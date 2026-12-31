//! Windows TCP 监听端口探测与外部占用进程排查/清理。

use std::collections::{BTreeSet, HashMap, HashSet};

use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortOccupant {
    pub pid: u32,
    pub process_name: String,
    pub port: u16,
    pub managed_by_xon: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command_name: Option<String>,
}

#[derive(Clone)]
pub(crate) struct ManagedMeta {
    pub run_id: String,
    pub command_name: String,
}

#[cfg(windows)]
fn collect_tcp_listeners_af(af: u32, out: &mut HashMap<u32, BTreeSet<u16>>) {
    use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR};
    use windows::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID, MIB_TCPROW_OWNER_PID,
        MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
    };
    use windows::Win32::Networking::WinSock::AF_INET;

    let mut size: u32 = 0;
    let first = unsafe {
        GetExtendedTcpTable(
            None,
            &mut size,
            false,
            af,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    };
    if first != ERROR_INSUFFICIENT_BUFFER.0 && first != NO_ERROR.0 {
        return;
    }
    if size == 0 {
        return;
    }

    let mut buf = vec![0u8; size as usize];
    for _ in 0..3 {
        let rc = unsafe {
            GetExtendedTcpTable(
                Some(buf.as_mut_ptr().cast()),
                &mut size,
                false,
                af,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        if rc == NO_ERROR.0 {
            if af == AF_INET.0 as u32 {
                if buf.len() < std::mem::size_of::<u32>() {
                    return;
                }
                let table = unsafe { &*(buf.as_ptr() as *const MIB_TCPTABLE_OWNER_PID) };
                let count = table.dwNumEntries as usize;
                let max_fit = buf
                    .len()
                    .saturating_sub(std::mem::size_of::<u32>())
                    / std::mem::size_of::<MIB_TCPROW_OWNER_PID>();
                let rows = unsafe {
                    std::slice::from_raw_parts(table.table.as_ptr(), count.min(max_fit))
                };
                for row in rows {
                    let port = u16::from_be((row.dwLocalPort & 0xffff) as u16);
                    if port > 0 && row.dwOwningPid > 0 {
                        out.entry(row.dwOwningPid).or_default().insert(port);
                    }
                }
            } else {
                if buf.len() < std::mem::size_of::<u32>() {
                    return;
                }
                let table = unsafe { &*(buf.as_ptr() as *const MIB_TCP6TABLE_OWNER_PID) };
                let count = table.dwNumEntries as usize;
                let max_fit = buf
                    .len()
                    .saturating_sub(std::mem::size_of::<u32>())
                    / std::mem::size_of::<MIB_TCP6ROW_OWNER_PID>();
                let rows = unsafe {
                    std::slice::from_raw_parts(table.table.as_ptr(), count.min(max_fit))
                };
                for row in rows {
                    let port = u16::from_be((row.dwLocalPort & 0xffff) as u16);
                    if port > 0 && row.dwOwningPid > 0 {
                        out.entry(row.dwOwningPid).or_default().insert(port);
                    }
                }
            }
            return;
        }
        if rc == ERROR_INSUFFICIENT_BUFFER.0 && size > buf.len() as u32 {
            buf.resize(size as usize, 0);
            continue;
        }
        return;
    }
}

/// 枚举当前本机所有处于 LISTEN 状态的 TCP 端口（按所属 PID 聚合）。
pub(crate) fn list_listening_tcp_by_pid() -> HashMap<u32, Vec<u16>> {
    let mut map: HashMap<u32, BTreeSet<u16>> = HashMap::new();
    #[cfg(windows)]
    {
        use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};
        collect_tcp_listeners_af(AF_INET.0 as u32, &mut map);
        collect_tcp_listeners_af(AF_INET6.0 as u32, &mut map);
    }
    map.into_iter()
        .map(|(pid, ports)| (pid, ports.into_iter().collect()))
        .collect()
}

#[cfg(windows)]
fn resolve_process_name(pid: u32) -> String {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return format!("PID {pid}");
        };
        let mut buf = vec![0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if ok && len > 0 {
            let full = String::from_utf16_lossy(&buf[..len as usize]);
            if let Some(name) = std::path::Path::new(&full).file_name().and_then(|s| s.to_str()) {
                return name.to_owned();
            }
            return full;
        }
        format!("PID {pid}")
    }
}

#[cfg(not(windows))]
fn resolve_process_name(pid: u32) -> String {
    format!("PID {pid}")
}

pub(crate) fn inspect_port(
    port: u16,
    managed: &HashMap<u32, ManagedMeta>,
) -> Result<Vec<PortOccupant>, String> {
    if port == 0 {
        return Err("端口号必须为 1~65535".into());
    }
    let by_pid = list_listening_tcp_by_pid();
    let mut occupants = Vec::new();
    for (pid, ports) in by_pid {
        if ports.contains(&port) {
            let meta = managed.get(&pid);
            occupants.push(PortOccupant {
                pid,
                process_name: resolve_process_name(pid),
                port,
                managed_by_xon: meta.is_some(),
                run_id: meta.map(|m| m.run_id.clone()),
                command_name: meta.map(|m| m.command_name.clone()),
            });
        }
    }
    occupants.sort_by_key(|o| o.pid);
    Ok(occupants)
}

pub(crate) fn kill_port_occupant(
    port: u16,
    pid: u32,
    managed_pids: &HashSet<u32>,
) -> Result<(), String> {
    if port == 0 {
        return Err("端口号必须为 1~65535".into());
    }
    if pid <= 4 || pid == std::process::id() {
        return Err(format!("拒绝终止系统或自身关键进程 PID {pid}"));
    }
    if managed_pids.contains(&pid) {
        return Err("该进程属于 XON 托管运行中的服务，请直接在 XON 中点击停止".into());
    }
    let by_pid = list_listening_tcp_by_pid();
    let still_on_port = by_pid
        .get(&pid)
        .is_some_and(|ports| ports.contains(&port));
    if !still_on_port {
        return Err(format!("PID {pid} 当前未监听端口 {port}（可能已退出）"));
    }

    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{
            OpenProcess, TerminateProcess, PROCESS_TERMINATE,
        };

        let handle = OpenProcess(PROCESS_TERMINATE, false, pid)
            .map_err(|e| format!("无法打开进程 {pid}: {e}"))?;
        let res = TerminateProcess(handle, 1);
        let _ = CloseHandle(handle);
        res.map_err(|e| format!("结束进程 {pid} 失败: {e}"))?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (port, pid, managed_pids);
        Err("仅支持在 Windows 下结束进程".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn detects_local_listening_tcp_port_for_current_pid() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
        let port = listener.local_addr().unwrap().port();
        let pid = std::process::id();

        let by_pid = list_listening_tcp_by_pid();
        let my_ports = by_pid.get(&pid).expect("current pid must be in TCP listener table");
        assert!(
            my_ports.contains(&port),
            "expected port {port} in {:?} for pid {pid}",
            my_ports
        );

        let managed = HashMap::new();
        let occ = inspect_port(port, &managed).unwrap();
        assert!(occ.iter().any(|o| o.pid == pid && !o.managed_by_xon));
        drop(listener);
    }
}
