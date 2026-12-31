use gpui_kit::{
    assets::IconName,
    component::{
        Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        scroll::ScrollableElement as _,
        switch::Switch,
        v_flex,
    },
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px, rgb, rgba,
};
use xon_core::config::data_dir;

use crate::{
    modals::{field_label, modal_shell, seg_option},
    state::XonApp,
    theme::{ACCENT_PRESETS, THEME_PRESETS, parse_hex},
};

impl XonApp {
    pub fn render_settings_modal(&self, _window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(m) = &self.settings_modal else {
            return div().into_any_element();
        };
        let p = self.palette;
        let active_sec = m.active_section;

        let nav_items = [
            ("appearance", "外观与主题", IconName::Sun),
            ("typography", "字体与排版", IconName::Type),
            ("general", "通用与存储", IconName::FolderOpen),
            ("mcp", "MCP 控制", IconName::Shield),
        ];

        let right_content: AnyElement = match active_sec {
            "typography" => self.render_settings_typography(cx),
            "general" => self.render_settings_general(cx),
            "mcp" => self.render_settings_mcp(cx),
            _ => self.render_settings_appearance(cx),
        };

        // 使用标准 flex_row + items_stretch，避免 h_flex 默认 items_center 把左侧导航挤在中间
        let body = div()
            .flex()
            .flex_row()
            .items_stretch()
            .w_full()
            .h(px(490.))
            // 左侧 macOS 风格导航栏（严丝合缝贴齐上下边）
            .child(
                v_flex()
                    .w(px(172.))
                    .h_full()
                    .flex_shrink_0()
                    .justify_start()
                    .p_3()
                    .gap_1()
                    .bg(p.bg_surface)
                    .border_r_1()
                    .border_color(p.border)
                    .children(nav_items.into_iter().map(|(sec_id, label, icon)| {
                        let is_act = active_sec == sec_id;
                        h_flex()
                            .id(SharedString::from(format!("snav-{sec_id}")))
                            .h(px(34.))
                            .px_2p5()
                            .gap_2()
                            .rounded(px(10.))
                            .items_center()
                            .cursor_pointer()
                            .bg(if is_act {
                                p.accent_soft
                            } else {
                                rgba(0x00000000).into()
                            })
                            .when(is_act, |el| el.border_1().border_color(p.accent_border))
                            .text_color(if is_act { p.accent } else { p.text_muted })
                            .hover(move |s| if is_act { s } else { s.bg(p.bg_hover).text_color(p.text) })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(sm) = &mut this.settings_modal {
                                    sm.active_section = sec_id;
                                    sm.font_picker_target = None;
                                }
                                cx.notify();
                            }))
                            .child(Icon::new(icon).xsmall())
                            .child(
                                div()
                                    .text_xs()
                                    .when(is_act, |el| el.font_weight(FontWeight::SEMIBOLD))
                                    .child(label),
                            )
                    })),
            )
            // 右侧滚动内容
            .child(
                div()
                    .id("settings-scroll")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scrollbar()
                    .child(v_flex().p_5().gap_4().child(right_content)),
            );

        let err = m.error_msg.clone();
        let footer = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_xs()
                    .text_color(if err.is_some() { p.error } else { p.text_muted })
                    .child(err.unwrap_or_default()),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(crate::ui::pill_btn(
                        "set-cancel",
                        "取消",
                        None,
                        crate::ui::PillBtnVariant::Secondary,
                        false,
                        false,
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.settings_modal = None;
                            this.apply_settings_to_theme(cx);
                            cx.notify();
                        }),
                    ))
                    .child(crate::ui::pill_btn(
                        "set-save",
                        "保存",
                        None,
                        crate::ui::PillBtnVariant::Primary,
                        false,
                        false,
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.submit_settings_modal(cx);
                        }),
                    )),
            );

        modal_shell(
            "settings",
            "设置中心",
            780.0,
            640.0,
            p,
            cx.listener(|this, _, _, cx| {
                this.settings_modal = None;
                this.apply_settings_to_theme(cx);
                cx.notify();
            }),
            body,
            footer,
        )
    }

    fn render_settings_appearance(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(m) = &self.settings_modal else {
            return div().into_any_element();
        };
        let p = self.palette;
        let cur_theme = m.theme_id.clone();
        let cur_accent = m.accent_input.read(cx).value().to_string();
        let cur_density = m.density.clone();
        let cur_radius = m.radius.clone();

        v_flex()
            .gap_4()
            // 1. 6 套主题色卡（2 行 × 3 列）
            .child(
                v_flex()
                    .gap_2()
                    .child(field_label("主题预设", p))
                    .child(
                        v_flex().gap_2().children(THEME_PRESETS.chunks(3).map(|row| {
                            h_flex().gap_2p5().children(row.iter().map(|t| {
                                let selected = cur_theme == t.id;
                                let tid = t.id;
                                let def_acc = t.default_accent;
                                v_flex()
                                    .id(SharedString::from(format!("theme-card-{tid}")))
                                    .flex_1()
                                    .p_2()
                                    .gap_1p5()
                                    .rounded(p.r_md)
                                    .bg(p.bg_surface)
                                    .border_1()
                                    .border_color(if selected { p.accent } else { p.border })
                                    .cursor_pointer()
                                    .hover(|s| s.bg(p.bg_hover))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if let Some(sm) = &mut this.settings_modal {
                                            sm.theme_id = tid.to_owned();
                                            sm.accent_input.update(cx, |inp, cx| {
                                                inp.set_value(def_acc.to_owned(), window, cx);
                                            });
                                            sm.custom_log_bg_input.update(cx, |inp, cx| {
                                                inp.set_value("", window, cx);
                                            });
                                        }
                                        this.preview_settings_live(cx);
                                        cx.notify();
                                    }))
                                    .child(
                                        h_flex()
                                            .h(px(40.))
                                            .rounded(px(8.))
                                            .overflow_hidden()
                                            .border_1()
                                            .border_color(p.border)
                                            .child(div().w(px(34.)).h_full().bg(rgb(t.preview_sidebar)))
                                            .child(
                                                v_flex()
                                                    .flex_1()
                                                    .h_full()
                                                    .p_1p5()
                                                    .gap_1()
                                                    .bg(rgb(t.preview_canvas))
                                                    .child(
                                                        div()
                                                            .w(px(46.))
                                                            .h(px(5.))
                                                            .rounded_full()
                                                            .bg(rgb(t.preview_accent)),
                                                    )
                                                    .child(
                                                        div()
                                                            .w(px(30.))
                                                            .h(px(4.))
                                                            .rounded_full()
                                                            .bg(rgb(t.preview_success)),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .justify_between()
                                            .items_center()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.text)
                                                    .child(t.name),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(p.text_subtle)
                                                    .child(if t.is_light { "浅色" } else { "深色" }),
                                            ),
                                    )
                            }))
                        })),
                    ),
            )
            // 2. 强调色 & 自定义日志底色
            .child(
                v_flex()
                    .p_3p5()
                    .gap_3()
                    .rounded(p.r_md)
                    .bg(p.bg_surface)
                    .border_1()
                    .border_color(p.border)
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .gap_3()
                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).child("强调色"))
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .items_center()
                                    .children(ACCENT_PRESETS.iter().map(|&hex| {
                                        let active = cur_accent.eq_ignore_ascii_case(hex);
                                        let c = parse_hex(hex).unwrap_or(p.accent);
                                        div()
                                            .id(SharedString::from(format!("acc-{hex}")))
                                            .size(px(20.))
                                            .rounded_full()
                                            .bg(c)
                                            .cursor_pointer()
                                            .when(active, |el| el.border_2().border_color(p.text))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                if let Some(sm) = &mut this.settings_modal {
                                                    sm.accent_input.update(cx, |inp, cx| {
                                                        inp.set_value(hex.to_owned(), window, cx);
                                                    });
                                                }
                                                this.preview_settings_live(cx);
                                                cx.notify();
                                            }))
                                    }))
                                    .child(
                                        div()
                                            .w(px(96.))
                                            .child(crate::ui::pill_input_box(&m.accent_input, true, p)),
                                    ),
                            ),
                    )
                    .child(div().h(px(1.)).bg(p.border))
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .gap_3()
                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).child("日志底色"))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(
                                        div()
                                            .w(px(176.))
                                            .child(crate::ui::pill_input_box(&m.custom_log_bg_input, true, p)),
                                    )
                                    .child(crate::ui::pill_btn(
                                        "set-apply-color",
                                        "预览",
                                        None,
                                        crate::ui::PillBtnVariant::Secondary,
                                        true,
                                        false,
                                        p,
                                        cx.listener(|this, _, _, cx| {
                                            this.preview_settings_live(cx);
                                            cx.notify();
                                        }),
                                    )),
                            ),
                    ),
            )
            // 3. 密度 & 圆角风格
            .child(
                v_flex()
                    .p_3p5()
                    .gap_3()
                    .rounded(p.r_md)
                    .bg(p.bg_surface)
                    .border_1()
                    .border_color(p.border)
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).child("列表密度"))
                            .child(
                                h_flex()
                                    .p(px(2.5))
                                    .gap(px(2.))
                                    .rounded(p.r_pill)
                                    .bg(p.bg_canvas)
                                    .border_1()
                                    .border_color(p.border)
                                    .children(
                                        [("compact", "紧凑"), ("normal", "标准"), ("comfy", "舒适")]
                                            .into_iter()
                                            .map(|(v, lb)| {
                                                seg_option(
                                                    format!("den-{v}"),
                                                    lb,
                                                    cur_density == v,
                                                    p,
                                                    cx.listener(move |this, _, _, cx| {
                                                        if let Some(sm) = &mut this.settings_modal {
                                                            sm.density = v.into();
                                                        }
                                                        this.preview_settings_live(cx);
                                                        cx.notify();
                                                    }),
                                                )
                                            }),
                                    ),
                            ),
                    )
                    .child(div().h(px(1.)).bg(p.border))
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).child("圆角风格"))
                            .child(
                                h_flex()
                                    .p(px(2.5))
                                    .gap(px(2.))
                                    .rounded(p.r_pill)
                                    .bg(p.bg_canvas)
                                    .border_1()
                                    .border_color(p.border)
                                    .children(
                                        [("ios", "iOS 圆润"), ("normal", "标准"), ("sharp", "硬朗")]
                                            .into_iter()
                                            .map(|(v, lb)| {
                                                seg_option(
                                                    format!("rad-{v}"),
                                                    lb,
                                                    cur_radius == v,
                                                    p,
                                                    cx.listener(move |this, _, _, cx| {
                                                        if let Some(sm) = &mut this.settings_modal {
                                                            sm.radius = v.into();
                                                        }
                                                        this.preview_settings_live(cx);
                                                        cx.notify();
                                                    }),
                                                )
                                            }),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_settings_typography(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(m) = &self.settings_modal else {
            return div().into_any_element();
        };
        let p = self.palette;
        let ui_size = m.ui_size;
        let log_size = m.log_size;
        let line_h = m.log_line_height;
        let text_rendering = m.text_rendering.clone();
        let picker_target = m.font_picker_target;

        let font_q = m.font_search_input.read(cx).value().trim().to_ascii_lowercase();
        let matched_fonts: Vec<String> = if picker_target.is_some() {
            m.system_fonts
                .iter()
                .filter(|f| font_q.is_empty() || f.to_ascii_lowercase().contains(&font_q))
                .take(40)
                .cloned()
                .collect()
        } else {
            Vec::new()
        };

        v_flex()
            .gap_4()
            .child(
                v_flex()
                    .p_3p5()
                    .gap_3()
                    .rounded(p.r_md)
                    .bg(p.bg_surface)
                    .border_1()
                    .border_color(p.border)
                    .child(
                        v_flex()
                            .gap_1p5()
                            .child(field_label("界面字体", p))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(div().flex_1().child(crate::ui::pill_input_box(&m.ui_font_input, false, p)))
                                    .child(crate::ui::pill_btn(
                                        "pick-ui-font",
                                        "选择",
                                        None,
                                        crate::ui::PillBtnVariant::Secondary,
                                        false,
                                        false,
                                        p,
                                        cx.listener(|this, _, _, cx| {
                                            if let Some(sm) = &mut this.settings_modal {
                                                sm.font_picker_target =
                                                    if sm.font_picker_target == Some("ui") {
                                                        None
                                                    } else {
                                                        Some("ui")
                                                    };
                                            }
                                            cx.notify();
                                        }),
                                    )),
                            ),
                    )
                    .child(
                        v_flex()
                            .gap_1p5()
                            .child(field_label("日志等宽字体", p))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(div().flex_1().child(crate::ui::pill_input_box(&m.log_font_input, false, p)))
                                    .child(crate::ui::pill_btn(
                                        "pick-log-font",
                                        "选择",
                                        None,
                                        crate::ui::PillBtnVariant::Secondary,
                                        false,
                                        false,
                                        p,
                                        cx.listener(|this, _, _, cx| {
                                            if let Some(sm) = &mut this.settings_modal {
                                                sm.font_picker_target =
                                                    if sm.font_picker_target == Some("log") {
                                                        None
                                                    } else {
                                                        Some("log")
                                                    };
                                            }
                                            cx.notify();
                                        }),
                                    )),
                            ),
                    )
                    .when_some(picker_target, |col, target| {
                        col.child(
                            v_flex()
                                .p_2p5()
                                .gap_2()
                                .rounded(p.r_sm)
                                .bg(p.bg_canvas)
                                .border_1()
                                .border_color(p.border)
                                .child(crate::ui::pill_input_box(&m.font_search_input, true, p))
                                .child(
                                    div()
                                        .id("font-list-scroll")
                                        .max_h(px(150.))
                                        .overflow_y_scrollbar()
                                        .child(v_flex().gap(px(2.)).children(
                                            matched_fonts.into_iter().enumerate().map(|(i, f)| {
                                                let f_val = f.clone();
                                                div()
                                                    .id(SharedString::from(format!("font-opt-{i}")))
                                                    .px_2()
                                                    .py_1()
                                                    .rounded(px(6.))
                                                    .text_xs()
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(p.bg_hover))
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            if let Some(sm) =
                                                                &mut this.settings_modal
                                                            {
                                                                if target == "ui" {
                                                                    sm.ui_font_input.update(
                                                                        cx,
                                                                        |inp, cx| {
                                                                            inp.set_value(
                                                                                f_val.clone(),
                                                                                window,
                                                                                cx,
                                                                            );
                                                                        },
                                                                    );
                                                                } else {
                                                                    sm.log_font_input.update(
                                                                        cx,
                                                                        |inp, cx| {
                                                                            inp.set_value(
                                                                                f_val.clone(),
                                                                                window,
                                                                                cx,
                                                                            );
                                                                        },
                                                                    );
                                                                }
                                                                sm.font_picker_target = None;
                                                            }
                                                            this.preview_settings_live(cx);
                                                            cx.notify();
                                                        },
                                                    ))
                                                    .child(f)
                                            }),
                                        )),
                                ),
                        )
                    }),
            )
            .child(
                v_flex()
                    .p_3p5()
                    .gap_3()
                    .rounded(p.r_md)
                    .bg(p.bg_surface)
                    .border_1()
                    .border_color(p.border)
                    .child(stepper_row(
                        "界面字号",
                        format!("{ui_size} px"),
                        "ui-sz",
                        p,
                        cx.listener(|this, _, _, cx| {
                            if let Some(sm) = &mut this.settings_modal {
                                sm.ui_size = sm.ui_size.saturating_sub(1).max(11);
                            }
                            this.preview_settings_live(cx);
                            cx.notify();
                        }),
                        cx.listener(|this, _, _, cx| {
                            if let Some(sm) = &mut this.settings_modal {
                                sm.ui_size = (sm.ui_size + 1).min(18);
                            }
                            this.preview_settings_live(cx);
                            cx.notify();
                        }),
                    ))
                    .child(div().h(px(1.)).bg(p.border))
                    .child(stepper_row(
                        "日志字号",
                        format!("{log_size} px"),
                        "log-sz",
                        p,
                        cx.listener(|this, _, _, cx| {
                            if let Some(sm) = &mut this.settings_modal {
                                sm.log_size = sm.log_size.saturating_sub(1).max(10);
                            }
                            this.preview_settings_live(cx);
                            cx.notify();
                        }),
                        cx.listener(|this, _, _, cx| {
                            if let Some(sm) = &mut this.settings_modal {
                                sm.log_size = (sm.log_size + 1).min(18);
                            }
                            this.preview_settings_live(cx);
                            cx.notify();
                        }),
                    ))
                    .child(div().h(px(1.)).bg(p.border))
                    .child(stepper_row(
                        "日志行高",
                        format!("{:.2}", line_h as f32 / 100.0),
                        "log-lh",
                        p,
                        cx.listener(|this, _, _, cx| {
                            if let Some(sm) = &mut this.settings_modal {
                                sm.log_line_height = sm.log_line_height.saturating_sub(10).max(125);
                            }
                            this.preview_settings_live(cx);
                            cx.notify();
                        }),
                        cx.listener(|this, _, _, cx| {
                            if let Some(sm) = &mut this.settings_modal {
                                sm.log_line_height = (sm.log_line_height + 10).min(200);
                            }
                            this.preview_settings_live(cx);
                            cx.notify();
                        }),
                    ))
                    .child(div().h(px(1.)).bg(p.border))
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).child("字体渲染"))
                            .child(
                                h_flex()
                                    .p(px(2.5))
                                    .gap(px(2.))
                                    .rounded(p.r_pill)
                                    .bg(p.bg_canvas)
                                    .border_1()
                                    .border_color(p.border)
                                    .child(seg_option(
                                        "tr-sub",
                                        "Subpixel",
                                        text_rendering.eq_ignore_ascii_case("subpixel"),
                                        p,
                                        cx.listener(|this, _, _, cx| {
                                            if let Some(sm) = &mut this.settings_modal {
                                                sm.text_rendering = "subpixel".into();
                                            }
                                            this.preview_settings_live(cx);
                                            cx.notify();
                                        }),
                                    ))
                                    .child(seg_option(
                                        "tr-gray",
                                        "Grayscale",
                                        !text_rendering.eq_ignore_ascii_case("subpixel"),
                                        p,
                                        cx.listener(|this, _, _, cx| {
                                            if let Some(sm) = &mut this.settings_modal {
                                                sm.text_rendering = "grayscale".into();
                                            }
                                            this.preview_settings_live(cx);
                                            cx.notify();
                                        }),
                                    )),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_settings_general(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(m) = &self.settings_modal else {
            return div().into_any_element();
        };
        let p = self.palette;
        let close_action = m.close_action.clone();
        let log_persist = m.log_persist;
        let crash_snapshot = m.crash_snapshot;
        let dir_str = data_dir().to_string_lossy().to_string();

        v_flex()
            .gap_4()
            .child(
                v_flex()
                    .p_3p5()
                    .gap_3()
                    .rounded(p.r_md)
                    .bg(p.bg_surface)
                    .border_1()
                    .border_color(p.border)
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).child("关闭窗口行为"))
                            .child(
                                h_flex()
                                    .p(px(2.5))
                                    .gap(px(2.))
                                    .rounded(p.r_pill)
                                    .bg(p.bg_canvas)
                                    .border_1()
                                    .border_color(p.border)
                                    .child(seg_option(
                                        "ca-min",
                                        "托盘常驻",
                                        close_action != "exit",
                                        p,
                                        cx.listener(|this, _, _, cx| {
                                            if let Some(sm) = &mut this.settings_modal {
                                                sm.close_action = "minimize".into();
                                            }
                                            cx.notify();
                                        }),
                                    ))
                                    .child(seg_option(
                                        "ca-exit",
                                        "直接退出",
                                        close_action == "exit",
                                        p,
                                        cx.listener(|this, _, _, cx| {
                                            if let Some(sm) = &mut this.settings_modal {
                                                sm.close_action = "exit".into();
                                            }
                                            cx.notify();
                                        }),
                                    )),
                            ),
                    )
                    .child(div().h(px(1.)).bg(p.border))
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).child("日志按天落盘"))
                            .child(
                                Switch::new("sw-log-persist")
                                    .checked(log_persist)
                                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                        if let Some(sm) = &mut this.settings_modal {
                                            sm.log_persist = *checked;
                                        }
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(div().h(px(1.)).bg(p.border))
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).child("崩溃自动快照"))
                            .child(
                                Switch::new("sw-crash-snap")
                                    .checked(crash_snapshot)
                                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                        if let Some(sm) = &mut this.settings_modal {
                                            sm.crash_snapshot = *checked;
                                        }
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .p_3p5()
                    .gap_3()
                    .rounded(p.r_md)
                    .bg(p.bg_surface)
                    .border_1()
                    .border_color(p.border)
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .gap_2()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(2.))
                                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).child("便携数据目录"))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(p.text_muted)
                                            .truncate()
                                            .child(dir_str.clone()),
                                    ),
                            )
                            .child(crate::ui::pill_btn(
                                "open-data-dir",
                                "打开目录",
                                None,
                                crate::ui::PillBtnVariant::Secondary,
                                true,
                                false,
                                p,
                                cx.listener(move |this, _, window, cx| {
                                    if let Err(e) = xon_core::process::open_dir_in_explorer(&dir_str) {
                                        this.notify_err(e, Some(window), cx);
                                    }
                                }),
                            )),
                    )
                    .child(div().h(px(1.)).bg(p.border))
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(div().text_xs().font_weight(FontWeight::MEDIUM).child("配置导入导出"))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(crate::ui::pill_btn(
                                        "set-import",
                                        "导入",
                                        None,
                                        crate::ui::PillBtnVariant::Secondary,
                                        true,
                                        false,
                                        p,
                                        cx.listener(|this, _, window, cx| {
                                            this.import_config_dialog(window, cx);
                                        }),
                                    ))
                                    .child(crate::ui::pill_btn(
                                        "set-export",
                                        "导出",
                                        None,
                                        crate::ui::PillBtnVariant::Secondary,
                                        true,
                                        false,
                                        p,
                                        cx.listener(|this, _, window, cx| {
                                            this.export_config_dialog(window, cx);
                                        }),
                                    )),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_settings_mcp(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let st = &self.mcp_status;
        let exe_dir = data_dir();
        let mcp_exe = exe_dir.join("xon-mcp.exe").to_string_lossy().replace('\\', "\\\\");
        let snippet = format!(
            "{{\n  \"mcpServers\": {{\n    \"xon\": {{\n      \"command\": \"{mcp_exe}\",\n      \"args\": []\n    }}\n  }}\n}}"
        );

        v_flex()
            .gap_4()
            .child(
                v_flex()
                    .p_3p5()
                    .gap_3()
                    .rounded(p.r_md)
                    .bg(p.bg_surface)
                    .border_1()
                    .border_color(p.border)
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(div().size(px(7.)).rounded_full().bg(if st.listening {
                                        p.success
                                    } else {
                                        p.text_subtle
                                    }))
                                    .child(div().text_xs().font_weight(FontWeight::MEDIUM).child("本机 MCP 命名管道")),
                            )
                            .child(
                                Switch::new("sw-mcp-enable")
                                    .checked(st.enabled)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_mcp_enabled(cx);
                                    })),
                            ),
                    )
                    .child(div().h(px(1.)).bg(p.border))
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.text_muted)
                                    .child(if st.allow_all {
                                        "全局允许".into()
                                    } else {
                                        format!("已授权 {} 条命令", st.authorized.len())
                                    }),
                            )
                            .child(crate::ui::pill_btn(
                                "open-grants-from-set",
                                "管理授权",
                                None,
                                crate::ui::PillBtnVariant::Secondary,
                                true,
                                false,
                                p,
                                cx.listener(|this, _, _, cx| {
                                    this.open_grants_modal(cx);
                                }),
                            )),
                    ),
            )
            .child(
                v_flex()
                    .p_3()
                    .gap_2()
                    .rounded(p.r_md)
                    .bg(p.bg_log)
                    .border_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.text)
                            .child(snippet.clone()),
                    )
                    .child(
                        h_flex().justify_end().child(crate::ui::pill_btn(
                            "copy-mcp-json",
                            "复制 JSON",
                            None,
                            crate::ui::PillBtnVariant::Secondary,
                            true,
                            false,
                            p,
                            cx.listener(move |this, _, window, cx| {
                                this.copy_text(snippet.clone(), "已复制 MCP 配置", Some(window), cx);
                            }),
                        )),
                    ),
            )
            .into_any_element()
    }
}

fn stepper_row(
    label: &'static str,
    value_text: String,
    id_prefix: &'static str,
    p: crate::theme::XonPalette,
    on_dec: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
    on_inc: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    h_flex()
        .justify_between()
        .items_center()
        .child(div().text_xs().font_weight(FontWeight::MEDIUM).child(label))
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(
                    Button::new(SharedString::from(format!("{id_prefix}-dec")))
                        .xsmall()
                        .secondary()
                        .icon(Icon::new(IconName::Minus))
                        .on_click(on_dec),
                )
                .child(
                    div()
                        .w(px(54.))
                        .text_center()
                        .text_xs()
                        .text_color(p.text)
                        .child(value_text),
                )
                .child(
                    Button::new(SharedString::from(format!("{id_prefix}-inc")))
                        .xsmall()
                        .secondary()
                        .icon(Icon::new(IconName::Plus))
                        .on_click(on_inc),
                ),
        )
}
