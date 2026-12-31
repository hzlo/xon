use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    sync::Arc,
    time::Duration,
};

use gpui_kit::{
    component::{
        WindowExt as _,
        input::{InputEvent, InputState, TextareaState},
        notification::Notification,
        ResizableState,
    },
    AppContext as _, ClipboardItem, Context, Entity, ScrollStrategy, Subscription,
    UniformListScrollHandle, Window,
};
use tokio::sync::{mpsc, oneshot};
use xon_core::{
    ansi::{LineSeverity, ParsedLine, parse_ansi_line},
    all_projects, command_key,
    config::{append_log_lines, load_config, now_ms, write_crash_snapshot},
    is_task_command, locate_command,
    mcp_control::McpControl,
    metrics::MetricsSampler,
    model::{
        AppConfig, CoreEvent, McpStatus, RunResourceMetrics,
    },
    net_ports::PortOccupant,
    process::{ProcessManager, open_browser, open_dir_in_explorer},
};

use crate::{
    theme::{THEME_PRESETS, XonPalette, apply_xon_theme, available_font_families, format_hms, normalize_theme_id},
    tray,
};

pub const MAX_LOG_LINES: usize = 5000;

pub fn run_on_tokio<T: Send + 'static>(
    rt: &Arc<tokio::runtime::Runtime>,
    fut: impl std::future::Future<Output = T> + Send + 'static,
) -> oneshot::Receiver<T> {
    let (tx, rx) = oneshot::channel();
    rt.spawn(async move {
        let _ = tx.send(fut.await);
    });
    rx
}

#[derive(Clone)]
pub struct LogEntry {
    pub id: u64,
    pub ts_ms: u64,
    pub ts_str: String,
    pub stream: &'static str,
    pub parsed: ParsedLine,
    pub is_sys: bool,
    pub sys_ok: bool,
}

#[derive(Clone)]
pub struct TabItem {
    pub key: String,
    pub name: String,
}

#[derive(Clone)]
pub struct RunState {
    pub pid: u32,
    pub run_id: String,
    pub command_name: String,
    pub started_at_ms: u64,
}

#[derive(Clone)]
pub struct ExitInfo {
    pub code: Option<i32>,
    pub duration_ms: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum StreamFilter {
    All,
    Out,
    Err,
    ErrorOnly,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SidebarStatusFilter {
    All,
    Running,
    Error,
    Task,
    Pipeline,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AggScope {
    All,
    Running,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AggLevel {
    All,
    Err,
    Error,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AggSort {
    Desc,
    Asc,
}

#[derive(Clone)]
pub struct AggRow {
    pub key: String,
    pub id: u64,
    pub ts_str: String,
    pub project_name: String,
    pub command_name: String,
    pub is_running: bool,
    pub stream: &'static str,
    pub severity: LineSeverity,
    pub plain: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EditKind {
    Project,
    Command,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EditMode {
    Create,
    Edit,
}

pub struct EditModalState {
    pub kind: EditKind,
    pub mode: EditMode,
    pub title: String,
    pub project_id: Option<String>,
    pub command_id: Option<String>,
    pub name_input: Entity<InputState>,
    pub dir_input: Entity<InputState>,
    pub save_dir_input: Entity<InputState>,
    pub ssh_host_input: Entity<InputState>,
    pub git_tunnel_input: Entity<InputState>,
    pub remote_save_dir_input: Entity<InputState>,
    pub remote_public_url_input: Entity<InputState>,
    pub load_dot_env: bool,
    pub cmd_input: Entity<InputState>,
    pub stop_cmd_input: Entity<InputState>,
    pub cwd_input: Entity<InputState>,
    pub ready_rule_input: Entity<InputState>,
    pub shell: String,
    pub cmd_kind: String,
    pub notify_on_error: bool,
    pub auto_restart: bool,
    pub env_input: Entity<TextareaState>,
    // Pipeline
    pub pipe_repo_dir: Entity<InputState>,
    pub pipe_git_url: Entity<InputState>,
    pub pipe_git_branch: Entity<InputState>,
    pub pipe_image_name: Entity<InputState>,
    pub pipe_image_tag: Entity<InputState>,
    pub pipe_dockerfile: Entity<InputState>,
    pub pipe_context: Entity<InputState>,
    pub pipe_ssh_host: Entity<InputState>,
    pub pipe_git_tunnel: Entity<InputState>,
    pub pipe_remote_save_dir: Entity<InputState>,
    pub pipe_remote_public_url: Entity<InputState>,
    pub pipe_git_pull: bool,
    pub pipe_export_tar: bool,
    pub pipe_prune: bool,
    pub mcp_allowed: bool,
    pub error_msg: Option<String>,
}

pub struct ScenarioModalState {
    pub editing_id: Option<String>,
    pub name_input: Entity<InputState>,
    pub search_input: Entity<InputState>,
    pub checked: HashSet<String>,
    pub delay_inputs: HashMap<String, Entity<InputState>>,
    pub wait_inputs: HashMap<String, Entity<InputState>>,
    pub error_msg: Option<String>,
}

pub struct SettingsModalState {
    pub active_section: &'static str, // "appearance" | "typography" | "general" | "mcp"
    pub theme_id: String,
    pub accent_input: Entity<InputState>,
    pub custom_log_bg_input: Entity<InputState>,
    pub ui_font_input: Entity<InputState>,
    pub log_font_input: Entity<InputState>,
    pub ui_size: u32,
    pub log_size: u32,
    pub log_line_height: u32,
    pub density: String,
    pub radius: String,
    pub text_rendering: String,
    pub close_action: String,
    pub log_persist: bool,
    pub crash_snapshot: bool,
    pub system_fonts: Vec<String>,
    pub font_picker_target: Option<&'static str>,
    pub font_search_input: Entity<InputState>,
    pub error_msg: Option<String>,
}

pub struct GrantsModalState {
    pub allow_all: bool,
    pub checked: HashSet<String>,
    pub error_msg: Option<String>,
}

pub struct PortModalState {
    pub port_input: Entity<InputState>,
    pub checked_port: Option<u16>,
    pub occupants: Vec<PortOccupant>,
    pub error_msg: Option<String>,
}

pub struct PaletteModalState {
    pub query_input: Entity<InputState>,
    pub query: String,
    pub selected_idx: usize,
}

#[derive(Clone)]
pub enum ConfirmAction {
    DeleteProject(String),
    DeleteCommand(String, String),
    DeleteScenario(String),
    KillExternalPort { port: u16, pid: u32 },
}

pub struct ConfirmModalState {
    pub title: String,
    pub message: String,
    pub danger: bool,
    pub confirm_label: String,
    pub action: ConfirmAction,
}

pub struct XonApp {
    pub(crate) config: AppConfig,
    pub(crate) load_error: Option<String>,
    pub(crate) palette: XonPalette,
    pub(crate) now_ms: u64,
    pub(crate) window_visible: bool,

    pub(crate) tokio_rt: Arc<tokio::runtime::Runtime>,
    pub(crate) proc_mgr: Arc<ProcessManager>,
    pub(crate) mcp_ctrl: Arc<McpControl>,
    pub(crate) mcp_status: McpStatus,

    pub(crate) main_resizable: Entity<ResizableState>,
    pub(crate) sidebar_search_input: Entity<InputState>,
    pub(crate) log_search_input: Entity<InputState>,
    pub(crate) agg_search_input: Entity<InputState>,
    pub(crate) stdin_input: Entity<InputState>,
    pub(crate) log_scroll: UniformListScrollHandle,

    pub(crate) running_by_key: HashMap<String, RunState>,
    pub(crate) key_by_run_id: HashMap<String, String>,
    pub(crate) last_exit_by_key: HashMap<String, ExitInfo>,
    pub(crate) logs_by_key: HashMap<String, VecDeque<LogEntry>>,
    pub(crate) ports_by_run_id: HashMap<String, Vec<u16>>,
    pub(crate) metrics_by_run_id: HashMap<String, RunResourceMetrics>,
    pub(crate) manual_stop_keys: HashSet<String>,
    pub(crate) restart_history: HashMap<String, Vec<u64>>,

    pub(crate) sidebar_query: String,
    pub(crate) sidebar_status_filter: SidebarStatusFilter,
    pub(crate) all_collapsed: bool,

    pub(crate) open_tabs: Vec<TabItem>,
    pub(crate) selected_key: Option<String>,
    pub(crate) auto_scroll: bool,
    pub(crate) stream_filter: StreamFilter,
    pub(crate) log_query: String,
    pub(crate) filtered_indices: Vec<usize>,
    pub(crate) active_match_idx: usize,

    pub(crate) aggregate_mode: bool,
    pub(crate) agg_dirty: bool,
    pub(crate) agg_query: String,
    pub(crate) agg_scope: AggScope,
    pub(crate) agg_level: AggLevel,
    pub(crate) agg_sort: AggSort,
    pub(crate) agg_rows: Vec<AggRow>,
    pub(crate) agg_total_matched: usize,
    pub(crate) agg_session_count: usize,

    pub(crate) scenario_drawer_open: bool,
    pub(crate) expanded_scenarios: HashSet<String>,
    pub(crate) active_scenarios: HashSet<String>,
    pub(crate) scenario_gens: HashMap<String, u64>,

    pub(crate) running_menu_open: bool,
    pub(crate) edit_modal: Option<EditModalState>,
    pub(crate) scenario_modal: Option<ScenarioModalState>,
    pub(crate) settings_modal: Option<SettingsModalState>,
    pub(crate) grants_modal: Option<GrantsModalState>,
    pub(crate) port_modal: Option<PortModalState>,
    pub(crate) palette_modal: Option<PaletteModalState>,
    pub(crate) confirm_modal: Option<ConfirmModalState>,

    pub(crate) next_log_id: u64,
    pub(crate) status_toast: Option<String>,
    pub(crate) _subscriptions: Vec<Subscription>,
}

impl XonApp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (config, load_error) = match load_config() {
            Ok(c) => (c, None),
            Err(e) => (AppConfig::default(), Some(e)),
        };
        let palette = apply_xon_theme(&config.settings, cx);

        let tokio_rt = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .expect("create tokio runtime"),
        );
        let (events_tx, mut events_rx) = mpsc::unbounded_channel::<CoreEvent>();
        let proc_mgr = ProcessManager::new(events_tx);
        let mcp_ctrl = McpControl::load(Arc::clone(&proc_mgr));
        let mcp_status = {
            let _guard = tokio_rt.enter();
            mcp_ctrl.restore()
        };

        let main_resizable = cx.new(|_| ResizableState::default());
        let sidebar_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("过滤项目、命令、端口…"));
        let log_search_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索日志…"));
        let agg_search_input = cx.new(|cx| InputState::new(window, cx).placeholder("跨服务搜索…"));
        let stdin_input = cx.new(|cx| InputState::new(window, cx).placeholder("输入指令并回车发送…"));

        let s1 = cx.subscribe(&sidebar_search_input, |this, input, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.sidebar_query = input.read(cx).value().to_string();
                cx.notify();
            }
        });
        let s2 = cx.subscribe(&log_search_input, |this, input, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.log_query = input.read(cx).value().to_string();
                this.recompute_filtered();
                cx.notify();
            }
        });
        let s3 = cx.subscribe(&agg_search_input, |this, input, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.agg_query = input.read(cx).value().to_string();
                this.recompute_aggregate();
                cx.notify();
            }
        });
        let s4 = cx.subscribe(&stdin_input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.send_stdin_current(cx);
            }
        });

        // 批量消费 CoreEvent，避免高并发日志逐条刷新 UI
        cx.spawn(async move |this, cx| {
            while let Some(first) = events_rx.recv().await {
                let mut batch = vec![first];
                while let Ok(ev) = events_rx.try_recv() {
                    batch.push(ev);
                    if batch.len() >= 64 {
                        break;
                    }
                }
                let ok = this.update(cx, |app, cx| {
                    for ev in batch {
                        app.handle_core_event(ev, cx);
                    }
                    if tray::is_window_visible() {
                        cx.notify();
                    }
                });
                if ok.is_err() {
                    break;
                }
            }
        })
        .detach();

        // 1s 运行耗时刷新 + 3s 端口与作业树 CPU/RAM 采样 + 聚合日志防抖（托盘隐藏时自动休眠）
        let sample_mgr = Arc::clone(&proc_mgr);
        let sample_rt = Arc::clone(&tokio_rt);
        cx.spawn(async move |this, cx| {
            let mut tick: u32 = 0;
            let sampler = Arc::new(std::sync::Mutex::new(MetricsSampler::new()));
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                tick = tick.wrapping_add(1);

                if !tray::is_window_visible() {
                    continue;
                }

                // 聚合模式每 250ms 最多刷新一次
                let need_agg = this
                    .read_with(cx, |app, _| app.aggregate_mode && app.agg_dirty)
                    .unwrap_or(false);
                if need_agg {
                    let _ = this.update(cx, |app, cx| {
                        app.recompute_aggregate();
                        cx.notify();
                    });
                }

                if tick % 4 != 0 {
                    continue;
                }

                let has_running = this
                    .read_with(cx, |app, _| !app.running_by_key.is_empty())
                    .unwrap_or(false);
                if !has_running {
                    continue;
                }

                let _ = this.update(cx, |app, cx| {
                    app.now_ms = now_ms();
                    cx.notify();
                });

                // 每 3 秒采样一次端口与作业树资源
                if tick % 12 == 0 {
                    let mgr = Arc::clone(&sample_mgr);
                    let smp = Arc::clone(&sampler);
                    let rx = run_on_tokio(&sample_rt, async move {
                        let ports: HashMap<String, Vec<u16>> = mgr
                            .collect_running_ports()
                            .into_iter()
                            .map(|s| (s.run_id, s.ports))
                            .collect();
                        let metrics: HashMap<String, RunResourceMetrics> = {
                            let mut guard = smp.lock().unwrap_or_else(|e| e.into_inner());
                            mgr.collect_running_metrics(&mut guard)
                                .into_iter()
                                .map(|m| (m.run_id.clone(), m))
                                .collect()
                        };
                        (ports, metrics)
                    });
                    if let Ok((ports, metrics)) = rx.await {
                        let _ = this.update(cx, |app, cx| {
                            if app.ports_by_run_id != ports || app.metrics_by_run_id != metrics {
                                app.ports_by_run_id = ports;
                                app.metrics_by_run_id = metrics;
                                cx.notify();
                            }
                        });
                    }
                }
            }
        })
        .detach();

        let mut app = Self {
            config,
            load_error,
            palette,
            now_ms: now_ms(),
            window_visible: true,
            tokio_rt,
            proc_mgr,
            mcp_ctrl,
            mcp_status,
            main_resizable,
            sidebar_search_input,
            log_search_input,
            agg_search_input,
            stdin_input,
            log_scroll: UniformListScrollHandle::new(),
            running_by_key: HashMap::new(),
            key_by_run_id: HashMap::new(),
            last_exit_by_key: HashMap::new(),
            logs_by_key: HashMap::new(),
            ports_by_run_id: HashMap::new(),
            metrics_by_run_id: HashMap::new(),
            manual_stop_keys: HashSet::new(),
            restart_history: HashMap::new(),
            sidebar_query: String::new(),
            sidebar_status_filter: SidebarStatusFilter::All,
            all_collapsed: false,
            open_tabs: Vec::new(),
            selected_key: None,
            auto_scroll: true,
            stream_filter: StreamFilter::All,
            log_query: String::new(),
            filtered_indices: Vec::new(),
            active_match_idx: 0,
            aggregate_mode: false,
            agg_dirty: false,
            agg_query: String::new(),
            agg_scope: AggScope::All,
            agg_level: AggLevel::All,
            agg_sort: AggSort::Desc,
            agg_rows: Vec::new(),
            agg_total_matched: 0,
            agg_session_count: 0,
            scenario_drawer_open: true,
            expanded_scenarios: HashSet::new(),
            active_scenarios: HashSet::new(),
            scenario_gens: HashMap::new(),
            running_menu_open: false,
            edit_modal: None,
            scenario_modal: None,
            settings_modal: None,
            grants_modal: None,
            port_modal: None,
            palette_modal: None,
            confirm_modal: None,
            next_log_id: 1,
            status_toast: None,
            _subscriptions: vec![s1, s2, s3, s4],
        };
        app.select_first_command(cx);
        app
    }

    pub fn shutdown(&self) {
        self.mcp_ctrl.shutdown();
        self.proc_mgr.shutdown_sync();
    }

    pub fn notify(
        &mut self,
        msg: impl Into<String>,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let s = msg.into();
        self.status_toast = Some(s.clone());
        if let Some(w) = window {
            w.push_notification(Notification::info(s), cx);
        }
        cx.notify();
    }

    pub fn notify_err(
        &mut self,
        msg: impl Into<String>,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let s = msg.into();
        self.status_toast = Some(s.clone());
        if let Some(w) = window {
            w.push_notification(Notification::error(s), cx);
        }
        cx.notify();
    }

    pub fn copy_text(
        &mut self,
        text: impl Into<String>,
        msg: &str,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
        self.notify(msg, window, cx);
    }

    pub fn copy_selected_logs(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        let text = self
            .selected_key
            .as_ref()
            .and_then(|k| self.logs_by_key.get(k))
            .map(|buf| {
                buf.iter()
                    .map(|e| e.parsed.plain.as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        if text.is_empty() {
            return;
        }
        self.copy_text(text, "已复制当前日志", window, cx);
    }

    pub fn persist_config(&mut self, cx: &mut Context<Self>) {
        if self.load_error.is_some() {
            return;
        }
        let _guard = self.tokio_rt.enter();
        match self.mcp_ctrl.save_config(&self.config) {
            Ok(status) => self.mcp_status = status,
            Err(e) => self.status_toast = Some(e),
        }
        cx.notify();
    }

    pub fn reload_config_from_disk(&mut self, cx: &mut Context<Self>) {
        match load_config() {
            Ok(cfg) => {
                self.load_error = None;
                self.proc_mgr.sync_command_alerts(&cfg);
                self.config = cfg;
                self.mcp_status = self.mcp_ctrl.status();
                self.apply_settings_to_theme(cx);
            }
            Err(e) => {
                self.load_error = Some(e.clone());
                self.status_toast = Some(e);
            }
        }
        cx.notify();
    }

    pub fn apply_settings_to_theme(&mut self, cx: &mut Context<Self>) {
        self.palette = apply_xon_theme(&self.config.settings, cx);
    }

    pub fn cycle_theme_preset(&mut self, cx: &mut Context<Self>) {
        let cur = normalize_theme_id(&self.config.settings.theme);
        let idx = THEME_PRESETS
            .iter()
            .position(|t| t.id == cur)
            .unwrap_or(0);
        let next = THEME_PRESETS[(idx + 1) % THEME_PRESETS.len()];
        self.config.settings.theme = next.id.into();
        self.config.settings.accent = next.default_accent.into();
        self.config.settings.custom_log_bg.clear();
        self.apply_settings_to_theme(cx);
        self.persist_config(cx);
        self.status_toast = Some(format!("主题: {}", next.name));
        cx.notify();
    }

    pub fn total_cpu_and_mem(&self) -> (f32, u64) {
        let mut cpu = 0.0f32;
        let mut mem = 0u64;
        for m in self.metrics_by_run_id.values() {
            cpu += m.cpu_percent;
            mem = mem.saturating_add(m.mem_mb);
        }
        ((cpu * 10.0).round() / 10.0, mem)
    }

    pub fn handle_core_event(&mut self, event: CoreEvent, cx: &mut Context<Self>) {
        match event {
            CoreEvent::Started(info) => {
                let key = command_key(&info.project_id, &info.command_id);
                self.manual_stop_keys.remove(&key);
                self.key_by_run_id.insert(info.run_id.clone(), key.clone());
                self.last_exit_by_key.remove(&key);
                self.running_by_key.insert(
                    key.clone(),
                    RunState {
                        pid: info.pid,
                        run_id: info.run_id,
                        command_name: info.command_name,
                        started_at_ms: info.started_at_ms,
                    },
                );
                self.push_sys_line(&key, format!("已启动 · PID {}", info.pid), true);
                if self.selected_key.as_deref() == Some(&key) {
                    self.recompute_filtered();
                    self.scroll_to_bottom_if_auto();
                }
                if self.aggregate_mode {
                    self.agg_dirty = true;
                }
            }
            CoreEvent::Log(chunk) => {
                let Some(key) = self.key_by_run_id.get(&chunk.run_id).cloned() else {
                    return;
                };
                if self.config.settings.log_persist {
                    let cmd_name = self
                        .running_by_key
                        .get(&key)
                        .map(|r| r.command_name.clone())
                        .unwrap_or_else(|| key.clone());
                    let persist_lines = chunk.lines.clone();
                    self.tokio_rt.spawn_blocking(move || {
                        append_log_lines(&cmd_name, &persist_lines);
                    });
                }

                let ts_str = format_hms(chunk.ts);
                let is_selected = self.selected_key.as_deref() == Some(&key);
                let simple_filter =
                    self.stream_filter == StreamFilter::All && self.log_query.trim().is_empty();
                let mut popped = false;
                let buf = self.logs_by_key.entry(key.clone()).or_default();

                for (idx, text) in chunk.lines.into_iter().enumerate() {
                    let parsed = parse_ansi_line(chunk.stream, &text);
                    if idx == 0 && chunk.replace_first {
                        if let Some(last) = buf.back_mut() {
                            if !last.is_sys && last.stream == chunk.stream {
                                last.ts_ms = chunk.ts;
                                last.ts_str = ts_str.clone();
                                last.parsed = parsed;
                                continue;
                            }
                        }
                    }
                    let id = self.next_log_id;
                    self.next_log_id += 1;
                    buf.push_back(LogEntry {
                        id,
                        ts_ms: chunk.ts,
                        ts_str: ts_str.clone(),
                        stream: chunk.stream,
                        parsed,
                        is_sys: false,
                        sys_ok: true,
                    });
                    while buf.len() > MAX_LOG_LINES {
                        buf.pop_front();
                        popped = true;
                    }
                }

                if is_selected {
                    if simple_filter && !popped {
                        let target_len = self.logs_by_key.get(&key).map_or(0, VecDeque::len);
                        let cur_len = self.filtered_indices.len();
                        if target_len >= cur_len {
                            self.filtered_indices.extend(cur_len..target_len);
                        } else {
                            self.recompute_filtered();
                        }
                    } else {
                        self.recompute_filtered();
                    }
                    self.scroll_to_bottom_if_auto();
                }
                if self.aggregate_mode {
                    self.agg_dirty = true;
                }
            }
            CoreEvent::Exit(exit) => {
                let Some(key) = self.key_by_run_id.remove(&exit.run_id) else {
                    return;
                };
                self.ports_by_run_id.remove(&exit.run_id);
                self.metrics_by_run_id.remove(&exit.run_id);
                let cmd_name = self
                    .running_by_key
                    .get(&key)
                    .map(|r| r.command_name.clone())
                    .unwrap_or_else(|| key.clone());
                if self
                    .running_by_key
                    .get(&key)
                    .is_some_and(|r| r.run_id == exit.run_id)
                {
                    self.running_by_key.remove(&key);
                    self.last_exit_by_key.insert(
                        key.clone(),
                        ExitInfo {
                            code: exit.code,
                            duration_ms: exit.duration_ms,
                        },
                    );
                }

                let ok = exit.code == Some(0);
                let was_manual = self.manual_stop_keys.remove(&key);
                let mut extra_note = String::new();

                // 崩溃快照归档
                if !ok && !was_manual && self.config.settings.crash_snapshot {
                    if let Some(buf) = self.logs_by_key.get(&key) {
                        let lines: Vec<String> =
                            buf.iter().map(|e| e.parsed.plain.clone()).collect();
                        let name_clone = cmd_name.clone();
                        let code = exit.code;
                        self.tokio_rt.spawn_blocking(move || {
                            let _ = write_crash_snapshot(&name_clone, code, &lines);
                        });
                        extra_note = " · 已归档快照".into();
                    }
                }

                let msg = match exit.code {
                    Some(c) => format!(
                        "已退出 · code={c} · {:.1}s{extra_note}",
                        exit.duration_ms as f64 / 1000.0
                    ),
                    None => format!("已停止 · {:.1}s", exit.duration_ms as f64 / 1000.0),
                };
                self.push_sys_line(&key, msg, ok || was_manual);

                if self.selected_key.as_deref() == Some(&key) {
                    self.recompute_filtered();
                    self.scroll_to_bottom_if_auto();
                }
                if self.aggregate_mode {
                    self.agg_dirty = true;
                }

                // Watchdog 自动重启（非手动停止、非 0 退出、60s 内最多 3 次）
                if !ok && !was_manual {
                    if let Some((pid, cid)) = key.split_once("::") {
                        let should_restart = locate_command(&self.config, pid, cid)
                            .is_some_and(|(_, c)| c.auto_restart && !is_task_command(c));
                        if should_restart {
                            let now = now_ms();
                            let hist = self.restart_history.entry(key.clone()).or_default();
                            hist.retain(|&t| now.saturating_sub(t) < 60_000);
                            if hist.len() < 3 {
                                hist.push(now);
                                let pid_s = pid.to_owned();
                                let cid_s = cid.to_owned();
                                self.push_sys_line(&key, "Watchdog: 1.5s 后自动重启".into(), true);
                                cx.spawn(async move |this, cx| {
                                    cx.background_executor()
                                        .timer(Duration::from_millis(1500))
                                        .await;
                                    let _ = this.update(cx, |app, cx| {
                                        app.start_command(&pid_s, &cid_s, cx);
                                    });
                                })
                                .detach();
                            } else {
                                self.push_sys_line(
                                    &key,
                                    "Watchdog: 60s 内重启达上限，已停止自动拉起".into(),
                                    false,
                                );
                            }
                        }
                    }
                }
            }
            CoreEvent::ErrorAlert(alert) => {
                self.status_toast = Some(format!(
                    "{}: {} ({} 条)",
                    alert.command_name, alert.summary, alert.count
                ));
            }
            CoreEvent::McpStatus(status) => {
                self.mcp_status = status;
            }
            CoreEvent::ConfigChanged => {
                if let Ok(cfg) = load_config() {
                    self.config = cfg;
                    self.apply_settings_to_theme(cx);
                }
            }
            CoreEvent::ScenarioState {
                scenario_id,
                active,
            } => {
                if active {
                    self.active_scenarios.insert(scenario_id);
                } else {
                    self.active_scenarios.remove(&scenario_id);
                }
            }
        }
    }

    pub fn push_sys_line(&mut self, key: &str, msg: String, ok: bool) {
        let id = self.next_log_id;
        self.next_log_id += 1;
        let ts = now_ms();
        let buf = self.logs_by_key.entry(key.to_owned()).or_default();
        buf.push_back(LogEntry {
            id,
            ts_ms: ts,
            ts_str: format_hms(ts),
            stream: "sys",
            parsed: ParsedLine {
                plain: msg,
                segments: Vec::new(),
                severity: if ok {
                    LineSeverity::Normal
                } else {
                    LineSeverity::Error
                },
            },
            is_sys: true,
            sys_ok: ok,
        });
        while buf.len() > MAX_LOG_LINES {
            buf.pop_front();
        }
    }

    pub fn scroll_to_bottom_if_auto(&mut self) {
        if self.auto_scroll && !self.filtered_indices.is_empty() {
            self.log_scroll
                .scroll_to_item(self.filtered_indices.len() - 1, ScrollStrategy::Bottom);
        }
    }

    pub fn recompute_filtered(&mut self) {
        self.filtered_indices.clear();
        let Some(key) = &self.selected_key else {
            return;
        };
        let Some(buf) = self.logs_by_key.get(key) else {
            return;
        };
        let q = self.log_query.trim().to_ascii_lowercase();
        if q.is_empty() && self.stream_filter == StreamFilter::All {
            self.filtered_indices.extend(0..buf.len());
        } else {
            for (idx, line) in buf.iter().enumerate() {
                let stream_ok = match self.stream_filter {
                    StreamFilter::All => true,
                    StreamFilter::Out => line.stream == "out" || line.is_sys,
                    StreamFilter::Err => line.stream == "err" || line.is_sys,
                    StreamFilter::ErrorOnly => {
                        line.parsed.severity == LineSeverity::Error || line.is_sys
                    }
                };
                if !stream_ok {
                    continue;
                }
                if !q.is_empty() && !line.parsed.plain.to_ascii_lowercase().contains(&q) {
                    continue;
                }
                self.filtered_indices.push(idx);
            }
        }
        if self.filtered_indices.is_empty() {
            self.active_match_idx = 0;
        } else {
            self.active_match_idx = self.active_match_idx.min(self.filtered_indices.len() - 1);
        }
    }

    pub fn step_match(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.filtered_indices.is_empty() {
            return;
        }
        let len = self.filtered_indices.len() as isize;
        self.active_match_idx = ((self.active_match_idx as isize + delta).rem_euclid(len)) as usize;
        self.auto_scroll = false;
        self.log_scroll
            .scroll_to_item(self.active_match_idx, ScrollStrategy::Center);
        cx.notify();
    }

    /// 索引级排序再截断，仅克隆最终展示的前 2000 条，避免全量深拷贝
    pub fn recompute_aggregate(&mut self) {
        self.agg_dirty = false;
        let q = self.agg_query.trim().to_ascii_lowercase();

        let keys: Vec<String> = self.logs_by_key.keys().cloned().collect();
        let mut meta_by_key: Vec<(String, String, String, bool)> = Vec::with_capacity(keys.len());
        let mut index_hits: Vec<(u64, u64, usize, usize)> = Vec::new();
        let mut sessions = 0usize;

        for key in keys {
            let is_running = self.running_by_key.contains_key(&key);
            if self.agg_scope == AggScope::Running && !is_running {
                continue;
            }
            sessions += 1;
            let (proj_name, cmd_name) = key
                .split_once("::")
                .and_then(|(pid, cid)| locate_command(&self.config, pid, cid))
                .map(|(p, c)| (p.name.clone(), c.name.clone()))
                .unwrap_or_else(|| (String::new(), key.clone()));

            let svc_matches = !q.is_empty()
                && (proj_name.to_ascii_lowercase().contains(&q)
                    || cmd_name.to_ascii_lowercase().contains(&q));

            let k_idx = meta_by_key.len();
            meta_by_key.push((key.clone(), proj_name, cmd_name, is_running));

            if let Some(buf) = self.logs_by_key.get(&key) {
                for (b_idx, line) in buf.iter().enumerate() {
                    if line.is_sys {
                        continue;
                    }
                    match self.agg_level {
                        AggLevel::All => {}
                        AggLevel::Err if line.stream != "err" => continue,
                        AggLevel::Error if line.parsed.severity != LineSeverity::Error => continue,
                        _ => {}
                    }
                    if !q.is_empty()
                        && !svc_matches
                        && !line.parsed.plain.to_ascii_lowercase().contains(&q)
                    {
                        continue;
                    }
                    index_hits.push((line.ts_ms, line.id, k_idx, b_idx));
                }
            }
        }

        match self.agg_sort {
            AggSort::Desc => {
                index_hits.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)))
            }
            AggSort::Asc => {
                index_hits.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)))
            }
        }

        self.agg_total_matched = index_hits.len();
        self.agg_session_count = sessions;
        index_hits.truncate(2000);

        self.agg_rows = index_hits
            .into_iter()
            .filter_map(|(_, _, k_idx, b_idx)| {
                let (key, proj_name, cmd_name, is_running) = &meta_by_key[k_idx];
                let line = self.logs_by_key.get(key)?.get(b_idx)?;
                Some(AggRow {
                    key: key.clone(),
                    id: line.id,
                    ts_str: line.ts_str.clone(),
                    project_name: proj_name.clone(),
                    command_name: cmd_name.clone(),
                    is_running: *is_running,
                    stream: line.stream,
                    severity: line.parsed.severity,
                    plain: line.parsed.plain.clone(),
                })
            })
            .collect();
    }

    pub fn open_palette_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索服务、方案、主题或动作…"));
        let sub = cx.subscribe(&query_input, |this, inp, ev: &InputEvent, cx| match ev {
            InputEvent::Change => {
                if let Some(pm) = &mut this.palette_modal {
                    pm.query = inp.read(cx).value().to_string();
                    pm.selected_idx = 0;
                    cx.notify();
                }
            }
            InputEvent::PressEnter { .. } => {
                this.execute_palette_selected(cx);
            }
            _ => {}
        });
        self._subscriptions.push(sub);
        self.palette_modal = Some(PaletteModalState {
            query_input,
            query: String::new(),
            selected_idx: 0,
        });
        cx.notify();
    }

    pub fn sorted_env_text(map: &HashMap<String, String>) -> String {
        let ordered: BTreeMap<&String, &String> = map.iter().collect();
        ordered
            .into_iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn all_projects_list(&self) -> Vec<xon_core::Project> {
        all_projects(&self.config).into_iter().cloned().collect()
    }

    pub fn open_settings_modal(
        &mut self,
        section: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let s = &self.config.settings;
        let fonts = available_font_families(cx);
        self.settings_modal = Some(SettingsModalState {
            active_section: section,
            theme_id: normalize_theme_id(&s.theme).to_owned(),
            accent_input: cx
                .new(|cx| InputState::new(window, cx).default_value(s.accent.clone()).placeholder("#4DA3FF")),
            custom_log_bg_input: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(s.custom_log_bg.clone())
                    .placeholder("留空跟随主题，如 #101318")
            }),
            ui_font_input: cx
                .new(|cx| InputState::new(window, cx).default_value(s.ui_font.clone()).placeholder("Microsoft YaHei UI")),
            log_font_input: cx
                .new(|cx| InputState::new(window, cx).default_value(s.log_font.clone()).placeholder("JetBrains Mono")),
            ui_size: s.ui_font_size,
            log_size: s.log_font_size,
            log_line_height: s.log_line_height,
            density: s.density.clone(),
            radius: s.radius.clone(),
            text_rendering: s.text_rendering.clone(),
            close_action: s.close_action.clone(),
            log_persist: s.log_persist,
            crash_snapshot: s.crash_snapshot,
            system_fonts: fonts,
            font_picker_target: None,
            font_search_input: cx.new(|cx| InputState::new(window, cx).placeholder("搜索字体…")),
            error_msg: None,
        });
        cx.notify();
    }
}

pub fn open_save_target(target: &str) -> Result<Option<String>, String> {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        open_browser(trimmed)?;
        Ok(None)
    } else if trimmed.starts_with('/') || trimmed.starts_with('~') {
        Ok(Some(format!("远端目录: {trimmed}")))
    } else {
        open_dir_in_explorer(trimmed)?;
        Ok(None)
    }
}
