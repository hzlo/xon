use gpui_kit::{
    component::{ActiveTheme as _, h_flex, h_resizable, resizable_panel, v_flex},
    Context, FontWeight, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _,
    Styled, Window, div, prelude::FluentBuilder as _, px,
};

use crate::state::XonApp;

impl XonApp {
    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        let ctrl = ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform;

        if ctrl && key.eq_ignore_ascii_case("k") {
            if self.palette_modal.is_some() {
                self.palette_modal = None;
                cx.notify();
            } else {
                self.open_palette_modal(window, cx);
            }
            return;
        }

        if self.palette_modal.is_some() {
            if key == "down" {
                let len = self.palette_items().len();
                if len > 0 {
                    if let Some(pm) = &mut self.palette_modal {
                        pm.selected_idx = (pm.selected_idx + 1) % len;
                    }
                    cx.notify();
                }
                return;
            }
            if key == "up" {
                let len = self.palette_items().len();
                if len > 0 {
                    if let Some(pm) = &mut self.palette_modal {
                        pm.selected_idx = (pm.selected_idx + len - 1) % len;
                    }
                    cx.notify();
                }
                return;
            }
        }

        if key == "escape" {
            if self.confirm_modal.is_some() {
                self.confirm_modal = None;
                cx.notify();
            } else if self.palette_modal.is_some() {
                self.palette_modal = None;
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
            } else if self.settings_modal.is_some() {
                self.settings_modal = None;
                self.apply_settings_to_theme(cx);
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
            .bg(p.bg_app)
            .text_color(p.text)
            .font_family(ui_font)
            .text_size(px(ui_px))
            .font_weight(FontWeight::NORMAL)
            .on_key_down(cx.listener(Self::on_key_down))
            .child(self.render_title_bar(window, cx))
            .when_some(self.load_error.as_ref(), |col, err| {
                col.child(
                    h_flex()
                        .mx_2p5()
                        .mb_1p5()
                        .px_3()
                        .py_1p5()
                        .rounded(p.r_sm)
                        .bg(p.error_soft)
                        .border_1()
                        .border_color(p.error)
                        .text_xs()
                        .text_color(p.error)
                        .child(format!("配置加载失败，已暂停自动保存：{err}")),
                )
            })
            // 悬浮圆角卡片岛主工作区（四边预留阴影呼吸余量，防止被 resizable_panel 裁切）
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .size_full()
                    .px_2()
                    .pb_2()
                    .gap_1()
                    .child(
                        div()
                            .h_full()
                            .py(px(3.))
                            .pr(px(3.))
                            .child(self.render_rail(window, cx)),
                    )
                    .child(
                        div().flex().flex_1().min_w_0().min_h_0().size_full().child(
                            h_resizable("main-workspace-split")
                                .with_state(&self.main_resizable)
                                .child(
                                    resizable_panel()
                                        .size(px(290.))
                                        .size_range(px(220.)..px(480.))
                                        .fixed()
                                        .child(
                                            div()
                                                .size_full()
                                                .py(px(3.))
                                                .pr(px(4.))
                                                .child(self.render_sidebar_pane(window, cx)),
                                        ),
                                )
                                .child(
                                    resizable_panel().child(
                                        div()
                                            .size_full()
                                            .py(px(3.))
                                            .px(px(4.))
                                            .child(self.render_log_pane(window, cx)),
                                    ),
                                )
                                .child(
                                    resizable_panel()
                                        .visible(self.scenario_drawer_open)
                                        .size(px(268.))
                                        .size_range(px(210.)..px(400.))
                                        .fixed()
                                        .child(
                                            div()
                                                .size_full()
                                                .py(px(3.))
                                                .pl(px(4.))
                                                .child(self.render_scenario_drawer(window, cx)),
                                        ),
                                ),
                        ),
                    ),
            )
            .children(self.render_overlays(window, cx))
    }
}
