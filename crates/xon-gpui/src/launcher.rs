use std::collections::VecDeque;

use gpui_kit::{
    assets::IconName,
    base::InteractiveElementExt as _,
    component::{
        ActiveTheme as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{EditorState, Input, InputEvent, InputState, TextareaState},
        scroll::ScrollableElement as _,
        v_flex,
    },
    AppContext as _, Bounds, ClipboardItem, Context, Entity, FontWeight, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled, Subscription, WeakEntity, Window, WindowBounds, WindowControlArea, WindowOptions,
    TitlebarOptions, div, prelude::FluentBuilder as _, px, size,
};
use base64::Engine as _;
use xon_core::{
    all_projects,
    apps::{AppEntry, launch_app, scan_installed_apps},
    calc::{eval_expression, is_calc_expression, parse_column_stats},
    command_key,
    json_tool::{format_json, json_stats, strip_json_comments, unescape_json_string},
    plugin_host::{PluginManifest, PluginRequest, PluginResponse, invoke_external_plugin, scan_external_plugins},
    translate::{ALL_ENGINES, TranslateConfig, is_mostly_chinese, lang_label, translate_text},
};

use crate::{
    json_highlight::json_highlighter_factory,
    state::XonApp,
    theme::XonPalette,
    tray,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LauncherRoute {
    Home,
    Calc,
    Translate,
    TranslateSettings,
    Json,
    DevTools,
    ExternalPlugin(String),
}

#[derive(Clone)]
pub struct CalcLine {
    pub expr: String,
    pub result: String,
    pub numeric: Option<f64>,
    pub is_error: bool,
}

pub struct JsonTab {
    pub id: usize,
    pub title: String,
    pub editor: Entity<EditorState>,
    pub query_input: Entity<InputState>,
    pub error: Option<String>,
    pub query_result: Option<String>,
    pub chars: usize,
    pub lines: usize,
    pub _subs: Vec<Subscription>,
}

#[derive(Clone)]
pub enum LauncherItemKind {
    CopyDirect { value: String },
    OpenTool(LauncherRoute),
    OpenToolWithPayload { route: LauncherRoute, payload: String, target_lang: Option<&'static str> },
    RunCommand { key: String, project_id: String, command_id: String, is_running: bool },
    RunScenario { scenario_id: String },
    LaunchApp { target: String, args: String },
    OpenExternalPlugin { plugin_id: String },
}

#[derive(Clone)]
pub struct LauncherItem {
    pub title: String,
    pub subtitle: String,
    pub badge: &'static str,
    pub icon: IconName,
    pub kind: LauncherItemKind,
    pub score: i32,
}

pub struct LauncherView {
    pub(crate) app: WeakEntity<XonApp>,
    pub(crate) route: LauncherRoute,
    pub(crate) pending_open: Option<(LauncherRoute, Option<String>, Option<&'static str>)>,
    pub(crate) is_detached: bool,
    pub(crate) window_title: String,
    pub(crate) pinned: bool,
    pub(crate) toast: Option<String>,

    // Home search state
    pub(crate) search_input: Entity<InputState>,
    pub(crate) search_query: String,
    pub(crate) selected_idx: usize,
    pub(crate) results: Vec<LauncherItem>,
    pub(crate) installed_apps: Vec<AppEntry>,
    pub(crate) apps_loading: bool,
    pub(crate) external_plugins: Vec<PluginManifest>,

    // Calculator pad state
    pub(crate) calc_input: Entity<InputState>,
    pub(crate) calc_expr: String,
    pub(crate) calc_preview: Option<Result<String, String>>,
    pub(crate) calc_history: Vec<CalcLine>,
    pub(crate) pending_clear_calc_input: bool,

    // Translate state
    pub(crate) tr_input: Entity<TextareaState>,
    pub(crate) tr_output: Entity<TextareaState>,
    pub(crate) pending_tr_output: Option<String>,
    pub(crate) tr_engine: String,
    pub(crate) tr_source_lang: String,
    pub(crate) tr_target_lang: String,
    pub(crate) tr_loading: bool,
    pub(crate) tr_error: Option<String>,
    pub(crate) tr_seq: u64,
    pub(crate) tr_char_count: usize,
    // Translate settings inputs
    pub(crate) tr_cfg_draft: TranslateConfig,
    pub(crate) tr_ali_id: Entity<InputState>,
    pub(crate) tr_ali_secret: Entity<InputState>,
    pub(crate) tr_openai_url: Entity<InputState>,
    pub(crate) tr_openai_key: Entity<InputState>,
    pub(crate) tr_openai_model: Entity<InputState>,

    // JSON studio state (multi-tab + syntax highlighting)
    pub(crate) json_tabs: Vec<JsonTab>,
    pub(crate) active_json_tab: usize,
    pub(crate) next_json_tab_id: usize,
    pub(crate) json_highlight_dark: bool,
    pub(crate) json_history_open: bool,
    pub(crate) json_history: VecDeque<String>,

    // DevTools (timestamp / base64 / url / hash / uuid) state
    pub(crate) dev_input: Entity<TextareaState>,
    pub(crate) dev_output: Entity<TextareaState>,
    pub(crate) dev_status: Option<String>,

    // External plugin state
    pub(crate) plugin_query_input: Entity<InputState>,
    pub(crate) plugin_loading: bool,
    pub(crate) plugin_error: Option<String>,
    pub(crate) plugin_response: Option<PluginResponse>,

    pub(crate) _subscriptions: Vec<Subscription>,
}

impl LauncherView {
    pub fn new(app: WeakEntity<XonApp>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut initial_tr_cfg = app
            .read_with(cx, |a, _| a.config.settings.translate.clone())
            .unwrap_or_default();
        // 清理旧配置中已下线的引擎（例如 tencent）
        initial_tr_cfg
            .enabled_engines
            .retain(|id| ALL_ENGINES.iter().any(|(k, _)| *k == id));
        if initial_tr_cfg.enabled_engines.is_empty() {
            initial_tr_cfg.enabled_engines.push("google".into());
        }
        let default_engine = initial_tr_cfg
            .enabled_engines
            .first()
            .cloned()
            .unwrap_or_else(|| "google".into());
        let default_target = if initial_tr_cfg.target_lang.trim().is_empty() {
            "zh-CN".into()
        } else {
            initial_tr_cfg.target_lang.clone()
        };

        let search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("搜索应用、工作台命令、方案、算式或工具… (calc / tr / json / ts)")
        });
        let calc_input = cx.new(|cx| InputState::new(window, cx).placeholder("计算公式，如 (10+25)*0.8 或 ans*2"));
        let tr_input = cx.new(|cx| {
            TextareaState::new(window, cx).placeholder("输入要翻译的内容，Ctrl+Enter 或点击翻译")
        });
        let tr_output = cx.new(|cx| TextareaState::new(window, cx).placeholder("翻译结果"));

        let tr_ali_id = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(initial_tr_cfg.ali_access_key_id.clone())
                .placeholder("AccessKey ID")
        });
        let tr_ali_secret = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .default_value(initial_tr_cfg.ali_access_key_secret.clone())
                .placeholder("AccessKey Secret")
        });
        let tr_openai_url = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(initial_tr_cfg.openai_base_url.clone())
                .placeholder("如 https://api.openai.com/v1 或 http://localhost:11434/v1")
        });
        let tr_openai_key = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .default_value(initial_tr_cfg.openai_api_key.clone())
                .placeholder("API Key（本地 Ollama 可留空）")
        });
        let tr_openai_model = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(initial_tr_cfg.openai_model.clone())
                .placeholder("如 gpt-4o-mini / qwen-plus / deepseek-chat")
        });

        let initial_dark = app.read_with(cx, |a, _| a.dark_mode).unwrap_or(true);
        let first_tab = build_json_tab(1, "New Tab 1".into(), initial_dark, window, cx);

        let dev_input = cx.new(|cx| {
            TextareaState::new(window, cx).placeholder("输入时间戳 / 日期 / 待编解码文本…")
        });
        let dev_output = cx.new(|cx| TextareaState::new(window, cx).placeholder("转换结果"));

        let plugin_query_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("输入查询内容并回车执行插件…"));

        let s_search = cx.subscribe(&search_input, |this, input, ev: &InputEvent, cx| match ev {
            InputEvent::Change => {
                this.search_query = input.read(cx).value().to_string();
                this.selected_idx = 0;
                this.rebuild_results(cx);
                cx.notify();
            }
            InputEvent::PressEnter { .. } => {
                this.activate_selected(cx);
            }
            _ => {}
        });

        let s_calc = cx.subscribe(&calc_input, |this, input, ev: &InputEvent, cx| match ev {
            InputEvent::Change => {
                this.calc_expr = input.read(cx).value().to_string();
                let trimmed = this.calc_expr.trim();
                let last_ans = this.calc_history.iter().rev().find_map(|l| l.numeric);
                this.calc_preview = if trimmed.is_empty() {
                    None
                } else if let Some(stats) = parse_column_stats(trimmed) {
                    Some(Ok(format!("{} ({} 项求和)", stats.sum_formatted, stats.count)))
                } else {
                    Some(eval_expression(trimmed, last_ans).map(|r| r.formatted))
                };
                cx.notify();
            }
            InputEvent::PressEnter { .. } => {
                this.commit_calc_line(cx);
            }
            _ => {}
        });

        let s_tr = cx.subscribe(&tr_input, |this, input, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                let text = input.read(cx).value().to_string();
                this.tr_char_count = text.chars().count();
                if text.trim().is_empty() {
                    // 清空原文时同步取消在途请求并清空译文区与报错条
                    this.tr_seq = this.tr_seq.wrapping_add(1);
                    this.tr_loading = false;
                    this.tr_error = None;
                    this.pending_tr_output = Some(String::new());
                } else if this.tr_cfg_draft.auto_translate {
                    this.schedule_auto_translate(cx);
                }
                cx.notify();
            }
        });

        let s_plugin_q = cx.subscribe(&plugin_query_input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.run_current_external_plugin(cx);
            }
        });

        let mut view = Self {
            app,
            route: LauncherRoute::Home,
            pending_open: None,
            is_detached: false,
            window_title: "XON Launcher".into(),
            pinned: false,
            toast: None,
            search_input,
            search_query: String::new(),
            selected_idx: 0,
            results: Vec::new(),
            installed_apps: Vec::new(),
            apps_loading: true,
            external_plugins: Vec::new(),
            calc_input,
            calc_expr: String::new(),
            calc_preview: None,
            calc_history: Vec::new(),
            pending_clear_calc_input: false,
            tr_input,
            tr_output,
            pending_tr_output: None,
            tr_engine: default_engine,
            tr_source_lang: "auto".into(),
            tr_target_lang: default_target,
            tr_loading: false,
            tr_error: None,
            tr_seq: 0,
            tr_char_count: 0,
            tr_cfg_draft: initial_tr_cfg,
            tr_ali_id,
            tr_ali_secret,
            tr_openai_url,
            tr_openai_key,
            tr_openai_model,
            json_tabs: vec![first_tab],
            active_json_tab: 0,
            next_json_tab_id: 2,
            json_highlight_dark: initial_dark,
            json_history_open: false,
            json_history: VecDeque::new(),
            dev_input,
            dev_output,
            dev_status: None,
            plugin_query_input,
            plugin_loading: false,
            plugin_error: None,
            plugin_response: None,
            _subscriptions: vec![s_search, s_calc, s_tr, s_plugin_q],
        };

        view.rebuild_results(cx);
        view.refresh_apps_and_plugins(cx);
        view.focus_search(window, cx);

        // 仅在“时间与编解码”页面活跃时每秒刷新时间戳显示，其余视图零开销
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(1))
                .await;
            let on_devtools = this
                .read_with(cx, |v, _| v.route == LauncherRoute::DevTools)
                .unwrap_or(false);
            if on_devtools {
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            } else if this.upgrade().is_none() {
                break;
            }
        })
        .detach();

        view
    }

    pub fn new_json_tab(&mut self, initial: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.next_json_tab_id;
        self.next_json_tab_id += 1;
        let title = format!("New Tab {id}");
        let dark = self.app.read_with(cx, |a, _| a.dark_mode).unwrap_or(true);
        let mut tab = build_json_tab(id, title, dark, window, cx);
        if let Some(raw) = initial {
            let (c, l) = json_stats(&raw);
            tab.chars = c;
            tab.lines = l;
            let ed = tab.editor.clone();
            ed.update(cx, |s, cx| s.set_value(raw, window, cx));
        }
        let ed_focus = tab.editor.clone();
        self.json_tabs.push(tab);
        self.active_json_tab = self.json_tabs.len() - 1;
        ed_focus.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    pub fn close_json_tab(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.json_tabs.len() <= 1 {
            // 至少保留一个空标签页
            if let Some(tab) = self.json_tabs.get_mut(0) {
                tab.error = None;
                tab.query_result = None;
                tab.chars = 0;
                tab.lines = 0;
                let ed = tab.editor.clone();
                ed.update(cx, |s, cx| s.set_value("", window, cx));
                ed.update(cx, |s, cx| s.focus(window, cx));
            }
            cx.notify();
            return;
        }
        if idx < self.json_tabs.len() {
            self.json_tabs.remove(idx);
            if self.active_json_tab >= self.json_tabs.len() {
                self.active_json_tab = self.json_tabs.len() - 1;
            }
            if let Some(tab) = self.json_tabs.get(self.active_json_tab) {
                let ed = tab.editor.clone();
                ed.update(cx, |s, cx| s.focus(window, cx));
            }
            cx.notify();
        }
    }

    pub fn switch_json_tab(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        if idx < self.json_tabs.len() {
            self.active_json_tab = idx;
            let ed = self.json_tabs[idx].editor.clone();
            ed.update(cx, |s, cx| s.focus(window, cx));
            cx.notify();
        }
    }

    pub fn current_json_tab(&self) -> Option<&JsonTab> {
        self.json_tabs.get(self.active_json_tab)
    }

    pub fn current_json_tab_mut(&mut self) -> Option<&mut JsonTab> {
        self.json_tabs.get_mut(self.active_json_tab)
    }

    pub fn palette(&self, cx: &Context<Self>) -> XonPalette {
        self.app
            .read_with(cx, |a, _| a.palette)
            .unwrap_or_else(|_| XonPalette::dark("#3B9AF6"))
    }

    pub fn ui_font_size(&self, cx: &Context<Self>) -> f32 {
        self.app
            .read_with(cx, |a, _| a.config.settings.ui_font_size.clamp(11, 18) as f32)
            .unwrap_or(13.0)
    }

    pub fn mono_font_size(&self, cx: &Context<Self>) -> f32 {
        self.app
            .read_with(cx, |a, _| a.config.settings.log_font_size.clamp(10, 18) as f32)
            .unwrap_or(12.0)
    }

    pub fn set_toast(&mut self, msg: impl Into<String>, cx: &mut Context<Self>) {
        let text = msg.into();
        self.toast = Some(text.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(1800))
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.toast.as_deref() == Some(text.as_str()) {
                    view.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.search_input.clone();
        input.update(cx, |st, cx| st.focus(window, cx));
    }

    pub fn on_summon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.route = LauncherRoute::Home;
        self.search_query.clear();
        self.selected_idx = 0;
        let input = self.search_input.clone();
        input.update(cx, |st, cx| {
            st.set_value("", window, cx);
            st.focus(window, cx);
        });
        self.rebuild_results(cx);
        cx.notify();
    }

    pub fn refresh_apps_and_plugins(&mut self, cx: &mut Context<Self>) {
        self.apps_loading = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (apps, plugins) = cx
                .background_executor()
                .spawn(async move { (scan_installed_apps(), scan_external_plugins()) })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.installed_apps = apps;
                view.external_plugins = plugins;
                view.apps_loading = false;
                view.rebuild_results(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_route(&mut self, route: LauncherRoute, window: &mut Window, cx: &mut Context<Self>) {
        self.open_route_with_payload(route, None, None, window, cx);
    }

    pub fn open_route_with_payload(
        &mut self,
        route: LauncherRoute,
        payload: Option<String>,
        target_lang: Option<&'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.route = route.clone();
        match route {
            LauncherRoute::Home => {
                self.search_query = self.search_input.read(cx).value().to_string();
                self.rebuild_results(cx);
                self.focus_search(window, cx);
            }
            LauncherRoute::Calc => {
                let c = self.calc_input.clone();
                if let Some(expr) = payload {
                    if let Some(stats) = parse_column_stats(&expr) {
                        self.calc_history.push(CalcLine {
                            expr: format!(
                                "列求和 ({} 项) · 均值 {} · 最小 {} · 最大 {}",
                                stats.count, stats.avg_formatted, stats.min_formatted, stats.max_formatted
                            ),
                            result: stats.sum_formatted.clone(),
                            numeric: Some(stats.sum),
                            is_error: false,
                        });
                        c.update(cx, |st, cx| st.focus(window, cx));
                    } else {
                        self.calc_expr = expr.clone();
                        let last_ans = self.calc_history.iter().rev().find_map(|l| l.numeric);
                        self.calc_preview = Some(eval_expression(&expr, last_ans).map(|r| r.formatted));
                        c.update(cx, |st, cx| {
                            st.set_value(expr, window, cx);
                            st.focus(window, cx);
                        });
                    }
                } else {
                    c.update(cx, |st, cx| st.focus(window, cx));
                }
            }
            LauncherRoute::Translate => {
                if !self.tr_cfg_draft.enabled_engines.contains(&self.tr_engine) {
                    self.tr_engine = self
                        .tr_cfg_draft
                        .enabled_engines
                        .first()
                        .cloned()
                        .unwrap_or_else(|| "google".into());
                }
                if let Some(lang) = target_lang {
                    self.tr_source_lang = "auto".into();
                    self.tr_target_lang = lang.to_string();
                }
                let t = self.tr_input.clone();
                if let Some(text) = payload {
                    self.tr_char_count = text.chars().count();
                    t.update(cx, |st, cx| {
                        st.set_value(text, window, cx);
                        st.focus(window, cx);
                    });
                    self.trigger_translate(cx);
                } else {
                    t.update(cx, |st, cx| st.focus(window, cx));
                }
            }
            LauncherRoute::TranslateSettings => {
                if let Ok(mut cfg) = self.app.read_with(cx, |a, _| a.config.settings.translate.clone()) {
                    cfg.enabled_engines
                        .retain(|id| ALL_ENGINES.iter().any(|(k, _)| *k == id));
                    if cfg.enabled_engines.is_empty() {
                        cfg.enabled_engines.push("google".into());
                    }
                    self.tr_cfg_draft = cfg.clone();
                    self.tr_ali_id.update(cx, |s, cx| s.set_value(cfg.ali_access_key_id, window, cx));
                    self.tr_ali_secret.update(cx, |s, cx| s.set_value(cfg.ali_access_key_secret, window, cx));
                    self.tr_openai_url.update(cx, |s, cx| s.set_value(cfg.openai_base_url, window, cx));
                    self.tr_openai_key.update(cx, |s, cx| s.set_value(cfg.openai_api_key, window, cx));
                    self.tr_openai_model.update(cx, |s, cx| s.set_value(cfg.openai_model, window, cx));
                }
            }
            LauncherRoute::Json => {
                if self.json_tabs.is_empty() {
                    let dark = self.app.read_with(cx, |a, _| a.dark_mode).unwrap_or(true);
                    let id = self.next_json_tab_id;
                    self.next_json_tab_id += 1;
                    self.json_tabs.push(build_json_tab(id, format!("New Tab {id}"), dark, window, cx));
                    self.active_json_tab = 0;
                }
                let cur_empty = self
                    .current_json_tab()
                    .map(|t| t.editor.read(cx).value().trim().is_empty())
                    .unwrap_or(true);
                let incoming = payload.filter(|p| !p.trim().is_empty()).or_else(|| {
                    if cur_empty {
                        cx.read_from_clipboard()
                            .and_then(|c| c.text())
                            .filter(|t| looks_like_json(t.trim()) || looks_like_escaped_json(t.trim()))
                    } else {
                        None
                    }
                });
                if let Some(raw) = incoming {
                    let prepared = prepare_json_for_editor(raw.trim());
                    if cur_empty {
                        if let Some(tab) = self.current_json_tab_mut() {
                            let (chars, lines) = json_stats(&prepared);
                            tab.chars = chars;
                            tab.lines = lines;
                            tab.error = None;
                            tab.query_result = None;
                            let ed = tab.editor.clone();
                            ed.update(cx, |s, cx| {
                                s.set_value(prepared, window, cx);
                                s.focus(window, cx);
                            });
                        }
                    } else {
                        self.new_json_tab(Some(prepared), window, cx);
                    }
                } else if let Some(tab) = self.current_json_tab() {
                    let ed = tab.editor.clone();
                    ed.update(cx, |s, cx| s.focus(window, cx));
                }
            }
            LauncherRoute::DevTools => {
                let d = self.dev_input.clone();
                if let Some(text) = payload {
                    let trimmed = text.trim();
                    if let Some((_, formatted)) = parse_timestamp_query(trimmed) {
                        let out = self.dev_output.clone();
                        out.update(cx, |s, cx| s.set_value(formatted, window, cx));
                        self.dev_status = Some("已自动解析时间戳".into());
                    } else if looks_like_url_encoded(trimmed) {
                        let decoded = percent_encoding::percent_decode_str(trimmed)
                            .decode_utf8_lossy()
                            .to_string();
                        let out = self.dev_output.clone();
                        out.update(cx, |s, cx| s.set_value(decoded, window, cx));
                        self.dev_status = Some("已自动执行 URL 解码".into());
                    } else if let Some(decoded) = try_decode_base64_utf8(trimmed) {
                        let out = self.dev_output.clone();
                        out.update(cx, |s, cx| s.set_value(decoded, window, cx));
                        self.dev_status = Some("已自动执行 Base64 解码".into());
                    }
                    d.update(cx, |st, cx| {
                        st.set_value(text, window, cx);
                        st.focus(window, cx);
                    });
                } else {
                    d.update(cx, |st, cx| st.focus(window, cx));
                }
            }
            LauncherRoute::ExternalPlugin(_) => {
                self.plugin_response = None;
                self.plugin_error = None;
                let pq = self.plugin_query_input.clone();
                pq.update(cx, |st, cx| st.focus(window, cx));
            }
        }
        cx.notify();
    }

    pub fn rebuild_results(&mut self, cx: &Context<Self>) {
        let q_raw = self.search_query.trim().to_string();
        let q = q_raw.to_ascii_lowercase();
        let mut items: Vec<LauncherItem> = Vec::new();

        // 1. 智能意图识别（直出结果 & 自动带入工具）
        let is_calc = is_calc_expression(&q_raw);
        let col_stats = if !is_calc { parse_column_stats(&q_raw) } else { None };
        let is_json = looks_like_json(&q_raw);
        let is_escaped_json = !is_json && looks_like_escaped_json(&q_raw);
        let is_ts = parse_timestamp_query(&q_raw);
        let is_url_enc = looks_like_url_encoded(&q_raw);
        let is_b64 = !is_json && !is_calc && col_stats.is_none() && is_ts.is_none() && try_decode_base64_utf8(&q_raw).is_some();

        if let Some(stats) = &col_stats {
            items.push(LauncherItem {
                title: format!("求和 = {}", stats.sum_formatted),
                subtitle: format!(
                    "共 {} 项 · 均值 {} · 最小 {} · 最大 {}（回车复制总和）",
                    stats.count, stats.avg_formatted, stats.min_formatted, stats.max_formatted
                ),
                badge: "计算",
                icon: IconName::Calculator,
                kind: LauncherItemKind::CopyDirect {
                    value: stats.sum_formatted.clone(),
                },
                score: 1210,
            });
            items.push(LauncherItem {
                title: "在计算器中展开统计".into(),
                subtitle: format!("带入当前 {} 条数值记录到计算器", stats.count),
                badge: "智能推荐",
                icon: IconName::Calculator,
                kind: LauncherItemKind::OpenToolWithPayload {
                    route: LauncherRoute::Calc,
                    payload: q_raw.clone(),
                    target_lang: None,
                },
                score: 910,
            });
        }

        if is_calc {
            if let Ok(res) = eval_expression(&q_raw, None) {
                items.push(LauncherItem {
                    title: format!("= {}", res.formatted),
                    subtitle: format!("计算: {q_raw}（回车复制结果）"),
                    badge: "计算",
                    icon: IconName::Calculator,
                    kind: LauncherItemKind::CopyDirect {
                        value: res.formatted,
                    },
                    score: 1200,
                });
                items.push(LauncherItem {
                    title: "在计算器中打开".into(),
                    subtitle: format!("带入表达式「{q_raw}」继续多行演算"),
                    badge: "智能推荐",
                    icon: IconName::Calculator,
                    kind: LauncherItemKind::OpenToolWithPayload {
                        route: LauncherRoute::Calc,
                        payload: q_raw.clone(),
                        target_lang: None,
                    },
                    score: 900,
                });
            }
        }

        if is_json || is_escaped_json {
            let char_count = q_raw.chars().count();
            let valid = if is_json {
                serde_json::from_str::<serde_json::Value>(&q_raw).is_ok()
            } else {
                true
            };
            let sub = if is_escaped_json {
                format!("检测到转义 JSON（{char_count} 字符），回车自动去转义并格式化")
            } else if valid {
                format!("检测到 JSON（{char_count} 字符），回车带入并自动格式化")
            } else {
                format!("疑似 JSON / JSONC（{char_count} 字符），回车带入排查或去注释")
            };
            items.push(LauncherItem {
                title: "用 JSON 工具打开".into(),
                subtitle: sub,
                badge: "智能推荐",
                icon: IconName::Braces,
                kind: LauncherItemKind::OpenToolWithPayload {
                    route: LauncherRoute::Json,
                    payload: q_raw.clone(),
                    target_lang: None,
                },
                score: 1180,
            });
        }

        if let Some((_ms, formatted_dt)) = &is_ts {
            let first_line = formatted_dt
                .lines()
                .nth(1)
                .or_else(|| formatted_dt.lines().next())
                .unwrap_or(formatted_dt)
                .to_string();
            items.push(LauncherItem {
                title: first_line.clone(),
                subtitle: format!("时间戳 {q_raw}（回车复制时间）"),
                badge: "时间",
                icon: IconName::Clock,
                kind: LauncherItemKind::CopyDirect {
                    value: first_line,
                },
                score: 1160,
            });
            items.push(LauncherItem {
                title: "在时间与编解码中打开".into(),
                subtitle: "带入当前时间戳进行更多转换".into(),
                badge: "智能推荐",
                icon: IconName::Clock,
                kind: LauncherItemKind::OpenToolWithPayload {
                    route: LauncherRoute::DevTools,
                    payload: q_raw.clone(),
                    target_lang: None,
                },
                score: 880,
            });
        }

        if is_url_enc {
            let decoded = percent_encoding::percent_decode_str(&q_raw)
                .decode_utf8_lossy()
                .to_string();
            let preview: String = decoded.chars().take(72).collect();
            items.push(LauncherItem {
                title: "URL 解码".into(),
                subtitle: format!("预览: {preview}（回车进入工具）"),
                badge: "智能推荐",
                icon: IconName::Clock,
                kind: LauncherItemKind::OpenToolWithPayload {
                    route: LauncherRoute::DevTools,
                    payload: q_raw.clone(),
                    target_lang: None,
                },
                score: 1120,
            });
        } else if is_b64 {
            if let Some(decoded) = try_decode_base64_utf8(&q_raw) {
                let preview: String = decoded.chars().take(72).collect();
                items.push(LauncherItem {
                    title: "Base64 解码".into(),
                    subtitle: format!("预览: {preview}（回车进入工具）"),
                    badge: "智能推荐",
                    icon: IconName::Clock,
                    kind: LauncherItemKind::OpenToolWithPayload {
                        route: LauncherRoute::DevTools,
                        payload: q_raw.clone(),
                        target_lang: None,
                    },
                    score: 1080,
                });
            }
        }

        if !is_calc && !is_json && !is_escaped_json && is_ts.is_none() && !is_url_enc {
            if let Some((target_lang, base_score)) = detect_translate_intent(&q_raw) {
                let preview: String = q_raw.chars().take(50).collect();
                let suffix = if q_raw.chars().count() > 50 { "…" } else { "" };
                items.push(LauncherItem {
                    title: format!("翻译：{preview}{suffix}"),
                    subtitle: format!("回车自动翻译为{}", lang_label(target_lang)),
                    badge: "智能推荐",
                    icon: IconName::Languages,
                    kind: LauncherItemKind::OpenToolWithPayload {
                        route: LauncherRoute::Translate,
                        payload: q_raw.clone(),
                        target_lang: Some(target_lang),
                    },
                    score: base_score,
                });
            }
        }

        // 2. 内置效率工具
        let builtins: &[(&str, &str, &str, LauncherRoute, IconName)] = &[
            ("计算器", "多行公式草稿、支持变量 ans 与常用函数", "calc js jisuan 计算 稿纸 数学", LauncherRoute::Calc, IconName::Calculator),
            ("翻译", "谷歌 / 阿里 / 腾讯 / AI 多引擎互译", "tr fy fanyi translate 翻译", LauncherRoute::Translate, IconName::Languages),
            ("JSON 工具", "格式化、字段排序、压缩、转义、去注释、路径查询", "json format pretty minify 格式化", LauncherRoute::Json, IconName::Braces),
            ("时间与编解码", "时间戳转换、Base64、URL 编码、SHA256、UUID", "ts time timestamp base64 b64 url hash sha256 uuid 时间 编码", LauncherRoute::DevTools, IconName::Clock),
        ];
        for (title, sub, kw, route, icon) in builtins {
            let score = if q.is_empty() {
                500
            } else {
                match_score(&q, title, kw)
            };
            if q.is_empty() || score > 0 {
                items.push(LauncherItem {
                    title: (*title).to_string(),
                    subtitle: (*sub).to_string(),
                    badge: "工具",
                    icon: *icon,
                    kind: LauncherItemKind::OpenTool(route.clone()),
                    score: if q.is_empty() { 500 } else { score + 220 },
                });
            }
        }

        // 3. 外部分仓插件
        for plug in &self.external_plugins {
            let kw = format!("{} {}", plug.description, plug.keywords.join(" "));
            let score = if q.is_empty() {
                410
            } else {
                match_score(&q, &plug.name, &kw)
            };
            if q.is_empty() || score > 0 {
                items.push(LauncherItem {
                    title: plug.name.clone(),
                    subtitle: if plug.description.is_empty() {
                        format!("v{} · {}", plug.version, plug.entry)
                    } else {
                        plug.description.clone()
                    },
                    badge: "插件",
                    icon: IconName::Plug,
                    kind: LauncherItemKind::OpenExternalPlugin {
                        plugin_id: plug.id.clone(),
                    },
                    score: if q.is_empty() { 410 } else { score + 180 },
                });
            }
        }

        // 4. 工作台命令与运行方案
        if let Ok((cmd_items, scen_items)) = self.app.read_with(cx, |a, _| {
            let mut cmds = Vec::new();
            for proj in all_projects(&a.config) {
                for cmd in &proj.commands {
                    let key = command_key(&proj.id, &cmd.id);
                    let is_running = a.running_by_key.contains_key(&key);
                    let title = format!("{} / {}", proj.name, cmd.name);
                    let sub = if is_running {
                        format!("运行中 · {}（回车停止）", cmd.cmd)
                    } else {
                        format!("{}（回车启动）", cmd.cmd)
                    };
                    let kw = format!("{} {} {}", proj.name, cmd.name, cmd.cmd);
                    cmds.push((key, proj.id.clone(), cmd.id.clone(), is_running, title, sub, kw));
                }
            }
            let mut scens = Vec::new();
            for s in &a.config.scenarios {
                scens.push((s.id.clone(), s.name.clone(), s.items.len()));
            }
            (cmds, scens)
        }) {
            for (key, pid, cid, running, title, sub, kw) in cmd_items {
                let score = if q.is_empty() {
                    if running { 390 } else { 0 }
                } else {
                    match_score(&q, &title, &kw)
                };
                if score > 0 {
                    items.push(LauncherItem {
                        title,
                        subtitle: sub,
                        badge: if running { "运行中" } else { "命令" },
                        icon: if running { IconName::Square } else { IconName::Play },
                        kind: LauncherItemKind::RunCommand {
                            key,
                            project_id: pid,
                            command_id: cid,
                            is_running: running,
                        },
                        score: if q.is_empty() { 390 } else { score + if running { 160 } else { 120 } },
                    });
                }
            }
            for (sid, sname, count) in scen_items {
                let score = if q.is_empty() {
                    0
                } else {
                    match_score(&q, &sname, "方案 scenario 启动")
                };
                if score > 0 {
                    items.push(LauncherItem {
                        title: sname,
                        subtitle: format!("运行方案 · 包含 {count} 条命令"),
                        badge: "方案",
                        icon: IconName::Layers,
                        kind: LauncherItemKind::RunScenario { scenario_id: sid },
                        score: score + 110,
                    });
                }
            }
        }

        // 5. 本地已安装应用（应用启动器）
        let app_limit = if q.is_empty() { 8 } else { 24 };
        let mut matched_apps = 0usize;
        for app_entry in &self.installed_apps {
            let score = if q.is_empty() {
                if app_entry.launch_count > 0 {
                    300 + (app_entry.launch_count.min(50) as i32)
                } else {
                    200
                }
            } else {
                match_score(&q, &app_entry.name, &format!("{} {}", app_entry.subtitle, app_entry.target))
            };
            if score > 0 {
                let boost = (app_entry.launch_count.min(30) as i32) * 2;
                items.push(LauncherItem {
                    title: app_entry.name.clone(),
                    subtitle: app_entry.subtitle.clone(),
                    badge: "应用",
                    icon: IconName::AppWindow,
                    kind: LauncherItemKind::LaunchApp {
                        target: app_entry.target.clone(),
                        args: app_entry.args.clone(),
                    },
                    score: score + boost,
                });
                matched_apps += 1;
                if matched_apps >= app_limit && q.is_empty() {
                    break;
                }
            }
        }

        items.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
        items.truncate(40);
        self.results = items;
        if self.selected_idx >= self.results.len() {
            self.selected_idx = 0;
        }
    }

    pub fn activate_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(item) = self.results.get(self.selected_idx).cloned() {
            self.execute_item_by_kind(item.kind, cx);
        }
    }

    pub fn execute_item(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.results.get(idx).cloned() else {
            return;
        };
        match item.kind {
            LauncherItemKind::OpenTool(route) => self.open_route(route, window, cx),
            LauncherItemKind::OpenToolWithPayload { route, payload, target_lang } => {
                self.open_route_with_payload(route, Some(payload), target_lang, window, cx)
            }
            LauncherItemKind::OpenExternalPlugin { plugin_id } => {
                self.open_route(LauncherRoute::ExternalPlugin(plugin_id), window, cx)
            }
            other => self.execute_item_by_kind(other, cx),
        }
    }

    fn execute_item_by_kind(&mut self, kind: LauncherItemKind, cx: &mut Context<Self>) {
        match kind {
            LauncherItemKind::CopyDirect { value } => {
                cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
                self.set_toast(format!("已复制: {value}"), cx);
            }
            LauncherItemKind::OpenTool(route) => {
                self.pending_open = Some((route, None, None));
                cx.notify();
            }
            LauncherItemKind::OpenToolWithPayload { route, payload, target_lang } => {
                self.pending_open = Some((route, Some(payload), target_lang));
                cx.notify();
            }
            LauncherItemKind::OpenExternalPlugin { plugin_id } => {
                self.pending_open = Some((LauncherRoute::ExternalPlugin(plugin_id), None, None));
                cx.notify();
            }
            LauncherItemKind::RunCommand {
                key,
                project_id,
                command_id,
                is_running,
            } => {
                let _ = self.app.update(cx, |a, cx| {
                    if is_running {
                        a.stop_command(&key, cx);
                    } else {
                        a.start_command(&project_id, &command_id, cx);
                    }
                    a.select_command(&project_id, &command_id, cx);
                });
                self.set_toast(if is_running { "已发送停止指令" } else { "已启动命令" }, cx);
                self.rebuild_results(cx);
                cx.notify();
            }
            LauncherItemKind::RunScenario { scenario_id } => {
                let _ = self.app.update(cx, |a, cx| {
                    a.run_scenario(&scenario_id, cx);
                });
                self.set_toast("已启动运行方案", cx);
            }
            LauncherItemKind::LaunchApp { target, args } => {
                match launch_app(&target, &args) {
                    Ok(()) => {
                        if let Some(app_entry) = self.installed_apps.iter_mut().find(|e| e.target == target && e.args == args) {
                            app_entry.launch_count = app_entry.launch_count.saturating_add(1);
                        }
                        if !self.pinned {
                            tray::hide_launcher_window();
                        }
                    }
                    Err(e) => self.set_toast(e, cx),
                }
            }
        }
    }

    pub fn schedule_auto_translate(&mut self, cx: &mut Context<Self>) {
        self.tr_seq = self.tr_seq.wrapping_add(1);
        let seq = self.tr_seq;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(450))
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.tr_seq == seq && view.route == LauncherRoute::Translate {
                    view.trigger_translate(cx);
                }
            });
        })
        .detach();
    }

    pub fn trigger_translate(&mut self, cx: &mut Context<Self>) {
        let source_text = self.tr_input.read(cx).value().to_string();
        if source_text.trim().is_empty() {
            self.tr_error = None;
            cx.notify();
            return;
        }
        let cfg = self
            .app
            .read_with(cx, |a, _| a.config.settings.translate.clone())
            .unwrap_or_else(|_| self.tr_cfg_draft.clone());
        let engine = self.tr_engine.clone();
        let src_lang = self.tr_source_lang.clone();
        let dst_lang = self.tr_target_lang.clone();
        self.tr_seq = self.tr_seq.wrapping_add(1);
        let seq = self.tr_seq;
        self.tr_loading = true;
        self.tr_error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { translate_text(&cfg, &engine, &source_text, &src_lang, &dst_lang) })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.tr_seq != seq {
                    return;
                }
                view.tr_loading = false;
                match res {
                    Ok(translated) => {
                        view.tr_error = None;
                        view.toast = None;
                        view.pending_tr_result_set(translated, cx);
                    }
                    Err(e) => {
                        view.tr_error = Some(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn pending_tr_result_set(&mut self, text: String, _cx: &mut Context<Self>) {
        self.tr_error = None;
        self.pending_tr_output = Some(text);
    }

    pub fn run_current_external_plugin(&mut self, cx: &mut Context<Self>) {
        let LauncherRoute::ExternalPlugin(plugin_id) = &self.route else {
            return;
        };
        let Some(manifest) = self
            .external_plugins
            .iter()
            .find(|p| p.id == *plugin_id)
            .cloned()
        else {
            self.plugin_error = Some("未找到该插件清单".into());
            cx.notify();
            return;
        };
        let query = self.plugin_query_input.read(cx).value().to_string();
        self.plugin_loading = true;
        self.plugin_error = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let req = PluginRequest {
                query,
                action: "query".into(),
                payload: String::new(),
            };
            let res = cx
                .background_executor()
                .spawn(async move { invoke_external_plugin(&manifest, &req) })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.plugin_loading = false;
                match res {
                    Ok(resp) => {
                        view.plugin_error = resp.error.clone();
                        view.plugin_response = Some(resp);
                    }
                    Err(e) => view.plugin_error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        let mods = ev.keystroke.modifiers;

        // 窗口分离快捷键：Ctrl+D（任意工具视图下生效）
        if key.eq_ignore_ascii_case("d")
            && mods.control
            && !mods.alt
            && !mods.shift
            && !self.is_detached
            && self.route != LauncherRoute::Home
        {
            self.detach_current_tool(window, cx);
            cx.stop_propagation();
            return;
        }

        // JSON 工具快捷键
        if self.route == LauncherRoute::Json {
            if key.eq_ignore_ascii_case("f") && mods.shift && mods.alt {
                self.format_current_json(window, cx);
                cx.stop_propagation();
                return;
            }
            if key.eq_ignore_ascii_case("t") && mods.control && !mods.alt && !mods.shift {
                self.new_json_tab(None, window, cx);
                cx.stop_propagation();
                return;
            }
            if key.eq_ignore_ascii_case("w") && mods.control && !mods.alt && !mods.shift {
                let idx = self.active_json_tab;
                self.close_json_tab(idx, window, cx);
                cx.stop_propagation();
                return;
            }
            if key.eq_ignore_ascii_case("s") && mods.control && !mods.alt && !mods.shift {
                self.save_current_json(cx);
                cx.stop_propagation();
                return;
            }
            if key.eq_ignore_ascii_case("m") && mods.control && mods.shift {
                self.minify_current_json(window, cx);
                cx.stop_propagation();
                return;
            }
        }

        match key {
            "escape" => {
                if self.route == LauncherRoute::TranslateSettings {
                    self.open_route(LauncherRoute::Translate, window, cx);
                } else if self.is_detached {
                    // 分离后的独立工具窗不响应 Esc 退回搜索页，避免误切走正在对照的内容
                } else if self.route != LauncherRoute::Home {
                    self.open_route(LauncherRoute::Home, window, cx);
                } else {
                    tray::hide_launcher_window();
                }
            }
            "down" if self.route == LauncherRoute::Home && !self.results.is_empty() => {
                self.selected_idx = (self.selected_idx + 1).min(self.results.len() - 1);
                cx.notify();
            }
            "up" if self.route == LauncherRoute::Home && !self.results.is_empty() => {
                self.selected_idx = self.selected_idx.saturating_sub(1);
                cx.notify();
            }
            "enter" if mods.control && self.route == LauncherRoute::Translate => {
                self.trigger_translate(cx);
            }
            "enter" if self.route == LauncherRoute::Home => {
                self.execute_item(self.selected_idx, window, cx);
            }
            _ => {}
        }
    }

    fn detach_current_tool(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_detached || self.route == LauncherRoute::Home {
            return;
        }
        let route = match &self.route {
            LauncherRoute::TranslateSettings => LauncherRoute::Translate,
            other => other.clone(),
        };
        let snap = DetachedToolSnapshot {
            route: route.clone(),
            calc_history: self.calc_history.clone(),
            calc_expr: self.calc_expr.clone(),
            tr_input: self.tr_input.read(cx).value().to_string(),
            tr_output: self.tr_output.read(cx).value().to_string(),
            tr_engine: self.tr_engine.clone(),
            tr_source_lang: self.tr_source_lang.clone(),
            tr_target_lang: self.tr_target_lang.clone(),
            json_tabs: self
                .json_tabs
                .iter()
                .map(|t| (t.title.clone(), t.editor.read(cx).value().to_string()))
                .collect(),
            active_json_tab: self.active_json_tab,
            json_history: self.json_history.clone(),
            dev_input: self.dev_input.read(cx).value().to_string(),
            dev_output: self.dev_output.read(cx).value().to_string(),
            dev_status: self.dev_status.clone(),
            plugin_query: self.plugin_query_input.read(cx).value().to_string(),
            plugin_response: self.plugin_response.clone(),
        };
        let app_weak = self.app.clone();
        cx.spawn(async move |_this, cx| {
            let open_task = cx.update(|cx| open_detached_tool_window(app_weak, snap, cx));
            let _ = open_task.await;
        })
        .detach();
        self.set_toast("已分离为独立窗口", cx);
        self.open_route(LauncherRoute::Home, window, cx);
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette(cx);
        let title: String = match &self.route {
            LauncherRoute::Home => "快捷启动器".into(),
            LauncherRoute::Calc => "计算器".into(),
            LauncherRoute::Translate => "翻译".into(),
            LauncherRoute::TranslateSettings => "翻译设置".into(),
            LauncherRoute::Json => "JSON 工具".into(),
            LauncherRoute::DevTools => "时间与编解码".into(),
            LauncherRoute::ExternalPlugin(id) => self
                .external_plugins
                .iter()
                .find(|pl| pl.id == *id)
                .map(|pl| pl.name.clone())
                .unwrap_or_else(|| "外部插件".into()),
        };
        let is_home = self.route == LauncherRoute::Home;
        let is_detached = self.is_detached;
        let show_back = !is_home && (!is_detached || self.route == LauncherRoute::TranslateSettings);
        let pinned = self.pinned;
        let win_title = self.window_title.clone();

        h_flex()
            .id("launcher-header")
            .flex_shrink_0()
            .w_full()
            .h(px(34.))
            .px_2p5()
            .bg(p.bg_header)
            .border_b_1()
            .border_color(p.border)
            .items_center()
            .justify_between()
            .gap_2()
            // 返回按钮放在 WindowControlArea::Drag 之外，避免 Windows 下点击被拖拽热区吞掉
            .when(show_back, |row| {
                row.child(
                    Button::new("ln-back")
                        .ghost()
                        .xsmall()
                        .flex_shrink_0()
                        .icon(Icon::new(IconName::ArrowLeft))
                        .tooltip("返回搜索 (Esc)")
                        .on_click(cx.listener(|this, _, window, cx| {
                            let back = if this.route == LauncherRoute::TranslateSettings {
                                LauncherRoute::Translate
                            } else {
                                LauncherRoute::Home
                            };
                            this.open_route(back, window, cx);
                        })),
                )
            })
            .child(
                h_flex()
                    .id("launcher-header-drag")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .items_center()
                    .gap_2()
                    .when(!cfg!(target_family = "wasm"), |r| {
                        r.window_control_area(WindowControlArea::Drag)
                    })
                    .on_double_click(|_, window, _| {
                        window.zoom_window();
                    })
                    .child(div().size(px(7.)).rounded_full().bg(p.accent))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(title),
                    )
                    .when_some(self.toast.as_ref(), |row, msg| {
                        row.child(
                            div()
                                .px_1p5()
                                .py(px(1.))
                                .rounded(px(4.))
                                .bg(p.accent_soft)
                                .text_xs()
                                .text_color(p.accent)
                                .truncate()
                                .child(msg.clone()),
                        )
                    }),
            )
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .flex_shrink_0()
                    .when(is_home, |row| {
                        row.child(
                            Button::new("ln-rescan")
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(IconName::RefreshCw))
                                .tooltip("重新扫描本地应用与插件")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.refresh_apps_and_plugins(cx);
                                    this.set_toast("正在重新扫描…", cx);
                                })),
                        )
                    })
                    .when(!is_home && !is_detached, |row| {
                        row.child(
                            Button::new("ln-detach")
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(IconName::ExternalLink))
                                .tooltip("分离为独立窗口 (Ctrl+D)")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.detach_current_tool(window, cx);
                                })),
                        )
                    })
                    .child(
                        Button::new("ln-pin")
                            .xsmall()
                            .when(pinned, |b| b.secondary())
                            .when(!pinned, |b| b.ghost())
                            .icon(Icon::new(if pinned { IconName::Pin } else { IconName::PinOff }))
                            .tooltip(if pinned { "取消置顶" } else { "置顶窗口" })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.pinned = !this.pinned;
                                tray::set_window_topmost_by_title(&win_title, this.pinned);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("ln-hide")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::X))
                            .tooltip(if is_detached { "关闭此窗口" } else { "隐藏启动器 (Esc)" })
                            .on_click(move |_, window, _| {
                                if is_detached {
                                    window.remove_window();
                                } else {
                                    tray::hide_launcher_window();
                                }
                            }),
                    ),
            )
    }

    fn render_home(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette(cx);
        let selected = self.selected_idx;

        v_flex()
            .flex_1()
            .min_h_0()
            .size_full()
            // 搜索栏
            .child(
                h_flex()
                    .px_3()
                    .py_2()
                    .gap_2()
                    .items_center()
                    .border_b_1()
                    .border_color(p.border)
                    .bg(p.bg_canvas)
                    .child(Icon::new(IconName::Search).small().text_color(p.text_muted))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.search_input).appearance(false).cleanable(true)),
                    ),
            )
            // 结果列表
            .child(
                div()
                    .id("ln-results-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .p_1p5()
                    .child(
                        v_flex()
                            .gap(px(2.))
                            .when(self.results.is_empty(), |col| {
                                col.child(
                                    div()
                                        .py_8()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_xs()
                                        .text_color(p.text_subtle)
                                        .child(if self.apps_loading {
                                            "正在扫描本机应用与插件…"
                                        } else {
                                            "没有匹配项，试试输入 1+2、calc、tr、json 或应用名"
                                        }),
                                )
                            })
                            .children(self.results.iter().enumerate().map(|(idx, item)| {
                                let is_sel = idx == selected;
                                let item_icon = item.icon;
                                let title = item.title.clone();
                                let sub = item.subtitle.clone();
                                let badge = item.badge;
                                let badge_color = match badge {
                                    "计算" | "运行中" | "时间" => p.success,
                                    "智能推荐" | "工具" => p.accent,
                                    "插件" => p.warning,
                                    _ => p.text_muted,
                                };
                                h_flex()
                                    .id(SharedString::from(format!("ln-row-{idx}")))
                                    .w_full()
                                    .px_2p5()
                                    .py_1p5()
                                    .gap_2p5()
                                    .rounded(px(6.))
                                    .items_center()
                                    .bg(if is_sel { p.bg_selected } else { gpui_kit::transparent_black() })
                                    .hover(|s| s.bg(p.bg_hover))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.selected_idx = idx;
                                        this.execute_item(idx, window, cx);
                                    }))
                                    .child(
                                        div()
                                            .size(px(26.))
                                            .flex_shrink_0()
                                            .rounded(px(6.))
                                            .bg(p.bg_surface)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(Icon::new(item_icon).small().text_color(badge_color)),
                                    )
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap(px(1.))
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .text_color(p.text)
                                                    .truncate()
                                                    .child(title),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(p.text_subtle)
                                                    .truncate()
                                                    .child(sub),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .px_1p5()
                                            .py(px(1.))
                                            .rounded(px(4.))
                                            .bg(p.bg_surface)
                                            .text_xs()
                                            .text_color(badge_color)
                                            .flex_shrink_0()
                                            .child(badge),
                                    )
                            })),
                    ),
            )
            // 底部提示栏
            .child(
                h_flex()
                    .flex_shrink_0()
                    .h(px(26.))
                    .px_3()
                    .border_t_1()
                    .border_color(p.border)
                    .bg(p.bg_header)
                    .items_center()
                    .justify_between()
                    .text_xs()
                    .text_color(p.text_subtle)
                    .child(format!(
                        "已索引 {} 个应用 · {} 个外部插件",
                        self.installed_apps.len(),
                        self.external_plugins.len()
                    ))
                    .child("↑↓ 选择 · Enter 执行 · Esc 隐藏"),
            )
    }
}

impl gpui_kit::Render for LauncherView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let target_rem = cx.theme().font_size;
        if window.rem_size() != target_rem {
            window.set_rem_size(target_rem);
        }
        if let Some(pending) = self.pending_tr_output.take() {
            let out = self.tr_output.clone();
            out.update(cx, |st, cx| st.set_value(pending, window, cx));
        }
        if self.pending_clear_calc_input {
            self.pending_clear_calc_input = false;
            let ci = self.calc_input.clone();
            ci.update(cx, |st, cx| st.set_value("", window, cx));
        }
        if let Some((route, payload, lang)) = self.pending_open.take() {
            self.open_route_with_payload(route, payload, lang, window, cx);
        }
        // 主题深/浅色切换时同步更新 JSON 语法高亮配色
        let is_dark = self.app.read_with(cx, |a, _| a.dark_mode).unwrap_or(true);
        if self.json_highlight_dark != is_dark {
            self.json_highlight_dark = is_dark;
            for tab in &self.json_tabs {
                let ed = tab.editor.clone();
                ed.update(cx, |s, cx| {
                    s.set_highlighter_factory(json_highlighter_factory(is_dark), cx);
                    s.set_highlighter("json", cx);
                });
            }
        }
        let p = self.palette(cx);
        let ui_font = cx.theme().font_family.clone();
        let ui_px = self.ui_font_size(cx);

        v_flex()
            .id("launcher-root")
            .size_full()
            .bg(p.bg_canvas)
            .text_color(p.text)
            .font_family(ui_font)
            .text_size(px(ui_px))
            .border_1()
            .border_color(p.border_strong)
            .on_key_down(cx.listener(Self::on_key_down))
            .child(self.render_header(cx))
            .child(match &self.route {
                LauncherRoute::Home => self.render_home(cx).into_any_element(),
                LauncherRoute::Calc => self.render_calc_tool(cx).into_any_element(),
                LauncherRoute::Translate => self.render_translate_tool(cx).into_any_element(),
                LauncherRoute::TranslateSettings => {
                    self.render_translate_settings(cx).into_any_element()
                }
                LauncherRoute::Json => self.render_json_tool(cx).into_any_element(),
                LauncherRoute::DevTools => self.render_dev_tools(cx).into_any_element(),
                LauncherRoute::ExternalPlugin(id) => {
                    let pid = id.clone();
                    self.render_external_plugin(&pid, cx).into_any_element()
                }
            })
    }
}

fn build_json_tab(
    id: usize,
    title: String,
    dark: bool,
    window: &mut Window,
    cx: &mut Context<LauncherView>,
) -> JsonTab {
    let editor = cx.new(|cx| {
        let mut st = EditorState::new(window, cx)
            .language("json")
            .folding(true)
            .placeholder("粘贴 JSON 后按 Shift+Alt+F 格式化，或使用上方按钮折叠/展开/排序/压缩/转义…");
        st.set_highlighter_factory(json_highlighter_factory(dark), cx);
        st.set_highlighter("json", cx);
        st
    });
    let query_input = cx.new(|cx| {
        InputState::new(window, cx).placeholder("JSON 路径查询，例如: .MenuNames 或 .data.items[0].name")
    });

    let tab_id = id;
    let s_ed = cx.subscribe(&editor, move |this, ed, ev: &InputEvent, cx| {
        if matches!(ev, InputEvent::Change) {
            let val = ed.read(cx).value();
            let (chars, lines) = json_stats(&val);
            if let Some(tab) = this.json_tabs.iter_mut().find(|t| t.id == tab_id) {
                tab.chars = chars;
                tab.lines = lines;
                // 若此前处于报错状态，用户修复内容后自动清除或刷新报错位置
                if tab.error.is_some() {
                    let trimmed = val.trim();
                    if trimmed.is_empty() {
                        tab.error = None;
                    } else {
                        match serde_json::from_str::<serde_json::Value>(trimmed) {
                            Ok(_) => tab.error = None,
                            Err(e) => {
                                tab.error = Some(format!(
                                    "JSON 解析失败 (第 {} 行, 第 {} 列): {e}",
                                    e.line(),
                                    e.column()
                                ));
                            }
                        }
                    }
                }
            }
            cx.notify();
        }
    });

    let s_q = cx.subscribe(&query_input, move |this, _, ev: &InputEvent, cx| {
        if matches!(ev, InputEvent::PressEnter { .. }) {
            this.run_json_query(cx);
        }
    });

    JsonTab {
        id,
        title,
        editor,
        query_input,
        error: None,
        query_result: None,
        chars: 0,
        lines: 0,
        _subs: vec![s_ed, s_q],
    }
}

fn match_score(q: &str, title: &str, keywords: &str) -> i32 {
    let t = title.to_ascii_lowercase();
    let k = keywords.to_ascii_lowercase();
    if t == q {
        return 600;
    }
    if t.starts_with(q) {
        return 450;
    }
    if t.contains(q) {
        return 320;
    }
    // 支持缩写首字母匹配（如 `vsc` -> `Visual Studio Code`）
    let initials: String = title
        .split(|c: char| !c.is_alphanumeric())
        .filter_map(|w| w.chars().next())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if !initials.is_empty() && initials.contains(q) {
        return 260;
    }
    if k.contains(q) {
        return 180;
    }
    0
}

/// 识别 JSON / JSONC 对象或数组
fn looks_like_json(s: &str) -> bool {
    let t = s.trim();
    if t.len() < 2 {
        return false;
    }
    let bracketed = (t.starts_with('{') && t.ends_with('}'))
        || (t.starts_with('[') && t.ends_with(']'));
    if !bracketed {
        return false;
    }
    if serde_json::from_str::<serde_json::Value>(t).is_ok() {
        return true;
    }
    let stripped = strip_json_comments(t);
    if serde_json::from_str::<serde_json::Value>(&stripped).is_ok() {
        return true;
    }
    // 哪怕有轻微语法错误（如用户粘贴截断或漏引号），只要包含冒号/引号特征也推荐进 JSON 工具排查
    t.starts_with('{') && (t.contains(':') || t.contains('"'))
}

/// 识别被转义的 JSON 字符串，如 `{\"a\":1}` 或 `"{\"a\":1}"`
fn looks_like_escaped_json(s: &str) -> bool {
    let t = s.trim();
    if !t.contains("\\\"") {
        return false;
    }
    if let Ok(unesc) = unescape_json_string(t) {
        return looks_like_json(&unesc);
    }
    false
}

fn prepare_json_for_editor(raw: &str) -> String {
    if let Ok(pretty) = format_json(raw, 2) {
        return pretty;
    }
    if looks_like_escaped_json(raw) {
        if let Ok(unesc) = unescape_json_string(raw) {
            return format_json(&unesc, 2).unwrap_or(unesc);
        }
    }
    let stripped = strip_json_comments(raw);
    if let Ok(pretty) = format_json(&stripped, 2) {
        return pretty;
    }
    raw.to_string()
}

/// 识别 10 位秒级或 13 位毫秒级时间戳
fn parse_timestamp_query(s: &str) -> Option<(u64, String)> {
    let t = s.trim();
    if !(t.len() == 10 || t.len() == 13) || !t.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let n = t.parse::<u64>().ok()?;
    let ms = if t.len() == 10 { n.saturating_mul(1000) } else { n };
    // 合理范围：1971 ~ 2100
    if !(31_536_000_000..=4_102_444_800_000).contains(&ms) {
        return None;
    }
    Some((ms, crate::launcher_tools::format_utc_datetime(ms)))
}

fn looks_like_url_encoded(s: &str) -> bool {
    let bytes = s.as_bytes();
    let mut hits = 0usize;
    let mut i = 0;
    while i + 2 < bytes.len() {
        if bytes[i] == b'%'
            && bytes[i + 1].is_ascii_hexdigit()
            && bytes[i + 2].is_ascii_hexdigit()
        {
            hits += 1;
            if hits >= 2 {
                return true;
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    false
}

fn try_decode_base64_utf8(s: &str) -> Option<String> {
    let t = s.trim();
    if t.len() < 12 || t.len() % 4 != 0 || t.contains(' ') {
        return None;
    }
    let valid_chars = t
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=' | '-' | '_'));
    if !valid_chars {
        return None;
    }
    // 普通纯英文单词如果没有 `=`/`+`/`/` 且不含数字，不误判成 Base64
    let has_b64_hint = t.contains('=') || t.contains('+') || t.contains('/') || t.chars().any(|c| c.is_ascii_digit());
    if !has_b64_hint {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(t.as_bytes()).ok()?;
    let decoded = String::from_utf8(bytes).ok()?;
    if decoded.chars().all(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
        && !decoded.trim().is_empty()
    {
        Some(decoded)
    } else {
        None
    }
}

/// 识别英文单词/短语/中文句子，返回 `(目标语言, 推荐分值)`
fn detect_translate_intent(s: &str) -> Option<(&'static str, i32)> {
    let t = s.trim();
    if t.len() < 2 || t.contains("://") || t.contains('\\') {
        return None;
    }
    // 跳过常见单字母或纯工具关键词，避免喧宾夺主
    let lower = t.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "calc" | "json" | "tr" | "fy" | "ts" | "js" | "b64" | "url" | "uuid" | "hash"
    ) {
        return None;
    }

    let has_cjk = t.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c));
    let has_alpha = t.chars().any(|c| c.is_ascii_alphabetic());
    let has_space = t.contains(' ');

    if has_cjk && is_mostly_chinese(t) {
        // 含中文句子/词组 -> 翻译为英语
        let score = if has_space || t.chars().count() >= 4 { 780 } else { 420 };
        return Some(("en", score));
    }

    if has_alpha && !has_cjk {
        // 英文句子（带空格）权重拉高，直接排第一
        if has_space && t.split_whitespace().count() >= 2 {
            return Some(("zh-CN", 950));
        }
        // 纯英文单词（至少 2 字母）：有应用/命令前缀匹配时让位给应用，否则置顶推荐翻译
        if t.chars().all(|c| c.is_ascii_alphabetic() || c == '-' || c == '\'') {
            return Some(("zh-CN", 400));
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_json_timestamp_url_and_translate_intents() {
        assert!(looks_like_json(r#"{"name":"xon","count":1}"#));
        assert!(looks_like_json(r#"[1, 2, 3]"#));
        assert!(looks_like_json("{ // comment\n \"a\": 1, }"));
        assert!(!looks_like_json("hello"));
        assert!(looks_like_escaped_json(r#"{\"a\":1}"#));
        assert!(parse_timestamp_query("1700000000").is_some());
        assert!(parse_timestamp_query("1797989575164").is_some());
        assert!(parse_timestamp_query("12345").is_none());
        assert!(looks_like_url_encoded("%E4%BD%A0%E5%A5%BD"));
        assert_eq!(detect_translate_intent("hello"), Some(("zh-CN", 400)));
        assert_eq!(detect_translate_intent("good morning"), Some(("zh-CN", 950)));
        assert_eq!(detect_translate_intent("你好世界"), Some(("en", 780)));
        assert_eq!(detect_translate_intent("json"), None);
    }
}

pub fn open_launcher_window(
    app: WeakEntity<XonApp>,
    cx: &mut gpui_kit::App,
) -> gpui_kit::Task<
    Result<(gpui_kit::AnyWindowHandle, Entity<LauncherView>), gpui_kit::private::anyhow::Error>,
> {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(820.), px(540.)),
            cx,
        ))),
        window_min_size: Some(size(px(580.), px(380.))),
        titlebar: Some(TitlebarOptions {
            title: Some("XON Launcher".into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        is_resizable: true,
        focus: true,
        show: true,
        ..Default::default()
    };

    gpui_kit::open_window(options, cx, move |window, cx| {
        let view = cx.new(|cx| LauncherView::new(app.clone(), window, cx));
        let close_view = view.clone();
        window.on_window_should_close(cx, move |_window, _cx| {
            let _ = &close_view;
            tray::hide_launcher_window();
            false
        });
        tray::capture_launcher_hwnd();
        view
    })
}

pub struct DetachedToolSnapshot {
    pub route: LauncherRoute,
    pub calc_history: Vec<CalcLine>,
    pub calc_expr: String,
    pub tr_input: String,
    pub tr_output: String,
    pub tr_engine: String,
    pub tr_source_lang: String,
    pub tr_target_lang: String,
    pub json_tabs: Vec<(String, String)>,
    pub active_json_tab: usize,
    pub json_history: VecDeque<String>,
    pub dev_input: String,
    pub dev_output: String,
    pub dev_status: Option<String>,
    pub plugin_query: String,
    pub plugin_response: Option<PluginResponse>,
}

pub fn open_detached_tool_window(
    app: WeakEntity<XonApp>,
    snap: DetachedToolSnapshot,
    cx: &mut gpui_kit::App,
) -> gpui_kit::Task<
    Result<(gpui_kit::AnyWindowHandle, Entity<LauncherView>), gpui_kit::private::anyhow::Error>,
> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static DETACH_SEQ: AtomicUsize = AtomicUsize::new(1);
    let seq = DETACH_SEQ.fetch_add(1, Ordering::Relaxed);
    let label = match &snap.route {
        LauncherRoute::Calc => "计算器",
        LauncherRoute::Translate | LauncherRoute::TranslateSettings => "翻译",
        LauncherRoute::Json => "JSON 工具",
        LauncherRoute::DevTools => "时间与编解码",
        LauncherRoute::ExternalPlugin(_) => "插件",
        LauncherRoute::Home => "工具",
    };
    let win_title = format!("XON · {label} #{seq}");
    let offset = ((seq % 6) as f32) * 28.0;
    let init_w = if snap.route == LauncherRoute::Json { 900.0 } else { 760.0 };
    let init_h = if snap.route == LauncherRoute::Json { 600.0 } else { 520.0 };
    let mut bounds = Bounds::centered(None, size(px(init_w), px(init_h)), cx);
    bounds.origin.x += px(offset);
    bounds.origin.y += px(offset);

    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(460.), px(340.))),
        titlebar: Some(TitlebarOptions {
            title: Some(win_title.clone().into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        is_resizable: true,
        focus: true,
        show: true,
        ..Default::default()
    };

    gpui_kit::open_window(options, cx, move |window, cx| {
        let title_for_view = win_title.clone();
        let view = cx.new(|cx| {
            let mut v = LauncherView::new(app.clone(), window, cx);
            v.is_detached = true;
            v.window_title = title_for_view;
            v.route = snap.route.clone();
            v.calc_history = snap.calc_history;
            v.calc_expr = snap.calc_expr.clone();
            if !snap.calc_expr.is_empty() {
                let last_ans = v.calc_history.iter().rev().find_map(|l| l.numeric);
                v.calc_preview = Some(eval_expression(&snap.calc_expr, last_ans).map(|r| r.formatted));
                let ci = v.calc_input.clone();
                ci.update(cx, |s, cx| s.set_value(snap.calc_expr, window, cx));
            }
            v.tr_engine = snap.tr_engine;
            v.tr_source_lang = snap.tr_source_lang;
            v.tr_target_lang = snap.tr_target_lang;
            v.tr_char_count = snap.tr_input.chars().count();
            let ti = v.tr_input.clone();
            let to = v.tr_output.clone();
            ti.update(cx, |s, cx| s.set_value(snap.tr_input, window, cx));
            to.update(cx, |s, cx| s.set_value(snap.tr_output, window, cx));

            if !snap.json_tabs.is_empty() {
                let dark = v.json_highlight_dark;
                let mut tabs = Vec::with_capacity(snap.json_tabs.len());
                for (i, (title, content)) in snap.json_tabs.into_iter().enumerate() {
                    let id = i + 1;
                    let mut tab = build_json_tab(id, title, dark, window, cx);
                    let (c, l) = json_stats(&content);
                    tab.chars = c;
                    tab.lines = l;
                    let ed = tab.editor.clone();
                    ed.update(cx, |s, cx| s.set_value(content, window, cx));
                    tabs.push(tab);
                }
                v.next_json_tab_id = tabs.len() + 1;
                v.active_json_tab = snap.active_json_tab.min(tabs.len() - 1);
                v.json_tabs = tabs;
            }
            v.json_history = snap.json_history;

            let di = v.dev_input.clone();
            let dout = v.dev_output.clone();
            di.update(cx, |s, cx| s.set_value(snap.dev_input, window, cx));
            dout.update(cx, |s, cx| s.set_value(snap.dev_output, window, cx));
            v.dev_status = snap.dev_status;

            let pq = v.plugin_query_input.clone();
            pq.update(cx, |s, cx| s.set_value(snap.plugin_query, window, cx));
            v.plugin_response = snap.plugin_response;
            v
        });
        view
    })
}
