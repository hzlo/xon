use std::time::Duration;

use gpui_kit::{
    assets::IconName,
    base::InteractiveElementExt as _,
    component::{
        ActiveTheme as _, Icon, Sizable as _, h_flex,
    },
    Animation, AnimationExt as _, Context, FontWeight, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, StatefulInteractiveElement as _, Styled, Window,
    WindowControlArea, div, prelude::FluentBuilder as _, pulsating_between, px,
};

use crate::state::XonApp;

impl XonApp {
    pub fn render_title_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let running_count = self.running_by_key.len();
        let (total_cpu, total_mem) = self.total_cpu_and_mem();
        let is_macos = cfg!(target_os = "macos");
        let is_windows = cfg!(target_os = "windows");
        let is_linux = cfg!(target_os = "linux");
        let is_maximized = window.is_maximized();
        let close_hover_bg = cx.theme().danger;
        let close_hover_fg = cx.theme().danger_foreground;

        h_flex()
            .id("xon-title-bar")
            .flex_shrink_0()
            .w_full()
            .h(px(44.))
            .bg(p.bg_header)
            .items_center()
            .px_3()
            .gap_2()
            // 左侧品牌 + 拖拽/双击最大化热区（铺满左侧至居中搜索框的全部空白）
            .child(
                h_flex()
                    .id("xon-titlebar-drag-l")
                    .flex_1()
                    .min_w(px(96.))
                    .h_full()
                    .items_center()
                    .gap_2()
                    .when(is_macos, |row| row.pl(px(72.)))
                    .window_control_area(WindowControlArea::Drag)
                    .on_mouse_down(MouseButton::Right, |ev, window, _| {
                        window.show_window_menu(ev.position);
                    })
                    .on_double_click(|_, window, _| {
                        if cfg!(target_os = "macos") {
                            window.titlebar_double_click();
                        } else {
                            window.zoom_window();
                        }
                    })
                    // 新 Logo（几何双翼 + 绿色 ON 指示点）
                    .child(
                        h_flex()
                            .size(px(26.))
                            .rounded(px(8.))
                            .bg(p.bg_elevated)
                            .border_1()
                            .border_color(p.border_strong)
                            .items_center()
                            .justify_center()
                            .gap(px(1.))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(p.accent)
                                    .child("X"),
                            )
                            .child(div().size(px(5.)).rounded_full().bg(p.success)),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::BOLD)
                            .text_color(p.text)
                            .child("XON"),
                    ),
            )
            // 居中 Spotlight 胶囊命令面板触发器
            .child(
                h_flex()
                    .id("tb-cmd-palette")
                    .w(px(320.))
                    .flex_shrink_0()
                    .h(px(28.))
                    .px_3()
                    .rounded(p.r_pill)
                    .bg(p.bg_surface)
                    .border_1()
                    .border_color(p.border)
                    .items_center()
                    .justify_between()
                    .cursor_pointer()
                    .hover(|s| s.bg(p.bg_surface_strong).border_color(p.border_strong))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_palette_modal(window, cx);
                    }))
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .min_w_0()
                            .child(Icon::new(IconName::Search).xsmall().text_color(p.text_muted))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.text_muted)
                                    .truncate()
                                    .child("搜索服务、方案、主题…"),
                            ),
                    )
                    .child(
                        div()
                            .px_1p5()
                            .py(px(1.))
                            .rounded(p.r_pill)
                            .bg(p.bg_surface_strong)
                            .border_1()
                            .border_color(p.border)
                            .text_xs()
                            .text_color(p.text_subtle)
                            .child("Ctrl K"),
                    ),
            )
            // 右中空白拖拽/双击最大化热区
            .child(
                div()
                    .id("xon-titlebar-drag-r")
                    .flex_1()
                    .min_w(px(24.))
                    .h_full()
                    .window_control_area(WindowControlArea::Drag)
                    .on_mouse_down(MouseButton::Right, |ev, window, _| {
                        window.show_window_menu(ev.position);
                    })
                    .on_double_click(|_, window, _| {
                        if cfg!(target_os = "macos") {
                            window.titlebar_double_click();
                        } else {
                            window.zoom_window();
                        }
                    }),
            )
            // 右侧拖拽填充 + 高频运行控制 + 窗口控制
            .child(
                h_flex()
                    .h_full()
                    .items_center()
                    .gap_1p5()
                    .flex_shrink_0()
                    // 运行中灵动胶囊（含作业树 CPU / RAM）
                    .child(
                        h_flex()
                            .id("tb-running-pill")
                            .h(px(28.))
                            .px_2p5()
                            .gap_1p5()
                            .rounded(p.r_pill)
                            .bg(if running_count > 0 {
                                p.success_soft
                            } else {
                                p.bg_surface
                            })
                            .border_1()
                            .border_color(if running_count > 0 {
                                p.success
                            } else {
                                p.border
                            })
                            .items_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(p.bg_surface_strong))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if !this.running_by_key.is_empty() {
                                    this.running_menu_open = !this.running_menu_open;
                                    cx.notify();
                                }
                            }))
                            .child({
                                let dot = div().size(px(7.)).rounded_full().bg(if running_count > 0 {
                                    p.success
                                } else {
                                    p.text_subtle
                                });
                                if running_count > 0 && self.window_visible {
                                    dot.with_animation(
                                        "tb-running-pulse",
                                        Animation::new(Duration::from_millis(1800))
                                            .repeat()
                                            .with_easing(pulsating_between(0.4, 1.0)),
                                        |el, alpha| el.opacity(alpha),
                                    )
                                    .into_any_element()
                                } else {
                                    dot.into_any_element()
                                }
                            })
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.text)
                                    .child(format!("{running_count} 运行中")),
                            )
                            .when(running_count > 0, |row| {
                                row.child(
                                    div()
                                        .pl_1p5()
                                        .border_l_1()
                                        .border_color(p.border)
                                        .text_xs()
                                        .text_color(p.text_muted)
                                        .child(format!("CPU {total_cpu:.1}% · {total_mem}M")),
                                )
                            }),
                    )
                    .when(running_count > 0, |row| {
                        row.child(
                            h_flex()
                                .id("tb-stop-all")
                                .h(px(28.))
                                .px_2p5()
                                .gap_1()
                                .rounded(p.r_pill)
                                .bg(p.error_soft)
                                .border_1()
                                .border_color(p.error)
                                .items_center()
                                .cursor_pointer()
                                .text_xs()
                                .text_color(p.error)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.stop_all_running(cx);
                                }))
                                .child(Icon::new(IconName::Square).xsmall())
                                .child("全部停止"),
                        )
                    })
                    .child(div().w(px(1.)).h(px(14.)).mx_1().bg(p.border))
                    // 聚合日志胶囊
                    .child(
                        h_flex()
                            .id("tb-agg")
                            .h(px(28.))
                            .px_2p5()
                            .gap_1()
                            .rounded(p.r_pill)
                            .bg(if self.aggregate_mode {
                                p.accent_soft
                            } else {
                                p.bg_surface
                            })
                            .border_1()
                            .border_color(if self.aggregate_mode {
                                p.accent_border
                            } else {
                                p.border
                            })
                            .items_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(p.bg_surface_strong))
                            .text_xs()
                            .text_color(if self.aggregate_mode {
                                p.accent
                            } else {
                                p.text_muted
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.aggregate_mode = !this.aggregate_mode;
                                if this.aggregate_mode {
                                    this.recompute_aggregate();
                                }
                                cx.notify();
                            }))
                            .child(Icon::new(IconName::Layers).xsmall())
                            .child("聚合"),
                    )
                    // 方案栏开关胶囊
                    .child(
                        h_flex()
                            .id("tb-drawer")
                            .h(px(28.))
                            .px_2p5()
                            .gap_1()
                            .rounded(p.r_pill)
                            .bg(if self.scenario_drawer_open {
                                p.accent_soft
                            } else {
                                p.bg_surface
                            })
                            .border_1()
                            .border_color(if self.scenario_drawer_open {
                                p.accent_border
                            } else {
                                p.border
                            })
                            .items_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(p.bg_surface_strong))
                            .text_xs()
                            .text_color(if self.scenario_drawer_open {
                                p.accent
                            } else {
                                p.text_muted
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.scenario_drawer_open = !this.scenario_drawer_open;
                                cx.notify();
                            }))
                            .child(Icon::new(IconName::PanelRight).xsmall())
                            .child("方案"),
                    )
                    // 圆形窗口控制按钮
                    .when(is_windows || is_linux, |bar| {
                        bar.child(
                            h_flex()
                                .pl_1()
                                .gap_1()
                                .items_center()
                                .child(window_ctrl_btn(
                                    "win-min",
                                    IconName::WindowMinimize,
                                    WindowControlArea::Min,
                                    p.text_muted,
                                    p.bg_surface_strong,
                                    p.text,
                                    |window| window.minimize_window(),
                                ))
                                .child(window_ctrl_btn(
                                    "win-max",
                                    if is_maximized {
                                        IconName::WindowRestore
                                    } else {
                                        IconName::WindowMaximize
                                    },
                                    WindowControlArea::Max,
                                    p.text_muted,
                                    p.bg_surface_strong,
                                    p.text,
                                    |window| window.zoom_window(),
                                ))
                                .child(window_ctrl_btn(
                                    "win-close",
                                    IconName::WindowClose,
                                    WindowControlArea::Close,
                                    p.text_muted,
                                    close_hover_bg,
                                    close_hover_fg,
                                    |window| window.remove_window(),
                                )),
                        )
                    }),
            )
    }
}

fn window_ctrl_btn(
    id: &'static str,
    icon: IconName,
    area: WindowControlArea,
    fg: gpui_kit::Hsla,
    hover_bg: gpui_kit::Hsla,
    hover_fg: gpui_kit::Hsla,
    on_click_non_win: fn(&mut Window),
) -> impl IntoElement {
    div()
        .id(id)
        .flex()
        .size(px(28.))
        .rounded_full()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .text_color(fg)
        .hover(move |s| s.bg(hover_bg).text_color(hover_fg))
        .when(cfg!(target_os = "windows"), |el| {
            el.window_control_area(area)
        })
        .when(cfg!(not(target_os = "windows")), |el| {
            el.on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                on_click_non_win(window);
            })
        })
        .child(Icon::new(icon).xsmall())
}
