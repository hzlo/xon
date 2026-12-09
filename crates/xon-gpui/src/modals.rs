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
    Animation, AnimationExt as _, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled, div,
    ease_out_quint, prelude::FluentBuilder as _, pulsating_between, px, AnyElement,
};
use xon_core::{command_key, process::open_browser};

use crate::{
    state::{ConfirmAction, ConfirmModalState, EditKind, EditMode, XonApp},
    theme::{XonPalette, format_duration},
};

impl XonApp {
    pub fn render_overlays(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut layers = Vec::new();
        if self.running_menu_open && !self.running_by_key.is_empty() {
            layers.push(self.render_running_popover(cx).into_any_element());
        }
        if self.port_modal.is_some() {
            layers.push(self.render_port_modal(cx));
        }
        if self.edit_modal.is_some() {
            layers.push(self.render_edit_modal(cx));
        }
        if self.scenario_modal.is_some() {
            layers.push(self.render_scenario_modal(cx));
        }
        if self.settings_modal.is_some() {
            layers.push(self.render_settings_modal(cx));
        }
        if self.grants_modal.is_some() {
            layers.push(self.render_grants_modal(cx));
        }
        if self.confirm_modal.is_some() {
            layers.push(self.render_confirm_modal(cx));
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
                    .rounded(px(10.))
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
                                                            .with_max_fps(30.0)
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

    fn render_edit_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let m = self.edit_modal.as_ref().unwrap();
        let is_project = m.kind == EditKind::Project;
        let is_pipe = !is_project && m.cmd_kind == "pipeline";
        let is_edit_cmd = !is_project && m.mode == EditMode::Edit;

        let dir_target = m.dir_input.clone();
        let save_target = m.save_dir_input.clone();
        let cwd_target = m.cwd_input.clone();

        modal_shell(
            "edit-modal",
            &m.title,
            560.,
            p,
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
                        .child(div().h(px(88.)).child(Textarea::new(&m.env_input).small())),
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

    fn render_scenario_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let m = self.scenario_modal.as_ref().unwrap();
        let q = m.search_input.read(cx).value().trim().to_ascii_lowercase();
        let projects = self.all_projects_list();
        let title = if m.editing_id.is_some() {
            "编辑运行方案"
        } else {
            "新建运行方案"
        };

        modal_shell(
            "scenario-modal",
            title,
            540.,
            p,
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
                        .h(px(280.))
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

    fn render_settings_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let m = self.settings_modal.as_ref().unwrap();
        let accent_input = m.accent_input.clone();

        modal_shell(
            "settings-modal",
            "设置",
            540.,
            p,
            cx.listener(|this, _, _, cx| {
                this.settings_modal = None;
                cx.notify();
            }),
            v_flex()
                .gap_3()
                .child(
                    h_flex()
                        .gap_3()
                        .child(
                            v_flex()
                                .flex_1()
                                .gap_1()
                                .child(div().text_xs().text_color(p.text_muted).child("外观主题"))
                                .child(
                                    h_flex()
                                        .gap_1p5()
                                        .child(pill_option(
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
                                        .child(pill_option(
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
                                ),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .gap_1()
                                .child(div().text_xs().text_color(p.text_muted).child("强调色"))
                                .child(
                                    h_flex()
                                        .gap_1p5()
                                        .items_center()
                                        .child(div().flex_1().child(sleek_input(&m.accent_input, false, p)))
                                        .children(["#88C0D0", "#3B82F6", "#A3BE8C", "#B48EAD"].into_iter().map(|hex| {
                                            let h = hex.to_owned();
                                            let inp = accent_input.clone();
                                            let c = crate::theme::parse_hex(hex).unwrap_or(p.accent);
                                            div()
                                                .id(SharedString::from(format!("preset-{hex}")))
                                                .size(px(18.))
                                                .rounded(px(4.))
                                                .border_1()
                                                .border_color(p.border_strong)
                                                .bg(c)
                                                .cursor_pointer()
                                                .on_click(cx.listener(move |_, _, window, cx| {
                                                    inp.update(cx, |s, cx| s.set_value(h.clone(), window, cx));
                                                }))
                                        })),
                                ),
                        ),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .child(div().flex_1().child(field_with_action(
                            "界面字体",
                            sleek_input(&m.ui_font_input, false, p),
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
                            p,
                        )))
                        .child(
                            v_flex()
                                .w(px(120.))
                                .gap_1()
                                .child(div().text_xs().text_color(p.text_muted).child("界面字号"))
                                .child(stepper_row("ui-sz", m.ui_size, 11, 18, p, cx.listener(|this, _, _, cx| {
                                    if let Some(sm) = &mut this.settings_modal {
                                        sm.ui_size = (sm.ui_size.saturating_sub(1)).max(11);
                                        cx.notify();
                                    }
                                }), cx.listener(|this, _, _, cx| {
                                    if let Some(sm) = &mut this.settings_modal {
                                        sm.ui_size = (sm.ui_size + 1).min(18);
                                        cx.notify();
                                    }
                                }))),
                        ),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .child(div().flex_1().child(field_with_action(
                            "日志字体",
                            sleek_input(&m.log_font_input, false, p),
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
                            p,
                        )))
                        .child(
                            v_flex()
                                .w(px(120.))
                                .gap_1()
                                .child(div().text_xs().text_color(p.text_muted).child("日志字号"))
                                .child(stepper_row("log-sz", m.log_size, 10, 18, p, cx.listener(|this, _, _, cx| {
                                    if let Some(sm) = &mut this.settings_modal {
                                        sm.log_size = (sm.log_size.saturating_sub(1)).max(10);
                                        cx.notify();
                                    }
                                }), cx.listener(|this, _, _, cx| {
                                    if let Some(sm) = &mut this.settings_modal {
                                        sm.log_size = (sm.log_size + 1).min(18);
                                        cx.notify();
                                    }
                                }))),
                        ),
                )
                .when_some(m.font_picker_target, |col, target| {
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
                        .take(120)
                        .cloned()
                        .collect();
                    col.child(
                        div()
                            .id("font-picker-list")
                            .h(px(140.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(p.border)
                            .bg(p.bg_sidebar)
                            .overflow_y_scrollbar()
                            .p_1()
                            .with_animation(
                                SharedString::from(format!("fp-enter-{target}")),
                                Animation::new(Duration::from_millis(160))
                                    .with_easing(ease_out_quint()),
                                |el, t| el.opacity(0.6 + 0.4 * t),
                            )
                            .child(v_flex().gap(px(2.)).children(fonts.into_iter().map(|f| {
                                let inp = target_inp.clone();
                                let font_name = f.clone();
                                let active = f.eq_ignore_ascii_case(&current_val);
                                h_flex()
                                    .id(SharedString::from(format!("fp-{f}")))
                                    .px_2()
                                    .py_1()
                                    .rounded(px(4.))
                                    .justify_between()
                                    .items_center()
                                    .text_xs()
                                    .bg(if active { p.bg_selected } else { gpui_kit::rgba(0x00000000).into() })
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
                })
                .child(
                    v_flex()
                        .gap_1()
                        .child(div().text_xs().text_color(p.text_muted).child("关闭窗口行为"))
                        .child(
                            h_flex()
                                .gap_1p5()
                                .child(pill_option(
                                    "close-min",
                                    "最小化到托盘",
                                    m.close_action != "exit",
                                    p,
                                    cx.listener(|this, _, _, cx| {
                                        if let Some(sm) = &mut this.settings_modal {
                                            sm.close_action = "minimize".into();
                                            cx.notify();
                                        }
                                    }),
                                ))
                                .child(pill_option(
                                    "close-exit",
                                    "完全退出 (终止托管进程)",
                                    m.close_action == "exit",
                                    p,
                                    cx.listener(|this, _, _, cx| {
                                        if let Some(sm) = &mut this.settings_modal {
                                            sm.close_action = "exit".into();
                                            cx.notify();
                                        }
                                    }),
                                )),
                        ),
                )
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
                            v_flex()
                                .gap(px(2.))
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .items_center()
                                        .child(div().text_xs().text_color(p.text).child("本机 MCP 命名管道服务"))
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
                                                .child(if self.mcp_status.listening {
                                                    "监听中"
                                                } else if self.mcp_status.enabled {
                                                    "异常"
                                                } else {
                                                    "已关闭"
                                                }),
                                        ),
                                )
                                .child(div().text_xs().text_color(p.text_muted).child(
                                    self.mcp_status
                                        .error
                                        .clone()
                                        .unwrap_or_else(|| format!("已授权 {} 条命令", self.mcp_status.authorized.len())),
                                )),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(
                                    Button::new("btn-mcp-grants")
                                        .xsmall()
                                        .secondary()
                                        .label("管理授权")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.open_grants_modal(cx);
                                        })),
                                )
                                .child(
                                    Switch::new("sw-mcp-enabled")
                                        .checked(self.mcp_status.enabled)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.toggle_mcp_enabled(cx);
                                        })),
                                ),
                        ),
                )
                .when_some(m.error_msg.as_ref(), |col, err| {
                    col.child(div().text_xs().text_color(p.error).child(err.clone()))
                }),
            h_flex()
                .justify_between()
                .items_center()
                .child(div().text_xs().text_color(p.text_muted).child(concat!("XON v", env!("CARGO_PKG_VERSION"))))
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
        )
    }

    fn render_grants_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let m = self.grants_modal.as_ref().unwrap();
        let projects = self.all_projects_list();

        modal_shell(
            "grants-modal",
            "MCP 授权管理",
            520.,
            p,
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
                        .h(px(260.))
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

    fn render_port_modal(&self, cx: &mut Context<Self>) -> AnyElement {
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

        modal_shell(
            "port-modal",
            "端口探测与占用清理",
            540.,
            p,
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

    fn render_confirm_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let m = self.confirm_modal.as_ref().unwrap();
        modal_shell(
            "confirm-modal",
            &m.title,
            400.,
            p,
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
}

fn modal_shell(
    id: &str,
    title: &str,
    width: f32,
    p: XonPalette,
    on_close: impl Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
    body: impl IntoElement,
    footer: impl IntoElement,
) -> AnyElement {
    let on_close_btn = std::rc::Rc::new(on_close);
    let on_close_bg = on_close_btn.clone();

    div()
        .id(SharedString::from(format!("{id}-scrim")))
        .absolute()
        .inset_0()
        .bg(p.scrim)
        .flex()
        .items_center()
        .justify_center()
        .on_click(move |ev, window, cx| on_close_bg(ev, window, cx))
        .with_animation(
            SharedString::from(format!("{id}-scrim-anim")),
            Animation::new(Duration::from_millis(140)).with_easing(ease_out_quint()),
            |el, t| el.opacity(t),
        )
        .child(
            v_flex()
                .id(SharedString::from(format!("{id}-card")))
                .w(px(width))
                .max_h(px(620.))
                .rounded(px(12.))
                .border_1()
                .border_color(p.border_strong)
                .bg(p.bg_elevated)
                .overflow_hidden()
                .on_click(|_, _, cx| cx.stop_propagation())
                .with_animation(
                    SharedString::from(format!("{id}-card-anim")),
                    Animation::new(Duration::from_millis(190)).with_easing(ease_out_quint()),
                    |el, t| el.opacity(0.8 + 0.2 * t).mt(px(12.0 * (1.0 - t))),
                )
                .child(
                    h_flex()
                        .h(px(44.))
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
                        .bg(p.bg_header)
                        .child(footer),
                ),
        )
        .into_any_element()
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
        .rounded(px(6.))
        .border_1()
        .border_color(if active { p.accent } else { p.border })
        .bg(if active { p.accent_soft } else { p.bg_surface })
        .text_xs()
        .text_color(if active { p.text } else { p.text_muted })
        .cursor_pointer()
        .on_click(on_click)
        .child(label.to_owned())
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
