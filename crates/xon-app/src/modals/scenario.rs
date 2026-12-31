use gpui_kit::{
    component::{
        Sizable as _,
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputState},
        scroll::ScrollableElement as _,
        v_flex,
    },
    AnyElement, AppContext as _, Context, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use xon_core::command_key;

use crate::{
    modals::{field_label, modal_shell},
    state::XonApp,
};

impl XonApp {
    pub fn render_scenario_modal(&self, _window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(m) = &self.scenario_modal else {
            return div().into_any_element();
        };
        let p = self.palette;
        let q = m.search_input.read(cx).value().trim().to_ascii_lowercase();
        let projects = self.all_projects_list();
        let title = if m.editing_id.is_some() {
            "编辑方案"
        } else {
            "新建方案"
        };

        let mut rows = Vec::new();
        for proj in projects {
            for cmd in proj.commands {
                let k = command_key(&proj.id, &cmd.id);
                if !q.is_empty()
                    && !proj.name.to_ascii_lowercase().contains(&q)
                    && !cmd.name.to_ascii_lowercase().contains(&q)
                {
                    continue;
                }
                let is_chk = m.checked.contains(&k);
                let delay_inp = m.delay_inputs.get(&k).cloned();
                let wait_inp = m.wait_inputs.get(&k).cloned();
                let k_toggle = k.clone();
                let def_ready = cmd.ready_rule.clone();
                rows.push(
                    h_flex()
                        .px_3()
                        .py_2()
                        .gap_2()
                        .rounded(p.r_sm)
                        .bg(p.bg_surface)
                        .border_1()
                        .border_color(if is_chk { p.accent_border } else { p.border })
                        .items_center()
                        .justify_between()
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_2()
                                .items_center()
                                .child(
                                    Checkbox::new(SharedString::from(format!("sc-chk-{k}")))
                                        .checked(is_chk)
                                        .on_click(cx.listener(move |this, c: &bool, window, cx| {
                                            if let Some(sm) = &mut this.scenario_modal {
                                                if *c {
                                                    sm.checked.insert(k_toggle.clone());
                                                    sm.delay_inputs
                                                        .entry(k_toggle.clone())
                                                        .or_insert_with(|| {
                                                            cx.new(|cx| {
                                                                InputState::new(window, cx)
                                                                    .default_value("0")
                                                                    .placeholder("0")
                                                            })
                                                        });
                                                    let dr = def_ready.clone();
                                                    sm.wait_inputs
                                                        .entry(k_toggle.clone())
                                                        .or_insert_with(|| {
                                                            cx.new(|cx| {
                                                                InputState::new(window, cx)
                                                                    .default_value(dr)
                                                                    .placeholder("port:8080")
                                                            })
                                                        });
                                                } else {
                                                    sm.checked.remove(&k_toggle);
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
                                        .truncate()
                                        .child(cmd.name),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(p.text_subtle)
                                        .truncate()
                                        .child(proj.name.clone()),
                                ),
                        )
                        .when(is_chk, |row| {
                            row.child(
                                h_flex()
                                    .gap_1p5()
                                    .items_center()
                                    .when_some(wait_inp, |r, wi| {
                                        r.child(div().w(px(115.)).child(Input::new(&wi).xsmall()))
                                    })
                                    .when_some(delay_inp, |r, di| {
                                        r.child(div().w(px(56.)).child(Input::new(&di).xsmall()))
                                            .child(div().text_xs().text_color(p.text_subtle).child("s"))
                                    }),
                            )
                        }),
                );
            }
        }

        let body = v_flex()
            .flex_1()
            .min_h_0()
            .p_5()
            .gap_3()
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        v_flex()
                            .flex_1()
                            .gap_1()
                            .child(field_label("方案名称 *", p))
                            .child(Input::new(&m.name_input).small()),
                    )
                    .child(
                        v_flex()
                            .w(px(200.))
                            .gap_1()
                            .child(field_label("筛选命令", p))
                            .child(Input::new(&m.search_input).small()),
                    ),
            )
            .child(
                div()
                    .id("scen-modal-scroll")
                    .flex_1()
                    .min_h_0()
                    .max_h(px(360.))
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
                        "sc-cancel",
                        "取消",
                        None,
                        crate::ui::PillBtnVariant::Secondary,
                        false,
                        false,
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.scenario_modal = None;
                            cx.notify();
                        }),
                    ))
                    .child(crate::ui::pill_btn(
                        "sc-save",
                        "保存",
                        None,
                        crate::ui::PillBtnVariant::Primary,
                        false,
                        false,
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.submit_scenario_modal(cx);
                        }),
                    )),
            );

        modal_shell(
            "scenario",
            title,
            640.0,
            600.0,
            p,
            cx.listener(|this, _, _, cx| {
                this.scenario_modal = None;
                cx.notify();
            }),
            body,
            footer,
        )
    }
}
