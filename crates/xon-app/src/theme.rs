use std::collections::BTreeSet;

use gpui_kit::{
    component::{ActiveTheme as _, Theme, ThemeMode},
    App, Hsla, Pixels, SharedString, TextRenderingMode, font, px, rgb, rgba,
};
use xon_core::AppSettings;

#[derive(Clone, Copy, Debug)]
pub struct ThemePresetMeta {
    pub id: &'static str,
    pub name: &'static str,
    pub is_light: bool,
    pub default_accent: &'static str,
    pub preview_sidebar: u32,
    pub preview_canvas: u32,
    pub preview_accent: u32,
    pub preview_success: u32,
}

pub const THEME_PRESETS: &[ThemePresetMeta] = &[
    ThemePresetMeta {
        id: "graphite",
        name: "Graphite Pro",
        is_light: false,
        default_accent: "#4DA3FF",
        preview_sidebar: 0x171A21,
        preview_canvas: 0x1B1F27,
        preview_accent: 0x4DA3FF,
        preview_success: 0x3AD884,
    },
    ThemePresetMeta {
        id: "nord",
        name: "Nord Frost",
        is_light: false,
        default_accent: "#88C0D0",
        preview_sidebar: 0x242933,
        preview_canvas: 0x2E3440,
        preview_accent: 0x88C0D0,
        preview_success: 0xA3BE8C,
    },
    ThemePresetMeta {
        id: "obsidian",
        name: "Obsidian OLED",
        is_light: false,
        default_accent: "#38BDF8",
        preview_sidebar: 0x0F1115,
        preview_canvas: 0x13161B,
        preview_accent: 0x38BDF8,
        preview_success: 0x34D399,
    },
    ThemePresetMeta {
        id: "tokyo",
        name: "Tokyo Slate",
        is_light: false,
        default_accent: "#7AA2F7",
        preview_sidebar: 0x161824,
        preview_canvas: 0x1A1B26,
        preview_accent: 0x7AA2F7,
        preview_success: 0x9ECE6A,
    },
    ThemePresetMeta {
        id: "paper",
        name: "Paper Light",
        is_light: true,
        default_accent: "#2563EB",
        preview_sidebar: 0xF5F6F8,
        preview_canvas: 0xFFFFFF,
        preview_accent: 0x2563EB,
        preview_success: 0x15803D,
    },
    ThemePresetMeta {
        id: "dawn",
        name: "Solar Dawn",
        is_light: true,
        default_accent: "#0D7F8C",
        preview_sidebar: 0xF2EEE5,
        preview_canvas: 0xFBF9F4,
        preview_accent: 0x0D7F8C,
        preview_success: 0x1D7A46,
    },
];

pub const ACCENT_PRESETS: &[&str] = &[
    "#4DA3FF", "#88C0D0", "#34D399", "#A78BFA", "#F59E0B", "#F472B6", "#FB7185", "#2563EB",
];

pub fn normalize_theme_id(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "nord" => "nord",
        "obsidian" => "obsidian",
        "tokyo" => "tokyo",
        "paper" | "light" => "paper",
        "dawn" => "dawn",
        _ => "graphite",
    }
}

pub fn preset_meta(id: &str) -> &'static ThemePresetMeta {
    let norm = normalize_theme_id(id);
    THEME_PRESETS
        .iter()
        .find(|p| p.id == norm)
        .unwrap_or(&THEME_PRESETS[0])
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DensityMode {
    Compact,
    Normal,
    Comfy,
}

#[derive(Clone, Copy)]
pub struct XonPalette {
    pub is_light: bool,
    pub bg_app: Hsla,
    pub bg_rail: Hsla,
    pub bg_sidebar: Hsla,
    pub bg_header: Hsla,
    pub bg_canvas: Hsla,
    pub bg_log: Hsla,
    pub bg_tabbar: Hsla,
    pub bg_tab_inactive: Hsla,
    pub bg_tab_hover: Hsla,
    pub bg_tab_active: Hsla,
    pub bg_surface: Hsla,
    pub bg_surface_strong: Hsla,
    pub bg_elevated: Hsla,
    pub bg_glass_modal: Hsla,
    pub bg_hover: Hsla,
    pub bg_selected: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    pub text: Hsla,
    pub text_muted: Hsla,
    pub text_subtle: Hsla,
    pub accent: Hsla,
    pub accent_soft: Hsla,
    pub accent_border: Hsla,
    pub on_accent: Hsla,
    pub success: Hsla,
    pub success_soft: Hsla,
    pub warning: Hsla,
    pub warning_soft: Hsla,
    pub error: Hsla,
    pub error_soft: Hsla,
    pub purple: Hsla,
    pub purple_soft: Hsla,
    pub scrim: Hsla,
    // 布局几何（iOS 圆润 / 标准 / 硬朗）
    pub r_sm: Pixels,
    pub r_md: Pixels,
    pub r_lg: Pixels,
    pub r_pane: Pixels,
    pub r_pill: Pixels,
    pub density: DensityMode,
    pub log_line_ratio: f32,
}

impl XonPalette {
    pub fn from_settings(s: &AppSettings) -> Self {
        let tid = normalize_theme_id(&s.theme);
        let meta = preset_meta(tid);
        let is_light = meta.is_light;
        let accent = parse_hex(&s.accent)
            .or_else(|| parse_hex(meta.default_accent))
            .unwrap_or_else(|| rgb(0x4DA3FF).into());
        let accent_soft = with_alpha(accent, if is_light { 0.13 } else { 0.16 });
        let accent_border = with_alpha(accent, if is_light { 0.42 } else { 0.38 });
        let bg_selected = with_alpha(accent, if is_light { 0.11 } else { 0.15 });

        let (
            bg_app,
            bg_rail,
            bg_sidebar,
            bg_canvas,
            mut bg_log,
            bg_elevated,
            text,
            text_muted,
            text_subtle,
            success,
            warning,
            error,
            purple,
        ): (
            Hsla, Hsla, Hsla, Hsla, Hsla, Hsla, Hsla, Hsla, Hsla, Hsla, Hsla, Hsla, Hsla,
        ) = match tid {
            "nord" => (
                rgb(0x1E222A).into(),
                rgb(0x252A34).into(),
                rgb(0x262B35).into(),
                rgb(0x2E3440).into(),
                rgb(0x232832).into(),
                rgb(0x3B4252).into(),
                rgb(0xECEFF4).into(),
                rgb(0xB8C1D1).into(),
                rgb(0x7C869B).into(),
                rgb(0xA3BE8C).into(),
                rgb(0xEBCB8B).into(),
                rgb(0xE2868F).into(),
                rgb(0xB48EAD).into(),
            ),
            "obsidian" => (
                rgb(0x090A0D).into(),
                rgb(0x101217).into(),
                rgb(0x101217).into(),
                rgb(0x14171D).into(),
                rgb(0x0B0C10).into(),
                rgb(0x1B1F27).into(),
                rgb(0xF0F2F6).into(),
                rgb(0x8F96A3).into(),
                rgb(0x5C6472).into(),
                rgb(0x34D399).into(),
                rgb(0xFBBF24).into(),
                rgb(0xF87171).into(),
                rgb(0xC084FC).into(),
            ),
            "tokyo" => (
                rgb(0x11121A).into(),
                rgb(0x171925).into(),
                rgb(0x171925).into(),
                rgb(0x1B1D2B).into(),
                rgb(0x131520).into(),
                rgb(0x24283B).into(),
                rgb(0xC8D3F5).into(),
                rgb(0x8C97C4).into(),
                rgb(0x59628C).into(),
                rgb(0x9ECE6A).into(),
                rgb(0xE0AF68).into(),
                rgb(0xF7768E).into(),
                rgb(0xBB9AF7).into(),
            ),
            "paper" => (
                rgb(0xE9EDF2).into(),
                rgb(0xF8F9FB).into(),
                rgb(0xF8F9FB).into(),
                rgb(0xFFFFFF).into(),
                rgb(0xFAFBFD).into(),
                rgb(0xFFFFFF).into(),
                rgb(0x181D27).into(),
                rgb(0x5C6574).into(),
                rgb(0x8C95A4).into(),
                rgb(0x15803D).into(),
                rgb(0xB45309).into(),
                rgb(0xDC2626).into(),
                rgb(0x7C3AED).into(),
            ),
            "dawn" => (
                rgb(0xE7E2D7).into(),
                rgb(0xF5F1E8).into(),
                rgb(0xF5F1E8).into(),
                rgb(0xFCF9F4).into(),
                rgb(0xF7F3EA).into(),
                rgb(0xFFFDF8).into(),
                rgb(0x25211B).into(),
                rgb(0x665E52).into(),
                rgb(0x958C7E).into(),
                rgb(0x1D7A46).into(),
                rgb(0xB5620A).into(),
                rgb(0xC9343E).into(),
                rgb(0x7E4AD6).into(),
            ),
            _ => (
                // graphite
                rgb(0x111318).into(),
                rgb(0x171A21).into(),
                rgb(0x171A21).into(),
                rgb(0x1B1F27).into(),
                rgb(0x13161C).into(),
                rgb(0x232833).into(),
                rgb(0xEEF1F6).into(),
                rgb(0x98A1AE).into(),
                rgb(0x687280).into(),
                rgb(0x3AD884).into(),
                rgb(0xF5C45E).into(),
                rgb(0xFF6B78).into(),
                rgb(0xB58EFF).into(),
            ),
        };

        if let Some(custom) = parse_hex(&s.custom_log_bg) {
            bg_log = custom;
        }

        let (r_sm, r_md, r_lg, r_pane, r_pill) = match s.radius.as_str() {
            "sharp" => (px(5.), px(8.), px(12.), px(8.), px(6.)),
            "normal" => (px(8.), px(12.), px(16.), px(12.), px(10.)),
            _ => (px(10.), px(14.), px(22.), px(16.), px(999.)),
        };

        let density = match s.density.as_str() {
            "compact" => DensityMode::Compact,
            "comfy" => DensityMode::Comfy,
            _ => DensityMode::Normal,
        };
        let log_line_ratio = (s.log_line_height.clamp(125, 200) as f32) / 100.0;
        let bg_glass_modal = with_alpha(bg_elevated, if is_light { 0.93 } else { 0.90 });

        Self {
            is_light,
            bg_app,
            bg_rail,
            bg_sidebar,
            bg_header: bg_app,
            bg_canvas,
            bg_log,
            bg_tabbar: if is_light {
                rgba(0x0F172A0B).into()
            } else {
                rgba(0x00000038).into()
            },
            bg_tab_inactive: if is_light {
                rgba(0xFFFFFFA8).into()
            } else {
                rgba(0xFFFFFF0B).into()
            },
            bg_tab_hover: if is_light {
                rgba(0xFFFFFFE8).into()
            } else {
                rgba(0xFFFFFF16).into()
            },
            bg_tab_active: if is_light {
                rgb(0xFFFFFF).into()
            } else {
                bg_elevated
            },
            bg_surface: if is_light {
                rgba(0x0F172A0B).into()
            } else {
                rgba(0xFFFFFF0E).into()
            },
            bg_surface_strong: if is_light {
                rgba(0x0F172A15).into()
            } else {
                rgba(0xFFFFFF1A).into()
            },
            bg_elevated,
            bg_glass_modal,
            bg_hover: if is_light {
                rgba(0x0F172A0F).into()
            } else {
                rgba(0xFFFFFF12).into()
            },
            bg_selected,
            border: if is_light {
                rgba(0x0F172A18).into()
            } else {
                rgba(0xFFFFFF16).into()
            },
            border_strong: if is_light {
                rgba(0x0F172A2B).into()
            } else {
                rgba(0xFFFFFF26).into()
            },
            text,
            text_muted,
            text_subtle,
            accent,
            accent_soft,
            accent_border,
            on_accent: rgb(0xFFFFFF).into(),
            success,
            success_soft: with_alpha(success, if is_light { 0.14 } else { 0.16 }),
            warning,
            warning_soft: with_alpha(warning, if is_light { 0.14 } else { 0.16 }),
            error,
            error_soft: with_alpha(error, if is_light { 0.14 } else { 0.16 }),
            purple,
            purple_soft: with_alpha(purple, if is_light { 0.14 } else { 0.16 }),
            scrim: if is_light {
                rgba(0x0F172A38).into()
            } else {
                rgba(0x05070C78).into()
            },
            r_sm,
            r_md,
            r_lg,
            r_pane,
            r_pill,
            density,
            log_line_ratio,
        }
    }
}

pub fn apply_xon_theme(settings: &AppSettings, cx: &mut App) -> XonPalette {
    let p = XonPalette::from_settings(settings);
    let dark = !p.is_light;
    let target_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    if cx.theme().mode != target_mode {
        Theme::change(target_mode, None, cx);
    }

    let resolved_ui_font = resolve_font_family(
        &settings.ui_font,
        &["Microsoft YaHei UI", "Segoe UI", ".SystemUIFont"],
        cx,
    );
    let resolved_log_font = resolve_font_family(
        &settings.log_font,
        &["JetBrains Mono", "Cascadia Mono", "Consolas", ".SystemUIFont"],
        cx,
    );

    let render_mode = if settings.text_rendering.eq_ignore_ascii_case("grayscale") {
        TextRenderingMode::Grayscale
    } else {
        TextRenderingMode::Subpixel
    };
    cx.set_text_rendering_mode(render_mode);

    Theme::update(cx, |theme| {
        let rem_px = (settings.ui_font_size.clamp(11, 18) as f32) / 0.875;
        theme.font_size = px(rem_px);
        theme.mono_font_size = px(settings.log_font_size.clamp(10, 18) as f32);
        theme.radius = p.r_sm;
        theme.radius_lg = p.r_md;
        theme.shadow = false;

        theme.font_family = resolved_ui_font;
        theme.mono_font_family = resolved_log_font;

        let pri_hover = p.accent.blend(rgba(0xFFFFFF24).into());
        let pri_active = p.accent.blend(rgba(0x0000001F).into());
        let err_hover = p.error.blend(rgba(0xFFFFFF22).into());

        let colors = &mut theme.colors;
        colors.background = p.bg_canvas;
        colors.foreground = p.text;
        colors.muted = p.bg_surface;
        colors.muted_foreground = p.text_muted;
        colors.border = p.border;
        colors.input = p.border_strong;
        colors.ring = with_alpha(p.accent, 0.45);
        colors.caret = p.accent;
        colors.selection = with_alpha(p.accent, 0.26);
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
        colors.tab_bar = p.bg_tabbar;
        colors.tab_active = p.bg_tab_active;
        colors.tab_active_foreground = p.text;
        colors.tab_foreground = p.text_muted;
        colors.accent = p.accent;
        colors.accent_foreground = p.text;
        colors.primary = p.accent;
        colors.primary_hover = pri_hover;
        colors.primary_active = pri_active;
        colors.primary_foreground = p.on_accent;
        colors.secondary = p.bg_surface;
        colors.secondary_hover = p.bg_surface_strong;
        colors.secondary_active = p.bg_hover;
        colors.secondary_foreground = p.text;
        colors.button = p.bg_surface;
        colors.button_hover = p.bg_surface_strong;
        colors.button_active = p.bg_hover;
        colors.button_foreground = p.text;
        colors.button_primary = p.accent;
        colors.button_primary_hover = pri_hover;
        colors.button_primary_active = pri_active;
        colors.button_primary_foreground = p.on_accent;
        colors.button_secondary = p.bg_surface;
        colors.button_secondary_hover = p.bg_surface_strong;
        colors.button_secondary_active = p.bg_hover;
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
        colors.switch = if dark {
            rgba(0xFFFFFF2E).into()
        } else {
            rgba(0x00000024).into()
        };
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

pub fn with_alpha(mut c: Hsla, a: f32) -> Hsla {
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
    if let Some(exact) = installed.iter().find(|n| n.eq_ignore_ascii_case(q)) {
        return Some(exact.clone());
    }
    let stripped = strip_font_weight_suffix(q);
    if !stripped.is_empty() && !stripped.eq_ignore_ascii_case(q) {
        if let Some(hit) = installed.iter().find(|n| n.eq_ignore_ascii_case(&stripped)) {
            return Some(hit.clone());
        }
    }
    let q_lower = q.to_ascii_lowercase();
    let aliases: &[&str] = if q.contains("微软雅黑") || q_lower.contains("microsoft yahei") {
        &["Microsoft YaHei UI", "Microsoft YaHei", "微软雅黑"]
    } else if q.contains("思源黑体") || q_lower.contains("source han sans") {
        &["Noto Sans CJK SC", "Source Han Sans SC", "Source Han Sans CN"]
    } else if q.contains("霞鹜文楷") || q_lower.contains("lxgw") {
        &["LXGW WenKai", "LXGW WenKai Mono"]
    } else {
        &[]
    };
    for alias in aliases {
        if let Some(hit) = installed.iter().find(|n| n.eq_ignore_ascii_case(alias)) {
            return Some(hit.clone());
        }
    }
    let base = if stripped.is_empty() { q } else { &stripped };
    let base_lower = base.to_ascii_lowercase();
    installed
        .iter()
        .filter(|n| n.to_ascii_lowercase().starts_with(&base_lower))
        .min_by_key(|n| n.len())
        .cloned()
}

fn strip_font_weight_suffix(name: &str) -> String {
    const WEIGHTS: &[&str] = &[
        "thin", "extralight", "ultralight", "light", "semilight", "book", "regular", "normal",
        "roman", "medium", "semibold", "demibold", "bold", "extrabold", "ultrabold", "heavy",
        "black",
    ];
    let mut parts: Vec<&str> = name.split_whitespace().collect();
    while let Some(&last) = parts.last() {
        let lower = last.to_ascii_lowercase();
        let is_w = WEIGHTS.contains(&lower.as_str());
        let is_num = last.len() <= 3 && last.chars().all(|c| c.is_ascii_digit());
        if (is_w || is_num) && parts.len() > 1 {
            parts.pop();
        } else {
            break;
        }
    }
    parts.join(" ")
}
