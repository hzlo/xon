/// 解析全局热键字符串（如 `"Alt+Space"`, `"Ctrl+Shift+K"`, `"Ctrl+Alt+Space"`）
/// 返回 `(modifiers, vk)`，modifiers 使用 Win32 `MOD_*` 位掩码。
#[cfg(windows)]
pub fn parse_hotkey(spec: &str) -> Option<(u32, u32)> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, VK_BACK, VK_DELETE, VK_END,
        VK_ESCAPE, VK_F1, VK_F2, VK_F3, VK_F4, VK_F5, VK_F6, VK_F7, VK_F8, VK_F9, VK_F10, VK_F11,
        VK_F12, VK_HOME, VK_INSERT, VK_OEM_1, VK_OEM_2, VK_OEM_3, VK_OEM_MINUS, VK_OEM_PLUS,
        VK_RETURN, VK_SPACE, VK_TAB,
    };

    let mut mods = MOD_NOREPEAT.0;
    let mut vk: Option<u32> = None;

    for raw in spec.split('+') {
        let part = raw.trim();
        if part.is_empty() {
            continue;
        }
        let lower = part.to_ascii_lowercase();
        match lower.as_str() {
            "alt" | "option" => mods |= MOD_ALT.0,
            "ctrl" | "control" => mods |= MOD_CONTROL.0,
            "shift" => mods |= MOD_SHIFT.0,
            "win" | "super" | "meta" | "cmd" => mods |= MOD_WIN.0,
            "space" => vk = Some(VK_SPACE.0 as u32),
            "enter" | "return" => vk = Some(VK_RETURN.0 as u32),
            "tab" => vk = Some(VK_TAB.0 as u32),
            "esc" | "escape" => vk = Some(VK_ESCAPE.0 as u32),
            "back" | "backspace" => vk = Some(VK_BACK.0 as u32),
            "delete" | "del" => vk = Some(VK_DELETE.0 as u32),
            "insert" | "ins" => vk = Some(VK_INSERT.0 as u32),
            "home" => vk = Some(VK_HOME.0 as u32),
            "end" => vk = Some(VK_END.0 as u32),
            "`" | "~" | "backtick" => vk = Some(VK_OEM_3.0 as u32),
            ";" | "semicolon" => vk = Some(VK_OEM_1.0 as u32),
            "/" | "slash" => vk = Some(VK_OEM_2.0 as u32),
            "-" | "minus" => vk = Some(VK_OEM_MINUS.0 as u32),
            "=" | "plus" | "equal" => vk = Some(VK_OEM_PLUS.0 as u32),
            "f1" => vk = Some(VK_F1.0 as u32),
            "f2" => vk = Some(VK_F2.0 as u32),
            "f3" => vk = Some(VK_F3.0 as u32),
            "f4" => vk = Some(VK_F4.0 as u32),
            "f5" => vk = Some(VK_F5.0 as u32),
            "f6" => vk = Some(VK_F6.0 as u32),
            "f7" => vk = Some(VK_F7.0 as u32),
            "f8" => vk = Some(VK_F8.0 as u32),
            "f9" => vk = Some(VK_F9.0 as u32),
            "f10" => vk = Some(VK_F10.0 as u32),
            "f11" => vk = Some(VK_F11.0 as u32),
            "f12" => vk = Some(VK_F12.0 as u32),
            s if s.len() == 1 => {
                let ch = s.as_bytes()[0].to_ascii_uppercase();
                if ch.is_ascii_alphanumeric() {
                    vk = Some(ch as u32);
                } else {
                    return None;
                }
            }
            _ => return None,
        }
    }

    // 必须至少带一个修饰键，避免把普通字母键劫持为全局热键
    let mod_mask = MOD_ALT.0 | MOD_CONTROL.0 | MOD_SHIFT.0 | MOD_WIN.0;
    if (mods & mod_mask) == 0 {
        return None;
    }
    vk.map(|code| (mods, code))
}

#[cfg(not(windows))]
pub fn parse_hotkey(_spec: &str) -> Option<(u32, u32)> {
    None
}
