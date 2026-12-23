use std::time::Duration;

use gpui_kit::{
    assets::IconName,
    component::{
        Disableable as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::{Input, Textarea},
        scroll::ScrollableElement as _,
        switch::Switch,
        v_flex,
    },
    Animation, AnimationExt as _, Context, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled,
    Window, div, ease_out_quint, prelude::FluentBuilder as _, pulsating_between, px, AnyElement,
};
use xon_core::{
    command_key,
    process::open_browser,
    updater::GITHUB_RELEASES_PAGE_URL,
};

use crate::{
    state::{ConfirmAction, ConfirmModalState, EditKind, EditMode, ModalResizeDrag, XonApp},
    theme::{XonPalette, format_duration},
};

impl XonApp {
    pub fn render_overlays(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut layers = Vec::new();
        if self.running_menu_open && !self.running_by_key.is_empty() {
            layers.push(self.render_running_popover(cx).into_any_element());
        }
        if self.port_modal.is_some() {
            layers.push(self.render_port_modal(window, cx));
        }
        if self.edit_modal.is_some() {
            layers.push(self.render_edit_modal(window, cx));
        }
        if self.scenario_modal.is_some() {
            layers.push(self.render_scenario_modal(window, cx));
        }
        if self.settings_modal.is_some() {
            layers.push(self.render_settings_modal(window, cx));
        }
        if self.grants_modal.is_some() {
            layers.push(self.render_grants_modal(window, cx));
        }
        if self.update_modal.is_some() {
            layers.push(self.render_update_modal(window, cx));
        }
        if self.confirm_modal.is_some() {
            layers.push(self.render_confirm_modal(window, cx));
        }
        layers
    }

    fn render_running_popover(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let items: Vec<_> = self
            .running_by_key
            .iter()
            .map(|(k, r)| (k.clone(), r.clone()))
            .collect();

        div()
            .id("running-popover-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .on_click(cx.listener(|this, _, _, cx| {
                this.running_menu_open = false;
                cx.notify();
            }))
            .child(
                v_flex()
                    .id("running-popover-card")
                    .absolute()
                    .top(px(38.))
                    .right(px(140.))
                    .w(px(360.))
                    .max_h(px(420.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(p.border_strong)
                    .bg(p.bg_elevated)
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .with_animation(
                        "running-popover-enter",
                        Animation::new(Duration::from_millis(160))
                            .with_easing(ease_out_quint()),
                        |el, t| el.opacity(0.75 + 0.25 * t).mt(px(-6.0 * (1.0 - t))),
                    )
                    .child(
                        h_flex()
                            .h(px(36.))
                            .px_3()
                            .items_center()
                            .justify_between()
                            .border_b_1()
                            .border_color(p.border)
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.text)
                                    .child(format!("运行中命令 ({})", items.len())),
                            )
                            .child(
                                Button::new("pop-stop-all")
                                    .xsmall()
                                    .danger()
                                    .icon(Icon::new(IconName::Square))
                                    .label("全部停止")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.stop_all_running(cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .id("running-popover-list")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scrollbar()
                            .p_1p5()
                            .child(v_flex().gap_1().children(items.into_iter().map(|(key, run)| {
                                let k_jump = key.clone();
                                let k_stop = key.clone();
                                let uptime = format_duration(self.now_ms.saturating_sub(run.started_at_ms));
                                h_flex()
                                    .id(SharedString::from(format!("pop-run-{}", run.run_id)))
                                    .px_2p5()
                                    .py_1p5()
                                    .gap_2()
                                    .items_center()
                                    .justify_between()
                                    .rounded(px(6.))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(p.bg_hover))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.running_menu_open = false;
                                        if let Some((pid, cid)) = k_jump.split_once("::") {
                                            this.select_command(pid, cid, cx);
                                        }
                                    }))
                                    .child(
                                        h_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap_2()
                                            .items_center()
                                            .child(
                                                div()
                                                    .size(px(7.))
                                                    .rounded_full()
                                                    .bg(p.success)
                                                    .with_animation(
                                                        SharedString::from(format!("pop-dot-{}", run.run_id)),
                                                        Animation::new(Duration::from_millis(1600))
                                                            .repeat()
                                                            .with_easing(pulsating_between(0.4, 1.0)),
                                                        |el, alpha| el.opacity(alpha),
                                                    ),
                                            )
                                            .child(
                                                v_flex()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(p.text)
                                                            .truncate()
                                                            .child(run.command_name),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(p.text_muted)
                                                            .child(format!("PID {} · 运行 {uptime}", run.pid)),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        Button::new(SharedString::from(format!("pop-stop-{}", run.run_id)))
                                            .ghost()
                                            .xsmall()
                                            .icon(Icon::new(IconName::Square))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.stop_command(&k_stop, cx);
                                            })),
                                    )
                            }))),
                    ),
            )
    }

    fn render_edit_modal(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let m = self.edit_modal.as_ref().unwrap();
        let is_project = m.kind == EditKind::Project;
        let is_pipe = !is_project && m.cmd_kind == "pipeline";
        let is_edit_cmd = !is_project && m.mode == EditMode::Edit;

        let dir_target = m.dir_input.clone();
        let save_target = m.save_dir_input.clone();
        let cwd_target = m.cwd_input.clone();

        self.modal_shell(
            "edit-modal",
            &m.title,
            (580., 620.),
            window,
            cx,
            cx.listener(|this, _, _, cx| {
                this.edit_modal = None;
                cx.notify();
            }),
            v_flex()
                .gap_3()
                .child(field_row("名称 *", sleek_input(&m.name_input, false, p), p))
                .when(is_project, |col| {
                    col.child(field_with_action(
                        "工作目录",
                        sleek_input(&m.dir_input, false, p),
                        Button::new("pick-proj-dir")
                            .xsmall()
                            .secondary()
                            .icon(Icon::new(IconName::FolderOpen))
                            .label("浏览")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.pick_folder_for_input(dir_target.clone(), window, cx);
                            })),
                        p,
                    ))
                    .child(field_with_action(
                        "产物目录 / 下载链接",
                        sleek_input(&m.save_dir_input, false, p),
                        Button::new("pick-save-dir")
                            .xsmall()
                            .secondary()
                            .icon(Icon::new(IconName::FolderOpen))
                            .label("浏览")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.pick_folder_for_input(save_target.clone(), window, cx);
                            })),
                        p,
                    ))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(div().flex_1().child(field_row("默认 SSH 主机", sleek_input(&m.ssh_host_input, false, p), p)))
                            .child(div().flex_1().child(field_row("Git 反向隧道", sleek_input(&m.git_tunnel_input, false, p), p))),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(div().flex_1().child(field_row("远端产物目录", sleek_input(&m.remote_save_dir_input, false, p), p)))
                            .child(div().flex_1().child(field_row("远端下载 URL 前缀", sleek_input(&m.remote_public_url_input, false, p), p))),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .py_1()
                            .child(div().text_xs().text_color(p.text).child("自动加载工作目录 .env 文件"))
                            .child(
                                Switch::new("sw-dotenv")
                                    .checked(m.load_dot_env)
                                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                        if let Some(em) = &mut this.edit_modal {
                                            em.load_dot_env = *checked;
                                            cx.notify();
                                        }
                                    })),
                            ),
                    )
                })
                .when(!is_project, |col| {
                    col.child(
                        v_flex()
                            .gap_1()
                            .child(div().text_xs().text_color(p.text_muted).child("命令类型"))
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .children(
                                        [
                                            ("service", "常驻服务"),
                                            ("task", "一次性任务"),
                                            ("pipeline", "容器流水线"),
                                        ]
                                        .into_iter()
                                        .map(|(val, label)| {
                                            let active = m.cmd_kind == val;
                                            let v = val.to_owned();
                                            pill_option(
                                                &format!("kind-{val}"),
                                                label,
                                                active,
                                                p,
                                                cx.listener(move |this, _, _, cx| {
                                                    if let Some(em) = &mut this.edit_modal {
                                                        em.cmd_kind = v.clone();
                                                        cx.notify();
                                                    }
                                                }),
                                            )
                                        }),
                                    ),
                            ),
                    )
                    .when(!is_pipe, |c| {
                        c.child(field_row("启动命令 *", sleek_input(&m.cmd_input, false, p), p))
                            .child(field_row("停止命令 (可选)", sleek_input(&m.stop_cmd_input, false, p), p))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_end()
                                    .child(div().flex_1().child(field_with_action(
                                        "工作目录 (留空继承项目)",
                                        sleek_input(&m.cwd_input, false, p),
                                        Button::new("pick-cmd-cwd")
                                            .xsmall()
                                            .secondary()
                                            .icon(Icon::new(IconName::FolderOpen))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.pick_folder_for_input(cwd_target.clone(), window, cx);
                                            })),
                                        p,
                                    )))
                                    .child(
                                        v_flex()
                                            .gap_1()
                                            .child(div().text_xs().text_color(p.text_muted).child("Shell"))
                                            .child(
                                                h_flex()
                                                    .gap_1()
                                                    .child(pill_option(
                                                        "sh-cmd",
                                                        "CMD",
                                                        m.shell == "cmd",
                                                        p,
                                                        cx.listener(|this, _, _, cx| {
                                                            if let Some(em) = &mut this.edit_modal {
                                                                em.shell = "cmd".into();
                                                                cx.notify();
                                                            }
                                                        }),
                                                    ))
                                                    .child(pill_option(
                                                        "sh-ps",
                                                        "PowerShell",
                                                        m.shell == "powershell",
                                                        p,
                                                        cx.listener(|this, _, _, cx| {
                                                            if let Some(em) = &mut this.edit_modal {
                                                                em.shell = "powershell".into();
                                                                cx.notify();
                                                            }
                                                        }),
                                                    )),
                                            ),
                                    ),
                            )
                    })
                    .when(is_pipe, |c| {
                        c.child(
                            h_flex()
                                .gap_2()
                                .child(div().flex_1().child(field_row("远端仓库路径 *", sleek_input(&m.pipe_repo_dir, false, p), p)))
                                .child(div().flex_1().child(field_row("SSH 主机", sleek_input(&m.pipe_ssh_host, false, p), p))),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .child(div().flex_1().child(field_row("镜像名称 *", sleek_input(&m.pipe_image_name, false, p), p)))
                                .child(div().w(px(130.)).child(field_row("镜像标签", sleek_input(&m.pipe_image_tag, false, p), p))),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .child(div().flex_1().child(field_row("Dockerfile *", sleek_input(&m.pipe_dockerfile, false, p), p)))
                                .child(div().w(px(130.)).child(field_row("Build Context", sleek_input(&m.pipe_context, false, p), p))),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .child(div().flex_1().child(field_row("Git URL (可选)", sleek_input(&m.pipe_git_url, false, p), p)))
                                .child(div().w(px(130.)).child(field_row("分支", sleek_input(&m.pipe_git_branch, false, p), p))),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .child(div().flex_1().child(field_row("远端产物目录", sleek_input(&m.pipe_remote_save_dir, false, p), p)))
                                .child(div().flex_1().child(field_row("Git 反向隧道", sleek_input(&m.pipe_git_tunnel, false, p), p))),
                        )
                        .child(field_row("远端下载 URL 前缀", sleek_input(&m.pipe_remote_public_url, false, p), p))
                        .child(
                            h_flex()
                                .gap_4()
                                .py_1()
                                .child(
                                    Checkbox::new("chk-pipe-pull")
                                        .checked(m.pipe_git_pull)
                                        .label("构建前 git pull")
                                        .on_click(cx.listener(|this, v: &bool, _, cx| {
                                            if let Some(em) = &mut this.edit_modal {
                                                em.pipe_git_pull = *v;
                                                cx.notify();
                                            }
                                        })),
                                )
                                .child(
                                    Checkbox::new("chk-pipe-tar")
                                        .checked(m.pipe_export_tar)
                                        .label("导出 .tar")
                                        .on_click(cx.listener(|this, v: &bool, _, cx| {
                                            if let Some(em) = &mut this.edit_modal {
                                                em.pipe_export_tar = *v;
                                                cx.notify();
                                            }
                                        })),
                                )
                                .child(
                                    Checkbox::new("chk-pipe-prune")
                                        .checked(m.pipe_prune)
                                        .label("自动清理缓存")
                                        .on_click(cx.listener(|this, v: &bool, _, cx| {
                                            if let Some(em) = &mut this.edit_modal {
                                                em.pipe_prune = *v;
                                                cx.notify();
                                            }
                                        })),
                                ),
                        )
                    })
                    .child(
                        h_flex()
                            .gap_4()
                            .py_1()
                            .child(
                                Checkbox::new("chk-err-alert")
                                    .checked(m.notify_on_error)
                                    .label("出现错误日志时提醒")
                                    .on_click(cx.listener(|this, v: &bool, _, cx| {
                                        if let Some(em) = &mut this.edit_modal {
                                            em.notify_on_error = *v;
                                            cx.notify();
                                        }
                                    })),
                            )
                            .when(is_edit_cmd, |row| {
                                row.child(
                                    Checkbox::new("chk-mcp-allow")
                                        .checked(m.mcp_allowed)
                                        .label("允许 MCP 调度执行")
                                        .on_click(cx.listener(|this, v: &bool, _, cx| {
                                            if let Some(em) = &mut this.edit_modal {
                                                em.mcp_allowed = *v;
                                                cx.notify();
                                            }
                                        })),
                                )
                            }),
                    )
                })
                .child(
                    v_flex()
                        .gap_1()
                        .child(div().text_xs().text_color(p.text_muted).child("环境变量 (KEY=VALUE)"))
                        .child(
                            div()
                                .rounded(px(6.))
                                .bg(p.bg_surface)
                                .border_1()
                                .border_color(p.border)
                                .child(
                                    Textarea::new(&m.env_input)
                                        .h(px(128.))
                                        .xsmall()
                                        .appearance(false),
                                ),
                        ),
                )
                .when_some(m.error_msg.as_ref(), |col, err| {
                    col.child(div().text_xs().text_color(p.error).child(err.clone()))
                }),
            h_flex()
                .justify_end()
                .gap_2()
                .child(
                    Button::new("edit-cancel")
                        .small()
                        .secondary()
                        .label("取消")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.edit_modal = None;
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("edit-save")
                        .small()
                        .primary()
                        .label("保存")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.submit_edit_modal(cx);
                        })),
                ),
        )
    }

    fn render_scenario_modal(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let m = self.scenario_modal.as_ref().unwrap();
        let q = m.search_input.read(cx).value().trim().to_ascii_lowercase();
        let projects = self.all_projects_list();
        let title = if m.editing_id.is_some() {
            "编辑运行方案"
        } else {
            "新建运行方案"
        };

        self.modal_shell(
            "scenario-modal",
            title,
            (560., 540.),
            window,
            cx,
            cx.listener(|this, _, _, cx| {
                this.scenario_modal = None;
                cx.notify();
            }),
            v_flex()
                .gap_3()
                .child(field_row("方案名称 *", sleek_input(&m.name_input, false, p), p))
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(div().flex_1().child(sleek_input(&m.search_input, true, p)))
                        .child(div().text_xs().text_color(p.text_muted).child(format!("已选 {} 项", m.checked.len()))),
                )
                .child(
                    div()
                        .id("scen-modal-tree")
                        .flex_1()
                        .min_h(px(160.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(p.border)
                        .bg(p.bg_sidebar)
                        .overflow_y_scrollbar()
                        .p_2()
                        .child(v_flex().gap_2().children(projects.into_iter().filter_map(|proj| {
                            let cmds: Vec<_> = proj
                                .commands
                                .iter()
                                .filter(|c| {
                                    q.is_empty()
                                        || proj.name.to_ascii_lowercase().contains(&q)
                                        || c.name.to_ascii_lowercase().contains(&q)
                                })
                                .cloned()
                                .collect();
                            if cmds.is_empty() {
                                return None;
                            }
                            let all_checked = cmds
                                .iter()
                                .all(|c| m.checked.contains(&command_key(&proj.id, &c.id)));
                            let pid = proj.id.clone();
                            let cmd_keys: Vec<String> = cmds
                                .iter()
                                .map(|c| command_key(&proj.id, &c.id))
                                .collect();

                            Some(
                                v_flex()
                                    .gap_1()
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .items_center()
                                            .child(
                                                Checkbox::new(SharedString::from(format!("sm-proj-{pid}")))
                                                    .checked(all_checked)
                                                    .label(proj.name.clone())
                                                    .on_click(cx.listener(move |this, v: &bool, _, cx| {
                                                        if let Some(sm) = &mut this.scenario_modal {
                                                            for k in &cmd_keys {
                                                                if *v {
                                                                    sm.checked.insert(k.clone());
                                                                } else {
                                                                    sm.checked.remove(k);
                                                                }
                                                            }
                                                            cx.notify();
                                                        }
                                                    })),
                                            ),
                                    )
                                    .child(
                                        v_flex()
                                            .pl_5()
                                            .gap_1()
                                            .children(cmds.into_iter().map(|c| {
                                                let k = command_key(&proj.id, &c.id);
                                                let is_chk = m.checked.contains(&k);
                                                let k_toggle = k.clone();
                                                let delay_inp = m.delay_inputs.get(&k).cloned();
                                                h_flex()
                                                    .gap_2()
                                                    .items_center()
                                                    .justify_between()
                                                    .child(
                                                        Checkbox::new(SharedString::from(format!("sm-cmd-{k}")))
                                                            .checked(is_chk)
                                                            .label(c.name.clone())
                                                            .on_click(cx.listener(move |this, v: &bool, _, cx| {
                                                                if let Some(sm) = &mut this.scenario_modal {
                                                                    if *v {
                                                                        sm.checked.insert(k_toggle.clone());
                                                                    } else {
                                                                        sm.checked.remove(&k_toggle);
                                                                    }
                                                                    cx.notify();
                                                                }
                                                            })),
                                                    )
                                                    .when(is_chk, |row| {
                                                        row.when_some(delay_inp, |r, inp| {
                                                            r.child(
                                                                h_flex()
                                                                    .gap_1()
                                                                    .items_center()
                                                                    .child(div().text_xs().text_color(p.text_muted).child("延时(秒)"))
                                                                    .child(div().w(px(54.)).child(sleek_input(&inp, false, p))),
                                                            )
                                                        })
                                                    })
                                            })),
                                    ),
                            )
                        }))),
                )
                .when_some(m.error_msg.as_ref(), |col, err| {
                    col.child(div().text_xs().text_color(p.error).child(err.clone()))
                }),
            h_flex()
                .justify_between()
                .child(
                    div().when_some(m.editing_id.clone(), |row, sid| {
                        row.child(
                            Button::new("scen-del-in-modal")
                                .small()
                                .danger()
                                .label("删除方案")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.scenario_modal = None;
                                    this.confirm_modal = Some(ConfirmModalState {
                                        title: "删除方案".into(),
                                        message: "确定删除该运行方案吗？".into(),
                                        danger: true,
                                        confirm_label: "删除".into(),
                                        action: ConfirmAction::DeleteScenario(sid.clone()),
                                    });
                                    cx.notify();
                                })),
                        )
                    }),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("scen-cancel")
                                .small()
                                .secondary()
                                .label("取消")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.scenario_modal = None;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("scen-save")
                                .small()
                                .primary()
                                .label("保存")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.submit_scenario_modal(cx);
                                })),
                        ),
                ),
        )
    }

    fn render_settings_modal(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let m = self.settings_modal.as_ref().unwrap();
        let accent_input = m.accent_input.clone();
        let search_q = m.search_input.read(cx).value().trim().to_ascii_lowercase();
        let is_searching = !search_q.is_empty();
        let (cur_w, cur_h) = self.clamp_modal_size("settings-modal", (720., 560.), window);

        let section_title = if is_searching {
            "搜索结果"
        } else {
            match m.active_section {
                "general" => "通用",
                "mcp" => "服务与 MCP",
                _ => "外观",
            }
        };

        let show_appearance = is_searching
            || m.active_section == "appearance";
        let show_general = is_searching
            || m.active_section == "general";
        let show_mcp = is_searching
            || m.active_section == "mcp";

        let match_row = |keywords: &str| -> bool {
            !is_searching || keywords.to_ascii_lowercase().contains(&search_q)
        };

        let row_theme = show_appearance && match_row("外观 主题 深色 浅色 theme dark light");
        let row_accent = show_appearance && match_row("强调色 颜色 主题色 accent color");
        let row_ui_font = show_appearance && match_row("界面字体 字体 font ui");
        let row_ui_size = show_appearance && match_row("界面字号 字号 大小 size ui");
        let row_log_font = show_appearance && match_row("日志字体 终端 等宽 font log mono");
        let row_log_size = show_appearance && match_row("日志字号 字号 大小 size log");
        let row_close = show_general && match_row("关闭 窗口 托盘 最小化 退出 close tray");
        let row_launcher = show_general && match_row("启动器 快捷键 唤醒 插件 launcher hotkey plugin");
        let row_about = show_general && match_row("版本 关于 xon about version");
        let row_mcp_toggle = show_mcp && match_row("mcp 管道 服务 启用 监听");
        let row_mcp_grants = show_mcp && match_row("mcp 授权 权限 命令 grants");

        let mut appearance_theme_rows: Vec<AnyElement> = Vec::new();
        if row_theme {
            appearance_theme_rows.push(
                mac_setting_row(
                    "外观主题",
                    "切换深色石墨或浅色外观",
                    h_flex()
                        .gap(px(2.))
                        .p(px(2.))
                        .rounded(px(6.))
                        .bg(p.bg_surface)
                        .child(mac_segment_btn(
                            "set-dark",
                            "深色",
                            m.dark_mode,
                            p,
                            cx.listener(|this, _, _, cx| {
                                if let Some(sm) = &mut this.settings_modal {
                                    sm.dark_mode = true;
                                    cx.notify();
                                }
                            }),
                        ))
                        .child(mac_segment_btn(
                            "set-light",
                            "浅色",
                            !m.dark_mode,
                            p,
                            cx.listener(|this, _, _, cx| {
                                if let Some(sm) = &mut this.settings_modal {
                                    sm.dark_mode = false;
                                    cx.notify();
                                }
                            }),
                        )),
                    p,
                )
                .into_any_element(),
            );
        }
        if row_accent {
            appearance_theme_rows.push(
                mac_setting_row(
                    "强调色",
                    "用于主按钮、开关与焦点指示",
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .children(["#3B9AF6", "#88C0D0", "#63C784", "#B48EAD"].into_iter().map(|hex| {
                            let h = hex.to_owned();
                            let inp = accent_input.clone();
                            let c = crate::theme::parse_hex(hex).unwrap_or(p.accent);
                            div()
                                .id(SharedString::from(format!("preset-{hex}")))
                                .size(px(16.))
                                .rounded_full()
                                .border_1()
                                .border_color(p.border_strong)
                                .bg(c)
                                .cursor_pointer()
                                .on_click(cx.listener(move |_, _, window, cx| {
                                    inp.update(cx, |s, cx| s.set_value(h.clone(), window, cx));
                                }))
                        }))
                        .child(div().w(px(88.)).child(sleek_input(&m.accent_input, false, p))),
                    p,
                )
                .into_any_element(),
            );
        }

        let build_font_picker = |target: &'static str| -> AnyElement {
            let target_inp = if target == "ui" {
                m.ui_font_input.clone()
            } else {
                m.log_font_input.clone()
            };
            let current_val = target_inp.read(cx).value().trim().to_string();
            let current_lower = current_val.to_ascii_lowercase();
            let is_exact_selected = m
                .system_fonts
                .iter()
                .any(|f| f.eq_ignore_ascii_case(&current_val));
            let fonts: Vec<String> = m
                .system_fonts
                .iter()
                .filter(|f| {
                    current_lower.is_empty()
                        || is_exact_selected
                        || f.to_ascii_lowercase().contains(&current_lower)
                })
                .cloned()
                .collect();

            div()
                .px_3p5()
                .py_2()
                .child(
                    div()
                        .id(SharedString::from(format!("font-picker-list-{target}")))
                        .h(px(156.))
                        .rounded(px(7.))
                        .border_1()
                        .border_color(p.border)
                        .bg(p.bg_elevated)
                        .overflow_y_scrollbar()
                        .p_1p5()
                        .with_animation(
                            SharedString::from(format!("fp-enter-{target}")),
                            Animation::new(Duration::from_millis(140)).with_easing(ease_out_quint()),
                            |el, t| el.opacity(0.6 + 0.4 * t),
                        )
                        .child(v_flex().gap(px(2.)).children(fonts.into_iter().map(|f| {
                            let inp = target_inp.clone();
                            let font_name = f.clone();
                            let active = f.eq_ignore_ascii_case(&current_val);
                            h_flex()
                                .id(SharedString::from(format!("fp-{target}-{f}")))
                                .px_2p5()
                                .py_1()
                                .rounded(px(5.))
                                .justify_between()
                                .items_center()
                                .text_xs()
                                .bg(if active {
                                    p.bg_selected
                                } else {
                                    gpui_kit::rgba(0x00000000).into()
                                })
                                .text_color(if active { p.accent } else { p.text })
                                .cursor_pointer()
                                .hover(|s| if active { s } else { s.bg(p.bg_hover) })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    inp.update(cx, |s, cx| s.set_value(font_name.clone(), window, cx));
                                    if let Some(sm) = &mut this.settings_modal {
                                        sm.font_picker_target = None;
                                    }
                                    cx.notify();
                                }))
                                .child(div().font_family(f.clone()).child(f))
                                .when(active, |row| {
                                    row.child(div().text_xs().text_color(p.accent).child("当前"))
                                })
                        }))),
                )
                .into_any_element()
        };

        let mut appearance_font_rows: Vec<AnyElement> = Vec::new();
        if row_ui_font {
            appearance_font_rows.push(
                mac_setting_row(
                    "界面字体",
                    "主界面、侧栏与弹窗文字字体",
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .child(div().w(px(165.)).child(sleek_input(&m.ui_font_input, false, p)))
                        .child(
                            Button::new("pick-ui-font")
                                .xsmall()
                                .secondary()
                                .label("选择")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(sm) = &mut this.settings_modal {
                                        sm.font_picker_target = if sm.font_picker_target == Some("ui") {
                                            None
                                        } else {
                                            Some("ui")
                                        };
                                        cx.notify();
                                    }
                                })),
                        ),
                    p,
                )
                .into_any_element(),
            );
            if m.font_picker_target == Some("ui") {
                appearance_font_rows.push(build_font_picker("ui"));
            }
        }
        if row_ui_size {
            appearance_font_rows.push(
                mac_setting_row(
                    "界面字号",
                    "调整控件与列表文字大小",
                    div().w(px(110.)).child(stepper_row(
                        "ui-sz",
                        m.ui_size,
                        11,
                        18,
                        p,
                        cx.listener(|this, _, _, cx| {
                            if let Some(sm) = &mut this.settings_modal {
                                sm.ui_size = (sm.ui_size.saturating_sub(1)).max(11);
                                cx.notify();
                            }
                        }),
                        cx.listener(|this, _, _, cx| {
                            if let Some(sm) = &mut this.settings_modal {
                                sm.ui_size = (sm.ui_size + 1).min(18);
                                cx.notify();
                            }
                        }),
                    )),
                    p,
                )
                .into_any_element(),
            );
        }
        if row_log_font {
            appearance_font_rows.push(
                mac_setting_row(
                    "日志字体",
                    "终端与流式日志等宽字体",
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .child(div().w(px(165.)).child(sleek_input(&m.log_font_input, false, p)))
                        .child(
                            Button::new("pick-log-font")
                                .xsmall()
                                .secondary()
                                .label("选择")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(sm) = &mut this.settings_modal {
                                        sm.font_picker_target = if sm.font_picker_target == Some("log") {
                                            None
                                        } else {
                                            Some("log")
                                        };
                                        cx.notify();
                                    }
                                })),
                        ),
                    p,
                )
                .into_any_element(),
            );
            if m.font_picker_target == Some("log") {
                appearance_font_rows.push(build_font_picker("log"));
            }
        }
        if row_log_size {
            appearance_font_rows.push(
                mac_setting_row(
                    "日志字号",
                    "调整流式输出行文字大小",
                    div().w(px(110.)).child(stepper_row(
                        "log-sz",
                        m.log_size,
                        10,
                        18,
                        p,
                        cx.listener(|this, _, _, cx| {
                            if let Some(sm) = &mut this.settings_modal {
                                sm.log_size = (sm.log_size.saturating_sub(1)).max(10);
                                cx.notify();
                            }
                        }),
                        cx.listener(|this, _, _, cx| {
                            if let Some(sm) = &mut this.settings_modal {
                                sm.log_size = (sm.log_size + 1).min(18);
                                cx.notify();
                            }
                        }),
                    )),
                    p,
                )
                .into_any_element(),
            );
        }

        let mut general_rows: Vec<AnyElement> = Vec::new();
        if row_close {
            general_rows.push(
                mac_setting_row(
                    "关闭主窗口时最小化到托盘",
                    "开启后点击关闭按钮仅隐藏窗口，不终止后台服务",
                    Switch::new("sw-close-minimize")
                        .checked(m.close_action != "exit")
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            if let Some(sm) = &mut this.settings_modal {
                                sm.close_action = if *checked { "minimize" } else { "exit" }.into();
                                cx.notify();
                            }
                        })),
                    p,
                )
                .into_any_element(),
            );
        }
        if row_launcher {
            general_rows.push(
                mac_setting_row(
                    "全局快捷键唤醒启动器",
                    "呼出悬浮搜索窗，内置计算器、翻译、JSON 工具与应用启动器",
                    Switch::new("sw-launcher-enable")
                        .checked(m.launcher_enabled)
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            if let Some(sm) = &mut this.settings_modal {
                                sm.launcher_enabled = *checked;
                                cx.notify();
                            }
                        })),
                    p,
                )
                .into_any_element(),
            );
            general_rows.push(
                mac_setting_row(
                    "唤醒快捷键",
                    "常用: Alt+Space / Ctrl+Space / Alt+X / Ctrl+Shift+Space",
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .child(
                            div()
                                .w(px(140.))
                                .child(Input::new(&m.launcher_hotkey_input).small()),
                        )
                        .child(
                            Button::new("set-open-launcher")
                                .xsmall()
                                .secondary()
                                .label("立即呼出")
                                .on_click(cx.listener(|this, _, _, _cx| {
                                    this.toggle_launcher();
                                })),
                        ),
                    p,
                )
                .into_any_element(),
            );
            let plug_dir = xon_core::plugin_host::plugins_dir();
            let plug_dir_display = plug_dir.to_string_lossy().to_string();
            let plug_dir_for_click = plug_dir_display.clone();
            general_rows.push(
                mac_setting_row(
                    "外部分仓插件目录",
                    &plug_dir_display,
                    Button::new("set-open-plugins-dir")
                        .xsmall()
                        .secondary()
                        .label("打开目录")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let _ = std::fs::create_dir_all(&plug_dir);
                            if let Err(e) = xon_core::process::open_dir_in_explorer(&plug_dir_for_click) {
                                this.notify_err(e, Some(window), cx);
                            }
                        })),
                    p,
                )
                .into_any_element(),
            );
        }
        if row_about {
            general_rows.push(
                mac_setting_row(
                    "XON 命令控制中心",
                    concat!("当前版本 v", env!("CARGO_PKG_VERSION"), " · 从 GitHub 获取最新版本"),
                    h_flex()
                        .gap_2()
                        .items_center()
                        .when_some(self.available_update.as_ref(), |row, rel| {
                            row.child(
                                div()
                                    .px_1p5()
                                    .py(px(1.))
                                    .rounded(px(4.))
                                    .bg(p.success_soft)
                                    .text_xs()
                                    .text_color(p.success)
                                    .child(format!("v{}", rel.version)),
                            )
                        })
                        .child(
                            Button::new("set-check-update")
                                .xsmall()
                                .secondary()
                                .label("检查更新")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_update_modal(cx);
                                })),
                        ),
                    p,
                )
                .into_any_element(),
            );
        }

        let mut mcp_rows: Vec<AnyElement> = Vec::new();
        if row_mcp_toggle {
            let status_label = if self.mcp_status.listening {
                "监听中"
            } else if self.mcp_status.enabled {
                "异常"
            } else {
                "已关闭"
            };
            mcp_rows.push(
                mac_setting_row(
                    "本机 MCP 命名管道服务",
                    &self
                        .mcp_status
                        .error
                        .clone()
                        .unwrap_or_else(|| "允许外部工具受控读取日志与启停已授权命令".into()),
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .px_1p5()
                                .py(px(1.))
                                .rounded(px(4.))
                                .bg(if self.mcp_status.listening {
                                    p.success_soft
                                } else {
                                    p.bg_surface
                                })
                                .text_xs()
                                .text_color(if self.mcp_status.listening {
                                    p.success
                                } else {
                                    p.text_muted
                                })
                                .child(status_label),
                        )
                        .child(
                            Switch::new("sw-mcp-enabled")
                                .checked(self.mcp_status.enabled)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.toggle_mcp_enabled(cx);
                                })),
                        ),
                    p,
                )
                .into_any_element(),
            );
        }
        if row_mcp_grants {
            mcp_rows.push(
                mac_setting_row(
                    "命令执行授权",
                    &format!("当前已授权 {} 条命令", self.mcp_status.authorized.len()),
                    Button::new("btn-mcp-grants")
                        .xsmall()
                        .secondary()
                        .label("管理授权")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_grants_modal(cx);
                        })),
                    p,
                )
                .into_any_element(),
            );
        }

        let no_search_hits = is_searching
            && appearance_theme_rows.is_empty()
            && appearance_font_rows.is_empty()
            && general_rows.is_empty()
            && mcp_rows.is_empty();

        div()
            .id("settings-modal-scrim")
            .absolute()
            .inset_0()
            .occlude()
            .bg(p.scrim)
            .flex()
            .items_center()
            .justify_center()
            .with_animation(
                "settings-modal-scrim-anim",
                Animation::new(Duration::from_millis(120)).with_easing(ease_out_quint()),
                |el, t| el.opacity(t),
            )
            .child(
                h_flex()
                    .id("settings-modal-card")
                    .relative()
                    .w(px(cur_w))
                    .h(px(cur_h))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(p.border_strong)
                    .bg(p.bg_elevated)
                    .overflow_hidden()
                    .with_animation(
                        "settings-modal-card-anim",
                        Animation::new(Duration::from_millis(140)).with_easing(ease_out_quint()),
                        |el, t| el.opacity(0.85 + 0.15 * t).mt(px(8.0 * (1.0 - t))),
                    )
                    .children(modal_resize_handles("settings-modal", (cur_w, cur_h), p, cx))
                    // 左侧导航栏（macOS System Settings 风格）
                    .child(
                        v_flex()
                            .w(px(184.))
                            .h_full()
                            .flex_shrink_0()
                            .bg(p.bg_sidebar)
                            .border_r_1()
                            .border_color(p.border)
                            .p_2p5()
                            .gap_2p5()
                            .child(
                                h_flex()
                                    .h(px(28.))
                                    .px_2()
                                    .gap_1p5()
                                    .items_center()
                                    .rounded(px(6.))
                                    .bg(p.bg_surface)
                                    .child(Icon::new(IconName::Search).xsmall().text_color(p.text_muted))
                                    .child(
                                        div().flex_1().min_w_0().child(
                                            Input::new(&m.search_input)
                                                .xsmall()
                                                .appearance(false)
                                                .cleanable(true),
                                        ),
                                    ),
                            )
                            .child(
                                v_flex().gap(px(2.)).children(
                                    [
                                        ("appearance", IconName::Sun, "外观"),
                                        ("general", IconName::Settings, "通用"),
                                        ("mcp", IconName::Network, "服务与 MCP"),
                                    ]
                                    .into_iter()
                                    .map(|(sec_id, icon, label)| {
                                        let active = !is_searching && m.active_section == sec_id;
                                        h_flex()
                                            .id(SharedString::from(format!("set-nav-{sec_id}")))
                                            .h(px(28.))
                                            .px_2p5()
                                            .gap_2()
                                            .items_center()
                                            .rounded(px(6.))
                                            .bg(if active {
                                                p.bg_selected
                                            } else {
                                                gpui_kit::rgba(0x00000000).into()
                                            })
                                            .hover(|s| if active { s } else { s.bg(p.bg_hover) })
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if let Some(sm) = &mut this.settings_modal {
                                                    sm.active_section = sec_id;
                                                    cx.notify();
                                                }
                                            }))
                                            .child(
                                                Icon::new(icon)
                                                    .xsmall()
                                                    .text_color(if active { p.accent } else { p.text_muted }),
                                            )
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .text_color(if active { p.text } else { p.text_muted })
                                                    .child(label),
                                            )
                                    }),
                                ),
                            ),
                    )
                    // 右侧内容区
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(
                                h_flex()
                                    .h(px(42.))
                                    .px_5()
                                    .items_center()
                                    .justify_between()
                                    .border_b_1()
                                    .border_color(p.border)
                                    .child(
                                        h_flex()
                                            .gap_1p5()
                                            .items_center()
                                            .child(div().text_xs().text_color(p.text_muted).child("设置"))
                                            .child(div().text_xs().text_color(p.text_subtle).child(">"))
                                            .child(div().text_xs().text_color(p.text).child(section_title)),
                                    )
                                    .child(
                                        Button::new("settings-close-x")
                                            .ghost()
                                            .xsmall()
                                            .icon(Icon::new(IconName::X))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.settings_modal = None;
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .id("settings-content-scroll")
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scrollbar()
                                    .px_5()
                                    .py_4()
                                    .child(
                                        v_flex()
                                            .gap_4()
                                            .when(!appearance_theme_rows.is_empty(), |col| {
                                                col.child(mac_group("主题与色彩", appearance_theme_rows, p))
                                            })
                                            .when(!appearance_font_rows.is_empty(), |col| {
                                                col.child(mac_group("字体与排版", appearance_font_rows, p))
                                            })
                                            .when(!general_rows.is_empty(), |col| {
                                                col.child(mac_group("通用", general_rows, p))
                                            })
                                            .when(!mcp_rows.is_empty(), |col| {
                                                col.child(mac_group("服务与授权", mcp_rows, p))
                                            })
                                            .when(no_search_hits, |col| {
                                                col.child(
                                                    v_flex()
                                                        .py_10()
                                                        .items_center()
                                                        .gap_1p5()
                                                        .child(Icon::new(IconName::Search).small().text_color(p.text_subtle))
                                                        .child(div().text_xs().text_color(p.text_muted).child("没有匹配的设置项")),
                                                )
                                            })
                                            .when_some(m.error_msg.as_ref(), |col, err| {
                                                col.child(div().text_xs().text_color(p.error).child(err.clone()))
                                            }),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .px_5()
                                    .py_3()
                                    .border_t_1()
                                    .border_color(p.border)
                                    .items_center()
                                    .justify_between()
                                    .child(div().text_xs().text_color(p.text_subtle).child(concat!("XON v", env!("CARGO_PKG_VERSION"))))
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .child(
                                                Button::new("set-cancel")
                                                    .small()
                                                    .secondary()
                                                    .label("取消")
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.settings_modal = None;
                                                        cx.notify();
                                                    })),
                                            )
                                            .child(
                                                Button::new("set-save")
                                                    .small()
                                                    .primary()
                                                    .label("保存设置")
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.submit_settings_modal(cx);
                                                    })),
                                            ),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_grants_modal(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let m = self.grants_modal.as_ref().unwrap();
        let projects = self.all_projects_list();

        self.modal_shell(
            "grants-modal",
            "MCP 授权管理",
            (540., 480.),
            window,
            cx,
            cx.listener(|this, _, _, cx| {
                this.grants_modal = None;
                cx.notify();
            }),
            v_flex()
                .gap_3()
                .child(
                    h_flex()
                        .p_2p5()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(p.border)
                        .bg(p.bg_sidebar)
                        .items_center()
                        .justify_between()
                        .child(
                            Checkbox::new("chk-grants-all")
                                .checked(m.allow_all)
                                .label("全局允许全部命令 (含新建命令)")
                                .on_click(cx.listener(|this, v: &bool, _, cx| {
                                    if let Some(gm) = &mut this.grants_modal {
                                        gm.allow_all = *v;
                                        cx.notify();
                                    }
                                })),
                        )
                        .child(
                            Button::new("btn-grants-clear")
                                .xsmall()
                                .ghost()
                                .label("清空授权")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(gm) = &mut this.grants_modal {
                                        gm.allow_all = false;
                                        gm.checked.clear();
                                        cx.notify();
                                    }
                                })),
                        ),
                )
                .child(
                    div()
                        .id("grants-tree")
                        .flex_1()
                        .min_h(px(140.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(p.border)
                        .bg(p.bg_sidebar)
                        .overflow_y_scrollbar()
                        .p_2()
                        .child(v_flex().gap_2().children(projects.into_iter().filter_map(|proj| {
                            if proj.commands.is_empty() {
                                return None;
                            }
                            let pid = proj.id.clone();
                            let keys: Vec<String> = proj
                                .commands
                                .iter()
                                .map(|c| command_key(&proj.id, &c.id))
                                .collect();
                            let all_chk = m.allow_all || keys.iter().all(|k| m.checked.contains(k));
                            Some(
                                v_flex()
                                    .gap_1()
                                    .child(
                                        Checkbox::new(SharedString::from(format!("gm-p-{pid}")))
                                            .checked(all_chk)
                                            .disabled(m.allow_all)
                                            .label(proj.name.clone())
                                            .on_click(cx.listener(move |this, v: &bool, _, cx| {
                                                if let Some(gm) = &mut this.grants_modal {
                                                    for k in &keys {
                                                        if *v {
                                                            gm.checked.insert(k.clone());
                                                        } else {
                                                            gm.checked.remove(k);
                                                        }
                                                    }
                                                    cx.notify();
                                                }
                                            })),
                                    )
                                    .child(
                                        v_flex()
                                            .pl_5()
                                            .gap_1()
                                            .children(proj.commands.iter().map(|c| {
                                                let k = command_key(&proj.id, &c.id);
                                                let chk = m.allow_all || m.checked.contains(&k);
                                                let kt = k.clone();
                                                Checkbox::new(SharedString::from(format!("gm-c-{k}")))
                                                    .checked(chk)
                                                    .disabled(m.allow_all)
                                                    .label(c.name.clone())
                                                    .on_click(cx.listener(move |this, v: &bool, _, cx| {
                                                        if let Some(gm) = &mut this.grants_modal {
                                                            if *v {
                                                                gm.checked.insert(kt.clone());
                                                            } else {
                                                                gm.checked.remove(&kt);
                                                            }
                                                            cx.notify();
                                                        }
                                                    }))
                                            })),
                                    ),
                            )
                        }))),
                )
                .when_some(m.error_msg.as_ref(), |col, err| {
                    col.child(div().text_xs().text_color(p.error).child(err.clone()))
                }),
            h_flex()
                .justify_end()
                .gap_2()
                .child(
                    Button::new("grants-cancel")
                        .small()
                        .secondary()
                        .label("取消")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.grants_modal = None;
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("grants-save")
                        .small()
                        .primary()
                        .label("保存授权")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.submit_grants_modal(cx);
                        })),
                ),
        )
    }

    fn render_port_modal(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let m = self.port_modal.as_ref().unwrap();
        let active_runs: Vec<_> = self
            .running_by_key
            .iter()
            .filter_map(|(key, run)| {
                let ports = self.ports_by_run_id.get(&run.run_id)?.clone();
                if ports.is_empty() {
                    return None;
                }
                Some((key.clone(), run.clone(), ports))
            })
            .collect();

        self.modal_shell(
            "port-modal",
            "端口探测与占用清理",
            (540., 460.),
            window,
            cx,
            cx.listener(|this, _, _, cx| {
                this.port_modal = None;
                cx.notify();
            }),
            v_flex()
                .gap_3()
                .child(
                    v_flex()
                        .gap_1p5()
                        .child(div().text_xs().text_color(p.text_muted).child("运行中 XON 服务实时监听端口"))
                        .child(
                            v_flex()
                                .p_2()
                                .gap_1p5()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(p.border)
                                .bg(p.bg_sidebar)
                                .when(active_runs.is_empty(), |col| {
                                    col.child(div().text_xs().text_color(p.text_muted).child("当前运行中的服务暂未检测到 TCP 监听端口"))
                                })
                                .children(active_runs.into_iter().map(|(key, run, ports)| {
                                    let k_jump = key.clone();
                                    h_flex()
                                        .gap_2()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .id(SharedString::from(format!("pm-run-{}", run.run_id)))
                                                .text_xs()
                                                .text_color(p.text)
                                                .cursor_pointer()
                                                .hover(|s| s.text_color(p.accent))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.port_modal = None;
                                                    if let Some((pid, cid)) = k_jump.split_once("::") {
                                                        this.select_command(pid, cid, cx);
                                                    }
                                                }))
                                                .child(format!("{} (PID {})", run.command_name, run.pid)),
                                        )
                                        .child(h_flex().gap_1().children(ports.into_iter().map(|port| {
                                            let url = format!("http://localhost:{port}");
                                            div()
                                                .id(SharedString::from(format!("pm-p-{port}")))
                                                .px_1p5()
                                                .py(px(1.))
                                                .rounded(px(4.))
                                                .bg(p.success_soft)
                                                .text_xs()
                                                .text_color(p.success)
                                                .cursor_pointer()
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    if let Err(e) = open_browser(&url) {
                                                        this.notify_err(e, Some(window), cx);
                                                    }
                                                }))
                                                .child(format!(":{port}"))
                                        })))
                                })),
                        ),
                )
                .child(
                    v_flex()
                        .gap_1p5()
                        .child(div().text_xs().text_color(p.text_muted).child("按端口号排查与清理冲突"))
                        .child(
                            h_flex()
                                .gap_2()
                                .child(div().flex_1().child(sleek_input(&m.port_input, false, p)))
                                .child(
                                    Button::new("btn-port-probe")
                                        .small()
                                        .primary()
                                        .label("检测占用")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(pm) = &mut this.port_modal {
                                                let raw = pm.port_input.read(cx).value().trim().to_string();
                                                if let Ok(port) = raw.parse::<u16>() {
                                                    if port > 0 {
                                                        this.inspect_port_modal(port, cx);
                                                        return;
                                                    }
                                                }
                                                pm.error_msg = Some("请输入有效端口号 (1~65535)".into());
                                                cx.notify();
                                            }
                                        })),
                                ),
                        )
                        .when_some(m.error_msg.as_ref(), |col, err| {
                            col.child(div().text_xs().text_color(p.error).child(err.clone()))
                        })
                        .when_some(m.checked_port, |col, port| {
                            col.child(
                                v_flex()
                                    .p_2()
                                    .gap_1p5()
                                    .rounded(px(8.))
                                    .border_1()
                                    .border_color(p.border)
                                    .bg(p.bg_sidebar)
                                    .when(m.occupants.is_empty(), |box_| {
                                        box_.child(div().text_xs().text_color(p.success).child(format!("端口 {port} 当前空闲，无监听进程")))
                                    })
                                    .children(m.occupants.iter().map(|occ| {
                                        let occ_pid = occ.pid;
                                        let occ_name = occ.process_name.clone();
                                        let managed = occ.managed_by_xon;
                                        let run_id = occ.run_id.clone();
                                        h_flex()
                                            .gap_2()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                h_flex()
                                                    .gap_2()
                                                    .items_center()
                                                    .child(div().text_xs().text_color(p.text).child(occ.process_name.clone()))
                                                    .child(div().text_xs().text_color(p.text_muted).child(format!("PID {}", occ.pid)))
                                                    .child(
                                                        div()
                                                            .px_1p5()
                                                            .py(px(1.))
                                                            .rounded(px(4.))
                                                            .bg(if managed { p.accent_soft } else { p.error_soft })
                                                            .text_xs()
                                                            .text_color(if managed { p.accent } else { p.error })
                                                            .child(if managed {
                                                                format!("XON 托管: {}", occ.command_name.as_deref().unwrap_or(""))
                                                            } else {
                                                                "外部进程".into()
                                                            }),
                                                    ),
                                            )
                                            .child(
                                                Button::new(SharedString::from(format!("kill-occ-{port}-{occ_pid}")))
                                                    .xsmall()
                                                    .when(managed, |b| b.secondary())
                                                    .when(!managed, |b| b.danger())
                                                    .label(if managed { "停止服务" } else { "结束进程" })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        if managed {
                                                            if let Some(rid) = &run_id {
                                                                let key = this.key_by_run_id.get(rid).cloned();
                                                                if let Some(k) = key {
                                                                    this.stop_command(&k, cx);
                                                                }
                                                            }
                                                        } else {
                                                            this.confirm_modal = Some(ConfirmModalState {
                                                                title: "结束外部进程".into(),
                                                                message: format!("确定强行终止占用端口 {port} 的外部进程「{occ_name}」(PID {occ_pid}) 吗？"),
                                                                danger: true,
                                                                confirm_label: "结束进程".into(),
                                                                action: ConfirmAction::KillExternalPort { port, pid: occ_pid },
                                                            });
                                                            cx.notify();
                                                        }
                                                    })),
                                            )
                                    })),
                            )
                        }),
                ),
            h_flex().justify_end().child(
                Button::new("port-close")
                    .small()
                    .secondary()
                    .label("关闭")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.port_modal = None;
                        cx.notify();
                    })),
            ),
        )
    }

    fn render_update_modal(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let m = self.update_modal.as_ref().unwrap();
        let cur_ver = env!("CARGO_PKG_VERSION");
        let target_ver = m
            .release
            .as_ref()
            .map(|r| format!("v{}", r.version))
            .unwrap_or_else(|| "—".into());
        let github_url = m
            .release
            .as_ref()
            .map(|r| r.html_url.clone())
            .unwrap_or_else(|| GITHUB_RELEASES_PAGE_URL.to_string());

        self.modal_shell(
            "update-modal",
            "检查 GitHub 更新",
            (520., 430.),
            window,
            cx,
            cx.listener(|this, _, _, cx| {
                if this.update_modal.as_ref().is_some_and(|u| !u.installing) {
                    this.update_modal = None;
                    cx.notify();
                }
            }),
            v_flex()
                .flex_1()
                .min_h_0()
                .gap_3()
                .child(
                    h_flex()
                        .p_3()
                        .rounded(px(8.))
                        .bg(p.bg_group)
                        .items_center()
                        .justify_between()
                        .child(
                            h_flex()
                                .gap_3()
                                .items_center()
                                .child(
                                    v_flex()
                                        .gap(px(2.))
                                        .child(div().text_xs().text_color(p.text_muted).child("当前版本"))
                                        .child(div().text_sm().text_color(p.text).child(format!("v{cur_ver}"))),
                                )
                                .child(div().text_sm().text_color(p.text_subtle).child("->"))
                                .child(
                                    v_flex()
                                        .gap(px(2.))
                                        .child(div().text_xs().text_color(p.text_muted).child("GitHub 最新"))
                                        .child(
                                            div()
                                                .text_sm()
                                                .text_color(if m.has_update { p.success } else { p.text })
                                                .child(target_ver),
                                        ),
                                ),
                        )
                        .child(
                            Button::new("upd-open-gh")
                                .xsmall()
                                .secondary()
                                .icon(Icon::new(IconName::ExternalLink))
                                .label("Release 页面")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if let Err(e) = open_browser(&github_url) {
                                        this.notify_err(e, Some(window), cx);
                                    }
                                })),
                        ),
                )
                .when(!m.status_text.is_empty(), |col| {
                    col.child(
                        div()
                            .text_xs()
                            .text_color(if m.has_update || m.installing { p.accent } else { p.text_muted })
                            .child(m.status_text.clone()),
                    )
                })
                .when(m.installing, |col| {
                    let pct = (m.progress_pct.min(100) as f32) / 100.0;
                    col.child(
                        div()
                            .w_full()
                            .h(px(6.))
                            .rounded_full()
                            .bg(p.bg_surface)
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui_kit::relative(pct))
                                    .rounded_full()
                                    .bg(p.accent),
                            ),
                    )
                })
                .when_some(m.error_msg.as_ref(), |col, err| {
                    col.child(
                        div()
                            .p_2p5()
                            .rounded(px(6.))
                            .bg(p.error_soft)
                            .text_xs()
                            .text_color(p.error)
                            .child(err.clone()),
                    )
                })
                .when_some(m.release.as_ref(), |col, rel| {
                    let notes = if rel.body.is_empty() {
                        "此版本包含性能优化与已知问题修复。".to_string()
                    } else {
                        rel.body.clone()
                    };
                    col.child(
                        v_flex()
                            .flex_1()
                            .min_h(px(120.))
                            .gap_1()
                            .child(div().text_xs().text_color(p.text_muted).child("更新说明"))
                            .child(
                                div()
                                    .id("upd-notes-scroll")
                                    .flex_1()
                                    .min_h_0()
                                    .rounded(px(8.))
                                    .bg(p.bg_group)
                                    .p_3()
                                    .overflow_y_scrollbar()
                                    .text_xs()
                                    .text_color(p.text)
                                    .child(notes),
                            ),
                    )
                }),
            h_flex()
                .justify_between()
                .items_center()
                .child(
                    Button::new("upd-recheck")
                        .small()
                        .ghost()
                        .disabled(m.checking || m.installing)
                        .icon(Icon::new(IconName::RefreshCw))
                        .label(if m.checking { "检查中…" } else { "重新检查" })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.check_updates_manual(cx);
                        })),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("upd-close")
                                .small()
                                .secondary()
                                .disabled(m.installing)
                                .label("关闭")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.update_modal = None;
                                    cx.notify();
                                })),
                        )
                        .when(m.has_update, |row| {
                            row.child(
                                Button::new("upd-install")
                                    .small()
                                    .primary()
                                    .disabled(m.installing || m.checking)
                                    .icon(Icon::new(IconName::Download))
                                    .label(if m.installing { "正在更新…" } else { "立即更新并重启" })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.start_install_update(cx);
                                    })),
                            )
                        }),
                ),
        )
    }

    fn render_confirm_modal(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let m = self.confirm_modal.as_ref().unwrap();
        self.modal_shell(
            "confirm-modal",
            &m.title,
            (420., 210.),
            window,
            cx,
            cx.listener(|this, _, _, cx| {
                this.confirm_modal = None;
                cx.notify();
            }),
            div().text_sm().text_color(p.text).child(m.message.clone()),
            h_flex()
                .justify_end()
                .gap_2()
                .child(
                    Button::new("cfm-cancel")
                        .small()
                        .secondary()
                        .label("取消")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.confirm_modal = None;
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("cfm-ok")
                        .small()
                        .when(m.danger, |b| b.danger())
                        .when(!m.danger, |b| b.primary())
                        .label(m.confirm_label.clone())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.execute_confirm_modal(cx);
                        })),
                ),
        )
    }

    fn clamp_modal_size(&self, id: &'static str, default_size: (f32, f32), window: &Window) -> (f32, f32) {
        let vp = window.viewport_size();
        let max_w = (f32::from(vp.width) - 48.0).max(400.0);
        let max_h = (f32::from(vp.height) - 48.0).max(300.0);
        let (raw_w, raw_h) = self.modal_sizes.get(id).copied().unwrap_or(default_size);
        (raw_w.clamp(360.0, max_w), raw_h.clamp(210.0, max_h))
    }

    #[allow(clippy::too_many_arguments)]
    fn modal_shell(
        &self,
        id: &'static str,
        title: &str,
        default_size: (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
        on_close: impl Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
        body: impl IntoElement,
        footer: impl IntoElement,
    ) -> AnyElement {
        let p = self.palette;
        let on_close_btn = std::rc::Rc::new(on_close);
        let (cur_w, cur_h) = self.clamp_modal_size(id, default_size, window);

        div()
            .id(SharedString::from(format!("{id}-scrim")))
            .absolute()
            .inset_0()
            .occlude()
            .bg(p.scrim)
            .flex()
            .items_center()
            .justify_center()
            .with_animation(
                SharedString::from(format!("{id}-scrim-anim")),
                Animation::new(Duration::from_millis(120)).with_easing(ease_out_quint()),
                |el, t| el.opacity(t),
            )
            .child(
                v_flex()
                    .id(SharedString::from(format!("{id}-card")))
                    .relative()
                    .w(px(cur_w))
                    .h(px(cur_h))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(p.border_strong)
                    .bg(p.bg_elevated)
                    .overflow_hidden()
                    .with_animation(
                        SharedString::from(format!("{id}-card-anim")),
                        Animation::new(Duration::from_millis(140)).with_easing(ease_out_quint()),
                        |el, t| el.opacity(0.85 + 0.15 * t).mt(px(8.0 * (1.0 - t))),
                    )
                    .child(
                        h_flex()
                            .h(px(42.))
                            .px_4()
                            .items_center()
                            .justify_between()
                            .border_b_1()
                            .border_color(p.border)
                            .child(div().text_sm().text_color(p.text).child(title.to_owned()))
                            .child(
                                Button::new(SharedString::from(format!("{id}-close-x")))
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(IconName::X))
                                    .on_click(move |ev, window, cx| on_close_btn(ev, window, cx)),
                            ),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("{id}-body")))
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scrollbar()
                            .p_4()
                            .child(body),
                    )
                    .child(
                        div()
                            .px_4()
                            .py_3()
                            .border_t_1()
                            .border_color(p.border)
                            .child(footer),
                    )
                    .children(modal_resize_handles(id, (cur_w, cur_h), p, cx)),
            )
            .into_any_element()
    }
}

fn modal_resize_handles(
    modal_id: &'static str,
    cur_size: (f32, f32),
    p: XonPalette,
    cx: &mut Context<XonApp>,
) -> Vec<AnyElement> {
    vec![
        // 右侧边拖拽调整宽度
        div()
            .id(SharedString::from(format!("{modal_id}-rz-r")))
            .absolute()
            .top_0()
            .right_0()
            .bottom(px(12.))
            .w(px(6.))
            .cursor_ew_resize()
            .hover(move |s| s.bg(p.border))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.modal_resize_drag = Some(ModalResizeDrag {
                        modal_id,
                        start_mouse: ev.position,
                        start_size: cur_size,
                        resize_x: true,
                        resize_y: false,
                    });
                }),
            )
            .into_any_element(),
        // 底边拖拽调整高度
        div()
            .id(SharedString::from(format!("{modal_id}-rz-b")))
            .absolute()
            .left_0()
            .right(px(12.))
            .bottom_0()
            .h(px(6.))
            .cursor_ns_resize()
            .hover(move |s| s.bg(p.border))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.modal_resize_drag = Some(ModalResizeDrag {
                        modal_id,
                        start_mouse: ev.position,
                        start_size: cur_size,
                        resize_x: false,
                        resize_y: true,
                    });
                }),
            )
            .into_any_element(),
        // 右下角斜向拖拽同时调整宽高
        div()
            .id(SharedString::from(format!("{modal_id}-rz-br")))
            .absolute()
            .right_0()
            .bottom_0()
            .size(px(12.))
            .cursor_nwse_resize()
            .flex()
            .items_end()
            .justify_end()
            .p(px(3.))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.modal_resize_drag = Some(ModalResizeDrag {
                        modal_id,
                        start_mouse: ev.position,
                        start_size: cur_size,
                        resize_x: true,
                        resize_y: true,
                    });
                }),
            )
            .child(div().size(px(4.)).rounded_full().bg(p.text_subtle))
            .into_any_element(),
    ]
}

fn sleek_input(
    state: &gpui_kit::Entity<gpui_kit::component::input::InputState>,
    cleanable: bool,
    p: XonPalette,
) -> impl IntoElement {
    h_flex()
        .h(px(28.))
        .px_2()
        .items_center()
        .rounded(px(6.))
        .bg(p.bg_surface)
        .border_1()
        .border_color(p.border)
        .child(
            div().flex_1().min_w_0().child(
                Input::new(state)
                    .xsmall()
                    .appearance(false)
                    .cleanable(cleanable),
            ),
        )
}

fn field_row(label: &str, control: impl IntoElement, p: XonPalette) -> impl IntoElement {
    v_flex()
        .gap_1()
        .child(div().text_xs().text_color(p.text_muted).child(label.to_owned()))
        .child(control)
}

fn field_with_action(
    label: &str,
    control: impl IntoElement,
    action: impl IntoElement,
    p: XonPalette,
) -> impl IntoElement {
    v_flex()
        .gap_1()
        .child(div().text_xs().text_color(p.text_muted).child(label.to_owned()))
        .child(h_flex().gap_1p5().items_center().child(div().flex_1().min_w_0().child(control)).child(action))
}

fn pill_option(
    id: &str,
    label: &str,
    active: bool,
    p: XonPalette,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    div()
        .id(SharedString::from(id.to_owned()))
        .px_2p5()
        .py_1()
        .rounded(px(5.))
        .bg(if active { p.bg_selected } else { p.bg_surface })
        .hover(|s| if active { s } else { s.bg(p.bg_hover) })
        .text_xs()
        .text_color(if active { p.text } else { p.text_muted })
        .cursor_pointer()
        .on_click(on_click)
        .child(label.to_owned())
}

fn mac_segment_btn(
    id: &str,
    label: &str,
    active: bool,
    p: XonPalette,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    div()
        .id(SharedString::from(id.to_owned()))
        .px_2p5()
        .py(px(3.))
        .rounded(px(5.))
        .bg(if active {
            p.bg_selected
        } else {
            gpui_kit::rgba(0x00000000).into()
        })
        .hover(|s| if active { s } else { s.bg(p.bg_hover) })
        .text_xs()
        .text_color(if active { p.text } else { p.text_muted })
        .cursor_pointer()
        .on_click(on_click)
        .child(label.to_owned())
}

fn mac_group(title: &str, rows: Vec<AnyElement>, p: XonPalette) -> impl IntoElement {
    let mut box_col = v_flex().rounded(px(10.)).bg(p.bg_group).overflow_hidden();
    let count = rows.len();
    for (idx, row) in rows.into_iter().enumerate() {
        box_col = box_col.child(row);
        if idx + 1 < count {
            box_col = box_col.child(div().h(px(1.)).mx_3p5().bg(p.border));
        }
    }
    v_flex()
        .gap_1p5()
        .child(div().px_1().text_xs().text_color(p.text_muted).child(title.to_owned()))
        .child(box_col)
}

fn mac_setting_row(
    title: &str,
    subtitle: &str,
    control: impl IntoElement,
    p: XonPalette,
) -> impl IntoElement {
    h_flex()
        .px_3p5()
        .py_2p5()
        .gap_3()
        .items_center()
        .justify_between()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .child(div().text_sm().text_color(p.text).child(title.to_owned()))
                .when(!subtitle.is_empty(), |col| {
                    col.child(
                        div()
                            .text_xs()
                            .text_color(p.text_subtle)
                            .truncate()
                            .child(subtitle.to_owned()),
                    )
                }),
        )
        .child(div().flex_shrink_0().child(control))
}

fn stepper_row(
    id: &str,
    val: u32,
    min: u32,
    max: u32,
    p: XonPalette,
    on_dec: impl Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
    on_inc: impl Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    h_flex()
        .h(px(28.))
        .px_1()
        .rounded(px(6.))
        .border_1()
        .border_color(p.border)
        .bg(p.bg_surface)
        .items_center()
        .justify_between()
        .child(
            Button::new(SharedString::from(format!("{id}-dec")))
                .ghost()
                .xsmall()
                .disabled(val <= min)
                .label("-")
                .on_click(on_dec),
        )
        .child(div().text_xs().text_color(p.text).child(format!("{val}px")))
        .child(
            Button::new(SharedString::from(format!("{id}-inc")))
                .ghost()
                .xsmall()
                .disabled(val >= max)
                .label("+")
                .on_click(on_inc),
        )
}
