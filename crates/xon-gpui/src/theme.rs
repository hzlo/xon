use std::collections::BTreeSet;

use gpui_kit::{
    component::{ActiveTheme as _, Theme, ThemeMode},
    App, Hsla, SharedString, TextRenderingMode, font, px, rgb, rgba,
};

/// 主题调色板
#[derive(Clone, Copy)]
pub struct XonPalette {
    pub bg_canvas: Hsla,
    pub bg_sidebar: Hsla,
    pub bg_header: Hsla,
    pub bg_surface: Hsla,
    pub bg_elevated: Hsla,
    pub bg_group: Hsla,
    pub bg_hover: Hsla,
    pub bg_selected: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    pub text: Hsla,
    pub text_muted: Hsla,
    pub text_subtle: Hsla,
    pub accent: Hsla,
    pub accent_soft: Hsla,
    pub on_accent: Hsla,
    pub success: Hsla,
    pub success_soft: Hsla,
    pub warning: Hsla,
    pub warning_soft: Hsla,
    pub error: Hsla,
    pub error_soft: Hsla,
    pub scrim: Hsla,
}

impl XonPalette {
    pub fn dark(accent_hex: &str) -> Self {
        // 兼容历史默认色 #88C0D0：自动映射为更温润的 macOS 天蓝 #3B9AF6
        let accent = parse_hex(accent_hex)
            .filter(|_| !accent_hex.eq_ignore_ascii_case("#88C0D0"))
            .unwrap_or_else(|| rgb(0x3B9AF6).into());
        let accent_soft = with_alpha(accent, 0.18);
        Self {
            bg_canvas: rgb(0x27292F).into(),
            bg_sidebar: rgb(0x202227).into(),
            bg_header: rgb(0x202227).into(),
            bg_surface: rgba(0xFFFFFF0D).into(),
            bg_elevated: rgb(0x2C2F36).into(),
            bg_group: rgb(0x343841).into(),
            bg_hover: rgba(0xFFFFFF0D).into(),
            bg_selected: rgba(0xFFFFFF16).into(),
            border: rgba(0xFFFFFF12).into(),
            border_strong: rgba(0xFFFFFF22).into(),
            text: rgb(0xE6E8EE).into(),
            text_muted: rgb(0x949AA6).into(),
            text_subtle: rgb(0x686E7A).into(),
            accent,
            accent_soft,
            on_accent: rgb(0xFFFFFF).into(),
            success: rgb(0x63C784).into(),
            success_soft: rgba(0x63C78420).into(),
            warning: rgb(0xE5C07B).into(),
            warning_soft: rgba(0xE5C07B1E).into(),
            error: rgb(0xE06C75).into(),
            error_soft: rgba(0xE06C7522).into(),
            scrim: rgba(0x0B0D1258).into(),
        }
    }

    pub fn light(accent_hex: &str) -> Self {
        let accent = parse_hex(accent_hex)
            .filter(|_| !accent_hex.eq_ignore_ascii_case("#88C0D0"))
            .unwrap_or_else(|| rgb(0x0A84FF).into());
        let accent_soft = with_alpha(accent, 0.13);
        Self {
            bg_canvas: rgb(0xFFFFFF).into(),
            bg_sidebar: rgb(0xF5F6F8).into(),
            bg_header: rgb(0xF5F6F8).into(),
            bg_surface: rgba(0x00000008).into(),
            bg_elevated: rgb(0xFFFFFF).into(),
            bg_group: rgb(0xF2F3F7).into(),
            bg_hover: rgba(0x0000000A).into(),
            bg_selected: rgba(0x00000010).into(),
            border: rgba(0x00000012).into(),
            border_strong: rgba(0x00000022).into(),
            text: rgb(0x1D2026).into(),
            text_muted: rgb(0x6B7280).into(),
            text_subtle: rgb(0x9CA3AF).into(),
            accent,
            accent_soft,
            on_accent: rgb(0xFFFFFF).into(),
            success: rgb(0x16A34A).into(),
            success_soft: rgba(0x16A34A18).into(),
            warning: rgb(0xD97706).into(),
            warning_soft: rgba(0xD9770616).into(),
            error: rgb(0xDC2626).into(),
            error_soft: rgba(0xDC262614).into(),
            scrim: rgba(0x0F172A40).into(),
        }
    }
}

pub fn apply_xon_theme(
    dark: bool,
    accent_hex: &str,
    ui_font: &str,
    log_font: &str,
    ui_size: u32,
    log_size: u32,
    text_rendering: &str,
    cx: &mut App,
) -> XonPalette {
    let target_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    if cx.theme().mode != target_mode {
        Theme::change(target_mode, None, cx);
    }

    let p = if dark {
        XonPalette::dark(accent_hex)
    } else {
        XonPalette::light(accent_hex)
    };

    let resolved_ui_font = resolve_font_family(
        ui_font,
        &[".SystemUIFont", "Microsoft YaHei UI", "Microsoft YaHei", "Segoe UI"],
        cx,
    );
    let resolved_log_font = resolve_font_family(
        log_font,
        &["JetBrains Mono", "Cascadia Mono", "Consolas", ".SystemUIFont"],
        cx,
    );

    let render_mode = if text_rendering.eq_ignore_ascii_case("subpixel") {
        TextRenderingMode::Subpixel
    } else {
        TextRenderingMode::Grayscale
    };
    cx.set_text_rendering_mode(render_mode);

    Theme::update(cx, |theme| {
        // PopupMenu / Button::small / 主标签使用 .text_sm() (0.875 * rem_size)，
        // 按 0.875 反推保证右键菜单与常规文本不超过用户设定的界面字号(11..18)
        let rem_px = (ui_size.clamp(11, 18) as f32) / 0.875;
        theme.font_size = px(rem_px);
        theme.mono_font_size = px(log_size.clamp(10, 18) as f32);
        theme.radius = px(5.);
        theme.radius_lg = px(12.);
        theme.shadow = false;

        theme.font_family = resolved_ui_font;
        theme.mono_font_family = resolved_log_font;

        let sec_bg: Hsla = if dark {
            rgba(0xFFFFFF12).into()
        } else {
            rgb(0xEBEEF3).into()
        };
        let sec_hover: Hsla = if dark {
            rgba(0xFFFFFF1C).into()
        } else {
            rgb(0xE0E5ED).into()
        };
        let sec_active: Hsla = if dark {
            rgba(0xFFFFFF26).into()
        } else {
            rgb(0xD4DCE6).into()
        };
        let pri_hover = p.accent.blend(rgba(0xFFFFFF26).into());
        let pri_active = p.accent.blend(rgba(0x0000001F).into());
        let err_hover = p.error.blend(rgba(0xFFFFFF22).into());

        let colors = &mut theme.colors;
        colors.background = p.bg_canvas;
        colors.foreground = p.text;
        colors.muted = p.bg_surface;
        colors.muted_foreground = p.text_muted;
        colors.border = p.border;
        colors.input = p.border;
        colors.ring = with_alpha(p.accent, 0.45);
        colors.caret = p.accent;
        colors.selection = with_alpha(p.accent, 0.25);
        colors.popover = p.bg_elevated;
        colors.popover_foreground = p.text;
        colors.sidebar = p.bg_sidebar;
        colors.sidebar_border = p.border;
        colors.sidebar_foreground = p.text;
        colors.sidebar_accent = p.bg_selected;
        colors.sidebar_accent_foreground = p.text;
        colors.title_bar = p.bg_header;
        colors.title_bar_border = p.border;
        colors.status_bar = p.bg_header;
        colors.status_bar_border = p.border;
        colors.tab_bar = p.bg_header;
        colors.tab_active = p.bg_canvas;
        colors.tab_active_foreground = p.text;
        colors.tab_foreground = p.text_muted;
        colors.accent = p.accent;
        colors.accent_foreground = p.text;
        colors.primary = p.accent;
        colors.primary_hover = pri_hover;
        colors.primary_active = pri_active;
        colors.primary_foreground = p.on_accent;
        colors.secondary = sec_bg;
        colors.secondary_hover = sec_hover;
        colors.secondary_active = sec_active;
        colors.secondary_foreground = p.text;
        colors.button = sec_bg;
        colors.button_hover = sec_hover;
        colors.button_active = sec_active;
        colors.button_foreground = p.text;
        colors.button_primary = p.accent;
        colors.button_primary_hover = pri_hover;
        colors.button_primary_active = pri_active;
        colors.button_primary_foreground = p.on_accent;
        colors.button_secondary = sec_bg;
        colors.button_secondary_hover = sec_hover;
        colors.button_secondary_active = sec_active;
        colors.button_secondary_foreground = p.text;
        colors.list = p.bg_sidebar;
        colors.list_hover = p.bg_hover;
        colors.list_active = p.bg_selected;
        colors.list_active_border = p.accent;
        colors.success = p.success;
        colors.warning = p.warning;
        colors.danger = p.error;
        colors.danger_hover = err_hover;
        colors.danger_foreground = p.on_accent;
        colors.button_danger = p.error;
        colors.button_danger_hover = err_hover;
        colors.button_danger_foreground = p.on_accent;
        colors.switch = if dark { rgba(0xFFFFFF2E).into() } else { rgba(0x00000026).into() };
        colors.switch_thumb = rgb(0xFFFFFF).into();
        colors.link = p.accent;
    });

    cx.refresh_windows();
    p
}

pub fn parse_hex(raw: &str) -> Option<Hsla> {
    let hex = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
    if hex.len() != 6 {
        return None;
    }
    let val = u32::from_str_radix(hex, 16).ok()?;
    Some(rgb(val).into())
}

fn with_alpha(mut c: Hsla, a: f32) -> Hsla {
    c.a = a;
    c
}

pub fn format_duration(ms: u64) -> String {
    let total_secs = ms / 1000;
    let h = total_secs / 3600;
    let m = (total_secs % 3600) / 60;
    let s = total_secs % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

pub fn format_hms(ms: u64) -> String {
    let total_secs = (ms / 1000) % 86_400;
    let h = total_secs / 3600;
    let m = (total_secs % 3600) / 60;
    let s = total_secs % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

/// 枚举 DirectWrite（当前平台文本系统）真正可识别的字体家族列表
pub fn available_font_families(cx: &App) -> Vec<String> {
    let mut set = BTreeSet::new();
    for name in cx.text_system().all_font_names() {
        let trimmed = name.trim();
        if !trimmed.is_empty() && !trimmed.starts_with('.') {
            set.insert(trimmed.to_owned());
        }
    }
    if set.is_empty() {
        for name in xon_core::process::list_fonts() {
            let trimmed = name.trim();
            if !trimmed.is_empty() {
                set.insert(trimmed.to_owned());
            }
        }
    }
    set.into_iter().collect()
}

fn is_font_installed(family: &str, cx: &App) -> bool {
    let ts = cx.text_system();
    if ts.all_font_names().is_empty() {
        return false;
    }
    ts.resolve_font(&font(family.to_owned()))
        != ts.resolve_font(&font("__xon_missing_font_family__".to_owned()))
}

/// 将用户配置或 GDI 枚举字体名解析为 DirectWrite 可命中的真实 Family Name
pub fn resolve_font_family(requested: &str, fallbacks: &[&str], cx: &App) -> SharedString {
    let installed = cx.text_system().all_font_names();
    let trimmed = requested.trim();
    if !trimmed.is_empty() {
        for raw_part in trimmed.split(',') {
            let part = raw_part.trim().trim_matches(|c| c == '"' || c == '\'');
            if part.is_empty() {
                continue;
            }
            if let Some(hit) = match_font_in_list(part, &installed) {
                return hit.into();
            }
            if part.eq_ignore_ascii_case(".SystemUIFont") || is_font_installed(part, cx) {
                return part.to_owned().into();
            }
        }
    }

    for fb in fallbacks {
        if *fb == ".SystemUIFont" {
            return ".SystemUIFont".into();
        }
        if let Some(hit) = match_font_in_list(fb, &installed) {
            return hit.into();
        }
        if is_font_installed(fb, cx) {
            return (*fb).to_owned().into();
        }
    }

    ".SystemUIFont".into()
}

fn match_font_in_list(query: &str, installed: &[String]) -> Option<String> {
    let q = query.trim();
    if q.is_empty() {
        return None;
    }

    // 1. 精确大小写不敏感匹配
    if let Some(exact) = installed.iter().find(|n| n.eq_ignore_ascii_case(q)) {
        return Some(exact.clone());
    }

    // 2. 剥离 GDI 字重/编号后缀（如 "Alibaba PuHuiTi 3.0 55 Regular" -> "Alibaba PuHuiTi 3.0"）
    let stripped = strip_font_weight_suffix(q);
    if !stripped.is_empty() && !stripped.eq_ignore_ascii_case(q) {
        if let Some(hit) = installed.iter().find(|n| n.eq_ignore_ascii_case(&stripped)) {
            return Some(hit.clone());
        }
    }

    // 3. 常见中文字体别名与多语言家族名映射
    let q_lower = q.to_ascii_lowercase();
    let alias_prefixes: &[&str] = if q.contains("阿里巴巴普惠体")
        || q.contains("普惠体")
        || q_lower.contains("alibaba puhuiti")
        || q_lower.contains("alibabapuhuiti")
    {
        &[
            "阿里巴巴普惠体 3.0",
            "Alibaba PuHuiTi 3.0",
            "阿里巴巴普惠体 2.0",
            "Alibaba PuHuiTi 2.0",
            "Alibaba PuHuiTi",
            "AlibabaPuHuiTi",
            "阿里巴巴普惠体",
        ]
    } else if q.contains("微软雅黑") || q_lower.contains("microsoft yahei") {
        &["Microsoft YaHei UI", "Microsoft YaHei", "微软雅黑"]
    } else if q.contains("思源黑体") || q_lower.contains("source han sans") {
        &["Noto Sans CJK SC", "Source Han Sans SC", "Source Han Sans CN"]
    } else if q.contains("苹方") || q_lower.contains("pingfang") {
        &["PingFang SC", "PingFang"]
    } else if q.contains("霞鹜文楷") || q_lower.contains("lxgw") {
        &["LXGW WenKai", "LXGW WenKai Mono"]
    } else if q == "黑体" {
        &["SimHei"]
    } else if q == "宋体" {
        &["SimSun"]
    } else {
        &[]
    };

    for alias in alias_prefixes {
        if let Some(hit) = installed.iter().find(|n| n.eq_ignore_ascii_case(alias)) {
            return Some(hit.clone());
        }
        let a_lower = alias.to_ascii_lowercase();
        if let Some(hit) = installed
            .iter()
            .filter(|n| n.to_ascii_lowercase().starts_with(&a_lower))
            .min_by_key(|n| n.len())
        {
            return Some(hit.clone());
        }
    }

    // 4. 前缀匹配（选最短基础家族名，避免误选细/粗特定子变体）
    let base = if stripped.is_empty() { q } else { &stripped };
    let base_lower = base.to_ascii_lowercase();
    installed
        .iter()
        .filter(|n| n.to_ascii_lowercase().starts_with(&base_lower))
        .min_by_key(|n| n.len())
        .cloned()
}

fn strip_font_weight_suffix(name: &str) -> String {
    const WEIGHT_TOKENS: &[&str] = &[
        "thin", "extralight", "ultralight", "light", "semilight", "book", "regular", "normal",
        "roman", "medium", "semibold", "demibold", "bold", "extrabold", "ultrabold", "heavy",
        "black", "extrablack", "r", "m", "b", "l", "h",
    ];
    let mut parts: Vec<&str> = name.split_whitespace().collect();
    while let Some(&last) = parts.last() {
        let lower = last.to_ascii_lowercase();
        let is_weight = WEIGHT_TOKENS.contains(&lower.as_str());
        let is_num_code = last.len() <= 3 && last.chars().all(|c| c.is_ascii_digit());
        if (is_weight || is_num_code) && parts.len() > 1 {
            parts.pop();
        } else {
            break;
        }
    }
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use super::{match_font_in_list, strip_font_weight_suffix};

    #[test]
    fn resolves_gdi_style_and_chinese_font_aliases() {
        let installed = vec![
            "Alibaba PuHuiTi 3.0".to_string(),
            "Microsoft YaHei".to_string(),
            "JetBrains Mono".to_string(),
        ];
        assert_eq!(strip_font_weight_suffix("Alibaba PuHuiTi 3.0 55 Regular"), "Alibaba PuHuiTi 3.0");
        assert_eq!(
            match_font_in_list("Alibaba PuHuiTi 3.0 55 Regular", &installed).as_deref(),
            Some("Alibaba PuHuiTi 3.0")
        );
        assert_eq!(
            match_font_in_list("阿里巴巴普惠体", &installed).as_deref(),
            Some("Alibaba PuHuiTi 3.0")
        );
        assert_eq!(
            match_font_in_list("微软雅黑", &installed).as_deref(),
            Some("Microsoft YaHei")
        );
    }
}
