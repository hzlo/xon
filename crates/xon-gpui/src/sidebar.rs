use std::time::Duration;

use gpui_kit::{
    assets::IconName,
    base::{Spring, motion::MotionReveal, spring},
    component::{
        Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::Input,
        menu::{ContextMenuExt as _, PopupMenuItem},
        scroll::ScrollableElement as _,
        v_flex,
    },
    Animation, AnimationExt as _, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled, Window, div,
    percentage, prelude::FluentBuilder as _, pulsating_between, px, rgba,
};
use xon_core::{
    clean_cmd_snippet, command_key, effective_save_dir, is_pipeline_command, is_task_command,
    process::{open_browser, open_dir_in_explorer, open_terminal},
    CommandSpec, Project,
};

use crate::{
    state::{
        ConfirmAction, ConfirmModalState, EditKind, EditMode, SidebarStatusFilter, XonApp,
        open_save_target,
    },
    theme::format_duration,
};

impl XonApp {
    pub fn render_sidebar_pane(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let projects = self.all_projects_list();
        let running_count = self.running_by_key.len();

        let mut error_count = 0usize;
        let mut task_count = 0usize;
        let mut total_cmd_count = 0usize;
        for proj in &projects {
            for cmd in &proj.commands {
                total_cmd_count += 1;
                if is_task_command(cmd) {
                    task_count += 1;
                }
                let k = command_key(&proj.id, &cmd.id);
                if !self.running_by_key.contains_key(&k) {
                    if let Some(ex) = self.last_exit_by_key.get(&k) {
                        if ex.code.is_some_and(|c| c != 0) {
                            error_count += 1;
                        }
                    }
                }
            }
        }

        let q = self.sidebar_query.trim().to_ascii_lowercase();
        let is_filtering = !q.is_empty() || self.sidebar_status_filter != SidebarStatusFilter::All;

        let mut visible_projects: Vec<(usize, Project, Vec<(usize, CommandSpec)>)> = Vec::new();
        for (p_idx, proj) in projects.iter().enumerate() {
            let mut matched_cmds = Vec::new();
            for (c_idx, cmd) in proj.commands.iter().enumerate() {
                if self.command_matches_filter(proj, cmd, &q) {
                    matched_cmds.push((c_idx, cmd.clone()));
                }
            }
            let proj_name_hit = !q.is_empty() && proj.name.to_ascii_lowercase().contains(&q);
            if !is_filtering || !matched_cmds.is_empty() || (self.sidebar_status_filter == SidebarStatusFilter::All && proj_name_hit) {
                visible_projects.push((p_idx, proj.clone(), matched_cmds));
            }
        }

        let view = cx.entity();

        v_flex()
            .size_full()
            .bg(p.bg_sidebar)
            // 1. 顶部搜索与新建项目栏
            .child(
                h_flex()
                    .h(px(36.))
                    .px_2p5()
                    .gap_1p5()
                    .items_center()
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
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
                                        Input::new(&self.sidebar_search_input)
                                            .xsmall()
                                            .appearance(false)
                                            .cleanable(true),
                                    ),
                            ),
                    )
                    .child(
                        Button::new("sb-collapse-all")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(if self.all_collapsed {
                                IconName::ChevronsUpDown
                            } else {
                                IconName::ChevronsDownUp
                            }))
                            .tooltip(if self.all_collapsed {
                                "全部展开"
                            } else {
                                "全部折叠"
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_collapse_all(cx);
                            })),
                    )
                    .child(
                        Button::new("sb-add-project")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::Plus))
                            .tooltip("新建项目")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_edit_modal(EditKind::Project, EditMode::Create, None, None, window, cx);
                            })),
                    ),
            )
            // 2. 快捷状态过滤药丸条
            .when(running_count > 0 || error_count > 0 || is_filtering || task_count > 0, |col| {
                col.child(
                    h_flex()
                        .px_2p5()
                        .py_1p5()
                        .gap_1()
                        .flex_wrap()
                        .items_center()
                        .border_b_1()
                        .border_color(p.border)
                        .child(self.render_sidebar_pill("全部", SidebarStatusFilter::All, None, cx))
                        .when(running_count > 0, |row| {
                            row.child(self.render_sidebar_pill(
                                &format!("运行中 {running_count}"),
                                SidebarStatusFilter::Running,
                                Some(p.success),
                                cx,
                            ))
                        })
                        .when(error_count > 0, |row| {
                            row.child(self.render_sidebar_pill(
                                &format!("异常 {error_count}"),
                                SidebarStatusFilter::Error,
                                Some(p.error),
                                cx,
                            ))
                        })
                        .when(task_count > 0, |row| {
                            row.child(self.render_sidebar_pill(
                                &format!("任务 {task_count}"),
                                SidebarStatusFilter::Task,
                                None,
                                cx,
                            ))
                        })
                        .when(is_filtering, |row| {
                            row.child(
                                div()
                                    .id("sb-filter-reset")
                                    .px_1p5()
                                    .py(px(2.))
                                    .rounded(px(4.))
                                    .text_xs()
                                    .cursor_pointer()
                                    .text_color(p.accent)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.sidebar_query.clear();
                                        this.sidebar_status_filter = SidebarStatusFilter::All;
                                        this.sidebar_search_input.update(cx, |inp, cx| {
                                            inp.set_value("", window, cx);
                                        });
                                        cx.notify();
                                    }))
                                    .child("重置"),
                            )
                        }),
                )
            })
            // 3. 项目命令树滚动区
            .child(
                div()
                    .id("sidebar-tree-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .context_menu({
                        let view = view.clone();
                        move |menu, _window, _cx| {
                            let view = view.clone();
                            menu.item(
                                PopupMenuItem::new("新建项目")
                                    .icon(IconName::Plus)
                                    .on_click(move |_, window, cx| {
                                        view.update(cx, |this, cx| {
                                            this.open_edit_modal(
                                                EditKind::Project,
                                                EditMode::Create,
                                                None,
                                                None,
                                                window,
                                                cx,
                                            );
                                        });
                                    }),
                            )
                        }
                    })
                    .child(if projects.is_empty() {
                        v_flex()
                            .size_full()
                            .py_10()
                            .px_4()
                            .items_center()
                            .justify_center()
                            .gap_2()
                            .child(Icon::new(IconName::Folder).large().text_color(p.text_muted))
                            .child(div().text_sm().text_color(p.text).child("还没有项目"))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.text_muted)
                                    .child("点击「新建项目」开始管理本地服务与脚本"),
                            )
                            .child(
                                Button::new("empty-new-proj")
                                    .small()
                                    .primary()
                                    .icon(Icon::new(IconName::Plus))
                                    .label("新建项目")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_edit_modal(
                                            EditKind::Project,
                                            EditMode::Create,
                                            None,
                                            None,
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .into_any_element()
                    } else if visible_projects.is_empty() {
                        v_flex()
                            .py_10()
                            .px_4()
                            .items_center()
                            .gap_2()
                            .child(Icon::new(IconName::Search).large().text_color(p.text_muted))
                            .child(div().text_xs().text_color(p.text_muted).child("没有匹配的项目或命令"))
                            .into_any_element()
                    } else {
                        v_flex()
                            .px_1p5()
                            .py_1()
                            .gap(px(2.))
                            .children(visible_projects.into_iter().map(|(p_idx, proj, cmds)| {
                                self.render_project_card(p_idx, proj, cmds, is_filtering, window, cx)
                            }))
                            .into_any_element()
                    }),
            )
            // 4. 侧栏底部汇总条
            .child(
                h_flex()
                    .h(px(24.))
                    .px_3()
                    .items_center()
                    .justify_between()
                    .border_t_1()
                    .border_color(p.border)
                    .bg(p.bg_header)
                    .text_xs()
                    .text_color(p.text_muted)
                    .child(format!("{} 个项目 · {} 条命令", projects.len(), total_cmd_count))
                    .when(running_count > 0, |row| {
                        row.child(
                            div()
                                .text_color(p.success)
                                .child(format!("{running_count} 运行中")),
                        )
                    }),
            )
    }

    fn command_matches_filter(&self, project: &Project, cmd: &CommandSpec, q: &str) -> bool {
        let key = command_key(&project.id, &cmd.id);
        let is_running = self.running_by_key.contains_key(&key);
        let is_task = is_task_command(cmd);
        let is_err = !is_running
            && self
                .last_exit_by_key
                .get(&key)
                .is_some_and(|e| e.code.is_some_and(|c| c != 0));

        match self.sidebar_status_filter {
            SidebarStatusFilter::All => {}
            SidebarStatusFilter::Running if !is_running => return false,
            SidebarStatusFilter::Error if !is_err => return false,
            SidebarStatusFilter::Task if !is_task => return false,
            _ => {}
        }

        if q.is_empty() {
            return true;
        }
        let ports = self.ports_for_key(&key, &cmd.cmd);
        project.name.to_ascii_lowercase().contains(q)
            || cmd.name.to_ascii_lowercase().contains(q)
            || cmd.cmd.to_ascii_lowercase().contains(q)
            || cmd
                .pipeline
                .as_ref()
                .is_some_and(|pl| {
                    pl.image_name.to_ascii_lowercase().contains(q)
                        || pl.repo_dir.to_ascii_lowercase().contains(q)
                })
            || ports.iter().any(|(p, _)| p.to_string().contains(q))
    }

    fn render_sidebar_pill(
        &self,
        label: &str,
        mode: SidebarStatusFilter,
        dot_color: Option<gpui_kit::Hsla>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette;
        let active = self.sidebar_status_filter == mode;
        h_flex()
            .id(SharedString::from(format!("sb-pill-{label}")))
            .px_2()
            .py(px(2.))
            .gap_1()
            .items_center()
            .rounded(px(5.))
            .bg(if active {
                p.bg_selected
            } else {
                rgba(0x00000000).into()
            })
            .hover(|s| if active { s } else { s.bg(p.bg_hover) })
            .text_xs()
            .text_color(if active { p.text } else { p.text_muted })
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.sidebar_status_filter = if active && mode != SidebarStatusFilter::All {
                    SidebarStatusFilter::All
                } else {
                    mode
                };
                cx.notify();
            }))
            .when_some(dot_color, |row, c| {
                row.child(div().size(px(5.)).rounded_full().bg(c))
            })
            .child(label.to_owned())
    }

    fn render_project_card(
        &self,
        p_idx: usize,
        proj: Project,
        cmds: Vec<(usize, CommandSpec)>,
        force_expand: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette;
        let expanded = force_expand || !proj.collapsed;
        let pid = proj.id.clone();
        let expand_progress = spring(
            SharedString::from(format!("proj-spring-{pid}")),
            if expanded { 1.0 } else { 0.0 },
            Spring::new(Duration::from_millis(200))
                .with_damping(0.92)
                .with_epsilon(0.002),
            window,
            cx,
        )
        .clamp(0.0, 1.0);

        let mut running_in_proj = 0usize;
        let mut err_in_proj = 0usize;
        for c in &proj.commands {
            let k = command_key(&proj.id, &c.id);
            if self.running_by_key.contains_key(&k) {
                running_in_proj += 1;
            } else if self
                .last_exit_by_key
                .get(&k)
                .is_some_and(|e| e.code.is_some_and(|code| code != 0))
            {
                err_in_proj += 1;
            }
        }

        let view = cx.entity();
        let proj_menu = proj.clone();
        let total_projects = self.config.projects.len();
        let proj_group = SharedString::from(format!("proj-grp-{}", proj.id));

        v_flex()
            .w_full()
            // 项目头行（扁平树节点，无外框卡片）
            .child(
                h_flex()
                    .id(SharedString::from(format!("proj-hdr-{}", proj.id)))
                    .group(proj_group.clone())
                    .h(px(26.))
                    .px_1p5()
                    .gap_1()
                    .items_center()
                    .justify_between()
                    .rounded(px(5.))
                    .cursor_pointer()
                    .hover(|s| s.bg(p.bg_hover))
                    .on_click({
                        let pid = pid.clone();
                        cx.listener(move |this, _, _, cx| {
                            this.toggle_project_collapsed(&pid, cx);
                        })
                    })
                    .context_menu(move |menu, _window, _cx| {
                        build_project_context_menu(
                            menu,
                            view.clone(),
                            proj_menu.clone(),
                            p_idx,
                            total_projects,
                            running_in_proj,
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
                            .child(
                                Icon::new(IconName::Folder)
                                    .xsmall()
                                    .text_color(if running_in_proj > 0 { p.accent } else { p.text_muted }),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(p.text)
                                    .truncate()
                                    .child(proj.name.clone()),
                            )
                            .when(running_in_proj > 0, |row| {
                                row.child(
                                    h_flex()
                                        .gap_1()
                                        .items_center()
                                        .child(div().size(px(5.)).rounded_full().bg(p.success))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(p.success)
                                                .child(format!("{running_in_proj}")),
                                        ),
                                )
                            })
                            .when(err_in_proj > 0, |row| {
                                row.child(
                                    h_flex()
                                        .gap_1()
                                        .items_center()
                                        .child(div().size(px(5.)).rounded_full().bg(p.error))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(p.error)
                                                .child(format!("{err_in_proj}")),
                                        ),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .gap(px(2.))
                            .items_center()
                            .opacity(0.0)
                            .group_hover(proj_group, |s| s.opacity(1.0))
                            .child(
                                Button::new(SharedString::from(format!("add-cmd-{}", proj.id)))
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(IconName::Plus))
                                    .tooltip("新建命令")
                                    .on_click({
                                        let pid = pid.clone();
                                        cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.open_edit_modal(
                                                EditKind::Command,
                                                EditMode::Create,
                                                Some(pid.clone()),
                                                None,
                                                window,
                                                cx,
                                            );
                                        })
                                    }),
                            )
                            .child(
                                Button::new(SharedString::from(format!("edit-proj-{}", proj.id)))
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(IconName::Settings))
                                    .tooltip("编辑项目")
                                    .on_click({
                                        let pid = pid.clone();
                                        cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.open_edit_modal(
                                                EditKind::Project,
                                                EditMode::Edit,
                                                Some(pid.clone()),
                                                None,
                                                window,
                                                cx,
                                            );
                                        })
                                    }),
                            ),
                    ),
            )
            // 命令列表（弹簧高度 + 透明度双向过渡）
            .when(expand_progress > 0.002, |card| {
                card.child(MotionReveal::new(
                    SharedString::from(format!("proj-reveal-{pid}")),
                    expand_progress,
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .pt(px(1.))
                        .pb(px(2.))
                        .gap(px(1.))
                        .opacity(expand_progress)
                        .when(cmds.is_empty(), |list| {
                            list.child(
                                div()
                                    .pl(px(24.))
                                    .pr_2()
                                    .py_1()
                                    .text_xs()
                                    .text_color(p.text_subtle)
                                    .child("暂无命令 — 右键或悬停 + 添加"),
                            )
                        })
                        .children(cmds.into_iter().map(|(c_idx, cmd)| {
                            self.render_command_row(&proj, c_idx, cmd, cx)
                        }))
                        .into_any_element(),
                ))
            })
    }

    fn render_command_row(
        &self,
        proj: &Project,
        c_idx: usize,
        cmd: CommandSpec,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette;
        let key = command_key(&proj.id, &cmd.id);
        let run = self.running_by_key.get(&key);
        let is_running = run.is_some();
        let is_selected = !self.aggregate_mode && self.selected_key.as_deref() == Some(key.as_str());
        let is_task = is_task_command(&cmd);
        let is_pipe = is_pipeline_command(&cmd);
        let exit = self.last_exit_by_key.get(&key);
        let is_err = !is_running && exit.is_some_and(|e| e.code.is_some_and(|c| c != 0));

        let dot_color = if is_running {
            p.success
        } else if is_err {
            p.error
        } else if !is_running && exit.is_some() && is_task {
            p.accent
        } else {
            p.text_subtle
        };

        let snippet = clean_cmd_snippet(&cmd.cmd, Some(&cmd));
        let status_hint = if let Some(r) = run {
            Some((
                format_duration(self.now_ms.saturating_sub(r.started_at_ms)),
                p.success,
            ))
        } else if is_err {
            Some((
                format!("exit {}", exit.and_then(|e| e.code).unwrap_or(-1)),
                p.error,
            ))
        } else {
            None
        };

        let ports = self.ports_for_key(&key, &cmd.cmd);
        let pid = proj.id.clone();
        let cid = cmd.id.clone();
        let proj_clone = proj.clone();
        let cmd_clone = cmd.clone();
        let total_cmds = proj.commands.len();
        let view = cx.entity();
        let row_group = SharedString::from(format!("cmd-grp-{key}"));

        h_flex()
            .id(SharedString::from(format!("cmd-row-{key}")))
            .group(row_group.clone())
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .h(px(26.))
            .pl(px(22.))
            .pr_1p5()
            .gap_1p5()
            .items_center()
            .justify_between()
            .rounded(px(5.))
            .cursor_pointer()
            .bg(if is_selected {
                p.bg_selected
            } else {
                rgba(0x00000000).into()
            })
            .hover(|s| if is_selected { s } else { s.bg(p.bg_hover) })
            .on_click({
                let pid = pid.clone();
                let cid = cid.clone();
                cx.listener(move |this, _, _, cx| {
                    this.select_command(&pid, &cid, cx);
                })
            })
            .context_menu(move |menu, _window, _cx| {
                build_command_context_menu(
                    menu,
                    view.clone(),
                    proj_clone.clone(),
                    cmd_clone.clone(),
                    c_idx,
                    total_cmds,
                    is_running,
                )
            })
            // 左侧状态点、图标与名称（单行紧凑 IDE 树风格）
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1p5()
                    .items_center()
                    .child({
                        let dot = div()
                            .size(px(5.))
                            .rounded_full()
                            .flex_shrink_0()
                            .bg(dot_color);
                        if is_running {
                            dot.with_animation(
                                SharedString::from(format!("sb-dot-{key}")),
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
                        Icon::new(if is_pipe {
                            IconName::Package
                        } else if is_task {
                            IconName::Terminal
                        } else {
                            IconName::Box
                        })
                        .xsmall()
                        .text_color(if is_selected { p.accent } else { p.text_muted }),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .max_w(px(145.))
                            .text_sm()
                            .text_color(p.text)
                            .truncate()
                            .child(cmd.name.clone()),
                    )
                    .children(ports.into_iter().take(2).map(|(port, live)| {
                        let url = format!("http://localhost:{port}");
                        div()
                            .id(SharedString::from(format!("sb-port-{key}-{port}")))
                            .flex_shrink_0()
                            .px_1()
                            .rounded(px(3.))
                            .when(live, |el| el.bg(p.success_soft))
                            .text_xs()
                            .text_color(if live { p.success } else { p.text_subtle })
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                if let Err(e) = open_browser(&url) {
                                    this.notify_err(e, Some(window), cx);
                                }
                            }))
                            .child(format!(":{port}"))
                    }))
                    .when(status_hint.is_none() && !snippet.is_empty(), |row| {
                        row.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(p.text_subtle)
                                .truncate()
                                .child(snippet),
                        )
                    })
                    .when_some(status_hint, |row, (txt, col)| {
                        row.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(col)
                                .truncate()
                                .child(txt),
                        )
                    }),
            )
            // 右侧启停快捷按钮（运行中常驻，空闲时仅悬停显现）
            .child(
                h_flex()
                    .gap(px(2.))
                    .items_center()
                    .flex_shrink_0()
                    .when(!is_running, |act| {
                        act.opacity(0.0).group_hover(row_group, |s| s.opacity(1.0))
                    })
                    .child(
                        Button::new(SharedString::from(format!("cmd-run-{key}")))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(if is_running {
                                IconName::Square
                            } else {
                                IconName::Play
                            }))
                            .tooltip(if is_running { "停止" } else { "启动" })
                            .on_click({
                                let pid = pid.clone();
                                let cid = cid.clone();
                                let key = key.clone();
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    if is_running {
                                        this.stop_command(&key, cx);
                                    } else {
                                        this.start_command(&pid, &cid, cx);
                                    }
                                })
                            }),
                    )
                    .when(is_running, |row| {
                        let pid = pid.clone();
                        let cid = cid.clone();
                        row.child(
                            Button::new(SharedString::from(format!("cmd-restart-{key}")))
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(IconName::RotateCw))
                                .tooltip("重启")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.restart_command(&pid, &cid, cx);
                                })),
                        )
                    }),
            )
    }
}

fn build_project_context_menu(
    mut menu: gpui_kit::component::menu::PopupMenu,
    view: gpui_kit::Entity<XonApp>,
    proj: Project,
    p_idx: usize,
    total_projects: usize,
    running_count: usize,
) -> gpui_kit::component::menu::PopupMenu {
    let pid = proj.id.clone();
    if !proj.commands.is_empty() {
        let v = view.clone();
        let id = pid.clone();
        menu = menu.item(
            PopupMenuItem::new("启动全部命令")
                .icon(IconName::Play)
                .on_click(move |_, _, cx| v.update(cx, |this, cx| this.start_project_all(&id, cx))),
        );
        if running_count > 0 {
            let v = view.clone();
            let id = pid.clone();
            menu = menu.item(
                PopupMenuItem::new("停止全部命令")
                    .icon(IconName::Square)
                    .on_click(move |_, _, cx| v.update(cx, |this, cx| this.stop_project_all(&id, cx))),
            );
        }
        menu = menu.separator();
    }

    {
        let v = view.clone();
        let id = pid.clone();
        menu = menu.item(
            PopupMenuItem::new("新建命令")
                .icon(IconName::Plus)
                .on_click(move |_, window, cx| {
                    v.update(cx, |this, cx| {
                        this.open_edit_modal(EditKind::Command, EditMode::Create, Some(id.clone()), None, window, cx);
                    });
                }),
        );
    }

    if !proj.dir.trim().is_empty() {
        let dir1 = proj.dir.clone();
        let dir2 = proj.dir.clone();
        let v1 = view.clone();
        let v2 = view.clone();
        menu = menu
            .item(PopupMenuItem::new("打开工作目录").icon(IconName::FolderOpen).on_click(move |_, window, cx| {
                if let Err(e) = open_dir_in_explorer(&dir1) {
                    v1.update(cx, |this, cx| this.notify_err(e, Some(window), cx));
                }
            }))
            .item(PopupMenuItem::new("在此目录打开终端").icon(IconName::Terminal).on_click(move |_, window, cx| {
                if let Err(e) = open_terminal(&dir2) {
                    v2.update(cx, |this, cx| this.notify_err(e, Some(window), cx));
                }
            }));
    }

    if !proj.save_dir.trim().is_empty() || !proj.remote_public_url.trim().is_empty() {
        let target = if !proj.remote_public_url.trim().is_empty() {
            proj.remote_public_url.clone()
        } else {
            proj.save_dir.clone()
        };
        let v = view.clone();
        menu = menu.item(
            PopupMenuItem::new("打开产物目录")
                .icon(IconName::ExternalLink)
                .on_click(move |_, window, cx| match open_save_target(&target) {
                    Ok(Some(msg)) => v.update(cx, |this, cx| this.notify(msg, Some(window), cx)),
                    Ok(None) => {}
                    Err(e) => v.update(cx, |this, cx| this.notify_err(e, Some(window), cx)),
                }),
        );
    }

    menu = menu.separator();
    if p_idx > 0 {
        let v = view.clone();
        let id = pid.clone();
        menu = menu.item(
            PopupMenuItem::new("上移项目")
                .icon(IconName::ArrowUp)
                .on_click(move |_, _, cx| v.update(cx, |this, cx| this.move_project(&id, -1, cx))),
        );
    }
    if p_idx + 1 < total_projects {
        let v = view.clone();
        let id = pid.clone();
        menu = menu.item(
            PopupMenuItem::new("下移项目")
                .icon(IconName::ArrowDown)
                .on_click(move |_, _, cx| v.update(cx, |this, cx| this.move_project(&id, 1, cx))),
        );
    }

    {
        let v = view.clone();
        let id = pid.clone();
        menu = menu.item(
            PopupMenuItem::new("编辑项目")
                .icon(IconName::Settings)
                .on_click(move |_, window, cx| {
                    v.update(cx, |this, cx| {
                        this.open_edit_modal(EditKind::Project, EditMode::Edit, Some(id.clone()), None, window, cx);
                    });
                }),
        );
    }
    let pname = proj.name;
    menu.item(
        PopupMenuItem::new("删除项目")
            .icon(IconName::Trash)
            .danger()
            .on_click(move |_, _, cx| {
                view.update(cx, |this, cx| {
                    this.confirm_modal = Some(ConfirmModalState {
                        title: "删除项目".into(),
                        message: format!("确定删除项目「{pname}」及其下所有命令吗？"),
                        danger: true,
                        confirm_label: "删除".into(),
                        action: ConfirmAction::DeleteProject(pid.clone()),
                    });
                    cx.notify();
                });
            }),
    )
}

fn build_command_context_menu(
    mut menu: gpui_kit::component::menu::PopupMenu,
    view: gpui_kit::Entity<XonApp>,
    proj: Project,
    cmd: CommandSpec,
    c_idx: usize,
    total_cmds: usize,
    is_running: bool,
) -> gpui_kit::component::menu::PopupMenu {
    let pid = proj.id.clone();
    let cid = cmd.id.clone();
    let key = command_key(&pid, &cid);

    if is_running {
        let v = view.clone();
        let k = key.clone();
        menu = menu.item(
            PopupMenuItem::new("停止")
                .icon(IconName::Square)
                .on_click(move |_, _, cx| v.update(cx, |this, cx| this.stop_command(&k, cx))),
        );
        let v = view.clone();
        let p = pid.clone();
        let c = cid.clone();
        menu = menu.item(
            PopupMenuItem::new("重启")
                .icon(IconName::RotateCw)
                .on_click(move |_, _, cx| v.update(cx, |this, cx| this.restart_command(&p, &c, cx))),
        );
    } else {
        let v = view.clone();
        let p = pid.clone();
        let c = cid.clone();
        menu = menu.item(
            PopupMenuItem::new("启动")
                .icon(IconName::Play)
                .on_click(move |_, _, cx| v.update(cx, |this, cx| this.start_command(&p, &c, cx))),
        );
    }

    let save_dir = effective_save_dir(&proj, &cmd);
    let cwd = xon_core::effective_cwd(&proj, &cmd);

    menu = menu.separator();
    {
        let v = view.clone();
        let raw_cmd = cmd.cmd.clone();
        menu = menu.item(
            PopupMenuItem::new("复制命令行")
                .icon(IconName::Copy)
                .on_click(move |_, window, cx| {
                    v.update(cx, |this, cx| this.copy_text(raw_cmd.clone(), "已复制命令", Some(window), cx));
                }),
        );
    }
    if !cwd.is_empty() {
        let cwd1 = cwd.clone();
        let cwd2 = cwd;
        let v1 = view.clone();
        let v2 = view.clone();
        menu = menu
            .item(PopupMenuItem::new("打开工作目录").icon(IconName::FolderOpen).on_click(move |_, window, cx| {
                if let Err(e) = open_dir_in_explorer(&cwd1) {
                    v1.update(cx, |this, cx| this.notify_err(e, Some(window), cx));
                }
            }))
            .item(PopupMenuItem::new("在此目录打开终端").icon(IconName::Terminal).on_click(move |_, window, cx| {
                if let Err(e) = open_terminal(&cwd2) {
                    v2.update(cx, |this, cx| this.notify_err(e, Some(window), cx));
                }
            }));
    }
    if !save_dir.is_empty() {
        let v = view.clone();
        menu = menu.item(
            PopupMenuItem::new("打开产物目录")
                .icon(IconName::ExternalLink)
                .on_click(move |_, window, cx| match open_save_target(&save_dir) {
                    Ok(Some(msg)) => v.update(cx, |this, cx| this.notify(msg, Some(window), cx)),
                    Ok(None) => {}
                    Err(e) => v.update(cx, |this, cx| this.notify_err(e, Some(window), cx)),
                }),
        );
    }

    menu = menu.separator();
    if c_idx > 0 {
        let v = view.clone();
        let p = pid.clone();
        let c = cid.clone();
        menu = menu
            .item(PopupMenuItem::new("置顶").icon(IconName::ArrowUp).on_click(move |_, _, cx| {
                v.update(cx, |this, cx| this.move_command(&p, &c, 0, true, cx));
            }));
        let v = view.clone();
        let p = pid.clone();
        let c = cid.clone();
        menu = menu.item(PopupMenuItem::new("上移").icon(IconName::ArrowUp).on_click(move |_, _, cx| {
            v.update(cx, |this, cx| this.move_command(&p, &c, -1, false, cx));
        }));
    }
    if c_idx + 1 < total_cmds {
        let v = view.clone();
        let p = pid.clone();
        let c = cid.clone();
        menu = menu.item(PopupMenuItem::new("下移").icon(IconName::ArrowDown).on_click(move |_, _, cx| {
            v.update(cx, |this, cx| this.move_command(&p, &c, 1, false, cx));
        }));
    }

    {
        let v = view.clone();
        let p = pid.clone();
        let c = cid.clone();
        menu = menu.item(
            PopupMenuItem::new("复制为新命令")
                .icon(IconName::Copy)
                .on_click(move |_, _, cx| v.update(cx, |this, cx| this.duplicate_command(&p, &c, cx))),
        );
    }
    {
        let v = view.clone();
        let p = pid.clone();
        let c = cid.clone();
        menu = menu.item(
            PopupMenuItem::new("编辑命令")
                .icon(IconName::Settings)
                .on_click(move |_, window, cx| {
                    v.update(cx, |this, cx| {
                        this.open_edit_modal(EditKind::Command, EditMode::Edit, Some(p.clone()), Some(c.clone()), window, cx);
                    });
                }),
        );
    }
    let cname = cmd.name;
    menu.item(
        PopupMenuItem::new("删除命令")
            .icon(IconName::Trash)
            .danger()
            .on_click(move |_, _, cx| {
                view.update(cx, |this, cx| {
                    this.confirm_modal = Some(ConfirmModalState {
                        title: "删除命令".into(),
                        message: format!("确定删除命令「{cname}」吗？"),
                        danger: true,
                        confirm_label: "删除".into(),
                        action: ConfirmAction::DeleteCommand(pid.clone(), cid.clone()),
                    });
                    cx.notify();
                });
            }),
    )
}
