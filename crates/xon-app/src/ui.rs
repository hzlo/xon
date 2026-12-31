use gpui_kit::{
    assets::IconName,
    component::{
        Icon, Sizable as _, h_flex,
        input::{Input, InputState},
    },
    BoxShadow, Entity, FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled, Window, div, point,
    prelude::FluentBuilder as _, px, rgba,
};

use crate::theme::{XonPalette, with_alpha};

#[derive(Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum PillBtnVariant {
    Primary,
    Secondary,
    Danger,
    Ghost,
    Active,
}

/// 悬浮主卡片岛阴影（精致克制，不溢出裁切）
pub fn pane_shadows(p: XonPalette) -> Vec<BoxShadow> {
    if p.is_light {
        vec![
            BoxShadow {
                color: rgba(0x0F172A10).into(),
                offset: point(px(0.), px(2.)),
                blur_radius: px(6.),
                spread_radius: px(0.),
                inset: false,
            },
            BoxShadow {
                color: rgba(0xFFFFFFCC).into(),
                offset: point(px(0.), px(1.)),
                blur_radius: px(0.),
                spread_radius: px(0.),
                inset: true,
            },
        ]
    } else {
        vec![
            BoxShadow {
                color: rgba(0x0000003C).into(),
                offset: point(px(0.), px(2.)),
                blur_radius: px(8.),
                spread_radius: px(0.),
                inset: false,
            },
            BoxShadow {
                color: rgba(0xFFFFFF18).into(),
                offset: point(px(0.), px(1.)),
                blur_radius: px(0.),
                spread_radius: px(0.),
                inset: true,
            },
        ]
    }
}

/// 液态玻璃弹窗 / 浮层大阴影 + 晶莹内高光边
pub fn modal_shadows(p: XonPalette) -> Vec<BoxShadow> {
    if p.is_light {
        vec![
            BoxShadow {
                color: rgba(0x0F172A2B).into(),
                offset: point(px(0.), px(24.)),
                blur_radius: px(64.),
                spread_radius: px(-8.),
                inset: false,
            },
            BoxShadow {
                color: rgba(0x0F172A14).into(),
                offset: point(px(0.), px(6.)),
                blur_radius: px(18.),
                spread_radius: px(-2.),
                inset: false,
            },
            BoxShadow {
                color: rgba(0xFFFFFFF0).into(),
                offset: point(px(0.), px(1.5)),
                blur_radius: px(0.),
                spread_radius: px(0.),
                inset: true,
            },
        ]
    } else {
        vec![
            BoxShadow {
                color: rgba(0x00000099).into(),
                offset: point(px(0.), px(26.)),
                blur_radius: px(68.),
                spread_radius: px(-6.),
                inset: false,
            },
            BoxShadow {
                color: rgba(0x00000055).into(),
                offset: point(px(0.), px(6.)),
                blur_radius: px(18.),
                spread_radius: px(-2.),
                inset: false,
            },
            BoxShadow {
                color: rgba(0xFFFFFF2E).into(),
                offset: point(px(0.), px(1.)),
                blur_radius: px(0.),
                spread_radius: px(0.),
                inset: true,
            },
        ]
    }
}

/// 选中态 Tab 与分段控件滑块的干净浮起轻影（无 spread 脏边）
pub fn tab_active_shadows(p: XonPalette) -> Vec<BoxShadow> {
    if p.is_light {
        vec![BoxShadow {
            color: rgba(0x0F172A16).into(),
            offset: point(px(0.), px(1.)),
            blur_radius: px(4.),
            spread_radius: px(0.),
            inset: false,
        }]
    } else {
        vec![
            BoxShadow {
                color: rgba(0x00000048).into(),
                offset: point(px(0.), px(1.)),
                blur_radius: px(5.),
                spread_radius: px(0.),
                inset: false,
            },
            BoxShadow {
                color: rgba(0xFFFFFF1E).into(),
                offset: point(px(0.), px(1.)),
                blur_radius: px(0.),
                spread_radius: px(0.),
                inset: true,
            },
        ]
    }
}

/// 主按钮柔光立体阴影 + 顶高光
pub fn primary_btn_shadows(p: XonPalette) -> Vec<BoxShadow> {
    vec![
        BoxShadow {
            color: with_alpha(p.accent, if p.is_light { 0.34 } else { 0.38 }),
            offset: point(px(0.), px(4.)),
            blur_radius: px(12.),
            spread_radius: px(-2.),
            inset: false,
        },
        BoxShadow {
            color: rgba(0xFFFFFF44).into(),
            offset: point(px(0.), px(1.)),
            blur_radius: px(0.),
            spread_radius: px(0.),
            inset: true,
        },
    ]
}

/// 全应用统一圆润胶囊按钮
pub fn pill_btn(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    icon: Option<IconName>,
    variant: PillBtnVariant,
    compact: bool,
    disabled: bool,
    p: XonPalette,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    let (bg, hover_bg, border, fg): (Hsla, Hsla, Hsla, Hsla) = match variant {
        PillBtnVariant::Primary => (
            p.accent,
            p.accent.blend(rgba(0xFFFFFF22).into()),
            with_alpha(p.accent, 0.2),
            p.on_accent,
        ),
        PillBtnVariant::Secondary => (
            p.bg_surface,
            p.bg_surface_strong,
            p.border_strong,
            p.text,
        ),
        PillBtnVariant::Danger => (
            p.error_soft,
            with_alpha(p.error, 0.24),
            with_alpha(p.error, 0.35),
            p.error,
        ),
        PillBtnVariant::Active => (
            p.accent_soft,
            with_alpha(p.accent, 0.22),
            p.accent_border,
            p.accent,
        ),
        PillBtnVariant::Ghost => (
            rgba(0x00000000).into(),
            p.bg_hover,
            rgba(0x00000000).into(),
            p.text_muted,
        ),
    };

    let h = if compact { px(26.) } else { px(30.) };
    let px_pad = if compact { px(11.) } else { px(14.) };

    h_flex()
        .id(id.into())
        .h(h)
        .px(px_pad)
        .gap_1p5()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(p.r_pill)
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_xs()
        .font_weight(if matches!(variant, PillBtnVariant::Primary) {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(fg)
        .when(matches!(variant, PillBtnVariant::Primary) && !disabled, |el| {
            el.shadow(primary_btn_shadows(p))
        })
        .when(disabled, |el| el.opacity(0.45))
        .when(!disabled, |el| {
            el.cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_click(on_click)
        })
        .when_some(icon, |row, ic| row.child(Icon::new(ic).xsmall()))
        .child(label.into())
}

/// 统一圆润输入框容器（彻底解决原生 Input 方角/裁切不统一问题）
pub fn pill_input_box(
    input: &Entity<InputState>,
    compact: bool,
    p: XonPalette,
) -> impl IntoElement {
    let h = if compact { px(26.) } else { px(32.) };
    h_flex()
        .w_full()
        .h(h)
        .px_2p5()
        .items_center()
        .rounded(p.r_sm)
        .bg(p.bg_canvas)
        .border_1()
        .border_color(p.border_strong)
        .child(
            div().flex_1().min_w_0().child(if compact {
                Input::new(input).xsmall().appearance(false)
            } else {
                Input::new(input).small().appearance(false)
            }),
        )
}
