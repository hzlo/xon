use gpui_kit::{
    component::h_flex,
    AnyElement, Context, IntoElement, ParentElement as _, Styled, Window, div,
};

use crate::{modals::modal_shell, state::XonApp};

impl XonApp {
    pub fn render_confirm_modal(&self, _window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(m) = &self.confirm_modal else {
            return div().into_any_element();
        };
        let p = self.palette;

        let body = div()
            .p_5()
            .text_xs()
            .text_color(p.text)
            .child(m.message.clone());

        let variant = if m.danger {
            crate::ui::PillBtnVariant::Danger
        } else {
            crate::ui::PillBtnVariant::Primary
        };

        let footer = h_flex()
            .w_full()
            .justify_end()
            .gap_2()
            .child(crate::ui::pill_btn(
                "cfm-cancel",
                "取消",
                None,
                crate::ui::PillBtnVariant::Secondary,
                false,
                false,
                p,
                cx.listener(|this, _, _, cx| {
                    this.confirm_modal = None;
                    cx.notify();
                }),
            ))
            .child(crate::ui::pill_btn(
                "cfm-ok",
                m.confirm_label.clone(),
                None,
                variant,
                false,
                false,
                p,
                cx.listener(|this, _, _, cx| {
                    this.execute_confirm_modal(cx);
                }),
            ));

        modal_shell(
            "confirm",
            m.title.clone(),
            420.0,
            260.0,
            p,
            cx.listener(|this, _, _, cx| {
                this.confirm_modal = None;
                cx.notify();
            }),
            body,
            footer,
        )
    }
}
