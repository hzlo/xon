use gpui_kit::{
    assets::IconName,
    component::{
        Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{ContextMenuExt as _, PopupMenuItem},
        scroll::ScrollableElement as _,
        v_flex,
    },
    Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use xon_core::{command_key, locate_command, model::Scenario};

use crate::state::{ConfirmAction, ConfirmModalState, XonApp};

impl XonApp {
    pub fn render_scenario_drawer(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette;
        let scenarios = &self.config.scenarios;
        let running_scen_count = scenarios
            .iter()
            .filter(|s| {
                self.active_scenarios.contains(&s.id)
                    || s.items.iter().any(|it| {
                        self.running_by_key
                            .contains_key(&command_key(&it.project_id, &it.command_id))
                    })
            })
            .count();

        let view = cx.entity();

        v_flex()
            .size_full()
            .rounded(p.r_pane)
            .bg(p.bg_sidebar)
            .border_1()
            .border_color(p.border)
            .shadow(crate::ui::pane_shadows(p))
            .overflow_hidden()
            .child(
                h_flex()
                    .h(px(44.))
                    .px_3()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(Icon::new(IconName::Zap).xsmall().text_color(p.accent))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .child("运行方案"),
                            )
                            .when(running_scen_count > 0, |row| {
                                row.child(
                                    div()
                                        .px_1p5()
                                        .rounded(p.r_pill)
                                        .bg(p.success_soft)
                                        .text_xs()
                                        .text_color(p.success)
                                        .child(format!("{running_scen_count} 活跃")),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .gap(px(2.))
                            .items_center()
                            .child(
                                Button::new("scen-new")
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(IconName::Plus))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_scenario_modal(None, window, cx);
                                    })),
                            )
                            .child(
                                Button::new("scen-close")
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(IconName::X))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.scenario_drawer_open = false;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .id("scenario-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(if scenarios.is_empty() {
                        v_flex()
                            .py_12()
                            .px_4()
                            .items_center()
                            .gap_2p5()
                            .child(Icon::new(IconName::Zap).large().text_color(p.text_subtle))
                            .child(div().text_xs().text_color(p.text_muted).child("暂无方案"))
                            .child(crate::ui::pill_btn(
                                "scen-empty-add",
                                "新建方案",
                                Some(IconName::Plus),
                                crate::ui::PillBtnVariant::Primary,
                                false,
                                false,
                                p,
                                cx.listener(|this, _, window, cx| {
                                    this.open_scenario_modal(None, window, cx);
                                }),
                            ))
                            .into_any_element()
                    } else {
                        v_flex()
                            .p_2()
                            .gap_2()
                            .children(scenarios.iter().map(|s| {
                                self.render_scenario_card(s.clone(), view.clone(), cx)
                            }))
                            .into_any_element()
                    }),
            )
    }

    fn render_scenario_card(
        &self,
        scenario: Scenario,
        view: gpui_kit::Entity<XonApp>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette;
        let sid = scenario.id.clone();
        let expanded = self.expanded_scenarios.contains(&sid);
        let total = scenario.items.len();
        let running = scenario
            .items
            .iter()
            .filter(|it| {
                self.running_by_key
                    .contains_key(&command_key(&it.project_id, &it.command_id))
            })
            .count();
        let active = self.active_scenarios.contains(&sid) || (total > 0 && running == total);

        v_flex()
            .w_full()
            .rounded(p.r_md)
            .bg(if running > 0 || active {
                p.success_soft
            } else {
                p.bg_surface
            })
            .border_1()
            .border_color(if running > 0 || active {
                p.success
            } else {
                p.border
            })
            .overflow_hidden()
            .child(
                h_flex()
                    .id(SharedString::from(format!("scen-card-{sid}")))
                    .px_2p5()
                    .py(match p.density {
                        crate::theme::DensityMode::Compact => px(5.),
                        crate::theme::DensityMode::Normal => px(8.),
                        crate::theme::DensityMode::Comfy => px(12.),
                    })
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .cursor_pointer()
                    .hover(|s| s.bg(p.bg_hover))
                    .on_click({
                        let sid = sid.clone();
                        cx.listener(move |this, _, _, cx| {
                            if this.expanded_scenarios.contains(&sid) {
                                this.expanded_scenarios.remove(&sid);
                            } else {
                                this.expanded_scenarios.insert(sid.clone());
                            }
                            cx.notify();
                        })
                    })
                    .context_menu({
                        let scen = scenario.clone();
                        let v_menu = view.clone();
                        move |mut menu, _, _| {
                            let s_id = scen.id.clone();
                            let s_name = scen.name.clone();
                            let s_obj = scen.clone();
                            let (v1, v2, v3, v4, v5, v6, v7) = (
                                v_menu.clone(),
                                v_menu.clone(),
                                v_menu.clone(),
                                v_menu.clone(),
                                v_menu.clone(),
                                v_menu.clone(),
                                v_menu.clone(),
                            );
                            if !active || running < total {
                                let id = s_id.clone();
                                menu = menu.item(
                                    PopupMenuItem::new("启动方案")
                                        .icon(IconName::Play)
                                        .on_click(move |_, _, cx| {
                                            v1.update(cx, |this, cx| this.run_scenario(&id, cx));
                                        }),
                                );
                            }
                            if running > 0 || active {
                                let id = s_id.clone();
                                menu = menu.item(
                                    PopupMenuItem::new("停止方案")
                                        .danger()
                                        .icon(IconName::Square)
                                        .on_click(move |_, _, cx| {
                                            v2.update(cx, |this, cx| this.stop_scenario(&id, cx));
                                        }),
                                );
                            }
                            let id_dup = s_id.clone();
                            let id_up = s_id.clone();
                            let id_dn = s_id.clone();
                            let id_del = s_id.clone();
                            menu.separator()
                                .item(PopupMenuItem::new("编辑").icon(IconName::Pencil).on_click(
                                    move |_, window, cx| {
                                        v3.update(cx, |this, cx| {
                                            this.open_scenario_modal(Some(s_obj.clone()), window, cx);
                                        });
                                    },
                                ))
                                .item(PopupMenuItem::new("复制").icon(IconName::Copy).on_click(
                                    move |_, _, cx| {
                                        v4.update(cx, |this, cx| this.duplicate_scenario(&id_dup, cx));
                                    },
                                ))
                                .item(PopupMenuItem::new("上移").on_click(move |_, _, cx| {
                                    v5.update(cx, |this, cx| this.move_scenario(&id_up, -1, cx));
                                }))
                                .item(PopupMenuItem::new("下移").on_click(move |_, _, cx| {
                                    v6.update(cx, |this, cx| this.move_scenario(&id_dn, 1, cx));
                                }))
                                .separator()
                                .item(PopupMenuItem::new("删除").danger().on_click(move |_, _, cx| {
                                    let id = id_del.clone();
                                    let nm = s_name.clone();
                                    v7.update(cx, |this, cx| {
                                        this.confirm_modal = Some(ConfirmModalState {
                                            title: "删除方案".into(),
                                            message: format!("确定删除「{nm}」？"),
                                            danger: true,
                                            confirm_label: "删除".into(),
                                            action: ConfirmAction::DeleteScenario(id),
                                        });
                                        cx.notify();
                                    });
                                }))
                        }
                    })
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .truncate()
                                    .child(scenario.name.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.text_muted)
                                    .child(format!("{running}/{total} 运行中")),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .flex_shrink_0()
                            .when(!active || running < total, |row| {
                                let id = sid.clone();
                                row.child(
                                    Button::new(SharedString::from(format!("scen-run-{sid}")))
                                        .ghost()
                                        .xsmall()
                                        .icon(Icon::new(IconName::Play).text_color(p.success))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.run_scenario(&id, cx);
                                        })),
                                )
                            })
                            .when(running > 0 || active, |row| {
                                let id = sid.clone();
                                row.child(
                                    Button::new(SharedString::from(format!("scen-stop-{sid}")))
                                        .ghost()
                                        .xsmall()
                                        .icon(Icon::new(IconName::Square).text_color(p.error))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.stop_scenario(&id, cx);
                                        })),
                                )
                            }),
                    ),
            )
            .when(expanded && !scenario.items.is_empty(), |col| {
                col.child(
                    v_flex()
                        .px_2()
                        .py_1p5()
                        .gap_1()
                        .border_t_1()
                        .border_color(p.border)
                        .children(scenario.items.iter().enumerate().map(|(ix, it)| {
                            let key = command_key(&it.project_id, &it.command_id);
                            let is_run = self.running_by_key.contains_key(&key);
                            let name = locate_command(&self.config, &it.project_id, &it.command_id)
                                .map(|(_, c)| c.name.clone())
                                .unwrap_or_else(|| it.command_id.clone());
                            let cond = if !it.wait_for.trim().is_empty() {
                                it.wait_for.clone()
                            } else if it.delay_seconds > 0 {
                                format!("+{}s", it.delay_seconds)
                            } else {
                                "并行".into()
                            };
                            let pid = it.project_id.clone();
                            let cid = it.command_id.clone();
                            h_flex()
                                .id(SharedString::from(format!("scen-it-{sid}-{ix}")))
                                .px_1p5()
                                .py(px(3.))
                                .rounded(p.r_sm)
                                .items_center()
                                .justify_between()
                                .gap_1p5()
                                .cursor_pointer()
                                .hover(|s| s.bg(p.bg_hover))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.select_command(&pid, &cid, cx);
                                }))
                                .child(
                                    h_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .gap_1p5()
                                        .items_center()
                                        .child(div().size(px(6.)).rounded_full().bg(if is_run {
                                            p.success
                                        } else {
                                            p.text_subtle
                                        }))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(p.text)
                                                .truncate()
                                                .child(name),
                                        ),
                                )
                                .child(
                                    div()
                                        .px_1p5()
                                        .rounded(p.r_pill)
                                        .bg(p.bg_surface_strong)
                                        .text_xs()
                                        .text_color(p.text_subtle)
                                        .child(cond),
                                )
                        })),
                )
            })
    }
}
