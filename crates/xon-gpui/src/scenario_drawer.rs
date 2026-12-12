use std::time::Duration;

use gpui_kit::{
    assets::IconName,
    base::{Spring, motion::MotionReveal, spring},
    component::{
        Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{ContextMenuExt as _, PopupMenuItem},
        scroll::ScrollableElement as _,
        v_flex,
    },
    Animation, AnimationExt as _, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled, Window, div,
    ease_out_quint, percentage, prelude::FluentBuilder as _, pulsating_between, px, rgba,
};
use xon_core::{command_key, locate_command, model::Scenario};

use crate::state::{ConfirmAction, ConfirmModalState, XonApp};

impl XonApp {
    pub fn render_scenario_drawer(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let scenarios = &self.config.scenarios;
        let all_expanded = !scenarios.is_empty()
            && scenarios
                .iter()
                .all(|s| self.expanded_scenarios.contains(&s.id));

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
            .bg(p.bg_sidebar)
            .with_animation(
                "scen-drawer-enter",
                Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint()),
                |el, t| el.opacity(0.65 + 0.35 * t),
            )
            // 顶部头栏
            .child(
                h_flex()
                    .h(px(34.))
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
                            .child(div().text_xs().text_color(p.text).child("运行方案"))
                            .when(running_scen_count > 0, |row| {
                                row.child(
                                    h_flex()
                                        .gap_1()
                                        .items_center()
                                        .child(div().size(px(5.)).rounded_full().bg(p.success))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(p.success)
                                                .child(format!("{running_scen_count}")),
                                        ),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .gap(px(2.))
                            .items_center()
                            .when(!scenarios.is_empty(), |row| {
                                row.child(
                                    Button::new("scen-toggle-expand-all")
                                        .ghost()
                                        .xsmall()
                                        .icon(Icon::new(if all_expanded {
                                            IconName::ChevronsDownUp
                                        } else {
                                            IconName::ChevronsUpDown
                                        }))
                                        .tooltip(if all_expanded { "全部收起" } else { "全部展开" })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if all_expanded {
                                                this.expanded_scenarios.clear();
                                            } else {
                                                for s in &this.config.scenarios {
                                                    this.expanded_scenarios.insert(s.id.clone());
                                                }
                                            }
                                            cx.notify();
                                        })),
                                )
                            })
                            .child(
                                Button::new("scen-new")
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(IconName::Plus))
                                    .tooltip("新建运行方案")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_scenario_modal(None, window, cx);
                                    })),
                            )
                            .child(
                                Button::new("scen-close")
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(IconName::PanelRightClose))
                                    .tooltip("收起方案栏")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.scenario_drawer_open = false;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            // 方案列表滚动区
            .child(
                div()
                    .id("scenario-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(if scenarios.is_empty() {
                        v_flex()
                            .py_10()
                            .px_4()
                            .items_center()
                            .gap_2()
                            .child(Icon::new(IconName::Zap).large().text_color(p.text_muted))
                            .child(div().text_sm().text_color(p.text).child("暂无运行方案"))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.text_muted)
                                    .child("把常用服务编排成方案，一键按序启停"),
                            )
                            .child(
                                Button::new("scen-empty-add")
                                    .small()
                                    .primary()
                                    .icon(Icon::new(IconName::Plus))
                                    .label("新建方案")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_scenario_modal(None, window, cx);
                                    })),
                            )
                            .into_any_element()
                    } else {
                        v_flex()
                            .px_1p5()
                            .py_1()
                            .gap(px(2.))
                            .children(scenarios.iter().enumerate().map(|(idx, s)| {
                                self.render_scenario_card(idx, s.clone(), scenarios.len(), view.clone(), window, cx)
                            }))
                            .into_any_element()
                    }),
            )
    }

    fn render_scenario_card(
        &self,
        idx: usize,
        scenario: Scenario,
        total_scenarios: usize,
        view: gpui_kit::Entity<XonApp>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette;
        let sid = scenario.id.clone();
        let expanded = self.expanded_scenarios.contains(&sid);
        let expand_progress = spring(
            SharedString::from(format!("scen-spring-{sid}")),
            if expanded { 1.0 } else { 0.0 },
            Spring::new(Duration::from_millis(200))
                .with_damping(0.92)
                .with_epsilon(0.002),
            window,
            cx,
        )
        .clamp(0.0, 1.0);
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

        let scen_menu = scenario.clone();
        let v_menu = view.clone();
        let scen_group = SharedString::from(format!("scen-grp-{sid}"));

        v_flex()
            .w_full()
            .child(
                h_flex()
                    .id(SharedString::from(format!("scen-card-{sid}")))
                    .group(scen_group.clone())
                    .h(px(26.))
                    .px_1p5()
                    .gap_1()
                    .items_center()
                    .justify_between()
                    .rounded(px(5.))
                    .when(active || running > 0, |el| el.bg(p.bg_selected))
                    .cursor_pointer()
                    .hover(|s| if active || running > 0 { s } else { s.bg(p.bg_hover) })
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
                    .context_menu(move |mut menu, _, _| {
                        let s_id = scen_menu.id.clone();
                        let s_name = scen_menu.name.clone();
                        let s_obj = scen_menu.clone();

                        if !active || running < total {
                            let v = v_menu.clone();
                            let id = s_id.clone();
                            menu = menu.item(
                                PopupMenuItem::new(if running > 0 { "启动剩余项" } else { "启动方案" })
                                    .icon(IconName::Play)
                                    .disabled(total == 0)
                                    .on_click(move |_, _, cx| v.update(cx, |this, cx| this.run_scenario(&id, cx))),
                            );
                        }
                        if running > 0 || active {
                            let v = v_menu.clone();
                            let id = s_id.clone();
                            menu = menu.item(
                                PopupMenuItem::new("停止方案")
                                    .icon(IconName::Square)
                                    .on_click(move |_, _, cx| v.update(cx, |this, cx| this.stop_scenario(&id, cx))),
                            );
                        }
                        menu = menu.separator();
                        if idx > 0 {
                            let v = v_menu.clone();
                            let id = s_id.clone();
                            menu = menu.item(
                                PopupMenuItem::new("上移")
                                    .icon(IconName::ArrowUp)
                                    .on_click(move |_, _, cx| v.update(cx, |this, cx| this.move_scenario(&id, -1, cx))),
                            );
                        }
                        if idx + 1 < total_scenarios {
                            let v = v_menu.clone();
                            let id = s_id.clone();
                            menu = menu.item(
                                PopupMenuItem::new("下移")
                                    .icon(IconName::ArrowDown)
                                    .on_click(move |_, _, cx| v.update(cx, |this, cx| this.move_scenario(&id, 1, cx))),
                            );
                        }
                        {
                            let v = v_menu.clone();
                            let s = s_obj.clone();
                            menu = menu.item(
                                PopupMenuItem::new("编辑方案")
                                    .icon(IconName::Settings)
                                    .on_click(move |_, window, cx| {
                                        v.update(cx, |this, cx| this.open_scenario_modal(Some(s.clone()), window, cx));
                                    }),
                            );
                        }
                        {
                            let v = v_menu.clone();
                            let id = s_id.clone();
                            menu = menu.item(
                                PopupMenuItem::new("复制方案")
                                    .icon(IconName::Copy)
                                    .on_click(move |_, _, cx| v.update(cx, |this, cx| this.duplicate_scenario(&id, cx))),
                            );
                        }
                        menu = menu.separator();
                        let v = v_menu.clone();
                        menu.item(
                            PopupMenuItem::new("删除方案")
                                .icon(IconName::Trash)
                                .danger()
                                .on_click(move |_, _, cx| {
                                    v.update(cx, |this, cx| {
                                        this.confirm_modal = Some(ConfirmModalState {
                                            title: "删除方案".into(),
                                            message: format!("确定删除运行方案「{s_name}」吗？"),
                                            danger: true,
                                            confirm_label: "删除".into(),
                                            action: ConfirmAction::DeleteScenario(s_id.clone()),
                                        });
                                        cx.notify();
                                    });
                                }),
                        )
                    })
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1p5()
                            .items_center()
                            .child(
                                Icon::new(IconName::ChevronRight)
                                    .xsmall()
                                    .text_color(p.text_subtle)
                                    .rotate(percentage(expand_progress * 0.25)),
                            )
                            .child({
                                let dot = div()
                                    .size(px(5.))
                                    .rounded_full()
                                    .flex_shrink_0()
                                    .bg(if active || running > 0 {
                                        p.success
                                    } else {
                                        p.text_subtle
                                    });
                                if running > 0 {
                                    dot.with_animation(
                                        SharedString::from(format!("scen-dot-{sid}")),
                                        Animation::new(Duration::from_millis(1600))
                                            .repeat()
                                            .with_easing(pulsating_between(0.35, 1.0)),
                                        |el, alpha| el.opacity(alpha),
                                    )
                                    .into_any_element()
                                } else {
                                    dot.into_any_element()
                                }
                            })
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(p.text)
                                    .truncate()
                                    .child(scenario.name.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(if running > 0 { p.success } else { p.text_subtle })
                                    .child(format!("{running}/{total}")),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap(px(2.))
                            .items_center()
                            .when(!active && running == 0, |act| {
                                act.opacity(0.0).group_hover(scen_group, |s| s.opacity(1.0))
                            })
                            .child(
                                Button::new(SharedString::from(format!("scen-run-{sid}")))
                                    .xsmall()
                                    .when(active, |b| b.danger())
                                    .when(!active, |b| b.ghost())
                                    .icon(Icon::new(if active { IconName::Square } else { IconName::Play }))
                                    .tooltip(if active { "停止方案" } else { "一键启动方案" })
                                    .on_click({
                                        let sid = sid.clone();
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            if active {
                                                this.stop_scenario(&sid, cx);
                                            } else {
                                                this.run_scenario(&sid, cx);
                                            }
                                        })
                                    }),
                            )
                            .child(
                                Button::new(SharedString::from(format!("scen-edit-{sid}")))
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(IconName::Settings))
                                    .tooltip("编辑方案")
                                    .on_click({
                                        let s = scenario.clone();
                                        cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.open_scenario_modal(Some(s.clone()), window, cx);
                                        })
                                    }),
                            ),
                    ),
            )
            .when(expand_progress > 0.002, |card| {
                card.child(MotionReveal::new(
                    SharedString::from(format!("scen-reveal-{sid}")),
                    expand_progress,
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .pt(px(1.))
                        .pb(px(2.))
                        .gap(px(1.))
                        .opacity(expand_progress)
                        .when(scenario.items.is_empty(), |col| {
                            col.child(
                                div()
                                    .pl(px(22.))
                                    .pr_2()
                                    .py_1()
                                    .text_xs()
                                    .text_color(p.text_subtle)
                                    .child("该方案尚未添加任何命令"),
                            )
                        })
                        .children(scenario.items.iter().enumerate().map(|(ii, it)| {
                            let key = command_key(&it.project_id, &it.command_id);
                            let loc = locate_command(&self.config, &it.project_id, &it.command_id);
                            let has_loc = loc.is_some();
                            let is_running = self.running_by_key.contains_key(&key);
                            let label = loc
                                .map(|(proj, cmd)| format!("{} / {}", proj.name, cmd.name))
                                .unwrap_or_else(|| format!("已失效 ({})", it.command_id));
                            let pid = it.project_id.clone();
                            let cid = it.command_id.clone();
                            let pid2 = pid.clone();
                            let cid2 = cid.clone();
                            let key2 = key.clone();
                            let item_group = SharedString::from(format!("scen-it-grp-{sid}-{ii}"));

                            h_flex()
                                .id(SharedString::from(format!("scen-{sid}-it-{ii}")))
                                .group(item_group.clone())
                                .w_full()
                                .min_w_0()
                                .overflow_hidden()
                                .h(px(24.))
                                .pl(px(22.))
                                .pr_1p5()
                                .gap_1p5()
                                .items_center()
                                .justify_between()
                                .rounded(px(5.))
                                .bg(rgba(0x00000000))
                                .hover(|s| s.bg(p.bg_hover))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if has_loc {
                                        this.select_command(&pid, &cid, cx);
                                    }
                                }))
                                .child(
                                    h_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .gap_1p5()
                                        .items_center()
                                        .child(div().size(px(5.)).rounded_full().flex_shrink_0().bg(if is_running {
                                            p.success
                                        } else {
                                            p.text_subtle
                                        }))
                                        .child(div().text_sm().text_color(p.text).truncate().child(label)),
                                )
                                .child(
                                    h_flex()
                                        .gap_1()
                                        .items_center()
                                        .flex_shrink_0()
                                        .when(it.delay_seconds > 0, |row| {
                                            row.child(
                                                div()
                                                    .text_xs()
                                                    .text_color(p.text_subtle)
                                                    .child(format!("+{}s", it.delay_seconds)),
                                            )
                                        })
                                        .when(has_loc, |row| {
                                            row.child(
                                                div()
                                                    .when(!is_running, |el| {
                                                        el.opacity(0.0).group_hover(item_group, |s| s.opacity(1.0))
                                                    })
                                                    .child(
                                                        Button::new(SharedString::from(format!("scen-it-act-{sid}-{ii}")))
                                                            .ghost()
                                                            .xsmall()
                                                            .icon(Icon::new(if is_running {
                                                                IconName::Square
                                                            } else {
                                                                IconName::Play
                                                            }))
                                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                if is_running {
                                                                    this.stop_command(&key2, cx);
                                                                } else {
                                                                    this.start_command(&pid2, &cid2, cx);
                                                                }
                                                            })),
                                                    ),
                                            )
                                        }),
                                )
                        }))
                        .into_any_element(),
                ))
            })
    }
}
