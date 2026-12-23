#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Show,
    ToggleLauncher,
    StopAll,
    Exit,
}

#[cfg(windows)]
mod win_impl {
    use super::TrayAction;
    use crate::hotkey::parse_hotkey;
    use std::{
        ffi::c_void,
        sync::{Mutex, OnceLock},
    };
    use tokio::sync::mpsc;
    use windows::{
        core::{w, PCWSTR},
        Win32::{
            Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, WPARAM},
            System::LibraryLoader::GetModuleHandleW,
            System::Threading::CreateMutexW,
            UI::Input::KeyboardAndMouse::{
                HOT_KEY_MODIFIERS, RegisterHotKey, UnregisterHotKey,
            },
            UI::Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
                Shell_NotifyIconW,
            },
            UI::WindowsAndMessaging::{
                AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, CreateWindowExW,
                DefWindowProcW, DestroyMenu, DispatchMessageW, EnumWindows, FindWindowW,
                GetCursorPos, GetMessageW, GetWindowTextW, GetWindowThreadProcessId,
                HWND_NOTOPMOST, HWND_TOPMOST, IsWindow, LoadIconW, MF_SEPARATOR, MF_STRING, MSG,
                PostMessageW, PostQuitMessage, RegisterClassW, SWP_NOMOVE, SWP_NOSIZE,
                SW_HIDE, SW_RESTORE, SW_SHOW, SetForegroundWindow, SetWindowPos, ShowWindow,
                TPM_BOTTOMALIGN, TPM_LEFTALIGN, TrackPopupMenu, WM_APP, WM_COMMAND, WM_DESTROY,
                WM_HOTKEY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSW, CS_HREDRAW,
                CS_VREDRAW, IDI_APPLICATION, LR_DEFAULTCOLOR, WS_OVERLAPPED,
            },
        },
    };

    const TRAY_PNG: &[u8] = include_bytes!("../assets/32x32.png");
    const WM_TRAY_ICON: u32 = WM_APP + 1;
    const WM_UPDATE_HOTKEY: u32 = WM_APP + 2;
    const HOTKEY_LAUNCHER_ID: i32 = 1;
    const CMD_SHOW: usize = 1001;
    const CMD_LAUNCHER: usize = 1004;
    const CMD_STOP_ALL: usize = 1002;
    const CMD_EXIT: usize = 1003;

    static TRAY_TX: OnceLock<mpsc::UnboundedSender<TrayAction>> = OnceLock::new();
    static TRAY_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
    static MAIN_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
    static LAUNCHER_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
    static DESIRED_HOTKEY: Mutex<(bool, String)> = Mutex::new((true, String::new()));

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

    fn find_process_window_by_title(expected: &str) -> isize {
        struct SearchCtx<'a> {
            expected: &'a str,
            found: isize,
        }
        unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
            let ctx = unsafe { &mut *(lparam.0 as *mut SearchCtx<'_>) };
            let mut pid = 0u32;
            unsafe {
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                if pid == std::process::id() {
                    let mut buf = [0u16; 64];
                    let len = GetWindowTextW(hwnd, &mut buf);
                    if len > 0 {
                        let title = String::from_utf16_lossy(&buf[..len as usize]);
                        if title == ctx.expected {
                            ctx.found = hwnd.0 as isize;
                            return false.into();
                        }
                    }
                }
                true.into()
            }
        }
        let mut ctx = SearchCtx { expected, found: 0 };
        unsafe {
            let _ = EnumWindows(Some(enum_cb), LPARAM(&mut ctx as *mut SearchCtx<'_> as isize));
        }
        ctx.found
    }

    pub fn capture_main_hwnd() {
        let found = find_process_window_by_title("XON");
        if found != 0 {
            MAIN_HWND.store(found, std::sync::atomic::Ordering::Relaxed);
        }
    }

    pub fn capture_launcher_hwnd() {
        let found = find_process_window_by_title("XON Launcher");
        if found != 0 {
            LAUNCHER_HWND.store(found, std::sync::atomic::Ordering::Relaxed);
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

    pub fn hide_launcher_window() {
        capture_launcher_hwnd();
        let raw = LAUNCHER_HWND.load(std::sync::atomic::Ordering::Relaxed);
        if raw != 0 {
            let hwnd = HWND(raw as *mut c_void);
            unsafe {
                if IsWindow(Some(hwnd)).as_bool() {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
            }
        }
    }

    pub fn show_launcher_window(pinned: bool) {
        capture_launcher_hwnd();
        let raw = LAUNCHER_HWND.load(std::sync::atomic::Ordering::Relaxed);
        if raw != 0 {
            let hwnd = HWND(raw as *mut c_void);
            unsafe {
                if IsWindow(Some(hwnd)).as_bool() {
                    let _ = SetWindowPos(
                        hwnd,
                        Some(if pinned { HWND_TOPMOST } else { HWND_NOTOPMOST }),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE,
                    );
                    let _ = ShowWindow(hwnd, SW_SHOW);
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                    let _ = SetForegroundWindow(hwnd);
                }
            }
        }
    }

    pub fn set_window_topmost_by_title(title: &str, pinned: bool) {
        let raw = find_process_window_by_title(title);
        if raw != 0 {
            let hwnd = HWND(raw as *mut c_void);
            unsafe {
                if IsWindow(Some(hwnd)).as_bool() {
                    let _ = SetWindowPos(
                        hwnd,
                        Some(if pinned { HWND_TOPMOST } else { HWND_NOTOPMOST }),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE,
                    );
                }
            }
        }
    }

    pub fn is_launcher_visible() -> bool {
        capture_launcher_hwnd();
        let raw = LAUNCHER_HWND.load(std::sync::atomic::Ordering::Relaxed);
        if raw == 0 {
            return false;
        }
        let hwnd = HWND(raw as *mut c_void);
        unsafe {
            IsWindow(Some(hwnd)).as_bool()
                && windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd).as_bool()
        }
    }

    pub fn update_launcher_hotkey(enabled: bool, spec: &str) {
        if let Ok(mut guard) = DESIRED_HOTKEY.lock() {
            *guard = (enabled, spec.trim().to_string());
        }
        let raw = TRAY_HWND.load(std::sync::atomic::Ordering::Relaxed);
        if raw != 0 {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(raw as *mut c_void)),
                    WM_UPDATE_HOTKEY,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }

    fn apply_hotkey_on_tray_thread(hwnd: HWND) {
        unsafe {
            let _ = UnregisterHotKey(Some(hwnd), HOTKEY_LAUNCHER_ID);
        }
        let (enabled, spec) = DESIRED_HOTKEY
            .lock()
            .map(|g| g.clone())
            .unwrap_or((true, "Alt+Space".into()));
        if !enabled {
            return;
        }
        let effective = if spec.trim().is_empty() {
            "Alt+Space"
        } else {
            spec.trim()
        };
        if let Some((mods, vk)) = parse_hotkey(effective) {
            unsafe {
                let _ = RegisterHotKey(
                    Some(hwnd),
                    HOTKEY_LAUNCHER_ID,
                    HOT_KEY_MODIFIERS(mods),
                    vk,
                );
            }
        }
    }

    pub fn start_tray(tx: mpsc::UnboundedSender<TrayAction>, initial_enabled: bool, initial_hotkey: String) {
        let _ = TRAY_TX.set(tx);
        if let Ok(mut guard) = DESIRED_HOTKEY.lock() {
            *guard = (initial_enabled, initial_hotkey);
        }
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
            apply_hotkey_on_tray_thread(hwnd);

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
            let _ = UnregisterHotKey(Some(hwnd), HOTKEY_LAUNCHER_ID);
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        });
    }

    pub fn remove_tray() {
        let raw = TRAY_HWND.swap(0, std::sync::atomic::Ordering::Relaxed);
        if raw != 0 {
            let hwnd = HWND(raw as *mut c_void);
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_DESTROY, WPARAM(0), LPARAM(0));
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
            WM_HOTKEY => {
                if wparam.0 as i32 == HOTKEY_LAUNCHER_ID {
                    if let Some(tx) = TRAY_TX.get() {
                        let _ = tx.send(TrayAction::ToggleLauncher);
                    }
                }
                LRESULT(0)
            }
            WM_UPDATE_HOTKEY => {
                apply_hotkey_on_tray_thread(hwnd);
                LRESULT(0)
            }
            WM_TRAY_ICON => {
                let ev = (lparam.0 as u32) & 0xFFFF;
                if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                    if let Some(tx) = TRAY_TX.get() {
                        let _ = tx.send(TrayAction::Show);
                    }
                } else if ev == WM_RBUTTONUP {
                    if let Ok(menu) = CreatePopupMenu() {
                        let _ = AppendMenuW(menu, MF_STRING, CMD_LAUNCHER, PCWSTR(w!("快捷启动器").as_ptr()));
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
                        CMD_LAUNCHER => {
                            let _ = tx.send(TrayAction::ToggleLauncher);
                        }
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
    acquire_single_instance, capture_launcher_hwnd, capture_main_hwnd, hide_launcher_window,
    hide_main_window, is_launcher_visible, remove_tray, set_window_topmost_by_title,
    show_launcher_window, show_main_window, start_tray, update_launcher_hotkey,
};

#[cfg(not(windows))]
pub fn acquire_single_instance() -> bool {
    true
}
#[cfg(not(windows))]
pub fn capture_main_hwnd() {}
#[cfg(not(windows))]
pub fn capture_launcher_hwnd() {}
#[cfg(not(windows))]
pub fn hide_main_window() {}
#[cfg(not(windows))]
pub fn show_main_window() {}
#[cfg(not(windows))]
pub fn hide_launcher_window() {}
#[cfg(not(windows))]
pub fn show_launcher_window(_pinned: bool) {}
#[cfg(not(windows))]
pub fn set_window_topmost_by_title(_title: &str, _pinned: bool) {}
#[cfg(not(windows))]
pub fn is_launcher_visible() -> bool {
    false
}
#[cfg(not(windows))]
pub fn update_launcher_hotkey(_enabled: bool, _spec: &str) {}
#[cfg(not(windows))]
pub fn start_tray(_tx: mpsc::UnboundedSender<TrayAction>, _e: bool, _h: String) {}
#[cfg(not(windows))]
pub fn remove_tray() {}
