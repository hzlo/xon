use gpui_kit::{
    assets::IconName,
    component::{
        Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::Input,
        menu::{ContextMenuExt as _, PopupMenuItem},
        scroll::ScrollableElement as _,
        v_flex,
    },
    Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px, rgba,
};
use xon_core::{
    clean_cmd_snippet, command_key, effective_cwd, effective_save_dir, is_pipeline_command,
    is_task_command,
    process::{open_browser, open_dir_in_explorer, open_terminal},
    CommandSpec, Project,
};

use crate::state::{
    ConfirmAction, ConfirmModalState, EditKind, EditMode, SidebarStatusFilter, XonApp,
    open_save_target,
};

impl XonApp {
    pub fn render_sidebar_pane(&self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let projects = xon_core::all_projects(&self.config);
        let running_count = self.running_by_key.len();

        let mut error_count = 0usize;
        let mut task_count = 0usize;
        let mut pipe_count = 0usize;
        let mut total_cmd_count = 0usize;
        for proj in &projects {
            for cmd in &proj.commands {
                total_cmd_count += 1;
                if is_pipeline_command(cmd) {
                    pipe_count += 1;
                } else if is_task_command(cmd) {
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

        let mut visible: Vec<(usize, Project, Vec<(usize, CommandSpec)>)> = Vec::new();
        for (p_idx, proj) in projects.iter().enumerate() {
            let mut matched = Vec::new();
            for (c_idx, cmd) in proj.commands.iter().enumerate() {
                if self.command_matches_filter(proj, cmd, &q) {
                    matched.push((c_idx, cmd.clone()));
                }
            }
            let name_hit = !q.is_empty() && proj.name.to_ascii_lowercase().contains(&q);
            if !is_filtering
                || !matched.is_empty()
                || (self.sidebar_status_filter == SidebarStatusFilter::All && name_hit)
            {
                visible.push((p_idx, (*proj).clone(), matched));
            }
        }

        let view = cx.entity();

        v_flex()
            .size_full()
            .rounded(p.r_pane)
            .bg(p.bg_sidebar)
            .border_1()
            .border_color(p.border)
            .shadow(crate::ui::pane_shadows(p))
            .overflow_hidden()
            // 顶部胶囊搜索 + 折叠 + 新建项目
            .child(
                h_flex()
                    .h(px(44.))
                    .px_2p5()
                    .gap_1p5()
                    .items_center()
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .h(px(28.))
                            .px_2p5()
                            .gap_1p5()
                            .items_center()
                            .rounded(p.r_pill)
                            .bg(p.bg_surface)
                            .border_1()
                            .border_color(p.border)
                            .child(Icon::new(IconName::Search).xsmall().text_color(p.text_muted))
                            .child(
                                div().flex_1().min_w_0().child(
                                    Input::new(&self.sidebar_search_input)
                                        .xsmall()
                                        .appearance(false)
                                        .cleanable(true),
                                ),
                            ),
                    )
                    .child(
                        Button::new("sb-collapse")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(if self.all_collapsed {
                                IconName::ChevronsUpDown
                            } else {
                                IconName::ChevronsDownUp
                            }))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_collapse_all(cx);
                            })),
                    )
                    .child(
                        Button::new("sb-new-proj")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::Plus))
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
                    ),
            )
            // 状态筛选药丸
            .when(
                running_count > 0 || error_count > 0 || task_count > 0 || pipe_count > 0 || is_filtering,
                |col| {
                    col.child(
                        h_flex()
                            .px_2p5()
                            .py_2()
                            .gap_1()
                            .flex_wrap()
                            .items_center()
                            .border_b_1()
                            .border_color(p.border)
                            .child(self.render_sidebar_pill("全部", SidebarStatusFilter::All, None, cx))
                            .when(running_count > 0, |row| {
                                row.child(self.render_sidebar_pill(
                                    &format!("运行 {running_count}"),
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
                                    Some(p.warning),
                                    cx,
                                ))
                            })
                            .when(pipe_count > 0, |row| {
                                row.child(self.render_sidebar_pill(
                                    &format!("流水线 {pipe_count}"),
                                    SidebarStatusFilter::Pipeline,
                                    Some(p.purple),
                                    cx,
                                ))
                            }),
                    )
                },
            )
            // 项目命令树
            .child(
                div()
                    .id("sidebar-tree-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .context_menu({
                        let view = view.clone();
                        move |menu, _, _| {
                            let v = view.clone();
                            menu.item(
                                PopupMenuItem::new("新建项目")
                                    .icon(IconName::Plus)
                                    .on_click(move |_, window, cx| {
                                        v.update(cx, |this, cx| {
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
                            .py_12()
                            .px_4()
                            .items_center()
                            .gap_2p5()
                            .child(Icon::new(IconName::Folder).large().text_color(p.text_subtle))
                            .child(div().text_xs().text_color(p.text_muted).child("暂无项目"))
                            .child(crate::ui::pill_btn(
                                "empty-new-proj",
                                "新建项目",
                                Some(IconName::Plus),
                                crate::ui::PillBtnVariant::Primary,
                                false,
                                false,
                                p,
                                cx.listener(|this, _, window, cx| {
                                    this.open_edit_modal(
                                        EditKind::Project,
                                        EditMode::Create,
                                        None,
                                        None,
                                        window,
                                        cx,
                                    );
                                }),
                            ))
                            .into_any_element()
                    } else if visible.is_empty() {
                        v_flex()
                            .py_10()
                            .items_center()
                            .child(div().text_xs().text_color(p.text_muted).child("无匹配项"))
                            .into_any_element()
                    } else {
                        v_flex()
                            .p_2()
                            .gap_2()
                            .children(visible.into_iter().map(|(p_idx, proj, cmds)| {
                                self.render_project_card(p_idx, proj, cmds, is_filtering, cx)
                            }))
                            .into_any_element()
                    }),
            )
            // 底部统计条（显式底圆角防止顶破卡片圆角）
            .child(
                h_flex()
                    .h(px(28.))
                    .px_3()
                    .rounded_b(p.r_pane)
                    .items_center()
                    .justify_between()
                    .border_t_1()
                    .border_color(p.border)
                    .bg(p.bg_surface)
                    .text_xs()
                    .text_color(p.text_muted)
                    .child(format!("{} 项目 · {} 命令", projects.len(), total_cmd_count))
                    .when(running_count > 0, |row| {
                        row.child(div().text_color(p.success).child(format!("{running_count} 运行中")))
                    }),
            )
    }

    fn command_matches_filter(&self, project: &Project, cmd: &CommandSpec, q: &str) -> bool {
        let key = command_key(&project.id, &cmd.id);
        let is_running = self.running_by_key.contains_key(&key);
        let is_pipe = is_pipeline_command(cmd);
        let is_task = !is_pipe && is_task_command(cmd);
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
            SidebarStatusFilter::Pipeline if !is_pipe => return false,
            _ => {}
        }

        if q.is_empty() {
            return true;
        }
        let ports = self.ports_for_key(&key, &cmd.cmd);
        project.name.to_ascii_lowercase().contains(q)
            || cmd.name.to_ascii_lowercase().contains(q)
            || cmd.cmd.to_ascii_lowercase().contains(q)
            || ports.iter().any(|(p, _)| p.to_string().contains(q))
    }

    fn render_sidebar_pill(
        &self,
        label: &str,
        mode: SidebarStatusFilter,
        dot: Option<gpui_kit::Hsla>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette;
        let active = self.sidebar_status_filter == mode;
        h_flex()
            .id(SharedString::from(format!("sb-pill-{label}")))
            .h(px(22.))
            .px_2()
            .gap_1()
            .items_center()
            .rounded(p.r_pill)
            .bg(if active { p.accent_soft } else { p.bg_surface })
            .border_1()
            .border_color(if active { p.accent_border } else { rgba(0x00000000).into() })
            .text_xs()
            .text_color(if active { p.accent } else { p.text_muted })
            .cursor_pointer()
            .hover(move |s| if active { s } else { s.bg(p.bg_surface_strong).text_color(p.text) })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.sidebar_status_filter = if active && mode != SidebarStatusFilter::All {
                    SidebarStatusFilter::All
                } else {
                    mode
                };
                cx.notify();
            }))
            .when_some(dot, |row, c| row.child(div().size(px(5.)).rounded_full().bg(c)))
            .child(label.to_owned())
    }

    fn render_project_card(
        &self,
        _p_idx: usize,
        proj: Project,
        cmds: Vec<(usize, CommandSpec)>,
        force_expand: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette;
        let expanded = force_expand || !proj.collapsed;
        let pid = proj.id.clone();
        let proj_run = proj
            .commands
            .iter()
            .filter(|c| self.running_by_key.contains_key(&command_key(&proj.id, &c.id)))
            .count();
        let view = cx.entity();

        v_flex()
            .w_full()
            .gap(px(2.))
            .child(
                h_flex()
                    .id(SharedString::from(format!("proj-head-{pid}")))
                    .h(px(28.))
                    .px_2()
                    .gap_1p5()
                    .rounded(p.r_sm)
                    .items_center()
                    .justify_between()
                    .cursor_pointer()
                    .hover(|s| s.bg(p.bg_hover))
                    .on_click({
                        let pid = pid.clone();
                        cx.listener(move |this, _, _, cx| {
                            this.toggle_project_collapsed(&pid, cx);
                        })
                    })
                    .context_menu({
                        let pid = pid.clone();
                        let pname = proj.name.clone();
                        let pdir = proj.dir.clone();
                        let view = view.clone();
                        move |menu, _, _| {
                            let (p1, p2, p3, p4, p5, p6, p7) = (
                                pid.clone(),
                                pid.clone(),
                                pid.clone(),
                                pid.clone(),
                                pid.clone(),
                                pid.clone(),
                                pid.clone(),
                            );
                            let (v1, v2, v3, v4, v5, v6, v7) = (
                                view.clone(),
                                view.clone(),
                                view.clone(),
                                view.clone(),
                                view.clone(),
                                view.clone(),
                                view.clone(),
                            );
                            let pn = pname.clone();
                            let dir = pdir.clone();
                            menu.item(PopupMenuItem::new("启动全部服务").icon(IconName::Play).on_click(
                                move |_, _, cx| v1.update(cx, |this, cx| this.start_project_all(&p1, cx)),
                            ))
                            .item(PopupMenuItem::new("停止全部服务").icon(IconName::Square).on_click(
                                move |_, _, cx| v2.update(cx, |this, cx| this.stop_project_all(&p2, cx)),
                            ))
                            .separator()
                            .item(PopupMenuItem::new("新建命令").icon(IconName::Plus).on_click(
                                move |_, window, cx| {
                                    v3.update(cx, |this, cx| {
                                        this.open_edit_modal(
                                            EditKind::Command,
                                            EditMode::Create,
                                            Some(p3.clone()),
                                            None,
                                            window,
                                            cx,
                                        );
                                    });
                                },
                            ))
                            .item(PopupMenuItem::new("编辑项目").icon(IconName::Pencil).on_click(
                                move |_, window, cx| {
                                    v4.update(cx, |this, cx| {
                                        this.open_edit_modal(
                                            EditKind::Project,
                                            EditMode::Edit,
                                            Some(p4.clone()),
                                            None,
                                            window,
                                            cx,
                                        );
                                    });
                                },
                            ))
                            .item(
                                PopupMenuItem::new("打开项目目录")
                                    .icon(IconName::FolderOpen)
                                    .disabled(dir.is_empty())
                                    .on_click(move |_, _, _| {
                                        let _ = open_dir_in_explorer(&dir);
                                    }),
                            )
                            .separator()
                            .item(PopupMenuItem::new("上移").on_click(move |_, _, cx| {
                                v5.update(cx, |this, cx| this.move_project(&p5, -1, cx));
                            }))
                            .item(PopupMenuItem::new("下移").on_click(move |_, _, cx| {
                                v6.update(cx, |this, cx| this.move_project(&p6, 1, cx));
                            }))
                            .separator()
                            .item(PopupMenuItem::new("删除项目").danger().on_click(
                                move |_, _, cx| {
                                    let pid_del = p7.clone();
                                    let title_n = pn.clone();
                                    v7.update(cx, |this, cx| {
                                        this.confirm_modal = Some(ConfirmModalState {
                                            title: "删除项目".into(),
                                            message: format!("确定删除「{title_n}」及其全部命令？"),
                                            danger: true,
                                            confirm_label: "删除".into(),
                                            action: ConfirmAction::DeleteProject(pid_del),
                                        });
                                        cx.notify();
                                    });
                                },
                            ))
                        }
                    })
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1p5()
                            .items_center()
                            .child(
                                Icon::new(if expanded {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                })
                                .xsmall()
                                .text_color(p.text_subtle),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .truncate()
                                    .child(proj.name.clone()),
                            )
                            .child(
                                div()
                                    .px_1p5()
                                    .rounded(p.r_pill)
                                    .bg(p.bg_surface)
                                    .text_xs()
                                    .text_color(if proj_run > 0 { p.success } else { p.text_subtle })
                                    .child(if proj_run > 0 {
                                        format!("{proj_run}/{}", proj.commands.len())
                                    } else {
                                        format!("{}", proj.commands.len())
                                    }),
                            ),
                    )
                    .child(
                        Button::new(SharedString::from(format!("proj-add-cmd-{pid}")))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::Plus))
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
                    ),
            )
            .when(expanded, |col| {
                let list_gap = match p.density {
                    crate::theme::DensityMode::Compact => px(1.),
                    crate::theme::DensityMode::Normal => px(3.),
                    crate::theme::DensityMode::Comfy => px(6.),
                };
                col.child(
                    v_flex()
                        .pl_2()
                        .gap(list_gap)
                        .children(cmds.into_iter().map(|(_, cmd)| {
                            self.render_command_row(&proj, cmd, cx)
                        })),
                )
            })
    }

    fn render_command_row(
        &self,
        proj: &Project,
        cmd: CommandSpec,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette;
        let key = command_key(&proj.id, &cmd.id);
        let run = self.running_by_key.get(&key);
        let is_running = run.is_some();
        let is_err = !is_running
            && self
                .last_exit_by_key
                .get(&key)
                .is_some_and(|e| e.code.is_some_and(|c| c != 0));
        let selected = !self.aggregate_mode && self.selected_key.as_deref() == Some(key.as_str());

        let is_pipe = is_pipeline_command(&cmd);
        let is_task = !is_pipe && is_task_command(&cmd);
        let ports = self.ports_for_key(&key, &cmd.cmd);
        let first_port = ports.first().copied();
        let metrics = run.and_then(|r| self.metrics_by_run_id.get(&r.run_id));
        let sub_text = if let Some(r) = run {
            if let Some(m) = metrics {
                format!("PID {} · {:.1}% · {}M", r.pid, m.cpu_percent, m.mem_mb)
            } else {
                format!("PID {}", r.pid)
            }
        } else {
            clean_cmd_snippet(&cmd.cmd, Some(&cmd))
        };

        let pid = proj.id.clone();
        let cid = cmd.id.clone();
        let cwd = effective_cwd(proj, &cmd);
        let save_dir = effective_save_dir(proj, &cmd);
        let cname = cmd.name.clone();
        let view = cx.entity();

        let (row_py, show_sub) = match p.density {
            crate::theme::DensityMode::Compact => (px(3.), false),
            crate::theme::DensityMode::Normal => (px(5.), true),
            crate::theme::DensityMode::Comfy => (px(9.), true),
        };

        h_flex()
            .id(SharedString::from(format!("cmd-row-{key}")))
            .px_2p5()
            .py(row_py)
            .gap_2()
            .rounded(p.r_sm)
            .items_center()
            .justify_between()
            .cursor_pointer()
            .bg(if selected {
                p.bg_selected
            } else {
                rgba(0x00000000).into()
            })
            .when(selected, |el| el.border_1().border_color(p.accent_border))
            .hover(move |s| if selected { s } else { s.bg(p.bg_hover) })
            .on_click({
                let pid = pid.clone();
                let cid = cid.clone();
                cx.listener(move |this, _, _, cx| {
                    this.select_command(&pid, &cid, cx);
                })
            })
            .context_menu({
                let key = key.clone();
                let pid = pid.clone();
                let cid = cid.clone();
                let cname = cname.clone();
                let cwd = cwd.clone();
                let save_dir = save_dir.clone();
                let view = view.clone();
                move |mut menu, _, _| {
                    let (v1, v2, v3, v4, v5, v6, v7, v8) = (
                        view.clone(),
                        view.clone(),
                        view.clone(),
                        view.clone(),
                        view.clone(),
                        view.clone(),
                        view.clone(),
                        view.clone(),
                    );
                    let (p1, c1) = (pid.clone(), cid.clone());
                    let (p2, c2) = (pid.clone(), cid.clone());
                    let (p3, c3) = (pid.clone(), cid.clone());
                    let (p4, c4) = (pid.clone(), cid.clone());
                    let (p5, c5) = (pid.clone(), cid.clone());
                    let (p6, c6) = (pid.clone(), cid.clone());
                    let k_stop = key.clone();
                    let cn = cname.clone();

                    if is_running {
                        menu = menu
                            .item(PopupMenuItem::new("重启").icon(IconName::RotateCw).on_click(
                                move |_, _, cx| v1.update(cx, |this, cx| this.restart_command(&p1, &c1, cx)),
                            ))
                            .item(PopupMenuItem::new("停止").danger().icon(IconName::Square).on_click(
                                move |_, _, cx| v2.update(cx, |this, cx| this.stop_command(&k_stop, cx)),
                            ));
                    } else {
                        menu = menu.item(PopupMenuItem::new("启动").icon(IconName::Play).on_click(
                            move |_, _, cx| v1.update(cx, |this, cx| this.start_command(&p1, &c1, cx)),
                        ));
                    }
                    menu = menu
                        .separator()
                        .item(PopupMenuItem::new("编辑").icon(IconName::Pencil).on_click(
                            move |_, window, cx| {
                                v3.update(cx, |this, cx| {
                                    this.open_edit_modal(
                                        EditKind::Command,
                                        EditMode::Edit,
                                        Some(p2.clone()),
                                        Some(c2.clone()),
                                        window,
                                        cx,
                                    );
                                });
                            },
                        ))
                        .item(PopupMenuItem::new("复制").icon(IconName::Copy).on_click(
                            move |_, _, cx| v4.update(cx, |this, cx| this.duplicate_command(&p3, &c3, cx)),
                        ));
                    if !cwd.is_empty() {
                        let d1 = cwd.clone();
                        let d2 = cwd.clone();
                        menu = menu
                            .item(PopupMenuItem::new("打开目录").icon(IconName::FolderOpen).on_click(
                                move |_, _, _| {
                                    let _ = open_dir_in_explorer(&d1);
                                },
                            ))
                            .item(PopupMenuItem::new("在此打开终端").icon(IconName::Terminal).on_click(
                                move |_, _, _| {
                                    let _ = open_terminal(&d2);
                                },
                            ));
                    }
                    if !save_dir.is_empty() {
                        let sd = save_dir.clone();
                        menu = menu.item(
                            PopupMenuItem::new("打开产物位置")
                                .icon(IconName::ExternalLink)
                                .on_click(move |_, _, _| {
                                    let _ = open_save_target(&sd);
                                }),
                        );
                    }
                    menu.separator()
                        .item(PopupMenuItem::new("置顶").on_click(move |_, _, cx| {
                            v5.update(cx, |this, cx| this.move_command(&p4, &c4, 0, true, cx));
                        }))
                        .item(PopupMenuItem::new("上移").on_click(move |_, _, cx| {
                            v6.update(cx, |this, cx| this.move_command(&p5, &c5, -1, false, cx));
                        }))
                        .item(PopupMenuItem::new("下移").on_click(move |_, _, cx| {
                            v7.update(cx, |this, cx| this.move_command(&p6, &c6, 1, false, cx));
                        }))
                        .separator()
                        .item(PopupMenuItem::new("删除命令").danger().on_click({
                            let pid_del = pid.clone();
                            let cid_del = cid.clone();
                            move |_, _, cx| {
                                let pid_d = pid_del.clone();
                                let cid_d = cid_del.clone();
                                let cn_d = cn.clone();
                                v8.update(cx, |this, cx| {
                                    this.confirm_modal = Some(ConfirmModalState {
                                        title: "删除命令".into(),
                                        message: format!("确定删除「{cn_d}」？"),
                                        danger: true,
                                        confirm_label: "删除".into(),
                                        action: ConfirmAction::DeleteCommand(pid_d, cid_d),
                                    });
                                    cx.notify();
                                });
                            }
                        }))
                }
            })
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(1.))
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .min_w_0()
                            .child(div().size(px(6.5)).rounded_full().flex_shrink_0().bg(
                                if is_running {
                                    p.success
                                } else if is_err {
                                    p.error
                                } else {
                                    p.text_subtle
                                },
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .when(selected, |el| el.font_weight(FontWeight::SEMIBOLD))
                                    .text_color(p.text)
                                    .truncate()
                                    .child(cmd.name.clone()),
                            )
                            .when(is_pipe, |row| {
                                row.child(
                                    div()
                                        .px_1p5()
                                        .rounded(p.r_pill)
                                        .bg(p.purple_soft)
                                        .text_xs()
                                        .text_color(p.purple)
                                        .child("DOCKER"),
                                )
                            })
                            .when(is_task, |row| {
                                row.child(
                                    div()
                                        .px_1p5()
                                        .rounded(p.r_pill)
                                        .bg(p.warning_soft)
                                        .text_xs()
                                        .text_color(p.warning)
                                        .child("TASK"),
                                )
                            })
                            .when_some(first_port, |row, (port, live)| {
                                let url = format!("http://localhost:{port}");
                                row.child(
                                    div()
                                        .id(SharedString::from(format!("sb-port-{key}-{port}")))
                                        .px_1p5()
                                        .rounded(p.r_pill)
                                        .bg(if live { p.success_soft } else { p.bg_surface })
                                        .text_xs()
                                        .text_color(if live { p.success } else { p.text_subtle })
                                        .when(live, |el| {
                                            el.cursor_pointer().on_click(move |_, _, cx| {
                                                cx.stop_propagation();
                                                let _ = open_browser(&url);
                                            })
                                        })
                                        .child(format!(":{port}")),
                                )
                            }),
                    )
                    .when(show_sub, |col| {
                        col.child(
                            div()
                                .text_xs()
                                .text_color(if is_running { p.text_muted } else { p.text_subtle })
                                .truncate()
                                .child(sub_text),
                        )
                    }),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap(px(2.))
                    .child(if is_running {
                        Button::new(SharedString::from(format!("cmd-stop-{key}")))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::Square).text_color(p.error))
                            .on_click({
                                let k = key.clone();
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.stop_command(&k, cx);
                                })
                            })
                            .into_any_element()
                    } else {
                        Button::new(SharedString::from(format!("cmd-play-{key}")))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::Play).text_color(p.success))
                            .on_click({
                                let pid = proj.id.clone();
                                let cid = cmd.id.clone();
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.start_command(&pid, &cid, cx);
                                })
                            })
                            .into_any_element()
                    }),
            )
    }
}
