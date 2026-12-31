#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Show,
    StopAll,
    Exit,
}

#[cfg(windows)]
mod win_impl {
    use super::TrayAction;
    use std::{
        ffi::c_void,
        sync::{
            atomic::{AtomicBool, AtomicIsize, Ordering},
            OnceLock,
        },
    };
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
                DefWindowProcW, DestroyMenu, DispatchMessageW, EnumWindows, FindWindowW,
                GetCursorPos, GetMessageW, GetWindowTextW, GetWindowThreadProcessId, IsWindow,
                LoadIconW, PostMessageW, PostQuitMessage, RegisterClassW, SetForegroundWindow,
                ShowWindow, TrackPopupMenu, CS_HREDRAW, CS_VREDRAW, IDI_APPLICATION,
                LR_DEFAULTCOLOR, MF_SEPARATOR, MF_STRING, MSG, SW_HIDE, SW_RESTORE, SW_SHOW,
                TPM_BOTTOMALIGN, TPM_LEFTALIGN, WM_APP, WM_COMMAND, WM_DESTROY, WM_LBUTTONDBLCLK,
                WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSW, WS_OVERLAPPED,
            },
        },
    };

    const TRAY_PNG: &[u8] = include_bytes!("../assets/32x32.png");
    const WM_TRAY_ICON: u32 = WM_APP + 1;
    const CMD_SHOW: usize = 1001;
    const CMD_STOP_ALL: usize = 1002;
    const CMD_EXIT: usize = 1003;

    static TRAY_TX: OnceLock<mpsc::UnboundedSender<TrayAction>> = OnceLock::new();
    static TRAY_HWND: AtomicIsize = AtomicIsize::new(0);
    static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
    static WINDOW_VISIBLE: AtomicBool = AtomicBool::new(true);

    pub fn is_window_visible() -> bool {
        WINDOW_VISIBLE.load(Ordering::Relaxed)
    }

    pub fn acquire_single_instance() -> bool {
        unsafe {
            let Ok(mutex) = CreateMutexW(None, false, w!("Local\\xon_v2_single_instance")) else {
                return true;
            };
            let _ = Box::leak(Box::new(mutex));
            if GetLastError() == ERROR_ALREADY_EXISTS {
                if let Ok(hwnd) = FindWindowW(None, w!("XON")) {
                    if !hwnd.0.is_null() {
                        let _ = ShowWindow(hwnd, SW_SHOW);
                        let _ = ShowWindow(hwnd, SW_RESTORE);
                        let _ = SetForegroundWindow(hwnd);
                    }
                }
                return false;
            }
            true
        }
    }

    fn resolve_main_hwnd() -> Option<HWND> {
        let cached = MAIN_HWND.load(Ordering::Relaxed);
        if cached != 0 {
            let hwnd = HWND(cached as *mut c_void);
            if unsafe { IsWindow(Some(hwnd)).as_bool() } {
                return Some(hwnd);
            }
        }
        capture_main_hwnd();
        let updated = MAIN_HWND.load(Ordering::Relaxed);
        if updated != 0 {
            Some(HWND(updated as *mut c_void))
        } else {
            None
        }
    }

    pub fn capture_main_hwnd() {
        unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
            let mut pid = 0u32;
            unsafe {
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                if pid == std::process::id() {
                    let mut buf = [0u16; 32];
                    let len = GetWindowTextW(hwnd, &mut buf);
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
            MAIN_HWND.store(found, Ordering::Relaxed);
        }
    }

    pub fn hide_main_window() {
        WINDOW_VISIBLE.store(false, Ordering::Relaxed);
        if let Some(hwnd) = resolve_main_hwnd() {
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
    }

    pub fn show_main_window() {
        WINDOW_VISIBLE.store(true, Ordering::Relaxed);
        if let Some(hwnd) = resolve_main_hwnd() {
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
            }
        }
    }

    pub fn start_tray(tx: mpsc::UnboundedSender<TrayAction>) {
        let _ = TRAY_TX.set(tx);
        std::thread::spawn(|| unsafe {
            let hinstance = GetModuleHandleW(None).unwrap_or_default();
            let class_name = w!("XonV2TrayHiddenWindow");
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
            TRAY_HWND.store(hwnd.0 as isize, Ordering::Relaxed);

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
            let tip: Vec<u16> = "XON".encode_utf16().collect();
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
        let raw = TRAY_HWND.swap(0, Ordering::Relaxed);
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
            WM_TRAY_ICON => {
                let ev = (lparam.0 & 0xffff) as u32;
                match ev {
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                        if let Some(tx) = TRAY_TX.get() {
                            let _ = tx.send(TrayAction::Show);
                        }
                    }
                    WM_RBUTTONUP => unsafe {
                        show_context_menu(hwnd);
                    },
                    _ => {}
                }
                LRESULT(0)
            }
            WM_COMMAND => {
                let cmd = wparam.0 & 0xffff;
                if let Some(tx) = TRAY_TX.get() {
                    match cmd {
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
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    unsafe fn show_context_menu(hwnd: HWND) {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        let _ = AppendMenuW(menu, MF_STRING, CMD_SHOW, PCWSTR(w!("显示主窗口").as_ptr()));
        let _ = AppendMenuW(menu, MF_STRING, CMD_STOP_ALL, PCWSTR(w!("停止全部服务").as_ptr()));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, CMD_EXIT, PCWSTR(w!("退出 XON").as_ptr()));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let _ = TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_BOTTOMALIGN, pt.x, pt.y, None, hwnd, None);
        let _ = DestroyMenu(menu);
    }
}

#[cfg(not(windows))]
mod win_impl {
    use super::TrayAction;
    use tokio::sync::mpsc;
    pub fn is_window_visible() -> bool {
        true
    }
    pub fn acquire_single_instance() -> bool {
        true
    }
    pub fn capture_main_hwnd() {}
    pub fn hide_main_window() {}
    pub fn show_main_window() {}
    pub fn start_tray(_tx: mpsc::UnboundedSender<TrayAction>) {}
    pub fn remove_tray() {}
}

pub use win_impl::*;
