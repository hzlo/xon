use gpui_kit::{
    component::{
        checkbox::Checkbox,
        h_flex,
        scroll::ScrollableElement as _,
        switch::Switch,
        v_flex,
    },
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled, Window, div, px,
};
use xon_core::command_key;

use crate::{modals::modal_shell, state::XonApp};

impl XonApp {
    pub fn render_grants_modal(&self, _window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(m) = &self.grants_modal else {
            return div().into_any_element();
        };
        let p = self.palette;
        let allow_all = m.allow_all;
        let projects = self.all_projects_list();

        let mut rows = Vec::new();
        for proj in projects {
            for cmd in proj.commands {
                let k = command_key(&proj.id, &cmd.id);
                let checked = allow_all || m.checked.contains(&k);
                let k_click = k.clone();
                rows.push(
                    h_flex()
                        .px_3()
                        .py_2()
                        .rounded(p.r_sm)
                        .bg(p.bg_surface)
                        .border_1()
                        .border_color(p.border)
                        .items_center()
                        .justify_between()
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(
                                    Checkbox::new(SharedString::from(format!("mcp-g-{k}")))
                                        .checked(checked)
                                        .on_click(cx.listener(move |this, c: &bool, _, cx| {
                                            if let Some(gm) = &mut this.grants_modal {
                                                if !gm.allow_all {
                                                    if *c {
                                                        gm.checked.insert(k_click.clone());
                                                    } else {
                                                        gm.checked.remove(&k_click);
                                                    }
                                                }
                                            }
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.text)
                                        .child(cmd.name),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(p.text_subtle)
                                        .child(proj.name.clone()),
                                ),
                        ),
                );
            }
        }

        let body = v_flex()
            .flex_1()
            .min_h_0()
            .p_5()
            .gap_3()
            .child(
                v_flex()
                    .px_3p5()
                    .py_2p5()
                    .gap_2p5()
                    .rounded(p.r_md)
                    .bg(p.bg_surface)
                    .border_1()
                    .border_color(p.border)
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).child("启用 MCP 服务"))
                            .child(
                                Switch::new("gr-mcp-en")
                                    .checked(self.mcp_status.enabled)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_mcp_enabled(cx);
                                    })),
                            ),
                    )
                    .child(div().h(px(1.)).bg(p.border))
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).child("全部允许"))
                            .child(
                                Switch::new("gr-allow-all")
                                    .checked(allow_all)
                                    .on_click(cx.listener(|this, c: &bool, _, cx| {
                                        if let Some(gm) = &mut this.grants_modal {
                                            gm.allow_all = *c;
                                        }
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .id("grants-scroll")
                    .flex_1()
                    .min_h_0()
                    .max_h(px(300.))
                    .overflow_y_scrollbar()
                    .child(v_flex().gap_1p5().children(rows)),
            );

        let err = m.error_msg.clone();
        let footer = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_xs()
                    .text_color(p.error)
                    .child(err.unwrap_or_default()),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(crate::ui::pill_btn(
                        "gr-cancel",
                        "取消",
                        None,
                        crate::ui::PillBtnVariant::Secondary,
                        false,
                        false,
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.grants_modal = None;
                            cx.notify();
                        }),
                    ))
                    .child(crate::ui::pill_btn(
                        "gr-save",
                        "保存",
                        None,
                        crate::ui::PillBtnVariant::Primary,
                        false,
                        false,
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.submit_grants_modal(cx);
                        }),
                    )),
            );

        modal_shell(
            "grants",
            "MCP 授权管理",
            540.0,
            560.0,
            p,
            cx.listener(|this, _, _, cx| {
                this.grants_modal = None;
                cx.notify();
            }),
            body,
            footer,
        )
    }
}
