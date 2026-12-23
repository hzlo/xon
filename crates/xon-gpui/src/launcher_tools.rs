use base64::Engine as _;
use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::{Editor, Input, Textarea},
        scroll::ScrollableElement as _,
        v_flex,
    },
    ClipboardItem, Context, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled, Window,
    div, prelude::FluentBuilder as _, px, relative,
};
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use sha2::{Digest, Sha256};
use xon_core::{
    apps::generate_uuid,
    calc::{eval_expression, parse_column_stats},
    config::now_ms,
    json_tool::{
        escape_json_string, format_json, json_stats, minify_json, query_json_path,
        sort_json_keys, strip_json_comments, unescape_json_string,
    },
    translate::{ALL_ENGINES, LANG_OPTIONS, engine_label, lang_label},
};

use crate::launcher::{CalcLine, LauncherRoute, LauncherView};

const MAX_JSON_HISTORY: usize = 20;

impl LauncherView {
    // =========================================================================
    // 1. 计算器
    // =========================================================================
    pub(crate) fn commit_calc_line(&mut self, cx: &mut Context<Self>) {
        let raw = self.calc_expr.trim().to_string();
        if raw.is_empty() {
            return;
        }
        if let Some(stats) = parse_column_stats(&raw) {
            self.calc_history.push(CalcLine {
                expr: format!(
                    "列求和 ({} 项) · 均值 {} · 最小 {} · 最大 {}",
                    stats.count, stats.avg_formatted, stats.min_formatted, stats.max_formatted
                ),
                result: stats.sum_formatted.clone(),
                numeric: Some(stats.sum),
                is_error: false,
            });
        } else {
            let last_ans = self.calc_history.iter().rev().find_map(|l| l.numeric);
            match eval_expression(&raw, last_ans) {
                Ok(res) => {
                    self.calc_history.push(CalcLine {
                        expr: raw,
                        result: res.formatted,
                        numeric: Some(res.value),
                        is_error: false,
                    });
                }
                Err(err) => {
                    self.calc_history.push(CalcLine {
                        expr: raw,
                        result: err,
                        numeric: None,
                        is_error: true,
                    });
                }
            }
        }
        self.calc_expr.clear();
        self.calc_preview = None;
        self.pending_clear_calc_input = true;
        self.pending_clear_calc_flag(cx);
        cx.notify();
    }

    fn pending_clear_calc_flag(&mut self, cx: &mut Context<Self>) {
        // 复制最后一条成功结果? 不自动抢剪贴板，用户点击结果行即可复制
        if let Some(last) = self.calc_history.last() {
            if !last.is_error {
                self.set_toast(format!("= {}", last.result), cx);
            }
        }
    }

    pub(crate) fn render_calc_tool(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette(cx);
        let mono_font = cx.theme().mono_font_family.clone();
        let mono_px = self.mono_font_size(cx);

        v_flex()
            .flex_1()
            .min_h_0()
            .size_full()
            .child(
                div()
                    .id("calc-history-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(
                        v_flex()
                            .w_full()
                            .children(self.calc_history.iter().enumerate().map(|(idx, line)| {
                                let res_copy = line.result.clone();
                                let expr_text = line.expr.clone();
                                let is_err = line.is_error;
                                v_flex()
                                    .id(SharedString::from(format!("calc-row-{idx}")))
                                    .group(SharedString::from(format!("calc-row-{idx}")))
                                    .w_full()
                                    .px_4()
                                    .py_2p5()
                                    .gap_1()
                                    .border_b_1()
                                    .border_color(p.border)
                                    .bg(if idx % 2 == 0 {
                                        p.bg_canvas
                                    } else {
                                        p.bg_sidebar
                                    })
                                    .child(
                                        h_flex()
                                            .justify_between()
                                            .items_center()
                                            .child(
                                                div()
                                                    .font_family(mono_font.clone())
                                                    .text_size(px(mono_px + 2.0))
                                                    .text_color(p.text)
                                                    .child(expr_text),
                                            )
                                            .child(
                                                div()
                                                    .opacity(0.0)
                                                    .group_hover(
                                                        SharedString::from(format!("calc-row-{idx}")),
                                                        |s| s.opacity(1.0),
                                                    )
                                                    .child(
                                                        Button::new(SharedString::from(format!("calc-del-{idx}")))
                                                            .ghost()
                                                            .xsmall()
                                                            .icon(Icon::new(IconName::X))
                                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                                if idx < this.calc_history.len() {
                                                                    this.calc_history.remove(idx);
                                                                    cx.notify();
                                                                }
                                                            })),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .id(SharedString::from(format!("calc-res-{idx}")))
                                            .justify_end()
                                            .items_center()
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if !is_err {
                                                    cx.write_to_clipboard(ClipboardItem::new_string(res_copy.clone()));
                                                    this.set_toast(format!("已复制: {res_copy}"), cx);
                                                }
                                            }))
                                            .child(
                                                div()
                                                    .font_family(mono_font.clone())
                                                    .text_size(px(mono_px + 8.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(if is_err { p.error } else { p.text })
                                                    .child(format!("= {}", line.result)),
                                            ),
                                    )
                            }))
                            // 当前输入行（高亮条，对标图一）
                            .child(
                                v_flex()
                                    .w_full()
                                    .px_4()
                                    .py_3()
                                    .gap_1p5()
                                    .bg(p.bg_group)
                                    .border_b_1()
                                    .border_color(p.border_strong)
                                    .child(
                                        Input::new(&self.calc_input)
                                            .appearance(false)
                                            .cleanable(true),
                                    )
                                    .child(
                                        h_flex().justify_end().child(
                                            div()
                                                .font_family(mono_font.clone())
                                                .text_size(px(mono_px + 7.0))
                                                .text_color(match &self.calc_preview {
                                                    Some(Ok(_)) => p.accent,
                                                    Some(Err(_)) => p.error,
                                                    None => p.text_subtle,
                                                })
                                                .child(match &self.calc_preview {
                                                    Some(Ok(val)) => format!("= {val}"),
                                                    Some(Err(err)) => format!("= {err}"),
                                                    None => "= ".to_string(),
                                                }),
                                        ),
                                    ),
                            ),
                    ),
            )
            // 底部工具栏（清空 / 复制全部 / 保存 / 提示）
            .child(
                h_flex()
                    .flex_shrink_0()
                    .h(px(36.))
                    .px_3()
                    .border_t_1()
                    .border_color(p.border)
                    .bg(p.bg_header)
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.text_subtle)
                            .child("支持 + - * / ^ % () sqrt/abs/round/sin/cos/log、pi/e、ans 引用上一行结果"),
                    )
                    .child(
                        h_flex()
                            .gap_1p5()
                            .child(
                                Button::new("calc-clip-sum")
                                    .secondary()
                                    .xsmall()
                                    .icon(Icon::new(IconName::Calculator))
                                    .label("剪贴板列求和")
                                    .tooltip("直接读取剪贴板中从数据库或 Excel 复制的一列数字进行求和/均值/极值统计")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let Some(clip) = cx.read_from_clipboard().and_then(|c| c.text()) else {
                                            this.set_toast("剪贴板为空", cx);
                                            return;
                                        };
                                        if let Some(stats) = parse_column_stats(&clip) {
                                            this.calc_history.push(CalcLine {
                                                expr: format!(
                                                    "列求和 ({} 项) · 均值 {} · 最小 {} · 最大 {}",
                                                    stats.count, stats.avg_formatted, stats.min_formatted, stats.max_formatted
                                                ),
                                                result: stats.sum_formatted.clone(),
                                                numeric: Some(stats.sum),
                                                is_error: false,
                                            });
                                            cx.write_to_clipboard(ClipboardItem::new_string(stats.sum_formatted.clone()));
                                            this.set_toast(format!("已求和并复制: {}", stats.sum_formatted), cx);
                                            cx.notify();
                                        } else {
                                            this.set_toast("剪贴板内容不是有效的数字列", cx);
                                        }
                                    })),
                            )
                            .child(
                                Button::new("calc-clear")
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(IconName::Trash))
                                    .label("清空")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.calc_history.clear();
                                        this.calc_expr.clear();
                                        this.calc_preview = None;
                                        let ci = this.calc_input.clone();
                                        ci.update(cx, |s, cx| s.set_value("", window, cx));
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("calc-copy-all")
                                    .secondary()
                                    .xsmall()
                                    .icon(Icon::new(IconName::Copy))
                                    .label("复制稿纸")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let dump = this
                                            .calc_history
                                            .iter()
                                            .map(|l| format!("{} = {}", l.expr, l.result))
                                            .collect::<Vec<_>>()
                                            .join("\n");
                                        if !dump.is_empty() {
                                            cx.write_to_clipboard(ClipboardItem::new_string(dump));
                                            this.set_toast("已复制全部计算记录", cx);
                                        }
                                    })),
                            )
                            .child(
                                Button::new("calc-save")
                                    .secondary()
                                    .xsmall()
                                    .icon(Icon::new(IconName::Save))
                                    .label("保存")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let dump = this
                                            .calc_history
                                            .iter()
                                            .map(|l| format!("{} = {}", l.expr, l.result))
                                            .collect::<Vec<_>>()
                                            .join("\n");
                                        if dump.is_empty() {
                                            return;
                                        }
                                        let path = xon_core::config::data_dir()
                                            .join(format!("calc-{}.txt", now_ms() / 1000));
                                        match std::fs::write(&path, dump) {
                                            Ok(()) => this.set_toast(format!("已保存: {}", path.display()), cx),
                                            Err(e) => this.set_toast(format!("保存失败: {e}"), cx),
                                        }
                                    })),
                            ),
                    ),
            )
    }

    // =========================================================================
    // 2. 翻译（对标图二、三、四）
    // =========================================================================
    pub(crate) fn render_translate_tool(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette(cx);
        let mut enabled: Vec<String> = self
            .tr_cfg_draft
            .enabled_engines
            .iter()
            .filter(|id| ALL_ENGINES.iter().any(|(k, _)| *k == id.as_str()))
            .cloned()
            .collect();
        if enabled.is_empty() {
            enabled.push("google".into());
        }
        let active_engine = self.tr_engine.clone();
        let src_label = lang_label(&self.tr_source_lang);
        let dst_label = lang_label(&self.tr_target_lang);

        v_flex()
            .flex_1()
            .min_h_0()
            .size_full()
            .p_3()
            .gap_2p5()
            // 上方输入区
            .child(
                v_flex()
                    .flex_1()
                    .min_h(px(120.))
                    .rounded(px(8.))
                    .bg(p.bg_surface)
                    .border_1()
                    .border_color(p.border_strong)
                    .p_2()
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .child(
                                Textarea::new(&self.tr_input)
                                    .h(relative(1.0))
                                    .appearance(false),
                            ),
                    )
                    .child(
                        h_flex()
                            .justify_end()
                            .pt_1()
                            .text_xs()
                            .text_color(if self.tr_char_count > 5000 { p.error } else { p.text_subtle })
                            .child(format!("{} / 5000 字符", self.tr_char_count)),
                    ),
            )
            // 中间引擎切换 + 语言选择栏
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .flex_wrap()
                            .children(enabled.iter().map(|eng_id| {
                                let id_owned = eng_id.clone();
                                let is_cur = active_engine == *eng_id;
                                Button::new(SharedString::from(format!("tr-eng-{eng_id}")))
                                    .xsmall()
                                    .when(is_cur, |b| b.secondary())
                                    .when(!is_cur, |b| b.ghost())
                                    .label(engine_label(eng_id))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.tr_engine = id_owned.clone();
                                        this.trigger_translate(cx);
                                    }))
                            })),
                    )
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .flex_shrink_0()
                            .child(
                                Button::new("tr-lang-src")
                                    .ghost()
                                    .xsmall()
                                    .label(src_label)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let next = next_lang(&this.tr_source_lang, true);
                                        this.tr_source_lang = next.to_string();
                                        this.trigger_translate(cx);
                                    })),
                            )
                            .child(
                                Button::new("tr-lang-swap")
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(IconName::ArrowLeftRight))
                                    .tooltip("互换语言")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if this.tr_source_lang != "auto" {
                                            std::mem::swap(&mut this.tr_source_lang, &mut this.tr_target_lang);
                                        } else {
                                            this.tr_target_lang = if this.tr_target_lang == "zh-CN" {
                                                "en".into()
                                            } else {
                                                "zh-CN".into()
                                            };
                                        }
                                        this.trigger_translate(cx);
                                    })),
                            )
                            .child(
                                Button::new("tr-lang-dst")
                                    .secondary()
                                    .xsmall()
                                    .label(dst_label)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let next = next_lang(&this.tr_target_lang, false);
                                        this.tr_target_lang = next.to_string();
                                        this.trigger_translate(cx);
                                    })),
                            )
                            .child(
                                Button::new("tr-go")
                                    .primary()
                                    .xsmall()
                                    .disabled(self.tr_loading)
                                    .label(if self.tr_loading { "翻译中…" } else { "翻译" })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.trigger_translate(cx);
                                    })),
                            )
                            .child(
                                Button::new("tr-settings-btn")
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(IconName::Settings))
                                    .tooltip("翻译服务与密钥设置")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_route(LauncherRoute::TranslateSettings, window, cx);
                                    })),
                            ),
                    ),
            )
            // 错误提示条
            .when_some(self.tr_error.as_ref(), |col, err| {
                col.child(
                    div()
                        .px_2p5()
                        .py_1p5()
                        .rounded(px(6.))
                        .bg(p.error_soft)
                        .text_xs()
                        .text_color(p.error)
                        .child(err.clone()),
                )
            })
            // 下方结果区
            .child(
                v_flex()
                    .flex_1()
                    .min_h(px(120.))
                    .rounded(px(8.))
                    .bg(p.bg_group)
                    .border_1()
                    .border_color(p.border)
                    .p_2()
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .child(
                                Textarea::new(&self.tr_output)
                                    .h(relative(1.0))
                                    .appearance(false)
                                    .readonly(true),
                            ),
                    )
                    .child(
                        h_flex()
                            .pt_1p5()
                            .justify_between()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.text_subtle)
                                    .child(if self.tr_cfg_draft.auto_translate {
                                        "自动防抖翻译已开启 · 点击语言按钮切换语种"
                                    } else {
                                        "手动模式 · Ctrl+Enter 或点击翻译"
                                    }),
                            )
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .child(
                                        Button::new("tr-clear")
                                            .ghost()
                                            .xsmall()
                                            .icon(Icon::new(IconName::Trash))
                                            .label("清空")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                let i = this.tr_input.clone();
                                                let o = this.tr_output.clone();
                                                i.update(cx, |s, cx| s.set_value("", window, cx));
                                                o.update(cx, |s, cx| s.set_value("", window, cx));
                                                this.tr_char_count = 0;
                                                this.tr_error = None;
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("tr-copy")
                                            .secondary()
                                            .xsmall()
                                            .icon(Icon::new(IconName::Copy))
                                            .label("复制译文")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let val = this.tr_output.read(cx).value().to_string();
                                                if !val.is_empty() {
                                                    cx.write_to_clipboard(ClipboardItem::new_string(val));
                                                    this.set_toast("已复制译文", cx);
                                                }
                                            })),
                                    ),
                            ),
                    ),
            )
    }

    pub(crate) fn render_translate_settings(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette(cx);

        v_flex()
            .flex_1()
            .min_h_0()
            .size_full()
            .child(
                div()
                    .id("tr-cfg-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .p_4()
                    .child(
                        v_flex()
                            .gap_4()
                            // 启用引擎 & 行为
                            .child(
                                v_flex()
                                    .gap_2()
                                    .p_3()
                                    .rounded(px(8.))
                                    .bg(p.bg_group)
                                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(p.text).child("翻译服务与行为"))
                                    .child(
                                        h_flex()
                                            .gap_4()
                                            .flex_wrap()
                                            .children(ALL_ENGINES.iter().map(|(id, label)| {
                                                let eng_id = (*id).to_string();
                                                let checked = self.tr_cfg_draft.enabled_engines.iter().any(|e| e == id);
                                                Checkbox::new(SharedString::from(format!("tr-chk-{id}")))
                                                    .label(*label)
                                                    .checked(checked)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        if let Some(pos) = this.tr_cfg_draft.enabled_engines.iter().position(|e| e == &eng_id) {
                                                            if this.tr_cfg_draft.enabled_engines.len() > 1 {
                                                                this.tr_cfg_draft.enabled_engines.remove(pos);
                                                            }
                                                        } else {
                                                            this.tr_cfg_draft.enabled_engines.push(eng_id.clone());
                                                        }
                                                        cx.notify();
                                                    }))
                                            })),
                                    )
                                    .child(
                                        h_flex()
                                            .gap_4()
                                            .pt_1()
                                            .child(
                                                Checkbox::new("tr-auto-chk")
                                                    .label("输入文字后自动防抖翻译")
                                                    .checked(self.tr_cfg_draft.auto_translate)
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.tr_cfg_draft.auto_translate = !this.tr_cfg_draft.auto_translate;
                                                        cx.notify();
                                                    })),
                                            )
                                            .child(
                                                Checkbox::new("tr-strip-nl")
                                                    .label("自动去除原文换行（适合 PDF 粘贴）")
                                                    .checked(self.tr_cfg_draft.strip_newlines)
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.tr_cfg_draft.strip_newlines = !this.tr_cfg_draft.strip_newlines;
                                                        cx.notify();
                                                    })),
                                            ),
                                    ),
                            )
                            // 阿里翻译凭据
                            .child(
                                v_flex()
                                    .gap_2()
                                    .p_3()
                                    .rounded(px(8.))
                                    .bg(p.bg_group)
                                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(p.text).child("阿里翻译 (ACS3-HMAC-SHA256)"))
                                    .child(secret_row("AccessKey ID", Input::new(&self.tr_ali_id).small(), p.text_muted))
                                    .child(secret_row("AccessKey Secret", Input::new(&self.tr_ali_secret).small().mask_toggle(), p.text_muted)),
                            )
                            // OpenAI 兼容接口
                            .child(
                                v_flex()
                                    .gap_2()
                                    .p_3()
                                    .rounded(px(8.))
                                    .bg(p.bg_group)
                                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(p.text).child("AI / OpenAI 兼容翻译"))
                                    .child(secret_row("接口 Base URL", Input::new(&self.tr_openai_url).small(), p.text_muted))
                                    .child(secret_row("API Key", Input::new(&self.tr_openai_key).small().mask_toggle(), p.text_muted))
                                    .child(secret_row("模型名称", Input::new(&self.tr_openai_model).small(), p.text_muted)),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .h(px(42.))
                    .px_4()
                    .border_t_1()
                    .border_color(p.border)
                    .bg(p.bg_header)
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.text_subtle)
                            .child("密钥仅保存在本机数据目录 data.json 中，不会上传至任何第三方"),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("tr-cfg-cancel")
                                    .small()
                                    .secondary()
                                    .label("取消")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_route(LauncherRoute::Translate, window, cx);
                                    })),
                            )
                            .child(
                                Button::new("tr-cfg-save")
                                    .small()
                                    .primary()
                                    .label("保存配置")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.tr_cfg_draft.ali_access_key_id = this.tr_ali_id.read(cx).value().trim().to_string();
                                        this.tr_cfg_draft.ali_access_key_secret = this.tr_ali_secret.read(cx).value().trim().to_string();
                                        this.tr_cfg_draft.openai_base_url = this.tr_openai_url.read(cx).value().trim().to_string();
                                        this.tr_cfg_draft.openai_api_key = this.tr_openai_key.read(cx).value().trim().to_string();
                                        this.tr_cfg_draft.openai_model = this.tr_openai_model.read(cx).value().trim().to_string();
                                        let saved = this.tr_cfg_draft.clone();
                                        let _ = this.app.update(cx, |a, cx| {
                                            a.config.settings.translate = saved;
                                            a.persist_config(cx);
                                        });
                                        this.set_toast("翻译设置已保存", cx);
                                        this.open_route(LauncherRoute::Translate, window, cx);
                                    })),
                            ),
                    ),
            )
    }

    // =========================================================================
    // 3. JSON 工具（对标图五）
    // =========================================================================
    fn push_json_history(&mut self, text: &str) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.json_history.front().map(String::as_str) == Some(trimmed) {
            return;
        }
        self.json_history.push_front(trimmed.to_string());
        while self.json_history.len() > MAX_JSON_HISTORY {
            self.json_history.pop_back();
        }
    }

    pub(crate) fn format_current_json(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.apply_json_transform(
            window,
            cx,
            |s| format_json(s, 2).map_err(|e| e.message),
            "已格式化 (Shift+Alt+F)",
        );
    }

    pub(crate) fn minify_current_json(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.apply_json_transform(
            window,
            cx,
            |s| minify_json(s).map_err(|e| e.message),
            "已压缩为单行",
        );
    }

    pub(crate) fn save_current_json(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.current_json_tab() else {
            return;
        };
        let val = tab.editor.read(cx).value().to_string();
        if val.trim().is_empty() {
            return;
        }
        let path = xon_core::config::data_dir().join(format!("json-{}.json", now_ms() / 1000));
        match std::fs::write(&path, val) {
            Ok(()) => self.set_toast(format!("已保存: {}", path.display()), cx),
            Err(e) => self.set_toast(format!("保存失败: {e}"), cx),
        }
    }

    fn apply_json_transform(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&str) -> Result<String, String>,
        ok_toast: &str,
    ) {
        let Some(ed) = self.current_json_tab().map(|t| t.editor.clone()) else {
            return;
        };
        let raw = ed.read(cx).value().to_string();
        if raw.trim().is_empty() {
            return;
        }
        match f(&raw) {
            Ok(out) => {
                self.push_json_history(&raw);
                let (chars, lines) = json_stats(&out);
                if let Some(tab) = self.current_json_tab_mut() {
                    tab.chars = chars;
                    tab.lines = lines;
                    tab.error = None;
                }
                ed.update(cx, |s, cx| s.set_value(out, window, cx));
                self.set_toast(ok_toast, cx);
            }
            Err(err) => {
                if let Some(tab) = self.current_json_tab_mut() {
                    tab.error = Some(err);
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn run_json_query(&mut self, cx: &mut Context<Self>) {
        let Some((ed, qi)) = self
            .current_json_tab()
            .map(|t| (t.editor.clone(), t.query_input.clone()))
        else {
            return;
        };
        let raw = ed.read(cx).value().to_string();
        let query = qi.read(cx).value().to_string();
        match query_json_path(&raw, &query) {
            Ok(res) => {
                if let Some(tab) = self.current_json_tab_mut() {
                    tab.error = None;
                    tab.query_result = Some(res);
                }
            }
            Err(err) => {
                if let Some(tab) = self.current_json_tab_mut() {
                    tab.query_result = None;
                    tab.error = Some(err);
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn render_json_tool(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette(cx);
        let mono_font = cx.theme().mono_font_family.clone();
        let mono_px = self.mono_font_size(cx);
        let active_idx = self.active_json_tab;
        let cur_tab = self.current_json_tab();
        let cur_error = cur_tab.and_then(|t| t.error.clone());
        let cur_query_result = cur_tab.and_then(|t| t.query_result.clone());
        let cur_chars = cur_tab.map(|t| t.chars).unwrap_or(0);
        let cur_lines = cur_tab.map(|t| t.lines).unwrap_or(0);

        v_flex()
            .flex_1()
            .min_h_0()
            .size_full()
            // 标签页栏（对标图一，支持多 Tab 切换、新建 Ctrl+T、关闭 Ctrl+W）
            .child(
                h_flex()
                    .flex_shrink_0()
                    .h(px(30.))
                    .px_2()
                    .gap_1()
                    .items_center()
                    .bg(p.bg_sidebar)
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        Button::new("js-tab-add")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::Plus))
                            .tooltip("新建标签页 (Ctrl+T)")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.new_json_tab(None, window, cx);
                            })),
                    )
                    .child(
                        div()
                            .id("js-tabs-scroll")
                            .flex_1()
                            .min_w_0()
                            .overflow_x_scrollbar()
                            .child(
                                h_flex()
                                    .gap_1()
                                    .items_center()
                                    .children(self.json_tabs.iter().enumerate().map(|(idx, tab)| {
                                        let is_active = idx == active_idx;
                                        let title = tab.title.clone();
                                        h_flex()
                                            .id(SharedString::from(format!("js-tab-{idx}")))
                                            .px_2()
                                            .h(px(22.))
                                            .gap_1p5()
                                            .rounded(px(5.))
                                            .items_center()
                                            .flex_shrink_0()
                                            .cursor_pointer()
                                            .bg(if is_active {
                                                p.bg_selected
                                            } else {
                                                gpui_kit::transparent_black()
                                            })
                                            .hover(|s| s.bg(p.bg_hover))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.switch_json_tab(idx, window, cx);
                                            }))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(if is_active {
                                                        p.text
                                                    } else {
                                                        p.text_muted
                                                    })
                                                    .child(title),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!("js-tab-close-{idx}")))
                                                    .rounded(px(3.))
                                                    .px(px(2.))
                                                    .text_xs()
                                                    .text_color(p.text_subtle)
                                                    .hover(|s| s.bg(p.bg_surface).text_color(p.text))
                                                    .on_click(cx.listener(move |this, _, window, cx| {
                                                        cx.stop_propagation();
                                                        this.close_json_tab(idx, window, cx);
                                                    }))
                                                    .child("×"),
                                            )
                                    })),
                            ),
                    ),
            )
            // 顶部动作栏（对标图五）
            .child(
                h_flex()
                    .flex_shrink_0()
                    .px_2p5()
                    .py_1p5()
                    .gap_1()
                    .flex_wrap()
                    .items_center()
                    .border_b_1()
                    .border_color(p.border)
                    .bg(p.bg_header)
                    .child(
                        Button::new("js-copy")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::Copy))
                            .label("复制")
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(tab) = this.current_json_tab() {
                                    let val = tab.editor.read(cx).value().to_string();
                                    if !val.is_empty() {
                                        cx.write_to_clipboard(ClipboardItem::new_string(val));
                                        this.set_toast("已复制 JSON", cx);
                                    }
                                }
                            })),
                    )
                    .child(
                        Button::new("js-fmt")
                            .secondary()
                            .xsmall()
                            .icon(Icon::new(IconName::Braces))
                            .label("格式化")
                            .tooltip("格式化 JSON (Shift+Alt+F)")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.format_current_json(window, cx);
                            })),
                    )
                    .child(
                        Button::new("js-fold-all")
                            .ghost()
                            .xsmall()
                            .label("折叠")
                            .tooltip("折叠所有层级（也可点击行号旁箭头逐层展开/收缩）")
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(ed) = this.current_json_tab().map(|t| t.editor.clone()) {
                                    ed.update(cx, |s, cx| s.fold_all(cx));
                                }
                            })),
                    )
                    .child(
                        Button::new("js-unfold-all")
                            .ghost()
                            .xsmall()
                            .label("展开")
                            .tooltip("展开所有层级")
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(ed) = this.current_json_tab().map(|t| t.editor.clone()) {
                                    ed.update(cx, |s, cx| s.unfold_all(cx));
                                }
                            })),
                    )
                    .child(
                        Button::new("js-sort")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::ArrowDownAZ))
                            .label("字段排序")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.apply_json_transform(
                                    window,
                                    cx,
                                    |s| sort_json_keys(s).map_err(|e| e.message),
                                    "已按字段名排序",
                                );
                            })),
                    )
                    .child(
                        Button::new("js-minify")
                            .ghost()
                            .xsmall()
                            .label("压缩")
                            .tooltip("压缩为单行 (Ctrl+Shift+M)")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.minify_current_json(window, cx);
                            })),
                    )
                    .child(
                        Button::new("js-esc")
                            .ghost()
                            .xsmall()
                            .label("转义")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.apply_json_transform(
                                    window,
                                    cx,
                                    |s| Ok(escape_json_string(s)),
                                    "已转义",
                                );
                            })),
                    )
                    .child(
                        Button::new("js-unesc")
                            .ghost()
                            .xsmall()
                            .label("去除转义")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.apply_json_transform(window, cx, unescape_json_string, "已去除转义");
                            })),
                    )
                    .child(
                        Button::new("js-strip")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::Eraser))
                            .label("去除注释")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.apply_json_transform(
                                    window,
                                    cx,
                                    |s| {
                                        let stripped = strip_json_comments(s);
                                        Ok(format_json(&stripped, 2).unwrap_or(stripped))
                                    },
                                    "已去除注释与尾逗号",
                                );
                            })),
                    )
                    .child(
                        Button::new("js-save")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::Save))
                            .label("保存")
                            .tooltip("保存到文件 (Ctrl+S)")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.save_current_json(cx);
                            })),
                    )
                    .child(
                        Button::new("js-hist")
                            .xsmall()
                            .when(self.json_history_open, |b| b.secondary())
                            .when(!self.json_history_open, |b| b.ghost())
                            .icon(Icon::new(IconName::Clock))
                            .label(format!("历史 ({})", self.json_history.len()))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.json_history_open = !this.json_history_open;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("js-clear")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::Trash))
                            .label("清空")
                            .on_click(cx.listener(|this, _, window, cx| {
                                if let Some(ed) = this.current_json_tab().map(|t| t.editor.clone()) {
                                    let old = ed.read(cx).value().to_string();
                                    this.push_json_history(&old);
                                    ed.update(cx, |s, cx| s.set_value("", window, cx));
                                }
                                if let Some(tab) = this.current_json_tab_mut() {
                                    tab.chars = 0;
                                    tab.lines = 0;
                                    tab.error = None;
                                    tab.query_result = None;
                                }
                                cx.notify();
                            })),
                    ),
            )
            // 错误条
            .when_some(cur_error.as_ref(), |col, err| {
                col.child(
                    div()
                        .px_3()
                        .py_1p5()
                        .bg(p.error_soft)
                        .border_b_1()
                        .border_color(p.error)
                        .text_xs()
                        .text_color(p.error)
                        .child(err.clone()),
                )
            })
            // 编辑器 + 可选历史抽屉
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .when_some(cur_tab, |row, tab| {
                        row.child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .h_full()
                                .font_family(mono_font.clone())
                                .text_size(px(mono_px))
                                .child(
                                    Editor::new(&tab.editor)
                                        .h(relative(1.0))
                                        .appearance(false)
                                        .bordered(false),
                                ),
                        )
                    })
                    .when(self.json_history_open, |row| {
                        row.child(
                            v_flex()
                                .w(px(210.))
                                .h_full()
                                .flex_shrink_0()
                                .border_l_1()
                                .border_color(p.border)
                                .bg(p.bg_sidebar)
                                .child(
                                    div()
                                        .px_2p5()
                                        .py_1p5()
                                        .border_b_1()
                                        .border_color(p.border)
                                        .text_xs()
                                        .text_color(p.text_muted)
                                        .child("最近快照"),
                                )
                                .child(
                                    div()
                                        .id("js-hist-scroll")
                                        .flex_1()
                                        .min_h_0()
                                        .overflow_y_scrollbar()
                                        .p_1()
                                        .child(
                                            v_flex()
                                                .gap(px(2.))
                                                .children(self.json_history.iter().enumerate().map(|(idx, snap)| {
                                                    let preview: String = snap.lines().take(2).collect::<Vec<_>>().join(" ").chars().take(60).collect();
                                                    let snap_val = snap.clone();
                                                    div()
                                                        .id(SharedString::from(format!("js-h-{idx}")))
                                                        .p_2()
                                                        .rounded(px(5.))
                                                        .cursor_pointer()
                                                        .hover(|s| s.bg(p.bg_hover))
                                                        .on_click(cx.listener(move |this, _, window, cx| {
                                                            let (c, l) = json_stats(&snap_val);
                                                            if let Some(tab) = this.current_json_tab_mut() {
                                                                tab.chars = c;
                                                                tab.lines = l;
                                                                let ed = tab.editor.clone();
                                                                ed.update(cx, |s, cx| s.set_value(snap_val.clone(), window, cx));
                                                            }
                                                            this.json_history_open = false;
                                                            cx.notify();
                                                        }))
                                                        .text_xs()
                                                        .font_family(mono_font.clone())
                                                        .text_color(p.text_muted)
                                                        .child(preview)
                                                })),
                                        ),
                                ),
                        )
                    }),
            )
            // 查询结果预览栏
            .when_some(cur_query_result.as_ref(), |col, res| {
                let res_copy = res.clone();
                let res_apply = res.clone();
                col.child(
                    v_flex()
                        .max_h(px(150.))
                        .border_t_1()
                        .border_color(p.border_strong)
                        .bg(p.bg_group)
                        .child(
                            h_flex()
                                .px_3()
                                .py_1()
                                .justify_between()
                                .items_center()
                                .border_b_1()
                                .border_color(p.border)
                                .child(div().text_xs().text_color(p.accent).child("路径查询结果"))
                                .child(
                                    h_flex()
                                        .gap_1()
                                        .child(
                                            Button::new("js-q-copy")
                                                .ghost()
                                                .xsmall()
                                                .label("复制")
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.write_to_clipboard(ClipboardItem::new_string(res_copy.clone()));
                                                    this.set_toast("已复制查询结果", cx);
                                                })),
                                        )
                                        .child(
                                            Button::new("js-q-apply")
                                                .ghost()
                                                .xsmall()
                                                .label("替换到编辑器")
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    let (c, l) = json_stats(&res_apply);
                                                    if let Some(tab) = this.current_json_tab_mut() {
                                                        tab.chars = c;
                                                        tab.lines = l;
                                                        tab.query_result = None;
                                                        let ed = tab.editor.clone();
                                                        ed.update(cx, |s, cx| s.set_value(res_apply.clone(), window, cx));
                                                    }
                                                    cx.notify();
                                                })),
                                        )
                                        .child(
                                            Button::new("js-q-close")
                                                .ghost()
                                                .xsmall()
                                                .icon(Icon::new(IconName::X))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    if let Some(tab) = this.current_json_tab_mut() {
                                                        tab.query_result = None;
                                                    }
                                                    cx.notify();
                                                })),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .id("js-q-scroll")
                                .flex_1()
                                .min_h_0()
                                .p_2p5()
                                .overflow_y_scrollbar()
                                .font_family(mono_font.clone())
                                .text_xs()
                                .text_color(p.text)
                                .child(res.clone()),
                        ),
                )
            })
            // 底部查询框 + 状态栏（对标图五）
            .child(
                h_flex()
                    .flex_shrink_0()
                    .h(px(34.))
                    .px_3()
                    .gap_2()
                    .border_t_1()
                    .border_color(p.border)
                    .bg(p.bg_header)
                    .items_center()
                    .child(Icon::new(IconName::Search).small().text_color(p.text_subtle))
                    .when_some(cur_tab, |row, tab| {
                        row.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(&tab.query_input).appearance(false).cleanable(true)),
                        )
                    })
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.text_subtle)
                            .flex_shrink_0()
                            .child(format!("{cur_chars} 字符 · {cur_lines} 行")),
                    ),
            )
    }

    // =========================================================================
    // 4. 扩展实用工具：时间与编解码
    // =========================================================================
    pub(crate) fn render_dev_tools(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette(cx);
        let cur_ms = now_ms();
        let cur_sec = cur_ms / 1000;

        v_flex()
            .flex_1()
            .min_h_0()
            .size_full()
            .p_3()
            .gap_2p5()
            // 实时时间戳快捷条
            .child(
                h_flex()
                    .p_2p5()
                    .rounded(px(8.))
                    .bg(p.bg_group)
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_3()
                            .items_center()
                            .child(
                                Button::new("dev-ts-s")
                                    .secondary()
                                    .xsmall()
                                    .icon(Icon::new(IconName::Clock))
                                    .label(format!("秒: {cur_sec}"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let s = (now_ms() / 1000).to_string();
                                        cx.write_to_clipboard(ClipboardItem::new_string(s.clone()));
                                        this.set_toast(format!("已复制秒级时间戳: {s}"), cx);
                                    })),
                            )
                            .child(
                                Button::new("dev-ts-ms")
                                    .secondary()
                                    .xsmall()
                                    .label(format!("毫秒: {cur_ms}"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let s = now_ms().to_string();
                                        cx.write_to_clipboard(ClipboardItem::new_string(s.clone()));
                                        this.set_toast(format!("已复制毫秒时间戳: {s}"), cx);
                                    })),
                            ),
                    )
                    .child(
                        Button::new("dev-uuid")
                            .primary()
                            .xsmall()
                            .icon(Icon::new(IconName::Hash))
                            .label("生成 UUID")
                            .on_click(cx.listener(|this, _, window, cx| {
                                let id = generate_uuid();
                                cx.write_to_clipboard(ClipboardItem::new_string(id.clone()));
                                let out = this.dev_output.clone();
                                out.update(cx, |s, cx| s.set_value(id.clone(), window, cx));
                                this.dev_status = Some("已生成并复制 UUID v4".into());
                                cx.notify();
                            })),
                    ),
            )
            // 输入框
            .child(
                v_flex()
                    .flex_1()
                    .min_h(px(100.))
                    .rounded(px(8.))
                    .bg(p.bg_surface)
                    .border_1()
                    .border_color(p.border_strong)
                    .p_2()
                    .child(
                        Textarea::new(&self.dev_input)
                            .h(relative(1.0))
                            .appearance(false),
                    ),
            )
            // 转换动作栏
            .child(
                h_flex()
                    .gap_1p5()
                    .flex_wrap()
                    .child(dev_btn("dev-b64-enc", "Base64 编码", cx.listener(|this, _, window, cx| {
                        let raw = this.dev_input.read(cx).value().to_string();
                        let encoded = base64::engine::general_purpose::STANDARD.encode(raw.as_bytes());
                        this.set_dev_output(encoded, "已完成 Base64 编码", window, cx);
                    })))
                    .child(dev_btn("dev-b64-dec", "Base64 解码", cx.listener(|this, _, window, cx| {
                        let raw = this.dev_input.read(cx).value().trim().to_string();
                        match base64::engine::general_purpose::STANDARD.decode(raw.as_bytes()) {
                            Ok(bytes) => {
                                let decoded = String::from_utf8_lossy(&bytes).to_string();
                                this.set_dev_output(decoded, "已完成 Base64 解码", window, cx);
                            }
                            Err(e) => this.dev_status = Some(format!("Base64 解码失败: {e}")),
                        }
                        cx.notify();
                    })))
                    .child(dev_btn("dev-url-enc", "URL 编码", cx.listener(|this, _, window, cx| {
                        let raw = this.dev_input.read(cx).value().to_string();
                        let encoded = utf8_percent_encode(&raw, NON_ALPHANUMERIC).to_string();
                        this.set_dev_output(encoded, "已完成 URL 编码", window, cx);
                    })))
                    .child(dev_btn("dev-url-dec", "URL 解码", cx.listener(|this, _, window, cx| {
                        let raw = this.dev_input.read(cx).value().to_string();
                        let decoded = percent_decode_str(&raw).decode_utf8_lossy().to_string();
                        this.set_dev_output(decoded, "已完成 URL 解码", window, cx);
                    })))
                    .child(dev_btn("dev-sha256", "SHA256", cx.listener(|this, _, window, cx| {
                        let raw = this.dev_input.read(cx).value().to_string();
                        let digest = hex::encode(Sha256::digest(raw.as_bytes()));
                        this.set_dev_output(digest, "已计算 SHA256 摘要", window, cx);
                    })))
                    .child(dev_btn("dev-ts-fmt", "时间戳 -> UTC", cx.listener(|this, _, window, cx| {
                        let raw = this.dev_input.read(cx).value().trim().to_string();
                        if let Ok(n) = raw.parse::<u64>() {
                            let ms = if n > 10_000_000_000 { n } else { n.saturating_mul(1000) };
                            let text = format_utc_datetime(ms);
                            this.set_dev_output(text, "已转为 UTC 与本地参考时间", window, cx);
                        } else {
                            this.dev_status = Some("请输入纯数字时间戳（秒或毫秒）".into());
                            cx.notify();
                        }
                    }))),
            )
            // 结果框
            .child(
                v_flex()
                    .flex_1()
                    .min_h(px(100.))
                    .rounded(px(8.))
                    .bg(p.bg_group)
                    .border_1()
                    .border_color(p.border)
                    .p_2()
                    .child(
                        Textarea::new(&self.dev_output)
                            .h(relative(1.0))
                            .appearance(false)
                            .readonly(true),
                    )
                    .child(
                        h_flex()
                            .pt_1()
                            .justify_between()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.text_subtle)
                                    .child(self.dev_status.clone().unwrap_or_else(|| "点击上方按钮执行转换".into())),
                            )
                            .child(
                                Button::new("dev-copy-out")
                                    .secondary()
                                    .xsmall()
                                    .icon(Icon::new(IconName::Copy))
                                    .label("复制结果")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let val = this.dev_output.read(cx).value().to_string();
                                        if !val.is_empty() {
                                            cx.write_to_clipboard(ClipboardItem::new_string(val));
                                            this.set_toast("已复制结果", cx);
                                        }
                                    })),
                            ),
                    ),
            )
    }

    fn set_dev_output(&mut self, value: String, status: &str, window: &mut Window, cx: &mut Context<Self>) {
        let out = self.dev_output.clone();
        out.update(cx, |s, cx| s.set_value(value, window, cx));
        self.dev_status = Some(status.to_string());
        cx.notify();
    }

    // =========================================================================
    // 5. 外部分仓插件视图（stdin/stdout JSON 协议）
    // =========================================================================
    pub(crate) fn render_external_plugin(&self, plugin_id: &str, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette(cx);
        let manifest = self.external_plugins.iter().find(|pl| pl.id == plugin_id);
        let desc = manifest
            .map(|m| format!("v{} · {} ({})", m.version, m.description, m.entry))
            .unwrap_or_else(|| "插件未加载".into());

        v_flex()
            .flex_1()
            .min_h_0()
            .size_full()
            .child(
                h_flex()
                    .px_3()
                    .py_2()
                    .gap_2()
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.plugin_query_input).appearance(false).cleanable(true)),
                    )
                    .child(
                        Button::new("plug-run")
                            .primary()
                            .xsmall()
                            .disabled(self.plugin_loading)
                            .label(if self.plugin_loading { "执行中…" } else { "执行" })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.run_current_external_plugin(cx);
                            })),
                    ),
            )
            .when_some(self.plugin_error.as_ref(), |col, err| {
                col.child(
                    div()
                        .px_3()
                        .py_1p5()
                        .bg(p.error_soft)
                        .text_xs()
                        .text_color(p.error)
                        .child(err.clone()),
                )
            })
            .child(
                div()
                    .id("plug-body-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .p_3()
                    .child(if let Some(resp) = &self.plugin_response {
                        v_flex()
                            .gap_1p5()
                            .children(resp.items.iter().enumerate().map(|(idx, it)| {
                                let copy_target = if it.copy_text.is_empty() {
                                    if it.value.is_empty() { it.title.clone() } else { it.value.clone() }
                                } else {
                                    it.copy_text.clone()
                                };
                                h_flex()
                                    .id(SharedString::from(format!("plug-item-{idx}")))
                                    .px_2p5()
                                    .py_2()
                                    .rounded(px(6.))
                                    .bg(p.bg_group)
                                    .hover(|s| s.bg(p.bg_hover))
                                    .cursor_pointer()
                                    .justify_between()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(copy_target.clone()));
                                        this.set_toast("已复制结果", cx);
                                    }))
                                    .child(
                                        v_flex()
                                            .gap(px(2.))
                                            .child(div().text_sm().text_color(p.text).child(it.title.clone()))
                                            .when(!it.subtitle.is_empty(), |c| {
                                                c.child(div().text_xs().text_color(p.text_muted).child(it.subtitle.clone()))
                                            }),
                                    )
                                    .child(Icon::new(IconName::Copy).small().text_color(p.text_subtle))
                            }))
                            .when(!resp.text.is_empty(), |c| {
                                c.child(
                                    div()
                                        .p_3()
                                        .rounded(px(8.))
                                        .bg(p.bg_group)
                                        .text_xs()
                                        .text_color(p.text)
                                        .child(resp.text.clone()),
                                )
                            })
                            .into_any_element()
                    } else {
                        div()
                            .py_6()
                            .text_xs()
                            .text_color(p.text_subtle)
                            .child(format!("外部插件: {desc}\n输入内容后回车，通过 stdio JSON 协议调用。"))
                            .into_any_element()
                    }),
            )
    }
}

fn next_lang(current: &str, include_auto: bool) -> &'static str {
    let list: Vec<&str> = LANG_OPTIONS
        .iter()
        .map(|(k, _)| *k)
        .filter(|k| include_auto || *k != "auto")
        .collect();
    let idx = list.iter().position(|k| *k == current).unwrap_or(0);
    list[(idx + 1) % list.len()]
}

fn secret_row(label: &'static str, input: Input, label_color: gpui_kit::Hsla) -> impl IntoElement {
    h_flex()
        .gap_2()
        .items_center()
        .child(div().w(px(120.)).flex_shrink_0().text_xs().text_color(label_color).child(label))
        .child(div().flex_1().min_w_0().child(input))
}

fn dev_btn(
    id: &'static str,
    label: &'static str,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
) -> Button {
    Button::new(id).secondary().xsmall().label(label).on_click(on_click)
}

pub(crate) fn format_utc_datetime(ms: u64) -> String {
    let secs = ms / 1000;
    let millis = ms % 1000;
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let h = rem / 3600;
    let m = (rem % 3600) / 60;
    let s = rem % 60;
    let (y, mo, d) = civil_from_days(days);
    let local_secs = secs + 8 * 3600;
    let ldays = (local_secs / 86_400) as i64;
    let lrem = local_secs % 86_400;
    let (ly, lmo, ld) = civil_from_days(ldays);
    format!(
        "UTC:      {y:04}-{mo:02}-{d:02} {h:02}:{m:02}:{s:02}.{millis:03}\nUTC+8:    {ly:04}-{lmo:02}-{ld:02} {:02}:{:02}:{:02}.{millis:03}",
        lrem / 3600,
        (lrem % 3600) / 60,
        lrem % 60
    )
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}
