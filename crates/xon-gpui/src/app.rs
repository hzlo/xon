use std::time::Duration;

use gpui_kit::{
    assets::IconName,
    base::InteractiveElementExt as _,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex, h_resizable, resizable_panel, v_flex,
    },
    Animation, AnimationExt as _, Context, FontWeight, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, MouseMoveEvent, ParentElement as _, StatefulInteractiveElement as _,
    Styled, Window, WindowControlArea, div, ease_out_quint, prelude::FluentBuilder as _,
    pulsating_between, px,
};

use crate::state::XonApp;

impl XonApp {
    fn render_title_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let running_count = self.running_by_key.len();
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
            .h(px(32.))
            .bg(p.bg_header)
            .border_b_1()
            .border_color(p.border)
            .items_center()
            .justify_between()
            // 仅左侧标题与空白区域作为窗口拖拽/双击最大化热区，避免遮挡右侧交互按钮的 WM_NCHITTEST 点击
            .child(
                h_flex()
                    .id("xon-titlebar-drag")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .items_center()
                    .gap_2()
                    .when(is_macos, |row| row.pl(px(76.)))
                    .when(!is_macos, |row| row.pl_3())
                    .when(!cfg!(target_family = "wasm"), |row| {
                        row.window_control_area(WindowControlArea::Drag)
                    })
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
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(div().size(px(7.)).rounded_full().bg(p.accent))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .child("XON"),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.text_subtle)
                            .truncate()
                            .child("命令控制中心"),
                    ),
            )
            // 交互按钮区：位于 WindowControlArea::Drag 之外，保证 Windows 下悬停与点击 100% 触发
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .px_2()
                    .flex_shrink_0()
                    .child(
                        Button::new("tb-toggle-scen")
                            .xsmall()
                            .when(self.scenario_drawer_open, |b| b.secondary())
                            .when(!self.scenario_drawer_open, |b| b.ghost())
                            .icon(Icon::new(IconName::PanelRight))
                            .label("方案栏")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.scenario_drawer_open = !this.scenario_drawer_open;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("tb-running-chip")
                            .xsmall()
                            .when(running_count > 0, |b| b.secondary())
                            .when(running_count == 0, |b| b.ghost())
                            .disabled(running_count == 0)
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .items_center()
                                    .when(running_count > 0, |row| {
                                        row.child(
                                            div()
                                                .size(px(6.))
                                                .rounded_full()
                                                .bg(p.success)
                                                .with_animation(
                                                    "tb-running-pulse",
                                                    Animation::new(Duration::from_millis(1600))
                                                        .repeat()
                                                        .with_easing(pulsating_between(0.35, 1.0)),
                                                    |el, alpha| el.opacity(alpha),
                                                ),
                                        )
                                    })
                                    .child(format!("{running_count} 运行中")),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                if !this.running_by_key.is_empty() {
                                    this.running_menu_open = !this.running_menu_open;
                                    cx.notify();
                                }
                            })),
                    )
                    .when(running_count > 0, |row| {
                        row.child(
                            Button::new("tb-stop-all")
                                .xsmall()
                                .danger()
                                .icon(Icon::new(IconName::Square))
                                .label("全部停止")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.stop_all_running(cx);
                                })),
                        )
                    })
                    .child(
                        Button::new("tb-export")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::Download))
                            .tooltip("导出配置")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.export_config_dialog(window, cx);
                            })),
                    )
                    .child(
                        Button::new("tb-import")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::Upload))
                            .tooltip("导入配置")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.import_config_dialog(window, cx);
                            })),
                    )
                    .child(
                        Button::new("tb-theme")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(if self.dark_mode {
                                IconName::Sun
                            } else {
                                IconName::Moon
                            }))
                            .tooltip("切换深色/浅色主题")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_theme(cx);
                            })),
                    )
                    .child(
                        Button::new("tb-reload")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::RefreshCw))
                            .tooltip("重新加载配置")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reload_config_from_disk(cx);
                            })),
                    )
                    .child(
                        if let Some(rel) = &self.available_update {
                            Button::new("tb-update")
                                .xsmall()
                                .secondary()
                                .icon(Icon::new(IconName::ArrowUp))
                                .label(format!("v{}", rel.version))
                                .tooltip(format!("发现新版本 v{}，点击查看并更新", rel.version))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_update_modal(cx);
                                }))
                        } else {
                            Button::new("tb-update")
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(IconName::ArrowUp))
                                .tooltip("检查 GitHub 更新")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_update_modal(cx);
                                }))
                        },
                    )
                    .child(
                        Button::new("tb-launcher")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::Search))
                            .tooltip(format!(
                                "快捷启动器与工具箱 ({})",
                                self.config.settings.launcher_hotkey
                            ))
                            .on_click(cx.listener(|this, _, _, _cx| {
                                this.toggle_launcher();
                            })),
                    )
                    .child(
                        Button::new("tb-settings")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::Settings))
                            .tooltip("设置")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_settings_modal(window, cx);
                            })),
                    ),
            )
            // Windows / Linux 窗口控制按钮（最小化 / 最大化还原 / 关闭）
            .when(is_windows || is_linux, |bar| {
                bar.child(
                    h_flex()
                        .h_full()
                        .flex_shrink_0()
                        .items_center()
                        .child(window_ctrl_btn(
                            "win-min",
                            IconName::WindowMinimize,
                            WindowControlArea::Min,
                            p.text,
                            p.bg_hover,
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
                            p.text,
                            p.bg_hover,
                            p.text,
                            |window| window.zoom_window(),
                        ))
                        .child(window_ctrl_btn(
                            "win-close",
                            IconName::WindowClose,
                            WindowControlArea::Close,
                            p.text,
                            close_hover_bg,
                            close_hover_fg,
                            |window| window.remove_window(),
                        )),
                )
            })
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if ev.keystroke.key == "escape" {
            if self.confirm_modal.is_some() {
                self.confirm_modal = None;
                cx.notify();
            } else if self.grants_modal.is_some() {
                self.grants_modal = None;
                cx.notify();
            } else if self.port_modal.is_some() {
                self.port_modal = None;
                cx.notify();
            } else if self.edit_modal.is_some() {
                self.edit_modal = None;
                cx.notify();
            } else if self.scenario_modal.is_some() {
                self.scenario_modal = None;
                cx.notify();
            } else if self.update_modal.as_ref().is_some_and(|u| !u.installing) {
                self.update_modal = None;
                cx.notify();
            } else if self.settings_modal.is_some() {
                self.settings_modal = None;
                cx.notify();
            } else if self.running_menu_open {
                self.running_menu_open = false;
                cx.notify();
            }
        }
    }
}

impl gpui_kit::Render for XonApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let target_rem = cx.theme().font_size;
        if window.rem_size() != target_rem {
            window.set_rem_size(target_rem);
        }
        let p = self.palette;
        let ui_font = cx.theme().font_family.clone();
        let ui_px = self.config.settings.ui_font_size.clamp(11, 18) as f32;
        v_flex()
            .id("xon-root")
            .size_full()
            .relative()
            .bg(p.bg_canvas)
            .text_color(p.text)
            .font_family(ui_font)
            .text_size(px(ui_px))
            .font_weight(FontWeight::NORMAL)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                let Some(drag) = this.modal_resize_drag else {
                    return;
                };
                let vp = window.viewport_size();
                let max_w = (f32::from(vp.width) - 48.0).max(400.0);
                let max_h = (f32::from(vp.height) - 48.0).max(300.0);
                let dx = f32::from(ev.position.x - drag.start_mouse.x);
                let dy = f32::from(ev.position.y - drag.start_mouse.y);
                let new_w = if drag.resize_x {
                    (drag.start_size.0 + dx * 2.0).clamp(360.0, max_w)
                } else {
                    drag.start_size.0
                };
                let new_h = if drag.resize_y {
                    (drag.start_size.1 + dy * 2.0).clamp(240.0, max_h)
                } else {
                    drag.start_size.1
                };
                this.modal_sizes.insert(drag.modal_id, (new_w, new_h));
                cx.notify();
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| {
                if this.modal_resize_drag.take().is_some() {
                    cx.notify();
                }
            }))
            .child(self.render_title_bar(window, cx))
            .when_some(self.load_error.as_ref(), |col, err| {
                col.child(
                    h_flex()
                        .px_3()
                        .py_1p5()
                        .bg(p.error_soft)
                        .border_b_1()
                        .border_color(p.error)
                        .text_xs()
                        .text_color(p.error)
                        .child(format!("配置加载失败，自动保存已禁用（原文件未被覆盖）：{err}"))
                        .with_animation(
                            "load-err-enter",
                            Animation::new(Duration::from_millis(180))
                                .with_easing(ease_out_quint()),
                            |el, t| el.opacity(t),
                        ),
                )
            })
            .child(
                div().flex().flex_1().min_h_0().size_full().child(
                    h_resizable("main-workspace-split")
                        .with_state(&self.main_resizable)
                        .child(
                            resizable_panel()
                                .size(px(290.))
                                .size_range(px(220.)..px(500.))
                                .fixed()
                                .child(self.render_sidebar_pane(window, cx)),
                        )
                        .child(resizable_panel().child(self.render_log_pane(cx)))
                        .child(
                            resizable_panel()
                                .visible(self.scenario_drawer_open)
                                .size(px(248.))
                                .size_range(px(200.)..px(400.))
                                .fixed()
                                .child(self.render_scenario_drawer(window, cx)),
                        ),
                ),
            )
            .children(self.render_overlays(window, cx))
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
        .w(px(36.))
        .h_full()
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
        .child(Icon::new(icon).small())
}
