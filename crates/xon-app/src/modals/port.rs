use gpui_kit::{
    component::{
        h_flex,
        scroll::ScrollableElement as _,
        v_flex,
    },
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled, Window, div, prelude::FluentBuilder as _, px,
};

use crate::{
    modals::modal_shell,
    state::{ConfirmAction, ConfirmModalState, XonApp},
};

impl XonApp {
    pub fn render_port_modal(&self, _window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(m) = &self.port_modal else {
            return div().into_any_element();
        };
        let p = self.palette;
        let port_inp = m.port_input.clone();
        let occupants = m.occupants.clone();
        let checked_port = m.checked_port;
        let err = m.error_msg.clone();

        let body = v_flex()
            .flex_1()
            .min_h_0()
            .p_5()
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().child(crate::ui::pill_input_box(&m.port_input, false, p)))
                    .child(crate::ui::pill_btn(
                        "port-inspect-go",
                        "查询",
                        None,
                        crate::ui::PillBtnVariant::Primary,
                        false,
                        false,
                        p,
                        cx.listener(move |this, _, _, cx| {
                            let raw = port_inp.read(cx).value().trim().to_string();
                            match raw.parse::<u16>() {
                                Ok(port) if port > 0 => this.inspect_port_modal(port, cx),
                                _ => {
                                    if let Some(pm) = &mut this.port_modal {
                                        pm.error_msg = Some("请输入 1-65535 端口号".into());
                                    }
                                    cx.notify();
                                }
                            }
                        }),
                    )),
            )
            .when_some(err, |col, msg| {
                col.child(div().text_xs().text_color(p.error).child(msg))
            })
            .child(
                div()
                    .id("port-list-scroll")
                    .flex_1()
                    .min_h_0()
                    .max_h(px(300.))
                    .overflow_y_scrollbar()
                    .child(if let Some(port) = checked_port {
                        if occupants.is_empty() {
                            div()
                                .py_8()
                                .text_center()
                                .text_xs()
                                .text_color(p.success)
                                .child(format!("端口 :{port} 空闲"))
                                .into_any_element()
                        } else {
                            v_flex()
                                .gap_2()
                                .children(occupants.into_iter().enumerate().map(|(ix, occ)| {
                                    let pid = occ.pid;
                                    let pname = occ.process_name.clone();
                                    h_flex()
                                        .px_3()
                                        .py_2p5()
                                        .rounded(p.r_md)
                                        .bg(p.bg_surface)
                                        .border_1()
                                        .border_color(p.border)
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            v_flex()
                                                .gap(px(2.))
                                                .child(
                                                    h_flex()
                                                        .gap_2()
                                                        .items_center()
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .font_weight(FontWeight::BOLD)
                                                                .text_color(p.accent)
                                                                .child(format!(":{}", occ.port)),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .font_weight(FontWeight::MEDIUM)
                                                                .text_color(p.text)
                                                                .child(occ.process_name.clone()),
                                                        )
                                                        .child(
                                                            div()
                                                                .px_2()
                                                                .rounded(p.r_pill)
                                                                .bg(if occ.managed_by_xon {
                                                                    p.success_soft
                                                                } else {
                                                                    p.bg_surface_strong
                                                                })
                                                                .text_xs()
                                                                .text_color(if occ.managed_by_xon {
                                                                    p.success
                                                                } else {
                                                                    p.text_muted
                                                                })
                                                                .child(if occ.managed_by_xon {
                                                                    occ.command_name
                                                                        .clone()
                                                                        .unwrap_or_else(|| "XON".into())
                                                                } else {
                                                                    "外部进程".into()
                                                                }),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(p.text_muted)
                                                        .child(format!("PID {pid}")),
                                                ),
                                        )
                                        .when(!occ.managed_by_xon, |row| {
                                            row.child(crate::ui::pill_btn(
                                                SharedString::from(format!("kill-ext-{ix}-{pid}")),
                                                "终止",
                                                None,
                                                crate::ui::PillBtnVariant::Danger,
                                                true,
                                                false,
                                                p,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.confirm_modal = Some(ConfirmModalState {
                                                        title: "终止外部进程".into(),
                                                        message: format!(
                                                            "确定终止占用 :{port} 的 {pname} (PID {pid})？"
                                                        ),
                                                        danger: true,
                                                        confirm_label: "终止".into(),
                                                        action: ConfirmAction::KillExternalPort {
                                                            port,
                                                            pid,
                                                        },
                                                    });
                                                    cx.notify();
                                                }),
                                            ))
                                        })
                                }))
                                .into_any_element()
                        }
                    } else {
                        div()
                            .py_8()
                            .text_center()
                            .text_xs()
                            .text_color(p.text_muted)
                            .child("输入端口号查询本机监听进程")
                            .into_any_element()
                    }),
            );

        let footer = h_flex().w_full().justify_end().child(crate::ui::pill_btn(
            "port-close",
            "关闭",
            None,
            crate::ui::PillBtnVariant::Secondary,
            false,
            false,
            p,
            cx.listener(|this, _, _, cx| {
                this.port_modal = None;
                cx.notify();
            }),
        ));

        modal_shell(
            "port",
            "端口排查",
            520.0,
            480.0,
            p,
            cx.listener(|this, _, _, cx| {
                this.port_modal = None;
                cx.notify();
            }),
            body,
            footer,
        )
    }
}
