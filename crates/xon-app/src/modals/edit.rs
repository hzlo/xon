use gpui_kit::{
    assets::IconName,
    component::{
        Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, Textarea},
        scroll::ScrollableElement as _,
        switch::Switch,
        v_flex,
    },
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled, Window,
    div, prelude::FluentBuilder as _, px,
};

use crate::{
    modals::{field_label, modal_shell, seg_option},
    state::{EditKind, EditMode, XonApp},
};

impl XonApp {
    pub fn render_edit_modal(&self, _window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(m) = &self.edit_modal else {
            return div().into_any_element();
        };
        let p = self.palette;
        let is_proj = m.kind == EditKind::Project;
        let is_pipe = m.cmd_kind == "pipeline";
        let dir_target = m.dir_input.clone();
        let save_target = m.save_dir_input.clone();
        let cwd_target = m.cwd_input.clone();

        let content: AnyElement = if is_proj {
            v_flex()
                .p_5()
                .gap_3()
                .child(
                    v_flex()
                        .gap_1()
                        .child(field_label("项目名称 *", p))
                        .child(Input::new(&m.name_input).small()),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .child(
                            v_flex()
                                .flex_1()
                                .gap_1()
                                .child(field_label("工作目录", p))
                                .child(
                                    h_flex()
                                        .gap_1p5()
                                        .child(div().flex_1().child(Input::new(&m.dir_input).small()))
                                        .child(
                                            Button::new("ed-pick-dir")
                                                .small()
                                                .secondary()
                                                .icon(Icon::new(IconName::FolderOpen))
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    this.pick_folder_for_input(dir_target.clone(), window, cx);
                                                })),
                                        ),
                                ),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .gap_1()
                                .child(field_label("产物目录 / URL", p))
                                .child(
                                    h_flex()
                                        .gap_1p5()
                                        .child(div().flex_1().child(Input::new(&m.save_dir_input).small()))
                                        .child(
                                            Button::new("ed-pick-save")
                                                .small()
                                                .secondary()
                                                .icon(Icon::new(IconName::FolderOpen))
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    this.pick_folder_for_input(save_target.clone(), window, cx);
                                                })),
                                        ),
                                ),
                        ),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .child(
                            v_flex()
                                .flex_1()
                                .gap_1()
                                .child(field_label("SSH 主机", p))
                                .child(Input::new(&m.ssh_host_input).small()),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .gap_1()
                                .child(field_label("Git 隧道", p))
                                .child(Input::new(&m.git_tunnel_input).small()),
                        ),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .child(
                            v_flex()
                                .flex_1()
                                .gap_1()
                                .child(field_label("远端产物目录", p))
                                .child(Input::new(&m.remote_save_dir_input).small()),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .gap_1()
                                .child(field_label("远端下载前缀", p))
                                .child(Input::new(&m.remote_public_url_input).small()),
                        ),
                )
                .child(
                    h_flex()
                        .px_3()
                        .py_2()
                        .rounded(p.r_md)
                        .bg(p.bg_surface)
                        .border_1()
                        .border_color(p.border)
                        .justify_between()
                        .items_center()
                        .child(div().text_xs().child("加载 .env 文件"))
                        .child(
                            Switch::new("ed-dotenv")
                                .checked(m.load_dot_env)
                                .on_click(cx.listener(|this, c: &bool, _, cx| {
                                    if let Some(em) = &mut this.edit_modal {
                                        em.load_dot_env = *c;
                                    }
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    v_flex()
                        .gap_1()
                        .child(field_label("共享环境变量 (KEY=VALUE)", p))
                        .child(div().h(px(90.)).child(Textarea::new(&m.env_input).small())),
                )
                .into_any_element()
        } else {
            let cur_kind = m.cmd_kind.clone();
            let cur_shell = m.shell.clone();
            let is_edit = m.mode == EditMode::Edit;
            v_flex()
                .p_5()
                .gap_3()
                .child(
                    h_flex()
                        .gap_3()
                        .child(
                            v_flex()
                                .flex_1()
                                .gap_1()
                                .child(field_label("命令名称 *", p))
                                .child(Input::new(&m.name_input).small()),
                        )
                        .child(
                            v_flex()
                                .gap_1()
                                .child(field_label("类型", p))
                                .child(
                                    h_flex()
                                        .p(px(2.5))
                                        .gap(px(2.))
                                        .rounded(p.r_pill)
                                        .bg(p.bg_surface)
                                        .border_1()
                                        .border_color(p.border)
                                        .children(
                                            [
                                                ("service", "服务"),
                                                ("task", "任务"),
                                                ("pipeline", "Docker"),
                                            ]
                                            .into_iter()
                                            .map(|(k, lb)| {
                                                seg_option(
                                                    format!("ed-kind-{k}"),
                                                    lb,
                                                    cur_kind == k,
                                                    p,
                                                    cx.listener(move |this, _, _, cx| {
                                                        if let Some(em) = &mut this.edit_modal {
                                                            em.cmd_kind = k.into();
                                                        }
                                                        cx.notify();
                                                    }),
                                                )
                                            }),
                                        ),
                                ),
                        ),
                )
                .when(!is_pipe, |col| {
                    col.child(
                        v_flex()
                            .gap_1()
                            .child(field_label("启动命令 *", p))
                            .child(Input::new(&m.cmd_input).small()),
                    )
                    .child(
                        h_flex()
                            .gap_3()
                            .child(
                                v_flex()
                                    .gap_1()
                                    .child(field_label("Shell", p))
                                    .child(
                                        h_flex()
                                            .p(px(2.5))
                                            .gap(px(2.))
                                            .rounded(p.r_pill)
                                            .bg(p.bg_surface)
                                            .border_1()
                                            .border_color(p.border)
                                            .child(seg_option(
                                                "ed-sh-cmd",
                                                "CMD",
                                                cur_shell != "powershell",
                                                p,
                                                cx.listener(|this, _, _, cx| {
                                                    if let Some(em) = &mut this.edit_modal {
                                                        em.shell = "cmd".into();
                                                    }
                                                    cx.notify();
                                                }),
                                            ))
                                            .child(seg_option(
                                                "ed-sh-ps",
                                                "PowerShell",
                                                cur_shell == "powershell",
                                                p,
                                                cx.listener(|this, _, _, cx| {
                                                    if let Some(em) = &mut this.edit_modal {
                                                        em.shell = "powershell".into();
                                                    }
                                                    cx.notify();
                                                }),
                                            )),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .gap_1()
                                    .child(field_label("工作目录", p))
                                    .child(
                                        h_flex()
                                            .gap_1p5()
                                            .child(div().flex_1().child(Input::new(&m.cwd_input).small()))
                                            .child(
                                                Button::new("ed-pick-cwd")
                                                    .small()
                                                    .secondary()
                                                    .icon(Icon::new(IconName::FolderOpen))
                                                    .on_click(cx.listener(move |this, _, window, cx| {
                                                        this.pick_folder_for_input(cwd_target.clone(), window, cx);
                                                    })),
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_3()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .gap_1()
                                    .child(field_label("就绪探测", p))
                                    .child(Input::new(&m.ready_rule_input).small()),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .gap_1()
                                    .child(field_label("优雅停止命令", p))
                                    .child(Input::new(&m.stop_cmd_input).small()),
                            ),
                    )
                })
                .when(is_pipe, |col| {
                    col.child(
                        h_flex()
                            .gap_3()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .gap_1()
                                    .child(field_label("远端仓库目录 *", p))
                                    .child(Input::new(&m.pipe_repo_dir).small()),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .gap_1()
                                    .child(field_label("镜像名称 *", p))
                                    .child(Input::new(&m.pipe_image_name).small()),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_3()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .gap_1()
                                    .child(field_label("镜像标签", p))
                                    .child(Input::new(&m.pipe_image_tag).small()),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .gap_1()
                                    .child(field_label("Dockerfile *", p))
                                    .child(Input::new(&m.pipe_dockerfile).small()),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .gap_1()
                                    .child(field_label("构建上下文", p))
                                    .child(Input::new(&m.pipe_context).small()),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_3()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .gap_1()
                                    .child(field_label("Git 地址", p))
                                    .child(Input::new(&m.pipe_git_url).small()),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .gap_1()
                                    .child(field_label("Git 分支", p))
                                    .child(Input::new(&m.pipe_git_branch).small()),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_3()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .gap_1()
                                    .child(field_label("SSH 主机", p))
                                    .child(Input::new(&m.pipe_ssh_host).small()),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .gap_1()
                                    .child(field_label("Git 隧道", p))
                                    .child(Input::new(&m.pipe_git_tunnel).small()),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_3()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .gap_1()
                                    .child(field_label("远端产物目录", p))
                                    .child(Input::new(&m.pipe_remote_save_dir).small()),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .gap_1()
                                    .child(field_label("远端下载 URL", p))
                                    .child(Input::new(&m.pipe_remote_public_url).small()),
                            ),
                    )
                    .child(
                        h_flex()
                            .px_3()
                            .py_2()
                            .gap_4()
                            .rounded(p.r_md)
                            .bg(p.bg_surface)
                            .border_1()
                            .border_color(p.border)
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(div().text_xs().child("Git Pull"))
                                    .child(
                                        Switch::new("pipe-pull")
                                            .checked(m.pipe_git_pull)
                                            .on_click(cx.listener(|this, c: &bool, _, cx| {
                                                if let Some(em) = &mut this.edit_modal {
                                                    em.pipe_git_pull = *c;
                                                }
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(div().text_xs().child("导出 tar"))
                                    .child(
                                        Switch::new("pipe-tar")
                                            .checked(m.pipe_export_tar)
                                            .on_click(cx.listener(|this, c: &bool, _, cx| {
                                                if let Some(em) = &mut this.edit_modal {
                                                    em.pipe_export_tar = *c;
                                                }
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(div().text_xs().child("构建后清理"))
                                    .child(
                                        Switch::new("pipe-prune")
                                            .checked(m.pipe_prune)
                                            .on_click(cx.listener(|this, c: &bool, _, cx| {
                                                if let Some(em) = &mut this.edit_modal {
                                                    em.pipe_prune = *c;
                                                }
                                                cx.notify();
                                            })),
                                    ),
                            ),
                    )
                })
                .child(
                    v_flex()
                        .px_3()
                        .py_2()
                        .gap_2()
                        .rounded(p.r_md)
                        .bg(p.bg_surface)
                        .border_1()
                        .border_color(p.border)
                        .child(
                            h_flex()
                                .justify_between()
                                .items_center()
                                .child(div().text_xs().child("错误告警"))
                                .child(
                                    Switch::new("ed-err-alert")
                                        .checked(m.notify_on_error)
                                        .on_click(cx.listener(|this, c: &bool, _, cx| {
                                            if let Some(em) = &mut this.edit_modal {
                                                em.notify_on_error = *c;
                                            }
                                            cx.notify();
                                        })),
                                ),
                        )
                        .when(!is_pipe, |col| {
                            col.child(div().h(px(1.)).bg(p.border)).child(
                                h_flex()
                                    .justify_between()
                                    .items_center()
                                    .child(div().text_xs().child("崩溃自动重启 (Watchdog)"))
                                    .child(
                                        Switch::new("ed-auto-restart")
                                            .checked(m.auto_restart)
                                            .on_click(cx.listener(|this, c: &bool, _, cx| {
                                                if let Some(em) = &mut this.edit_modal {
                                                    em.auto_restart = *c;
                                                }
                                                cx.notify();
                                            })),
                                    ),
                            )
                        })
                        .when(is_edit, |col| {
                            col.child(div().h(px(1.)).bg(p.border)).child(
                                h_flex()
                                    .justify_between()
                                    .items_center()
                                    .child(div().text_xs().child("允许 MCP 控制"))
                                    .child(
                                        Switch::new("ed-mcp-allow")
                                            .checked(m.mcp_allowed)
                                            .on_click(cx.listener(|this, c: &bool, _, cx| {
                                                if let Some(em) = &mut this.edit_modal {
                                                    em.mcp_allowed = *c;
                                                }
                                                cx.notify();
                                            })),
                                    ),
                            )
                        }),
                )
                .child(
                    v_flex()
                        .gap_1()
                        .child(field_label("环境变量 (KEY=VALUE)", p))
                        .child(div().h(px(76.)).child(Textarea::new(&m.env_input).small())),
                )
                .into_any_element()
        };

        let body = div()
            .id("edit-modal-scroll")
            .flex_1()
            .min_h_0()
            .max_h(px(540.))
            .overflow_y_scrollbar()
            .child(content);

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
                        "ed-cancel",
                        "取消",
                        None,
                        crate::ui::PillBtnVariant::Secondary,
                        false,
                        false,
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.edit_modal = None;
                            cx.notify();
                        }),
                    ))
                    .child(crate::ui::pill_btn(
                        "ed-save",
                        "保存",
                        None,
                        crate::ui::PillBtnVariant::Primary,
                        false,
                        false,
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.submit_edit_modal(cx);
                        }),
                    )),
            );

        modal_shell(
            "edit",
            m.title.clone(),
            650.0,
            660.0,
            p,
            cx.listener(|this, _, _, cx| {
                this.edit_modal = None;
                cx.notify();
            }),
            body,
            footer,
        )
    }
}
