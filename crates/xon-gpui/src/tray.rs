#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Show,
    StopAll,
    Exit,
}

#[cfg(windows)]
mod win_impl {
    use super::TrayAction;
    use std::{ffi::c_void, sync::OnceLock};
    use tokio::sync::mpsc;
    use windows::{
        core::{w, PCWSTR},
        Win32::{
            Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, WPARAM},
            System::LibraryLoader::GetModuleHandleW,
            System::Threading::CreateMutexW,
            UI::Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
                Shell_NotifyIconW,
            },
            UI::WindowsAndMessaging::{
                AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, CreateWindowExW,
                DefWindowProcW, DestroyMenu, DispatchMessageW, FindWindowW, GetCursorPos,
                GetMessageW, GetWindowThreadProcessId, LoadIconW, MF_SEPARATOR, MF_STRING,
                MSG, PostQuitMessage, RegisterClassW, SetForegroundWindow, ShowWindow,
                TPM_BOTTOMALIGN, TPM_LEFTALIGN, TrackPopupMenu, WM_APP, WM_COMMAND, WM_DESTROY,
                WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSW, CS_HREDRAW, CS_VREDRAW,
                IDI_APPLICATION, LR_DEFAULTCOLOR, SW_HIDE, SW_RESTORE, SW_SHOW, WS_OVERLAPPED,
                EnumWindows, IsWindow,
            },
        },
    };

    const TRAY_PNG: &[u8] = include_bytes!("../../../src-tauri/icons/32x32.png");
    const WM_TRAY_ICON: u32 = WM_APP + 1;
    const CMD_SHOW: usize = 1001;
    const CMD_STOP_ALL: usize = 1002;
    const CMD_EXIT: usize = 1003;

    static TRAY_TX: OnceLock<mpsc::UnboundedSender<TrayAction>> = OnceLock::new();
    static TRAY_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
    static MAIN_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

    pub fn acquire_single_instance() -> bool {
        unsafe {
            let Ok(_mutex) = CreateMutexW(None, false, w!("Local\\xon_gpui_single_instance_v1"))
            else {
                return true;
            };
            // Mutex 句柄故意保留至进程结束
            let _ = Box::leak(Box::new(_mutex));
            if GetLastError() == ERROR_ALREADY_EXISTS {
                if let Ok(hwnd) = FindWindowW(None, w!("XON")) {
                    if !hwnd.0.is_null() {
                        let _ = ShowWindow(hwnd, SW_RESTORE);
                        let _ = SetForegroundWindow(hwnd);
                    }
                }
                return false;
            }
            true
        }
    }

    pub fn capture_main_hwnd() {
        unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
            let mut pid = 0u32;
            unsafe {
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                if pid == std::process::id() {
                    let mut buf = [0u16; 32];
                    let len = windows::Win32::UI::WindowsAndMessaging::GetWindowTextW(hwnd, &mut buf);
                    if len > 0 {
                        let title = String::from_utf16_lossy(&buf[..len as usize]);
                        if title == "XON" {
                            *(lparam.0 as *mut isize) = hwnd.0 as isize;
                            return false.into();
                        }
                    }
                }
                true.into()
            }
        }
        let mut found: isize = 0;
        unsafe {
            let _ = EnumWindows(Some(enum_cb), LPARAM(&mut found as *mut isize as isize));
        }
        if found != 0 {
            MAIN_HWND.store(found, std::sync::atomic::Ordering::Relaxed);
        }
    }

    pub fn hide_main_window() {
        capture_main_hwnd();
        let raw = MAIN_HWND.load(std::sync::atomic::Ordering::Relaxed);
        if raw != 0 {
            let hwnd = HWND(raw as *mut c_void);
            unsafe {
                if IsWindow(Some(hwnd)).as_bool() {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
            }
        }
    }

    pub fn show_main_window() {
        capture_main_hwnd();
        let raw = MAIN_HWND.load(std::sync::atomic::Ordering::Relaxed);
        if raw != 0 {
            let hwnd = HWND(raw as *mut c_void);
            unsafe {
                if IsWindow(Some(hwnd)).as_bool() {
                    let _ = ShowWindow(hwnd, SW_SHOW);
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                    let _ = SetForegroundWindow(hwnd);
                }
            }
        }
    }

    pub fn start_tray(tx: mpsc::UnboundedSender<TrayAction>) {
        let _ = TRAY_TX.set(tx);
        std::thread::spawn(|| unsafe {
            let hinstance = GetModuleHandleW(None).unwrap_or_default();
            let class_name = w!("XonGpuiTrayHiddenWindow");
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(tray_wnd_proc),
                hInstance: hinstance.into(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let Ok(hwnd) = CreateWindowExW(
                Default::default(),
                class_name,
                w!("XON Tray"),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(hinstance.into()),
                None,
            ) else {
                return;
            };
            TRAY_HWND.store(hwnd.0 as isize, std::sync::atomic::Ordering::Relaxed);

            let hicon = CreateIconFromResourceEx(
                TRAY_PNG,
                true,
                0x0003_0000,
                32,
                32,
                LR_DEFAULTCOLOR,
            )
            .unwrap_or_else(|_| LoadIconW(None, IDI_APPLICATION).unwrap_or_default());

            let mut nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
                uCallbackMessage: WM_TRAY_ICON,
                hIcon: hicon,
                ..Default::default()
            };
            let tip: Vec<u16> = "XON 命令控制中心".encode_utf16().collect();
            let copy_len = tip.len().min(nid.szTip.len().saturating_sub(1));
            nid.szTip[..copy_len].copy_from_slice(&tip[..copy_len]);
            let _ = Shell_NotifyIconW(NIM_ADD, &nid);

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                DispatchMessageW(&msg);
            }
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        });
    }

    pub fn remove_tray() {
        let raw = TRAY_HWND.swap(0, std::sync::atomic::Ordering::Relaxed);
        if raw != 0 {
            let hwnd = HWND(raw as *mut c_void);
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                    Some(hwnd),
                    WM_DESTROY,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }

    unsafe extern "system" fn tray_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_TRAY_ICON => {
                let ev = (lparam.0 as u32) & 0xFFFF;
                if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                    if let Some(tx) = TRAY_TX.get() {
                        let _ = tx.send(TrayAction::Show);
                    }
                } else if ev == WM_RBUTTONUP {
                    if let Ok(menu) = CreatePopupMenu() {
                        let _ = AppendMenuW(menu, MF_STRING, CMD_SHOW, PCWSTR(w!("显示主窗口").as_ptr()));
                        let _ = AppendMenuW(menu, MF_STRING, CMD_STOP_ALL, PCWSTR(w!("停止全部命令").as_ptr()));
                        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                        let _ = AppendMenuW(menu, MF_STRING, CMD_EXIT, PCWSTR(w!("退出 XON").as_ptr()));
                        let mut pt = POINT::default();
                        let _ = GetCursorPos(&mut pt);
                        let _ = SetForegroundWindow(hwnd);
                        let _ = TrackPopupMenu(
                            menu,
                            TPM_LEFTALIGN | TPM_BOTTOMALIGN,
                            pt.x,
                            pt.y,
                            None,
                            hwnd,
                            None,
                        );
                        let _ = DestroyMenu(menu);
                    }
                }
                LRESULT(0)
            }
            WM_COMMAND => {
                let id = wparam.0 & 0xFFFF;
                if let Some(tx) = TRAY_TX.get() {
                    match id {
                        CMD_SHOW => {
                            let _ = tx.send(TrayAction::Show);
                        }
                        CMD_STOP_ALL => {
                            let _ = tx.send(TrayAction::StopAll);
                        }
                        CMD_EXIT => {
                            let _ = tx.send(TrayAction::Exit);
                        }
                        _ => {}
                    }
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

#[cfg(windows)]
pub use win_impl::{
    acquire_single_instance, capture_main_hwnd, hide_main_window, remove_tray, show_main_window,
    start_tray,
};

#[cfg(not(windows))]
pub fn acquire_single_instance() -> bool {
    true
}
#[cfg(not(windows))]
pub fn capture_main_hwnd() {}
#[cfg(not(windows))]
pub fn hide_main_window() {}
#[cfg(not(windows))]
pub fn show_main_window() {}
#[cfg(not(windows))]
pub fn start_tray(_tx: mpsc::UnboundedSender<TrayAction>) {}
#[cfg(not(windows))]
pub fn remove_tray() {}
