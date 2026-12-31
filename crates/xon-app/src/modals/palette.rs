use std::time::Duration;

use gpui_kit::{
    assets::IconName,
    component::{Icon, Sizable as _, h_flex, input::Input, scroll::ScrollableElement as _, v_flex},
    Animation, AnimationExt as _, AnyElement, Context, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled, Window,
    div, ease_out_quint, px, rgba,
};

use crate::state::XonApp;

impl XonApp {
    pub fn render_palette_modal(&self, _window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(pm) = &self.palette_modal else {
            return div().into_any_element();
        };
        let p = self.palette;
        let items = self.palette_items();
        let sel = pm.selected_idx;

        div()
            .id("palette-scrim")
            .absolute()
            .inset_0()
            .occlude()
            .bg(p.scrim)
            .flex()
            .items_start()
            .justify_center()
            .pt(px(96.))
            .on_click(cx.listener(|this, _, _, cx| {
                this.palette_modal = None;
                cx.notify();
            }))
            .child(
                v_flex()
                    .id("palette-card")
                    .w(px(540.))
                    .max_w_full()
                    .rounded(p.r_lg)
                    .bg(p.bg_glass_modal)
                    .border_1()
                    .border_color(p.border_strong)
                    .shadow(crate::ui::modal_shadows(p))
                    .overflow_hidden()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .with_animation(
                        "palette-in",
                        Animation::new(Duration::from_millis(160)).with_easing(ease_out_quint()),
                        |el, t| el.opacity(0.65 + 0.35 * t).mt(px(-8.0 * (1.0 - t))),
                    )
                    .child(
                        h_flex()
                            .h(px(48.))
                            .px_4()
                            .gap_2p5()
                            .items_center()
                            .border_b_1()
                            .border_color(p.border)
                            .child(Icon::new(IconName::Search).small().text_color(p.accent))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(Input::new(&pm.query_input).small().appearance(false)),
                            )
                            .child(
                                div()
                                    .px_2()
                                    .py(px(1.))
                                    .rounded(p.r_pill)
                                    .bg(p.bg_surface_strong)
                                    .text_xs()
                                    .text_color(p.text_subtle)
                                    .child("ESC"),
                            ),
                    )
                    .child(
                        div()
                            .id("palette-list-scroll")
                            .max_h(px(340.))
                            .overflow_y_scrollbar()
                            .child(if items.is_empty() {
                                div()
                                    .py_8()
                                    .text_center()
                                    .text_xs()
                                    .text_color(p.text_muted)
                                    .child("无匹配项")
                                    .into_any_element()
                            } else {
                                v_flex()
                                    .p_2()
                                    .gap(px(2.))
                                    .children(items.into_iter().enumerate().map(|(ix, it)| {
                                        let is_sel = ix == sel;
                                        let kind = it.kind.clone();
                                        h_flex()
                                            .id(SharedString::from(format!("pal-item-{ix}")))
                                            .px_3()
                                            .py_2()
                                            .gap_2p5()
                                            .rounded(p.r_sm)
                                            .items_center()
                                            .justify_between()
                                            .cursor_pointer()
                                            .bg(if is_sel {
                                                p.bg_selected
                                            } else {
                                                rgba(0x00000000).into()
                                            })
                                            .hover(move |s| if is_sel { s } else { s.bg(p.bg_hover) })
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.execute_palette_action(
                                                    kind.clone(),
                                                    Some(window),
                                                    cx,
                                                );
                                            }))
                                            .child(
                                                h_flex()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .gap_2p5()
                                                    .items_center()
                                                    .child(
                                                        div()
                                                            .px_2()
                                                            .py(px(1.))
                                                            .rounded(p.r_pill)
                                                            .bg(p.bg_surface_strong)
                                                            .text_xs()
                                                            .text_color(p.text_muted)
                                                            .child(it.badge),
                                                    )
                                                    .child(
                                                        v_flex()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .child(
                                                                div()
                                                                    .text_xs()
                                                                    .font_weight(FontWeight::MEDIUM)
                                                                    .text_color(p.text)
                                                                    .truncate()
                                                                    .child(it.title),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_xs()
                                                                    .text_color(p.text_subtle)
                                                                    .truncate()
                                                                    .child(it.subtitle),
                                                            ),
                                                    ),
                                            )
                                    }))
                                    .into_any_element()
                            }),
                    ),
            )
            .into_any_element()
    }
}
