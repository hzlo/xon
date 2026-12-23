use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::config::data_dir;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppEntry {
    pub id: String,
    pub name: String,
    pub subtitle: String,
    pub target: String,
    pub args: String,
    pub launch_count: u32,
}

fn usage_path() -> PathBuf {
    data_dir().join("launcher_usage.json")
}

pub fn load_usage_counts() -> HashMap<String, u32> {
    let path = usage_path();
    let Ok(text) = fs::read_to_string(path) else {
        return HashMap::new();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

pub fn record_app_launch(target: &str) {
    let mut map = load_usage_counts();
    *map.entry(target.to_string()).or_insert(0) += 1;
    let path = usage_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_vec_pretty(&map) {
        let _ = fs::write(path, json);
    }
}

pub fn scan_installed_apps() -> Vec<AppEntry> {
    let usage = load_usage_counts();
    let mut seen: HashSet<String> = HashSet::new();
    let mut entries = Vec::new();

    // 1. 常用系统工具（内置直达）
    let builtins: &[(&str, &str, &str, &str)] = &[
        ("记事本 (Notepad)", "系统工具", "notepad.exe", ""),
        ("系统计算器 (Calc)", "系统工具", "calc.exe", ""),
        ("Windows 终端 (WT)", "系统工具", "wt.exe", ""),
        ("PowerShell", "系统工具", "powershell.exe", ""),
        ("命令提示符 (CMD)", "系统工具", "cmd.exe", ""),
        ("资源管理器 (Explorer)", "系统工具", "explorer.exe", ""),
        ("任务管理器 (TaskMgr)", "系统工具", "taskmgr.exe", ""),
        ("系统设置 (Settings)", "系统工具", "ms-settings:", ""),
        ("控制面板 (Control)", "系统工具", "control.exe", ""),
        ("注册表编辑器 (Regedit)", "系统工具", "regedit.exe", ""),
        ("服务管理 (Services)", "系统工具", "services.msc", ""),
        ("环境变量", "系统工具", "rundll32.exe", "sysdm.cpl,EditEnvironmentVariables"),
        ("远程桌面 (MSTSC)", "系统工具", "mstsc.exe", ""),
        ("画图 (Paint)", "系统工具", "mspaint.exe", ""),
        ("截图工具 (Snipping Tool)", "系统工具", "snippingtool.exe", ""),
    ];
    for (name, sub, target, args) in builtins {
        let key = name.to_ascii_lowercase();
        seen.insert(key);
        entries.push(AppEntry {
            id: format!("sys:{target}:{args}"),
            name: (*name).to_string(),
            subtitle: (*sub).to_string(),
            target: (*target).to_string(),
            args: (*args).to_string(),
            launch_count: *usage.get(*target).unwrap_or(&0),
        });
    }

    // 2. 扫描 Windows 开始菜单快捷方式
    #[cfg(windows)]
    {
        let mut roots = Vec::new();
        if let Ok(pd) = std::env::var("ProgramData") {
            roots.push((PathBuf::from(pd).join("Microsoft\\Windows\\Start Menu\\Programs"), "开始菜单"));
        }
        if let Ok(ad) = std::env::var("APPDATA") {
            roots.push((PathBuf::from(ad).join("Microsoft\\Windows\\Start Menu\\Programs"), "用户程序"));
        }
        for (root, label) in roots {
            if root.exists() {
                walk_shortcuts(&root, label, 0, &mut seen, &usage, &mut entries);
            }
        }
    }

    entries.sort_by(|a, b| {
        b.launch_count
            .cmp(&a.launch_count)
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    entries
}

#[cfg(windows)]
fn walk_shortcuts(
    dir: &Path,
    label: &str,
    depth: usize,
    seen: &mut HashSet<String>,
    usage: &HashMap<String, u32>,
    out: &mut Vec<AppEntry>,
) {
    if depth > 4 {
        return;
    }
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };
    for entry in read_dir.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk_shortcuts(&path, label, depth + 1, seen, usage, out);
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if ext != "lnk" && ext != "url" {
            continue;
        }
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .trim();
        if stem.is_empty() {
            continue;
        }
        let lower = stem.to_ascii_lowercase();
        // 过滤卸载、帮助、文档类噪音项
        if lower.contains("uninstall")
            || lower.contains("卸载")
            || lower.contains("readme")
            || lower.contains("website")
            || lower.contains("license")
            || lower.starts_with("help ")
        {
            continue;
        }
        if !seen.insert(lower) {
            continue;
        }
        let target = path.to_string_lossy().to_string();
        let parent_name = path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .filter(|n| !n.eq_ignore_ascii_case("Programs"))
            .unwrap_or(label);
        out.push(AppEntry {
            id: format!("app:{target}"),
            name: stem.to_string(),
            subtitle: parent_name.to_string(),
            launch_count: *usage.get(&target).unwrap_or(&0),
            target,
            args: String::new(),
        });
    }
}

pub fn launch_app(target: &str, args: &str) -> Result<(), String> {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return Err("启动目标为空".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use std::ffi::OsStr;
        use windows::{
            core::PCWSTR,
            Win32::UI::Shell::ShellExecuteW,
            Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        };
        let op: Vec<u16> = OsStr::new("open").encode_wide().chain(Some(0)).collect();
        let file: Vec<u16> = OsStr::new(trimmed).encode_wide().chain(Some(0)).collect();
        let param_wide: Vec<u16> = OsStr::new(args.trim()).encode_wide().chain(Some(0)).collect();
        let param_ptr = if args.trim().is_empty() {
            PCWSTR::null()
        } else {
            PCWSTR(param_wide.as_ptr())
        };
        let res = unsafe {
            ShellExecuteW(
                None,
                PCWSTR(op.as_ptr()),
                PCWSTR(file.as_ptr()),
                param_ptr,
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if (res.0 as isize) <= 32 {
            return Err(format!("启动失败 ({}): {trimmed}", res.0 as isize));
        }
        record_app_launch(trimmed);
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = args;
        Err("当前平台暂不支持应用启动器".into())
    }
}

/// 生成 RFC 4122 v4 风格随机 UUID（使用时间戳 + 原子计数 + SHA256 混洗，零额外依赖）
pub fn generate_uuid() -> String {
    use sha2::{Digest, Sha256};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();

    let mut hasher = Sha256::new();
    hasher.update(nanos.to_le_bytes());
    hasher.update(seq.to_le_bytes());
    hasher.update(pid.to_le_bytes());
    let hash = hasher.finalize();
    let mut b = [0u8; 16];
    b.copy_from_slice(&hash[..16]);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
    )
}
