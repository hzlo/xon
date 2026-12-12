use std::{collections::VecDeque, time::Duration};

use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::Input,
        menu::{ContextMenuExt as _, PopupMenuItem},
        scroll::ScrollableElement as _,
        tab::{Tab, TabBar},
        v_flex,
    },
    Animation, AnimationExt as _, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, pulsating_between, px, rgb, rgba, uniform_list,
};
use xon_core::{
    ansi::LineSeverity,
    effective_cwd, effective_save_dir, locate_command,
    process::{open_browser, open_dir_in_explorer, open_terminal},
};

use crate::{
    state::{
        AggLevel, AggScope, AggSort, LogEntry, StreamFilter, XonApp,
        open_save_target,
    },
    theme::{XonPalette, format_duration},
};

impl XonApp {
    pub fn render_log_pane(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let selected_idx = if self.aggregate_mode {
            None
        } else {
            self.selected_key
                .as_ref()
                .and_then(|k| self.open_tabs.iter().position(|t| &t.key == k))
        };

        let view_tab = cx.entity();
        let tab_keys: Vec<String> = self.open_tabs.iter().map(|t| t.key.clone()).collect();
        let tab_has_exited = self
            .open_tabs
            .iter()
            .any(|t| !self.running_by_key.contains_key(&t.key));
        let tab_empty = self.open_tabs.is_empty();

        v_flex()
            .size_full()
            .bg(p.bg_canvas)
            // 顶部多标签栏 + 聚合日志 / 端口排查 工具按钮
            .child(
                h_flex()
                    .h(px(34.))
                    .w_full()
                    .bg(p.bg_header)
                    .border_b_1()
                    .border_color(p.border)
                    .items_center()
                    .justify_between()
                    .context_menu({
                        let view = view_tab.clone();
                        move |menu, _, _| {
                            let v1 = view.clone();
                            let v2 = view.clone();
                            menu.item(
                                PopupMenuItem::new("关闭已退出选项卡")
                                    .disabled(!tab_has_exited)
                                    .on_click(move |_, _, cx| {
                                        v1.update(cx, |this, cx| this.close_exited_tabs(cx));
                                    }),
                            )
                            .item(
                                PopupMenuItem::new("关闭全部选项卡")
                                    .danger()
                                    .disabled(tab_empty)
                                    .on_click(move |_, _, cx| {
                                        v2.update(cx, |this, cx| this.close_all_tabs(cx));
                                    }),
                            )
                        }
                    })
                    .child(
                        div().flex_1().min_w_0().pl_1p5().pr_1().child(
                            TabBar::new("log-tabs")
                                .xsmall()
                                .when_some(selected_idx, |bar, ix| bar.selected_index(ix))
                                .on_click(move |ix, _, cx| {
                                    if let Some(key) = tab_keys.get(*ix).cloned() {
                                        view_tab.update(cx, |this, cx| {
                                            this.aggregate_mode = false;
                                            this.selected_key = Some(key);
                                            this.recompute_filtered();
                                            this.scroll_to_bottom_if_auto();
                                            cx.notify();
                                        });
                                    }
                                })
                                .context_menu({
                                    let view = cx.entity();
                                    let tabs = self.open_tabs.clone();
                                    let running_keys: Vec<String> =
                                        self.running_by_key.keys().cloned().collect();
                                    move |ix, menu, _, _| {
                                        let Some(tab) = tabs.get(ix).cloned() else {
                                            return menu;
                                        };
                                        let total = tabs.len();
                                        let has_exited = tabs.iter().any(|t| !running_keys.contains(&t.key));
                                        let k1 = tab.key.clone();
                                        let k2 = tab.key.clone();
                                        let k3 = tab.key.clone();
                                        let k4 = tab.key.clone();
                                        let v1 = view.clone();
                                        let v2 = view.clone();
                                        let v3 = view.clone();
                                        let v4 = view.clone();
                                        let v5 = view.clone();
                                        let v6 = view.clone();
                                        menu.item(PopupMenuItem::new("关闭选项卡").on_click(move |_, _, cx| {
                                            v1.update(cx, |this, cx| this.close_tab(&k1, cx));
                                        }))
                                        .item(
                                            PopupMenuItem::new("关闭其他选项卡")
                                                .disabled(total <= 1)
                                                .on_click(move |_, _, cx| {
                                                    v2.update(cx, |this, cx| this.close_other_tabs(&k2, cx));
                                                }),
                                        )
                                        .item(
                                            PopupMenuItem::new("关闭左侧选项卡")
                                                .disabled(ix == 0)
                                                .on_click(move |_, _, cx| {
                                                    v3.update(cx, |this, cx| this.close_tabs_left(&k3, cx));
                                                }),
                                        )
                                        .item(
                                            PopupMenuItem::new("关闭右侧选项卡")
                                                .disabled(ix + 1 >= total)
                                                .on_click(move |_, _, cx| {
                                                    v4.update(cx, |this, cx| this.close_tabs_right(&k4, cx));
                                                }),
                                        )
                                        .separator()
                                        .item(
                                            PopupMenuItem::new("关闭已退出选项卡")
                                                .disabled(!has_exited)
                                                .on_click(move |_, _, cx| {
                                                    v5.update(cx, |this, cx| this.close_exited_tabs(cx));
                                                }),
                                        )
                                        .item(
                                            PopupMenuItem::new("关闭全部选项卡")
                                                .danger()
                                                .on_click(move |_, _, cx| {
                                                    v6.update(cx, |this, cx| this.close_all_tabs(cx));
                                                }),
                                        )
                                    }
                                })
                                .children(self.open_tabs.iter().enumerate().map(|(ix, tab)| {
                                    let running = self.running_by_key.get(&tab.key);
                                    let is_err = running.is_none()
                                        && self
                                            .last_exit_by_key
                                            .get(&tab.key)
                                            .is_some_and(|e| e.code.is_some_and(|c| c != 0));
                                    let port_label = running
                                        .and_then(|r| self.ports_by_run_id.get(&r.run_id))
                                        .and_then(|ps| ps.first())
                                        .map(|p| format!(":{p}"));
                                    let close_key = tab.key.clone();
                                    let view_close = cx.entity();

                                    let tab_running = running.is_some();
                                    let tab_key = tab.key.clone();
                                    Tab::new()
                                        .prefix({
                                            let dot = div().size(px(6.)).rounded_full().bg(if tab_running {
                                                p.success
                                            } else if is_err {
                                                p.error
                                            } else {
                                                p.border_strong
                                            });
                                            let wrapped = div().pl_1().child(if tab_running {
                                                dot.with_animation(
                                                    SharedString::from(format!("tab-dot-{tab_key}")),
                                                    Animation::new(Duration::from_millis(1600))
                                                        .repeat()
                                                        .with_easing(pulsating_between(0.35, 1.0)),
                                                    |el, alpha| el.opacity(alpha),
                                                )
                                                .into_any_element()
                                            } else {
                                                dot.into_any_element()
                                            });
                                            wrapped
                                        })
                                        .label(match port_label {
                                            Some(pl) => format!("{}  {pl}", tab.name),
                                            None => tab.name.clone(),
                                        })
                                        .suffix(
                                            Button::new(("close-tab", ix))
                                                .ghost()
                                                .xsmall()
                                                .icon(Icon::new(IconName::X))
                                                .on_click(move |_, _, cx| {
                                                    cx.stop_propagation();
                                                    view_close.update(cx, |this, cx| {
                                                        this.close_tab(&close_key, cx);
                                                    });
                                                }),
                                        )
                                })),
                        ),
                    )
                    .child(
                        h_flex()
                            .px_2()
                            .gap_1()
                            .items_center()
                            .flex_shrink_0()
                            .child(
                                Button::new("btn-agg-mode")
                                    .xsmall()
                                    .when(self.aggregate_mode, |b| b.secondary())
                                    .when(!self.aggregate_mode, |b| b.ghost())
                                    .icon(Icon::new(IconName::Layers))
                                    .label("聚合日志")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.aggregate_mode = !this.aggregate_mode;
                                        if this.aggregate_mode {
                                            this.recompute_aggregate();
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("btn-port-modal")
                                    .xsmall()
                                    .when(self.port_modal.is_some(), |b| b.secondary())
                                    .when(self.port_modal.is_none(), |b| b.ghost())
                                    .icon(Icon::new(IconName::Network))
                                    .label("端口排查")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let default_port = this
                                            .selected_key
                                            .as_ref()
                                            .and_then(|k| this.running_by_key.get(k))
                                            .and_then(|r| this.ports_by_run_id.get(&r.run_id))
                                            .and_then(|ps| ps.first().copied());
                                        this.open_port_modal(default_port, window, cx);
                                    })),
                            ),
                    ),
            )
            // 聚合视图 vs 单服务视图
            .child(if self.aggregate_mode {
                self.render_aggregate_view(cx).into_any_element()
            } else {
                self.render_single_log_view(cx).into_any_element()
            })
    }

    fn render_aggregate_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let mono_font = cx.theme().mono_font_family.clone();
        let mono_size = cx.theme().mono_font_size;
        let mono_px: f32 = mono_size.into();
        let row_h = (mono_px * 1.65).ceil().max(20.0);
        let count = self.agg_rows.len();

        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .h(px(36.))
                    .px_3()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        h_flex()
                            .flex_1()
                            .gap_2()
                            .items_center()
                            .child(
                                h_flex()
                                    .w(px(250.))
                                    .h(px(24.))
                                    .px_2()
                                    .gap_1p5()
                                    .items_center()
                                    .rounded(px(6.))
                                    .bg(p.bg_surface)
                                    .child(Icon::new(IconName::Search).xsmall().text_color(p.text_muted))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(
                                                Input::new(&self.agg_search_input)
                                                    .xsmall()
                                                    .appearance(false)
                                                    .cleanable(true),
                                            ),
                                    ),
                            )
                            .child(self.render_agg_toggle(
                                "scope",
                                if self.agg_scope == AggScope::All { "全部缓存" } else { "仅运行中" },
                                cx.listener(|this, _, _, cx| {
                                    this.agg_scope = if this.agg_scope == AggScope::All {
                                        AggScope::Running
                                    } else {
                                        AggScope::All
                                    };
                                    this.recompute_aggregate();
                                    cx.notify();
                                }),
                            ))
                            .child(self.render_agg_toggle(
                                "level",
                                match self.agg_level {
                                    AggLevel::All => "全部级别",
                                    AggLevel::Err => "仅 stderr",
                                    AggLevel::Error => "仅错误行",
                                },
                                cx.listener(|this, _, _, cx| {
                                    this.agg_level = match this.agg_level {
                                        AggLevel::All => AggLevel::Err,
                                        AggLevel::Err => AggLevel::Error,
                                        AggLevel::Error => AggLevel::All,
                                    };
                                    this.recompute_aggregate();
                                    cx.notify();
                                }),
                            ))
                            .child(self.render_agg_toggle(
                                "sort",
                                if self.agg_sort == AggSort::Desc { "最新优先" } else { "时间正序" },
                                cx.listener(|this, _, _, cx| {
                                    this.agg_sort = if this.agg_sort == AggSort::Desc {
                                        AggSort::Asc
                                    } else {
                                        AggSort::Desc
                                    };
                                    this.recompute_aggregate();
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.text_muted)
                                    .child(format!(
                                        "{} 条命中 ({} 会话)",
                                        self.agg_total_matched, self.agg_session_count
                                    )),
                            )
                            .child(
                                Button::new("agg-back")
                                    .ghost()
                                    .xsmall()
                                    .label("返回单标签")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.aggregate_mode = false;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .font_family(mono_font.clone())
                    .text_size(mono_size)
                    .child(if count == 0 {
                        v_flex()
                            .size_full()
                            .items_center()
                            .justify_center()
                            .gap_2()
                            .child(Icon::new(IconName::Layers).large().text_color(p.text_muted))
                            .child(div().text_sm().text_color(p.text_muted).child("暂无匹配的跨服务日志"))
                            .into_any_element()
                    } else {
                        uniform_list(
                            "agg-log-lines",
                            count,
                            cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                                let p = this.palette;
                                let mut out = Vec::with_capacity(range.len());
                                for ix in range {
                                    let Some(row) = this.agg_rows.get(ix).cloned() else {
                                        continue;
                                    };
                                    let bg = match row.severity {
                                        LineSeverity::Error => p.error_soft,
                                        LineSeverity::Warning => p.warning_soft,
                                        LineSeverity::Normal => rgba(0x00000000).into(),
                                    };
                                    let fg = match row.severity {
                                        LineSeverity::Error => p.error,
                                        LineSeverity::Warning => p.warning,
                                        LineSeverity::Normal if row.stream == "err" => p.warning,
                                        LineSeverity::Normal => p.text,
                                    };
                                    let svc = if row.project_name.is_empty() {
                                        row.command_name.clone()
                                    } else {
                                        format!("{}/{}", row.project_name, row.command_name)
                                    };
                                    let key = row.key.clone();
                                    out.push(
                                        h_flex()
                                            .id(SharedString::from(format!("agg-{ix}-{}", row.id)))
                                            .h(px(row_h))
                                            .px_3()
                                            .gap_2()
                                            .items_center()
                                            .bg(bg)
                                            .cursor_pointer()
                                            .hover(|s| s.bg(p.bg_hover))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if let Some((pid, cid)) = key.split_once("::") {
                                                    this.select_command(pid, cid, cx);
                                                }
                                            }))
                                            .child(div().w(px(62.)).flex_shrink_0().text_color(p.text_muted).child(row.ts_str))
                                            .child(
                                                div()
                                                    .px_1p5()
                                                    .rounded(px(4.))
                                                    .bg(if row.is_running { p.success_soft } else { p.bg_surface })
                                                    .text_color(if row.is_running { p.success } else { p.text_muted })
                                                    .flex_shrink_0()
                                                    .child(svc),
                                            )
                                            .child(div().flex_1().min_w_0().truncate().text_color(fg).child(row.plain)),
                                    );
                                }
                                out
                            }),
                        )
                        .size_full()
                        .into_any_element()
                    }),
            )
            .child(
                h_flex()
                    .h(px(24.))
                    .px_3()
                    .items_center()
                    .justify_between()
                    .bg(p.bg_header)
                    .border_t_1()
                    .border_color(p.border)
                    .text_xs()
                    .text_color(p.text_muted)
                    .child("跨服务聚合时间线 — 点击任意日志行跳转对应服务标签")
                    .when(self.agg_total_matched > count, |row| {
                        row.child(format!("已截取前 {count} 条"))
                    }),
            )
    }

    fn render_agg_toggle(
        &self,
        id: &str,
        label: &str,
        on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
    ) -> impl IntoElement {
        let p = self.palette;
        div()
            .id(SharedString::from(format!("agg-btn-{id}")))
            .px_2()
            .py(px(3.))
            .rounded(px(5.))
            .bg(p.bg_surface)
            .text_xs()
            .text_color(p.text)
            .cursor_pointer()
            .hover(|s| s.bg(p.bg_hover))
            .on_click(on_click)
            .child(label.to_owned())
    }

    fn render_single_log_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let sel_key = self.selected_key.clone();
        let active_run = sel_key
            .as_ref()
            .and_then(|k| self.running_by_key.get(k))
            .cloned();
        let is_running = active_run.is_some();

        let sel_pair = sel_key
            .as_deref()
            .and_then(|k| k.split_once("::"))
            .and_then(|(pid, cid)| locate_command(&self.config, pid, cid));

        let proj_cmd_parts = sel_pair.map(|(proj, cmd)| (proj.name.clone(), cmd.name.clone()));
        let full_cmd_text = sel_pair
            .map(|(_, cmd)| cmd.cmd.clone())
            .unwrap_or_default();
        let cwd = sel_pair.map(|(proj, cmd)| effective_cwd(proj, cmd)).unwrap_or_default();
        let save_dir = sel_pair.map(|(proj, cmd)| effective_save_dir(proj, cmd)).unwrap_or_default();

        let total_lines = sel_key
            .as_ref()
            .and_then(|k| self.logs_by_key.get(k))
            .map_or(0, VecDeque::len);
        let filtered_len = self.filtered_indices.len();
        let has_query = !self.log_query.trim().is_empty();

        let mono_font = cx.theme().mono_font_family.clone();
        let mono_size = cx.theme().mono_font_size;
        let mono_px: f32 = mono_size.into();
        let row_h = (mono_px * 1.65).ceil().max(20.0);

        v_flex()
            .flex_1()
            .min_h_0()
            // 1. 控制工具栏
            .child(
                h_flex()
                    .h(px(36.))
                    .px_3()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1p5()
                            .items_center()
                            .when_some(proj_cmd_parts.clone(), |row, (pname, cname)| {
                                row.child(
                                    div()
                                        .text_xs()
                                        .text_color(p.text_muted)
                                        .truncate()
                                        .child(pname),
                                )
                                .child(div().text_xs().text_color(p.text_subtle).child(">"))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(p.text)
                                        .truncate()
                                        .child(cname),
                                )
                            })
                            .when(!cwd.is_empty(), |row| {
                                row.child(
                                    div()
                                        .text_xs()
                                        .text_color(p.text_subtle)
                                        .truncate()
                                        .child(cwd.clone()),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .flex_shrink_0()
                            .child(
                                h_flex()
                                    .w(px(160.))
                                    .h(px(24.))
                                    .px_2()
                                    .gap_1p5()
                                    .items_center()
                                    .rounded(px(6.))
                                    .bg(p.bg_surface)
                                    .child(Icon::new(IconName::Search).xsmall().text_color(p.text_muted))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(
                                                Input::new(&self.log_search_input)
                                                    .xsmall()
                                                    .appearance(false)
                                                    .cleanable(true),
                                            ),
                                    ),
                            )
                            .when(has_query && filtered_len > 0, |bar| {
                                bar.child(
                                    div()
                                        .text_xs()
                                        .text_color(p.text_muted)
                                        .child(format!("{}/{}", self.active_match_idx + 1, filtered_len)),
                                )
                                .child(
                                    Button::new("match-prev")
                                        .ghost()
                                        .xsmall()
                                        .icon(Icon::new(IconName::ChevronUp))
                                        .tooltip("上一条匹配")
                                        .on_click(cx.listener(|this, _, _, cx| this.step_match(-1, cx))),
                                )
                                .child(
                                    Button::new("match-next")
                                        .ghost()
                                        .xsmall()
                                        .icon(Icon::new(IconName::ChevronDown))
                                        .tooltip("下一条匹配")
                                        .on_click(cx.listener(|this, _, _, cx| this.step_match(1, cx))),
                                )
                            })
                            .child(self.render_stream_pills(cx))
                            .child(
                                Button::new("btn-run-restart")
                                    .xsmall()
                                    .primary()
                                    .disabled(sel_key.is_none())
                                    .icon(Icon::new(if is_running {
                                        IconName::RotateCw
                                    } else {
                                        IconName::Play
                                    }))
                                    .label(if is_running { "重启" } else { "启动" })
                                    .on_click({
                                        let key = sel_key.clone();
                                        cx.listener(move |this, _, _, cx| {
                                            if let Some((pid, cid)) = key.as_deref().and_then(|k| k.split_once("::")) {
                                                this.restart_command(pid, cid, cx);
                                            }
                                        })
                                    }),
                            )
                            .when(is_running, |bar| {
                                let key = sel_key.clone().unwrap_or_default();
                                bar.child(
                                    Button::new("btn-stop")
                                        .xsmall()
                                        .danger()
                                        .icon(Icon::new(IconName::Square))
                                        .label("停止")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.stop_command(&key, cx);
                                        })),
                                )
                            })
                            .when(!save_dir.is_empty(), |bar| {
                                let sd = save_dir.clone();
                                bar.child(
                                    Button::new("btn-save-dir")
                                        .ghost()
                                        .xsmall()
                                        .icon(Icon::new(IconName::ExternalLink))
                                        .tooltip(format!("打开产物目录 ({sd})"))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            match open_save_target(&sd) {
                                                Ok(Some(msg)) => this.notify(msg, Some(window), cx),
                                                Ok(None) => {}
                                                Err(e) => this.notify_err(e, Some(window), cx),
                                            }
                                        })),
                                )
                            })
                            .when(!cwd.is_empty(), |bar| {
                                let d1 = cwd.clone();
                                let d2 = cwd.clone();
                                bar.child(
                                    Button::new("btn-cwd")
                                        .ghost()
                                        .xsmall()
                                        .icon(Icon::new(IconName::FolderOpen))
                                        .tooltip("打开工作目录")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            if let Err(e) = open_dir_in_explorer(&d1) {
                                                this.notify_err(e, Some(window), cx);
                                            }
                                        })),
                                )
                                .child(
                                    Button::new("btn-term")
                                        .ghost()
                                        .xsmall()
                                        .icon(Icon::new(IconName::Terminal))
                                        .tooltip("在此目录打开终端")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            if let Err(e) = open_terminal(&d2) {
                                                this.notify_err(e, Some(window), cx);
                                            }
                                        })),
                                )
                            })
                            .child(
                                Button::new("btn-autoscroll")
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(if self.auto_scroll {
                                        IconName::Pause
                                    } else {
                                        IconName::Play
                                    }))
                                    .tooltip(if self.auto_scroll {
                                        "暂停自动滚动"
                                    } else {
                                        "恢复自动滚动"
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.auto_scroll = !this.auto_scroll;
                                        this.scroll_to_bottom_if_auto();
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("btn-clear")
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(IconName::Trash))
                                    .tooltip("清空日志")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.clear_selected_log(cx);
                                    })),
                            ),
                    ),
            )
            // 2. 虚拟化日志主视口
            .child(
                div()
                    .id("log-viewport")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .font_family(mono_font.clone())
                    .text_size(mono_size)
                    .context_menu({
                        let view = cx.entity();
                        let paused = !self.auto_scroll;
                        let all_text = sel_key
                            .as_ref()
                            .and_then(|k| self.logs_by_key.get(k))
                            .map(|buf| {
                                buf.iter()
                                    .map(|e| e.parsed.plain.as_str())
                                    .collect::<Vec<_>>()
                                    .join("\n")
                            })
                            .unwrap_or_default();
                        move |menu, _, _| {
                            let v1 = view.clone();
                            let v2 = view.clone();
                            let v3 = view.clone();
                            let text_copy = all_text.clone();
                            menu.item(
                                PopupMenuItem::new("复制全部日志")
                                    .icon(IconName::Copy)
                                    .disabled(text_copy.is_empty())
                                    .on_click(move |_, window, cx| {
                                        v1.update(cx, |this, cx| {
                                            this.copy_text(text_copy.clone(), "已复制当前日志", Some(window), cx);
                                        });
                                    }),
                            )
                            .separator()
                            .item(
                                PopupMenuItem::new("清空日志")
                                    .icon(IconName::Trash)
                                    .on_click(move |_, _, cx| v2.update(cx, |this, cx| this.clear_selected_log(cx))),
                            )
                            .item(
                                PopupMenuItem::new(if paused { "恢复自动滚动" } else { "暂停自动滚动" })
                                    .icon(if paused { IconName::Play } else { IconName::Pause })
                                    .on_click(move |_, _, cx| {
                                        v3.update(cx, |this, cx| {
                                            this.auto_scroll = !this.auto_scroll;
                                            this.scroll_to_bottom_if_auto();
                                            cx.notify();
                                        });
                                    }),
                            )
                        }
                    })
                    .child(if sel_key.is_none() {
                        v_flex()
                            .size_full()
                            .items_center()
                            .justify_center()
                            .gap_2()
                            .child(Icon::new(IconName::Terminal).large().text_color(p.text_subtle))
                            .child(div().text_xs().text_color(p.text_muted).child("在左侧选择一个命令查看输出"))
                            .into_any_element()
                    } else if filtered_len == 0 {
                        if total_lines == 0 {
                            v_flex()
                                .size_full()
                                .items_center()
                                .justify_center()
                                .px_6()
                                .child(
                                    v_flex()
                                        .w(px(460.))
                                        .max_w_full()
                                        .p_4()
                                        .gap_2p5()
                                        .rounded(px(10.))
                                        .bg(p.bg_surface)
                                        .when_some(proj_cmd_parts, |col, (pname, cname)| {
                                            col.child(
                                                h_flex()
                                                    .gap_1p5()
                                                    .items_center()
                                                    .child(Icon::new(IconName::Terminal).xsmall().text_color(p.accent))
                                                    .child(div().text_xs().text_color(p.text_muted).child(pname))
                                                    .child(div().text_xs().text_color(p.text_subtle).child("/"))
                                                    .child(div().text_xs().text_color(p.text).child(cname)),
                                            )
                                        })
                                        .when(!full_cmd_text.is_empty(), |col| {
                                            col.child(
                                                div()
                                                    .w_full()
                                                    .px_2p5()
                                                    .py_2()
                                                    .rounded(px(6.))
                                                    .bg(p.bg_sidebar)
                                                    .font_family(mono_font.clone())
                                                    .text_size(mono_size)
                                                    .text_color(p.text)
                                                    .child(full_cmd_text),
                                            )
                                        })
                                        .when(!cwd.is_empty(), |col| {
                                            col.child(
                                                div()
                                                    .text_xs()
                                                    .text_color(p.text_subtle)
                                                    .truncate()
                                                    .child(format!("目录  {cwd}")),
                                            )
                                        })
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(p.text_muted)
                                                .child("暂无输出 — 启动后 stdout / stderr 将逐行流式展示到这里"),
                                        ),
                                )
                                .into_any_element()
                        } else {
                            v_flex()
                                .size_full()
                                .items_center()
                                .justify_center()
                                .gap_2()
                                .child(Icon::new(IconName::Search).small().text_color(p.text_subtle))
                                .child(div().text_xs().text_color(p.text_muted).child("没有匹配的日志行"))
                                .into_any_element()
                        }
                    } else {
                        div()
                            .size_full()
                            .relative()
                            .child(
                                uniform_list(
                                    "log-lines",
                                    filtered_len,
                                    cx.processor(move |this, range: std::ops::Range<usize>, _window, _cx| {
                                        let mut rows = Vec::with_capacity(range.len());
                                        let Some(key) = &this.selected_key else {
                                            return rows;
                                        };
                                        let Some(buf) = this.logs_by_key.get(key) else {
                                            return rows;
                                        };
                                        let has_q = !this.log_query.trim().is_empty();
                                        let active_ix = this.active_match_idx;
                                        let view = _cx.entity();
                                        for filtered_ix in range {
                                            let Some(&buf_ix) = this.filtered_indices.get(filtered_ix) else {
                                                continue;
                                            };
                                            let Some(entry) = buf.get(buf_ix) else {
                                                continue;
                                            };
                                            let is_match_focus = has_q && filtered_ix == active_ix;
                                            rows.push(render_log_row(entry, p, row_h, mono_size, is_match_focus, view.clone()));
                                        }
                                        rows
                                    }),
                                )
                                .size_full()
                                .track_scroll(&self.log_scroll),
                            )
                            .vertical_scrollbar(&self.log_scroll)
                            .into_any_element()
                    }),
            )
            // 3. 运行中交互式标准输入栏 (stdin)
            .when(is_running, |col| {
                col.child(
                    h_flex()
                        .h(px(34.))
                        .px_3()
                        .gap_2()
                        .items_center()
                        .border_t_1()
                        .border_color(p.border)
                        .bg(p.bg_header)
                        .child(div().text_xs().text_color(p.accent).child("stdin >"))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .h(px(24.))
                                .px_2()
                                .items_center()
                                .rounded(px(6.))
                                .bg(p.bg_surface)
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(Input::new(&self.stdin_input).xsmall().appearance(false)),
                                ),
                        )
                        .child(
                            Button::new("btn-send-stdin")
                                .xsmall()
                                .secondary()
                                .label("发送")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.send_stdin_current(cx);
                                    this.stdin_input.update(cx, |inp, cx| inp.set_value("", window, cx));
                                })),
                        ),
                )
            })
            // 4. 底部轻量状态栏
            .child(self.render_status_bar(sel_key.as_deref(), active_run, total_lines, filtered_len, cx))
    }

    fn render_stream_pills(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        h_flex()
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(5.))
            .bg(p.bg_surface)
            .children(
                [
                    (StreamFilter::All, "全部"),
                    (StreamFilter::Out, "out"),
                    (StreamFilter::Err, "err"),
                ]
                .into_iter()
                .map(|(mode, label)| {
                    let active = self.stream_filter == mode;
                    div()
                        .id(SharedString::from(format!("sf-{label}")))
                        .px_2()
                        .py(px(1.))
                        .rounded(px(4.))
                        .text_xs()
                        .cursor_pointer()
                        .bg(if active { p.bg_selected } else { rgba(0x00000000).into() })
                        .text_color(if active { p.text } else { p.text_muted })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.stream_filter = mode;
                            this.recompute_filtered();
                            this.scroll_to_bottom_if_auto();
                            cx.notify();
                        }))
                        .child(label)
                }),
            )
    }

    fn render_status_bar(
        &self,
        sel_key: Option<&str>,
        active_run: Option<crate::state::RunState>,
        total_lines: usize,
        filtered_len: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette;
        let ports = active_run
            .as_ref()
            .and_then(|r| self.ports_by_run_id.get(&r.run_id))
            .cloned()
            .unwrap_or_default();
        let exit = sel_key.and_then(|k| self.last_exit_by_key.get(k));

        h_flex()
            .h(px(24.))
            .px_3()
            .items_center()
            .justify_between()
            .bg(p.bg_header)
            .border_t_1()
            .border_color(p.border)
            .text_xs()
            .text_color(p.text_muted)
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(div().size(px(6.)).rounded_full().bg(if active_run.is_some() {
                                p.success
                            } else if exit.is_some_and(|e| e.code.is_some_and(|c| c != 0)) {
                                p.error
                            } else {
                                p.text_subtle
                            }))
                            .child(if let Some(run) = &active_run {
                                format!(
                                    "PID {} · 运行 {}",
                                    run.pid,
                                    format_duration(self.now_ms.saturating_sub(run.started_at_ms))
                                )
                            } else if let Some(ex) = exit {
                                let dur = format_duration(ex.duration_ms);
                                match ex.code {
                                    Some(c) => format!("已退出 (code {c}) · 耗时 {dur}"),
                                    None => format!("已停止 · 耗时 {dur}"),
                                }
                            } else {
                                "就绪".into()
                            }),
                    )
                    .children(ports.into_iter().map(|port| {
                        let url = format!("http://localhost:{port}");
                        div()
                            .id(SharedString::from(format!("sb-live-port-{port}")))
                            .px_1p5()
                            .py(px(1.))
                            .rounded(px(4.))
                            .bg(p.success_soft)
                            .text_color(p.success)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Err(e) = open_browser(&url) {
                                    this.notify_err(e, Some(window), cx);
                                }
                            }))
                            .child(format!(":{port}"))
                    }))
                    .when_some(self.status_toast.as_ref(), |bar, msg| {
                        bar.child(div().text_color(p.warning).truncate().child(msg.clone()))
                    }),
            )
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(if filtered_len != total_lines {
                        format!("匹配 {filtered_len} / {total_lines} 行")
                    } else {
                        format!("缓冲区 {total_lines} 行")
                    })
                    .child(
                        div()
                            .text_color(if self.auto_scroll { p.accent } else { p.text_muted })
                            .child(if self.auto_scroll { "实时滚屏" } else { "滚屏暂停" }),
                    ),
            )
    }
}

fn render_log_row(
    entry: &LogEntry,
    p: XonPalette,
    row_h: f32,
    mono_size: gpui_kit::Pixels,
    is_match_focus: bool,
    view: gpui_kit::Entity<XonApp>,
) -> impl IntoElement {
    if entry.is_sys {
        let accent = if entry.sys_ok { p.success } else { p.error };
        return h_flex()
            .h(px(row_h))
            .px_3()
            .gap_2()
            .items_center()
            .child(div().flex_1().h(px(1.)).bg(p.border))
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .child(div().size(px(6.)).rounded_full().bg(accent))
                    .child(div().text_size(mono_size).text_color(p.text_muted).child(entry.ts_str.clone()))
                    .child(div().text_size(mono_size).text_color(accent).child(entry.parsed.plain.clone())),
            )
            .child(div().flex_1().h(px(1.)).bg(p.border))
            .into_any_element();
    }

    let row_bg = if is_match_focus {
        p.accent_soft
    } else {
        match entry.parsed.severity {
            LineSeverity::Error => p.error_soft,
            LineSeverity::Warning => p.warning_soft,
            LineSeverity::Normal => rgba(0x00000000).into(),
        }
    };
    let default_fg = match entry.parsed.severity {
        LineSeverity::Error => p.error,
        LineSeverity::Warning => p.warning,
        LineSeverity::Normal => p.text,
    };

    let plain_for_copy = entry.parsed.plain.clone();
    let row = h_flex()
        .id(SharedString::from(format!("row-copy-{}", entry.id)))
        .h(px(row_h))
        .px_3()
        .gap_2p5()
        .items_center()
        .bg(row_bg)
        .hover(|s| s.bg(p.bg_hover))
        .on_click(move |ev, window, cx| {
            if ev.click_count() == 2 {
                let text = plain_for_copy.clone();
                view.update(cx, |this, cx| {
                    this.copy_text(text, "已复制该行日志", Some(window), cx);
                });
            }
        })
        .child(
            div()
                .flex_shrink_0()
                .w(px(62.))
                .text_color(p.text_muted)
                .child(entry.ts_str.clone()),
        );

    let line_content = if entry.parsed.segments.is_empty() {
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_color(default_fg)
            .child(entry.parsed.plain.clone())
            .into_any_element()
    } else {
        h_flex()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .children(entry.parsed.segments.iter().enumerate().map(|(si, seg)| {
                let fg = seg
                    .style
                    .fg
                    .map(|(r, g, b)| rgb(((r as u32) << 16) | ((g as u32) << 8) | (b as u32)).into())
                    .unwrap_or(default_fg);
                let mut span = div()
                    .id(SharedString::from(format!("seg-{}-{si}", entry.id)))
                    .flex_shrink_0()
                    .text_color(if seg.url.is_some() { p.accent } else { fg })
                    .when(seg.style.underline || seg.url.is_some(), |s| s.underline())
                    .when_some(seg.style.bg, |s, (r, g, b)| {
                        s.bg(rgb(((r as u32) << 16) | ((g as u32) << 8) | (b as u32)))
                    });
                if let Some(url) = seg.url.clone() {
                    span = span.cursor_pointer().on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let _ = open_browser(&url);
                    });
                }
                span.child(seg.text.clone())
            }))
            .into_any_element()
    };

    row.child(line_content).into_any_element()
}
