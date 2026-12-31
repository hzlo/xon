mod confirm;
mod edit;
mod mcp;
mod palette;
mod port;
mod scenario;
mod settings;

use std::time::Duration;

use gpui_kit::{
    assets::IconName,
    component::{
        Icon, Sizable as _,
        h_flex,
        scroll::ScrollableElement as _,
        v_flex,
    },
    Animation, AnimationExt as _, AnyElement, Context, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled, Window,
    div, ease_out_quint, prelude::FluentBuilder as _, px,
};

use crate::{
    state::XonApp,
    theme::{XonPalette, format_duration},
};

impl XonApp {
    pub fn render_overlays(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut layers = Vec::new();
        if self.running_menu_open && !self.running_by_key.is_empty() {
            layers.push(self.render_running_popover(cx).into_any_element());
        }
        if self.port_modal.is_some() {
            layers.push(self.render_port_modal(window, cx));
        }
        if self.edit_modal.is_some() {
            layers.push(self.render_edit_modal(window, cx));
        }
        if self.scenario_modal.is_some() {
            layers.push(self.render_scenario_modal(window, cx));
        }
        if self.settings_modal.is_some() {
            layers.push(self.render_settings_modal(window, cx));
        }
        if self.grants_modal.is_some() {
            layers.push(self.render_grants_modal(window, cx));
        }
        if self.palette_modal.is_some() {
            layers.push(self.render_palette_modal(window, cx));
        }
        if self.confirm_modal.is_some() {
            layers.push(self.render_confirm_modal(window, cx));
        }
        layers
    }

    fn render_running_popover(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let items: Vec<_> = self
            .running_by_key
            .iter()
            .map(|(k, r)| (k.clone(), r.clone()))
            .collect();

        div()
            .id("running-popover-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .on_click(cx.listener(|this, _, _, cx| {
                this.running_menu_open = false;
                cx.notify();
            }))
            .child(
                v_flex()
                    .id("running-popover-card")
                    .absolute()
                    .top(px(48.))
                    .right(px(140.))
                    .w(px(350.))
                    .max_h(px(420.))
                    .rounded(p.r_lg)
                    .border_1()
                    .border_color(p.border_strong)
                    .bg(p.bg_glass_modal)
                    .shadow(crate::ui::modal_shadows(p))
                    .overflow_hidden()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .with_animation(
                        "running-popover-in",
                        Animation::new(Duration::from_millis(160)).with_easing(ease_out_quint()),
                        |el, t| el.opacity(0.6 + 0.4 * t).mt(px(-6.0 * (1.0 - t))),
                    )
                    .child(
                        h_flex()
                            .h(px(42.))
                            .px_3p5()
                            .items_center()
                            .justify_between()
                            .border_b_1()
                            .border_color(p.border)
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .child(format!("运行中 ({})", items.len())),
                            )
                            .child(crate::ui::pill_btn(
                                "pop-stop-all",
                                "全部停止",
                                None,
                                crate::ui::PillBtnVariant::Danger,
                                true,
                                false,
                                p,
                                cx.listener(|this, _, _, cx| {
                                    this.stop_all_running(cx);
                                }),
                            )),
                    )
                    .child(
                        div()
                            .id("pop-running-scroll")
                            .flex_1()
                            .max_h(px(340.))
                            .overflow_y_scrollbar()
                            .child(v_flex().p_2().gap_1().children(items.into_iter().map(
                                |(key, run)| {
                                    let metrics = self.metrics_by_run_id.get(&run.run_id);
                                    let dur = format_duration(
                                        self.now_ms.saturating_sub(run.started_at_ms),
                                    );
                                    let sub = if let Some(m) = metrics {
                                        format!(
                                            "PID {} · {} · {:.1}% · {}M",
                                            run.pid, dur, m.cpu_percent, m.mem_mb
                                        )
                                    } else {
                                        format!("PID {} · {}", run.pid, dur)
                                    };
                                    let k_sel = key.clone();
                                    let k_stop = key.clone();
                                    h_flex()
                                        .id(SharedString::from(format!("pop-run-{key}")))
                                        .px_2p5()
                                        .py_2()
                                        .rounded(p.r_sm)
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(p.bg_hover))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.running_menu_open = false;
                                            if let Some((pid, cid)) = k_sel.split_once("::") {
                                                this.select_command(pid, cid, cx);
                                            }
                                        }))
                                        .child(
                                            v_flex()
                                                .flex_1()
                                                .min_w_0()
                                                .gap(px(2.))
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(p.text)
                                                        .truncate()
                                                        .child(run.command_name),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(p.text_muted)
                                                        .child(sub),
                                                ),
                                        )
                                        .child(crate::ui::pill_btn(
                                            SharedString::from(format!("pop-stop-{key}")),
                                            "停止",
                                            None,
                                            crate::ui::PillBtnVariant::Danger,
                                            true,
                                            false,
                                            p,
                                            cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.stop_command(&k_stop, cx);
                                            }),
                                        ))
                                },
                            ))),
                    ),
            )
    }
}

/// 统一 iOS 大圆角弹窗外壳（毛玻璃感、圆角头尾、圆形关闭按钮）
pub fn modal_shell(
    id: &'static str,
    title: impl Into<SharedString>,
    width: f32,
    max_height: f32,
    p: XonPalette,
    on_close: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
    body: impl IntoElement,
    footer: impl IntoElement,
) -> AnyElement {
    div()
        .id(SharedString::from(format!("scrim-{id}")))
        .absolute()
        .inset_0()
        .occlude()
        .bg(p.scrim)
        .flex()
        .items_center()
        .justify_center()
        .p_6()
        .child(
            v_flex()
                .id(SharedString::from(format!("card-{id}")))
                .w(px(width))
                .max_w_full()
                .max_h(px(max_height))
                .rounded(p.r_lg)
                .bg(p.bg_glass_modal)
                .border_1()
                .border_color(p.border_strong)
                .shadow(crate::ui::modal_shadows(p))
                .overflow_hidden()
                .with_animation(
                    SharedString::from(format!("anim-{id}")),
                    Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint()),
                    |el, t| el.opacity(0.65 + 0.35 * t).mt(px(10.0 * (1.0 - t))),
                )
                .child(
                    h_flex()
                        .h(px(50.))
                        .px_5()
                        .flex_shrink_0()
                        .items_center()
                        .justify_between()
                        .border_b_1()
                        .border_color(p.border)
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::BOLD)
                                .text_color(p.text)
                                .child(title.into()),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("close-{id}")))
                                .flex()
                                .size(px(28.))
                                .rounded_full()
                                .bg(p.bg_surface_strong)
                                .text_color(p.text_muted)
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(move |s| s.bg(p.bg_hover).text_color(p.text))
                                .on_click(on_close)
                                .child(Icon::new(IconName::X).xsmall()),
                        ),
                )
                .child(body)
                .child(
                    h_flex()
                        .h(px(50.))
                        .px_5()
                        .rounded_b(p.r_lg)
                        .flex_shrink_0()
                        .items_center()
                        .justify_between()
                        .border_t_1()
                        .border_color(p.border)
                        .bg(p.bg_surface)
                        .child(footer),
                ),
        )
        .into_any_element()
}

pub fn field_label(label: &'static str, p: XonPalette) -> impl IntoElement {
    div()
        .pl_1()
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.text_muted)
        .child(label)
}

pub fn seg_option(
    id: impl Into<SharedString>,
    label: &'static str,
    active: bool,
    p: XonPalette,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id.into())
        .px_2p5()
        .py(px(3.))
        .rounded(p.r_pill)
        .text_xs()
        .when(active, |el| el.font_weight(FontWeight::SEMIBOLD))
        .cursor_pointer()
        .bg(if active {
            p.bg_tab_active
        } else {
            gpui_kit::rgba(0x00000000).into()
        })
        .when(active, |el| {
            el.border_1()
                .border_color(p.border)
                .shadow(crate::ui::tab_active_shadows(p))
        })
        .text_color(if active { p.text } else { p.text_muted })
        .on_click(on_click)
        .child(label)
}
