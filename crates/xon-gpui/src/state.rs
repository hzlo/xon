use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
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
    AppContext as _, ClipboardItem, Context, Entity, PathPromptOptions,
    ScrollStrategy, Subscription, UniformListScrollHandle, Window,
};
use tokio::sync::mpsc;
use xon_core::{
    ansi::{LineSeverity, ParsedLine, parse_ansi_line},
    all_projects, command_key,
    config::{export_config, import_config, load_config, now_ms},
    effective_cwd, gen_id, guess_ports_from_cmd, is_pipeline_command,
    is_task_command, locate_command,
    mcp_control::McpControl,
    merged_env,
    model::{
        AppConfig, AuthorizedCommand, CommandSpec, CoreEvent, McpStatus, PipelineSpec, Project,
        Scenario, ScenarioItem, StartRequest,
    },
    net_ports::PortOccupant,
    pipeline::{build_pipeline_start_request, format_pipeline_summary},
    process::{ProcessManager, open_browser, open_dir_in_explorer},
    updater::{
        ReleaseInfo, check_latest_release, download_and_prepare_update, fetch_latest_release,
        is_newer_version, launch_prepared_update,
    },
};

use crate::theme::{XonPalette, apply_xon_theme, available_font_families, format_hms};

pub const MAX_LOG_LINES: usize = 5000;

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
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SidebarStatusFilter {
    All,
    Running,
    Error,
    Task,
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
    pub shell: String,
    pub cmd_kind: String, // "service" | "task" | "pipeline"
    pub notify_on_error: bool,
    pub env_input: Entity<TextareaState>,
    // Pipeline fields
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
    pub error_msg: Option<String>,
}

pub struct SettingsModalState {
    pub active_section: &'static str, // "appearance" | "general" | "mcp"
    pub search_input: Entity<InputState>,
    pub dark_mode: bool,
    pub accent_input: Entity<InputState>,
    pub ui_font_input: Entity<InputState>,
    pub log_font_input: Entity<InputState>,
    pub ui_size: u32,
    pub log_size: u32,
    pub close_action: String,
    pub launcher_enabled: bool,
    pub launcher_hotkey_input: Entity<InputState>,
    pub system_fonts: Vec<String>,
    pub font_picker_target: Option<&'static str>, // "ui" | "log"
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

#[derive(Clone, Copy)]
pub struct ModalResizeDrag {
    pub modal_id: &'static str,
    pub start_mouse: gpui_kit::Point<gpui_kit::Pixels>,
    pub start_size: (f32, f32),
    pub resize_x: bool,
    pub resize_y: bool,
}

pub struct UpdateModalState {
    pub checking: bool,
    pub installing: bool,
    pub progress_pct: u32,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub release: Option<ReleaseInfo>,
    pub has_update: bool,
    pub status_text: String,
    pub error_msg: Option<String>,
}

pub struct XonApp {
    pub(crate) config: AppConfig,
    pub(crate) load_error: Option<String>,
    pub(crate) palette: XonPalette,
    pub(crate) dark_mode: bool,
    pub(crate) now_ms: u64,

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
    pub(crate) confirm_modal: Option<ConfirmModalState>,
    pub(crate) update_modal: Option<UpdateModalState>,
    pub(crate) available_update: Option<ReleaseInfo>,

    pub(crate) modal_sizes: HashMap<&'static str, (f32, f32)>,
    pub(crate) modal_resize_drag: Option<ModalResizeDrag>,

    pub(crate) next_log_id: u64,
    pub(crate) status_toast: Option<String>,
    pub(crate) tray_tx: mpsc::UnboundedSender<crate::tray::TrayAction>,
    pub(crate) _subscriptions: Vec<Subscription>,
}

impl XonApp {
    pub fn new(
        window: &mut Window,
        tray_tx: mpsc::UnboundedSender<crate::tray::TrayAction>,
        cx: &mut Context<Self>,
    ) -> Self {
        let (config, load_error) = match load_config() {
            Ok(c) => (c, None),
            Err(e) => (AppConfig::default(), Some(e)),
        };
        let dark_mode = !config.settings.theme.eq_ignore_ascii_case("light");
        let palette = apply_xon_theme(
            dark_mode,
            &config.settings.accent,
            &config.settings.ui_font,
            &config.settings.log_font,
            config.settings.ui_font_size,
            config.settings.log_font_size,
            cx,
        );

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
            cx.new(|cx| InputState::new(window, cx).placeholder("过滤服务、命令与端口…"));
        let log_search_input = cx.new(|cx| InputState::new(window, cx).placeholder("过滤日志…"));
        let agg_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("跨服务搜索关键词、服务名或 traceId…")
        });
        let stdin_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("输入并回车发送至标准输入…"));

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

        cx.spawn(async move |this, cx| {
            while let Some(ev) = events_rx.recv().await {
                let ok = this.update(cx, |app, cx| {
                    app.handle_core_event(ev);
                    cx.notify();
                });
                if ok.is_err() {
                    break;
                }
            }
        })
        .detach();

        // 1s 运行耗时刷新 + 3s 监听端口探测
        let port_mgr = Arc::clone(&proc_mgr);
        cx.spawn(async move |this, cx| {
            let mut tick: u32 = 0;
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                tick = tick.wrapping_add(1);
                let has_running = this
                    .read_with(cx, |app, _| !app.running_by_key.is_empty())
                    .unwrap_or(false);
                if has_running {
                    let _ = this.update(cx, |app, cx| {
                        app.now_ms = now_ms();
                        cx.notify();
                    });
                }
                if tick % 3 == 0 && has_running {
                    let mgr = Arc::clone(&port_mgr);
                    let ports: HashMap<String, Vec<u16>> = cx
                        .background_executor()
                        .spawn(async move {
                            mgr.collect_running_ports()
                                .into_iter()
                                .map(|s| (s.run_id, s.ports))
                                .collect()
                        })
                        .await;
                    let _ = this.update(cx, |app, cx| {
                        if app.ports_by_run_id != ports {
                            app.ports_by_run_id = ports;
                            cx.notify();
                        }
                    });
                }
            }
        })
        .detach();

        // 启动后延迟 3 秒静默检查一次 GitHub 新版本
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let res = cx
                .background_executor()
                .spawn(async move { check_latest_release(env!("CARGO_PKG_VERSION")) })
                .await;
            if let Ok(Some(info)) = res {
                let _ = this.update(cx, |app, cx| {
                    app.available_update = Some(info);
                    cx.notify();
                });
            }
        })
        .detach();

        let mut app = Self {
            config,
            load_error,
            palette,
            dark_mode,
            now_ms: now_ms(),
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
            confirm_modal: None,
            update_modal: None,
            available_update: None,
            modal_sizes: HashMap::new(),
            modal_resize_drag: None,
            next_log_id: 1,
            status_toast: None,
            tray_tx,
            _subscriptions: vec![s1, s2, s3, s4],
        };
        app.select_first_command(cx);
        app
    }

    pub fn shutdown(&self) {
        self.mcp_ctrl.shutdown();
        self.proc_mgr.shutdown_sync();
    }

    pub fn notify(&mut self, msg: impl Into<String>, window: Option<&mut Window>, cx: &mut Context<Self>) {
        let s = msg.into();
        self.status_toast = Some(s.clone());
        if let Some(w) = window {
            w.push_notification(Notification::info(s), cx);
        }
        cx.notify();
    }

    pub fn notify_err(&mut self, msg: impl Into<String>, window: Option<&mut Window>, cx: &mut Context<Self>) {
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

    pub fn persist_config(&mut self, cx: &mut Context<Self>) {
        if self.load_error.is_some() {
            return;
        }
        let _guard = self.tokio_rt.enter();
        match self.mcp_ctrl.save_config(&self.config) {
            Ok(status) => {
                self.mcp_status = status;
            }
            Err(e) => {
                self.status_toast = Some(e);
            }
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
        self.dark_mode = !self.config.settings.theme.eq_ignore_ascii_case("light");
        self.palette = apply_xon_theme(
            self.dark_mode,
            &self.config.settings.accent,
            &self.config.settings.ui_font,
            &self.config.settings.log_font,
            self.config.settings.ui_font_size,
            self.config.settings.log_font_size,
            cx,
        );
    }

    pub fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.dark_mode = !self.dark_mode;
        self.config.settings.theme = if self.dark_mode { "dark" } else { "light" }.into();
        self.apply_settings_to_theme(cx);
        self.persist_config(cx);
        cx.notify();
    }

    pub fn export_config_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dir = PathBuf::from(".");
        let rx = cx.prompt_for_new_path(&dir, Some("xon-config.json"));
        let config = self.config.clone();
        let wh = window.window_handle();
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(path))) = rx.await {
                let res = export_config(&path, &config);
                let _ = cx.update_window(wh, |_, window, cx| {
                    let _ = this.update(cx, |app, cx| match res {
                        Ok(()) => app.notify("配置已导出", Some(window), cx),
                        Err(e) => app.notify_err(e, Some(window), cx),
                    });
                });
            }
        })
        .detach();
    }

    pub fn import_config_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择要导入的 xon 配置文件".into()),
        });
        let wh = window.window_handle();
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(path) = paths.into_iter().next() {
                    let res = import_config(&path);
                    let _ = cx.update_window(wh, |_, window, cx| {
                        let _ = this.update(cx, |app, cx| match res {
                            Ok(cfg) => {
                                app.config = cfg;
                                app.load_error = None;
                                app.apply_settings_to_theme(cx);
                                app.persist_config(cx);
                                app.notify("配置已导入", Some(window), cx);
                            }
                            Err(e) => app.notify_err(e, Some(window), cx),
                        });
                    });
                }
            }
        })
        .detach();
    }

    pub fn pick_folder_for_input(&mut self, target: Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("选择目录".into()),
        });
        let wh = window.window_handle();
        cx.spawn(async move |_, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(path) = paths.into_iter().next() {
                    let s = path.to_string_lossy().to_string();
                    let _ = cx.update_window(wh, |_, window, cx| {
                        target.update(cx, |inp, cx| inp.set_value(s, window, cx));
                    });
                }
            }
        })
        .detach();
    }

    pub fn all_projects_list(&self) -> Vec<Project> {
        all_projects(&self.config).into_iter().cloned().collect()
    }

    pub fn select_first_command(&mut self, cx: &mut Context<Self>) {
        let first = all_projects(&self.config)
            .into_iter()
            .find_map(|p| p.commands.first().map(|c| (p.id.clone(), c.id.clone())));
        if let Some((pid, cid)) = first {
            self.select_command(&pid, &cid, cx);
        }
    }

    pub fn select_command(&mut self, project_id: &str, command_id: &str, cx: &mut Context<Self>) {
        let key = command_key(project_id, command_id);
        if !self.open_tabs.iter().any(|t| t.key == key) {
            if let Some((_, cmd)) = locate_command(&self.config, project_id, command_id) {
                self.open_tabs.push(TabItem {
                    key: key.clone(),
                    name: cmd.name.clone(),
                });
            }
        }
        self.aggregate_mode = false;
        self.selected_key = Some(key);
        self.recompute_filtered();
        self.scroll_to_bottom_if_auto();
        cx.notify();
    }

    pub fn close_tab(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(idx) = self.open_tabs.iter().position(|t| t.key == key) else {
            return;
        };
        self.open_tabs.remove(idx);
        if self.selected_key.as_deref() == Some(key) {
            self.selected_key = if self.open_tabs.is_empty() {
                None
            } else {
                Some(self.open_tabs[idx.min(self.open_tabs.len() - 1)].key.clone())
            };
            self.recompute_filtered();
        }
        cx.notify();
    }

    pub fn close_other_tabs(&mut self, key: &str, cx: &mut Context<Self>) {
        self.open_tabs.retain(|t| t.key == key);
        self.selected_key = self.open_tabs.first().map(|t| t.key.clone());
        self.recompute_filtered();
        cx.notify();
    }

    pub fn close_tabs_left(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(idx) = self.open_tabs.iter().position(|t| t.key == key) {
            self.open_tabs.drain(0..idx);
            if !self.open_tabs.iter().any(|t| Some(&t.key) == self.selected_key.as_ref()) {
                self.selected_key = Some(key.to_owned());
                self.recompute_filtered();
            }
            cx.notify();
        }
    }

    pub fn close_tabs_right(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(idx) = self.open_tabs.iter().position(|t| t.key == key) {
            self.open_tabs.truncate(idx + 1);
            if !self.open_tabs.iter().any(|t| Some(&t.key) == self.selected_key.as_ref()) {
                self.selected_key = Some(key.to_owned());
                self.recompute_filtered();
            }
            cx.notify();
        }
    }

    pub fn close_exited_tabs(&mut self, cx: &mut Context<Self>) {
        let running = &self.running_by_key;
        self.open_tabs.retain(|t| running.contains_key(&t.key));
        if !self.open_tabs.iter().any(|t| Some(&t.key) == self.selected_key.as_ref()) {
            self.selected_key = self.open_tabs.first().map(|t| t.key.clone());
            self.recompute_filtered();
        }
        cx.notify();
    }

    pub fn close_all_tabs(&mut self, cx: &mut Context<Self>) {
        self.open_tabs.clear();
        self.selected_key = None;
        self.filtered_indices.clear();
        cx.notify();
    }

    pub fn ports_for_key(&self, key: &str, cmd_text: &str) -> Vec<(u16, bool)> {
        if let Some(run) = self.running_by_key.get(key) {
            if let Some(live) = self.ports_by_run_id.get(&run.run_id) {
                if !live.is_empty() {
                    return live.iter().map(|&p| (p, true)).collect();
                }
            }
        }
        guess_ports_from_cmd(cmd_text)
            .into_iter()
            .map(|p| (p, false))
            .collect()
    }

    pub fn start_command(&mut self, project_id: &str, command_id: &str, cx: &mut Context<Self>) {
        let Some((project, cmd)) = locate_command(&self.config, project_id, command_id) else {
            return;
        };
        let key = command_key(project_id, command_id);
        if self.running_by_key.contains_key(&key) {
            return;
        }
        let req = if is_pipeline_command(cmd) {
            match build_pipeline_start_request(project, cmd) {
                Ok(r) => r,
                Err(e) => {
                    self.push_sys_line(&key, format!("流水线参数校验失败: {e}"), false);
                    self.status_toast = Some(e);
                    self.select_command(project_id, command_id, cx);
                    return;
                }
            }
        } else {
            StartRequest {
                project_id: project.id.clone(),
                command_id: cmd.id.clone(),
                command_name: cmd.name.clone(),
                cmd: cmd.cmd.clone(),
                stop_cmd: cmd.stop_cmd.clone(),
                shell: cmd.shell.clone(),
                cwd: effective_cwd(project, cmd),
                env: merged_env(project, cmd),
                load_dot_env: project.load_dot_env,
                notify_on_error: cmd.notify_on_error,
            }
        };

        let _guard = self.tokio_rt.enter();
        match self.proc_mgr.start_process(req) {
            Ok(_) => {
                self.select_command(project_id, command_id, cx);
                self.status_toast = None;
            }
            Err(e) => {
                self.push_sys_line(&key, format!("启动失败: {e}"), false);
                self.status_toast = Some(e);
                self.recompute_filtered();
            }
        }
        cx.notify();
    }

    pub fn stop_command(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(run) = self.running_by_key.get(key).cloned() else {
            return;
        };
        let mgr = Arc::clone(&self.proc_mgr);
        let rt = Arc::clone(&self.tokio_rt);
        let key_owned = key.to_owned();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { rt.block_on(mgr.stop_process(&run.run_id)) })
                .await;
            if let Err(e) = res {
                let _ = this.update(cx, |app, cx| {
                    app.push_sys_line(&key_owned, format!("停止失败: {e}"), false);
                    app.status_toast = Some(e);
                    app.recompute_filtered();
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn restart_command(&mut self, project_id: &str, command_id: &str, cx: &mut Context<Self>) {
        let key = command_key(project_id, command_id);
        let pid = project_id.to_owned();
        let cid = command_id.to_owned();
        if let Some(run) = self.running_by_key.get(&key).cloned() {
            let mgr = Arc::clone(&self.proc_mgr);
            let rt = Arc::clone(&self.tokio_rt);
            cx.spawn(async move |this, cx| {
                let _ = cx
                    .background_executor()
                    .spawn(async move {
                        rt.block_on(mgr.stop_and_wait_exit(&run.run_id, |_| true))
                    })
                    .await;
                let _ = this.update(cx, |app, cx| {
                    app.start_command(&pid, &cid, cx);
                });
            })
            .detach();
        } else {
            self.start_command(&pid, &cid, cx);
        }
    }

    pub fn start_project_all(&mut self, project_id: &str, cx: &mut Context<Self>) {
        let cmds: Vec<String> = self
            .all_projects_list()
            .into_iter()
            .find(|p| p.id == project_id)
            .map(|p| p.commands.into_iter().map(|c| c.id).collect())
            .unwrap_or_default();
        for cid in cmds {
            self.start_command(project_id, &cid, cx);
        }
    }

    pub fn stop_project_all(&mut self, project_id: &str, cx: &mut Context<Self>) {
        let keys: Vec<String> = self
            .running_by_key
            .keys()
            .filter(|k| k.starts_with(&format!("{project_id}::")))
            .cloned()
            .collect();
        for k in keys {
            self.stop_command(&k, cx);
        }
    }

    pub fn stop_all_running(&mut self, cx: &mut Context<Self>) {
        self.running_menu_open = false;
        self.mcp_ctrl.cancel_all_scenarios();
        for gen in self.scenario_gens.values_mut() {
            *gen = gen.wrapping_add(1);
        }
        self.active_scenarios.clear();
        let mgr = Arc::clone(&self.proc_mgr);
        let rt = Arc::clone(&self.tokio_rt);
        cx.spawn(async move |this, cx| {
            let _ = cx
                .background_executor()
                .spawn(async move { rt.block_on(mgr.stop_all_processes()) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.status_toast = Some("已停止全部运行中命令".into());
                cx.notify();
            });
        })
        .detach();
    }

    pub fn send_stdin_current(&mut self, cx: &mut Context<Self>) {
        let Some(key) = &self.selected_key else {
            return;
        };
        let Some(run) = self.running_by_key.get(key).cloned() else {
            return;
        };
        let text = self.stdin_input.read(cx).value().to_string();
        if text.is_empty() {
            return;
        }
        let mgr = Arc::clone(&self.proc_mgr);
        let rt = Arc::clone(&self.tokio_rt);
        let key_owned = key.clone();
        let echo = text.clone();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { rt.block_on(mgr.send_input(run.pid, text)) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => {
                    app.push_sys_line(&key_owned, format!("stdin > {echo}"), true);
                    app.recompute_filtered();
                    app.scroll_to_bottom_if_auto();
                    cx.notify();
                }
                Err(e) => {
                    app.status_toast = Some(e);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn run_scenario(&mut self, scenario_id: &str, cx: &mut Context<Self>) {
        let Some(scenario) = self
            .config
            .scenarios
            .iter()
            .find(|s| s.id == scenario_id)
            .cloned()
        else {
            return;
        };
        if scenario.items.is_empty() {
            self.status_toast = Some(format!("方案「{}」尚未包含命令", scenario.name));
            cx.notify();
            return;
        }
        let gen = self
            .scenario_gens
            .entry(scenario_id.to_owned())
            .and_modify(|g| *g = g.wrapping_add(1))
            .or_insert(1);
        let cur_gen = *gen;
        self.active_scenarios.insert(scenario_id.to_owned());

        let sid = scenario_id.to_owned();
        let items = scenario.items;
        cx.spawn(async move |this, cx| {
            let mut started_any = false;
            for item in items {
                let is_cur = this
                    .read_with(cx, |app, _| app.scenario_gens.get(&sid).copied() == Some(cur_gen))
                    .unwrap_or(false);
                if !is_cur {
                    return;
                }
                if item.delay_seconds > 0 {
                    cx.background_executor()
                        .timer(Duration::from_secs(u64::from(item.delay_seconds)))
                        .await;
                } else if started_any {
                    cx.background_executor()
                        .timer(Duration::from_millis(350))
                        .await;
                }
                let ok = this.update(cx, |app, cx| {
                    if app.scenario_gens.get(&sid).copied() == Some(cur_gen) {
                        app.start_command(&item.project_id, &item.command_id, cx);
                    }
                });
                if ok.is_err() {
                    return;
                }
                started_any = true;
            }
            let _ = this.update(cx, |app, cx| {
                if app.scenario_gens.get(&sid).copied() == Some(cur_gen) {
                    app.active_scenarios.remove(&sid);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn stop_scenario(&mut self, scenario_id: &str, cx: &mut Context<Self>) {
        if let Some(g) = self.scenario_gens.get_mut(scenario_id) {
            *g = g.wrapping_add(1);
        }
        self.active_scenarios.remove(scenario_id);
        let items = self
            .config
            .scenarios
            .iter()
            .find(|s| s.id == scenario_id)
            .map(|s| s.items.clone())
            .unwrap_or_default();
        for it in items {
            let key = command_key(&it.project_id, &it.command_id);
            if self.running_by_key.contains_key(&key) {
                self.stop_command(&key, cx);
            }
        }
        cx.notify();
    }

    pub fn toggle_collapse_all(&mut self, cx: &mut Context<Self>) {
        self.all_collapsed = !self.all_collapsed;
        let collapsed = self.all_collapsed;
        for p in &mut self.config.projects {
            p.collapsed = collapsed;
        }
        self.persist_config(cx);
    }

    pub fn toggle_project_collapsed(&mut self, project_id: &str, cx: &mut Context<Self>) {
        if let Some(p) = self.config.projects.iter_mut().find(|p| p.id == project_id) {
            p.collapsed = !p.collapsed;
            self.persist_config(cx);
        }
    }

    pub fn move_project(&mut self, project_id: &str, delta: isize, cx: &mut Context<Self>) {
        if let Some(idx) = self.config.projects.iter().position(|p| p.id == project_id) {
            let next = (idx as isize + delta).clamp(0, (self.config.projects.len() - 1) as isize) as usize;
            if next != idx {
                let item = self.config.projects.remove(idx);
                self.config.projects.insert(next, item);
                self.persist_config(cx);
            }
        }
    }

    pub fn move_command(&mut self, project_id: &str, command_id: &str, delta: isize, to_top: bool, cx: &mut Context<Self>) {
        if let Some(p) = self.config.projects.iter_mut().find(|p| p.id == project_id) {
            if let Some(idx) = p.commands.iter().position(|c| c.id == command_id) {
                let next = if to_top {
                    0
                } else {
                    (idx as isize + delta).clamp(0, (p.commands.len() - 1) as isize) as usize
                };
                if next != idx {
                    let cmd = p.commands.remove(idx);
                    p.commands.insert(next, cmd);
                    self.persist_config(cx);
                }
            }
        }
    }

    pub fn duplicate_command(&mut self, project_id: &str, command_id: &str, cx: &mut Context<Self>) {
        if let Some(p) = self.config.projects.iter_mut().find(|p| p.id == project_id) {
            if let Some(idx) = p.commands.iter().position(|c| c.id == command_id) {
                let mut copy = p.commands[idx].clone();
                copy.id = gen_id("c");
                copy.name = format!("{} (副本)", copy.name);
                p.commands.insert(idx + 1, copy);
                self.persist_config(cx);
            }
        }
    }

    pub fn delete_project(&mut self, project_id: &str, cx: &mut Context<Self>) {
        self.stop_project_all(project_id, cx);
        let prefix = format!("{project_id}::");
        self.open_tabs.retain(|t| !t.key.starts_with(&prefix));
        if self.selected_key.as_ref().is_some_and(|k| k.starts_with(&prefix)) {
            self.selected_key = self.open_tabs.first().map(|t| t.key.clone());
            self.recompute_filtered();
        }
        xon_core::remove_project_in_config(&mut self.config, project_id);
        self.persist_config(cx);
    }

    pub fn delete_command(&mut self, project_id: &str, command_id: &str, cx: &mut Context<Self>) {
        let key = command_key(project_id, command_id);
        self.stop_command(&key, cx);
        self.open_tabs.retain(|t| t.key != key);
        if self.selected_key.as_deref() == Some(&key) {
            self.selected_key = self.open_tabs.first().map(|t| t.key.clone());
            self.recompute_filtered();
        }
        if let Some(p) = xon_core::find_project_mut(&mut self.config, project_id) {
            p.commands.retain(|c| c.id != command_id);
        }
        for s in &mut self.config.scenarios {
            s.items.retain(|it| !(it.project_id == project_id && it.command_id == command_id));
        }
        self.persist_config(cx);
    }

    pub fn move_scenario(&mut self, scenario_id: &str, delta: isize, cx: &mut Context<Self>) {
        if let Some(idx) = self.config.scenarios.iter().position(|s| s.id == scenario_id) {
            let next = (idx as isize + delta).clamp(0, (self.config.scenarios.len() - 1) as isize) as usize;
            if next != idx {
                let s = self.config.scenarios.remove(idx);
                self.config.scenarios.insert(next, s);
                self.persist_config(cx);
            }
        }
    }

    pub fn duplicate_scenario(&mut self, scenario_id: &str, cx: &mut Context<Self>) {
        if let Some(idx) = self.config.scenarios.iter().position(|s| s.id == scenario_id) {
            let mut copy = self.config.scenarios[idx].clone();
            copy.id = gen_id("s");
            copy.name = format!("{} (副本)", copy.name);
            self.config.scenarios.insert(idx + 1, copy);
            self.persist_config(cx);
        }
    }

    pub fn delete_scenario(&mut self, scenario_id: &str, cx: &mut Context<Self>) {
        self.stop_scenario(scenario_id, cx);
        self.config.scenarios.retain(|s| s.id != scenario_id);
        self.expanded_scenarios.remove(scenario_id);
        self.persist_config(cx);
    }

    pub fn clear_selected_log(&mut self, cx: &mut Context<Self>) {
        if let Some(key) = &self.selected_key {
            self.logs_by_key.remove(key);
            self.filtered_indices.clear();
            if self.aggregate_mode {
                self.recompute_aggregate();
            }
            cx.notify();
        }
    }

    pub fn handle_core_event(&mut self, event: CoreEvent) {
        match event {
            CoreEvent::Started(info) => {
                let key = command_key(&info.project_id, &info.command_id);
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
                    self.recompute_aggregate();
                }
            }
            CoreEvent::Log(chunk) => {
                let Some(key) = self.key_by_run_id.get(&chunk.run_id).cloned() else {
                    return;
                };
                let ts_str = format_hms(chunk.ts);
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
                    }
                }
                if self.selected_key.as_deref() == Some(&key) {
                    self.recompute_filtered();
                    self.scroll_to_bottom_if_auto();
                }
                if self.aggregate_mode {
                    self.recompute_aggregate();
                }
            }
            CoreEvent::Exit(exit) => {
                let Some(key) = self.key_by_run_id.remove(&exit.run_id) else {
                    return;
                };
                self.ports_by_run_id.remove(&exit.run_id);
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
                let msg = match exit.code {
                    Some(c) => format!("已退出 · code={c} · {:.1}s", exit.duration_ms as f64 / 1000.0),
                    None => format!("已终止 · {:.1}s", exit.duration_ms as f64 / 1000.0),
                };
                self.push_sys_line(&key, msg, ok);
                if self.selected_key.as_deref() == Some(&key) {
                    self.recompute_filtered();
                    self.scroll_to_bottom_if_auto();
                }
                if self.aggregate_mode {
                    self.recompute_aggregate();
                }
            }
            CoreEvent::ErrorAlert(alert) => {
                self.status_toast = Some(format!(
                    "{}: {} ({} 条错误)",
                    alert.command_name, alert.summary, alert.count
                ));
            }
            CoreEvent::McpStatus(status) => {
                self.mcp_status = status;
            }
            CoreEvent::ConfigChanged => {
                if let Ok(cfg) = load_config() {
                    self.config = cfg;
                    self.apply_settings_to_theme_no_cx();
                }
            }
            CoreEvent::ScenarioState { scenario_id, active } => {
                if active {
                    self.active_scenarios.insert(scenario_id);
                } else {
                    self.active_scenarios.remove(&scenario_id);
                }
            }
        }
    }

    fn apply_settings_to_theme_no_cx(&mut self) {
        self.dark_mode = !self.config.settings.theme.eq_ignore_ascii_case("light");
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
        for (idx, line) in buf.iter().enumerate() {
            let stream_ok = match self.stream_filter {
                StreamFilter::All => true,
                StreamFilter::Out => line.stream == "out" || line.is_sys,
                StreamFilter::Err => line.stream == "err" || line.is_sys,
            };
            if !stream_ok {
                continue;
            }
            if !q.is_empty() && !line.parsed.plain.to_ascii_lowercase().contains(&q) {
                continue;
            }
            self.filtered_indices.push(idx);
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

    pub fn recompute_aggregate(&mut self) {
        let q = self.agg_query.trim().to_ascii_lowercase();
        let mut rows: Vec<(u64, AggRow)> = Vec::new();
        let mut sessions = 0usize;

        for (key, buf) in &self.logs_by_key {
            let is_running = self.running_by_key.contains_key(key);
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

            for line in buf {
                if line.is_sys {
                    continue;
                }
                match self.agg_level {
                    AggLevel::All => {}
                    AggLevel::Err => {
                        if line.stream != "err" {
                            continue;
                        }
                    }
                    AggLevel::Error => {
                        if line.parsed.severity != LineSeverity::Error {
                            continue;
                        }
                    }
                }
                if !q.is_empty() && !svc_matches && !line.parsed.plain.to_ascii_lowercase().contains(&q) {
                    continue;
                }
                rows.push((
                    line.ts_ms,
                    AggRow {
                        key: key.clone(),
                        id: line.id,
                        ts_str: line.ts_str.clone(),
                        project_name: proj_name.clone(),
                        command_name: cmd_name.clone(),
                        is_running,
                        stream: line.stream,
                        severity: line.parsed.severity,
                        plain: line.parsed.plain.clone(),
                    },
                ));
            }
        }

        match self.agg_sort {
            AggSort::Desc => rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.id.cmp(&a.1.id))),
            AggSort::Asc => rows.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id))),
        }

        self.agg_total_matched = rows.len();
        self.agg_session_count = sessions;
        rows.truncate(2000);
        self.agg_rows = rows.into_iter().map(|(_, r)| r).collect();
    }

    pub fn open_edit_modal(
        &mut self,
        kind: EditKind,
        mode: EditMode,
        project_id: Option<String>,
        command_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let proj = project_id
            .as_deref()
            .and_then(|pid| self.all_projects_list().into_iter().find(|p| p.id == pid));
        let cmd = match (&proj, &command_id) {
            (Some(p), Some(cid)) => p.commands.iter().find(|c| c.id == *cid).cloned(),
            _ => None,
        };

        let title = match (kind, mode) {
            (EditKind::Project, EditMode::Edit) => "编辑项目".into(),
            (EditKind::Project, EditMode::Create) => "新建项目".into(),
            (EditKind::Command, EditMode::Edit) => "编辑命令".into(),
            (EditKind::Command, EditMode::Create) => proj
                .as_ref()
                .map(|p| format!("在「{}」中新建命令", p.name))
                .unwrap_or_else(|| "新建命令".into()),
        };

        let (init_name, init_env_map) = match (kind, &proj, &cmd) {
            (EditKind::Project, Some(p), _) if mode == EditMode::Edit => (p.name.clone(), p.env.clone()),
            (EditKind::Command, _, Some(c)) if mode == EditMode::Edit => (c.name.clone(), c.env.clone()),
            _ => (String::new(), HashMap::new()),
        };
        let env_text = init_env_map
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("\n");

        let p_edit = if mode == EditMode::Edit { proj.as_ref() } else { None };
        let c_edit = if mode == EditMode::Edit { cmd.as_ref() } else { None };
        let pipe = c_edit.and_then(|c| c.pipeline.as_ref());

        let cmd_kind = c_edit
            .map(|c| {
                if !c.kind.is_empty() {
                    c.kind.clone()
                } else if is_task_command(c) {
                    "task".into()
                } else {
                    "service".into()
                }
            })
            .unwrap_or_else(|| "service".into());

        let mcp_allowed = match (&project_id, &command_id) {
            (Some(pid), Some(cid)) => {
                self.mcp_status.allow_all
                    || self
                        .mcp_status
                        .authorized
                        .iter()
                        .any(|a| a.project_id == *pid && a.command_id == *cid)
            }
            _ => false,
        };

        let state = EditModalState {
            kind,
            mode,
            title,
            project_id,
            command_id,
            name_input: cx.new(|cx| InputState::new(window, cx).default_value(init_name).placeholder("输入名称")),
            dir_input: cx.new(|cx| InputState::new(window, cx).default_value(p_edit.map(|p| p.dir.clone()).unwrap_or_default()).placeholder("例如 D:\\workspace\\app")),
            save_dir_input: cx.new(|cx| InputState::new(window, cx).default_value(p_edit.map(|p| p.save_dir.clone()).unwrap_or_default()).placeholder("本地产物目录或下载链接")),
            ssh_host_input: cx.new(|cx| InputState::new(window, cx).default_value(p_edit.map(|p| p.ssh_host.clone()).unwrap_or_default()).placeholder("例如 root@10.0.0.2")),
            git_tunnel_input: cx.new(|cx| InputState::new(window, cx).default_value(p_edit.map(|p| p.git_tunnel.clone()).unwrap_or_default()).placeholder("例如 1080:127.0.0.1:7890")),
            remote_save_dir_input: cx.new(|cx| InputState::new(window, cx).default_value(p_edit.map(|p| p.remote_save_dir.clone()).unwrap_or_default()).placeholder("远端产物目录")),
            remote_public_url_input: cx.new(|cx| InputState::new(window, cx).default_value(p_edit.map(|p| p.remote_public_url.clone()).unwrap_or_default()).placeholder("远端下载 URL 前缀")),
            load_dot_env: p_edit.is_some_and(|p| p.load_dot_env),
            cmd_input: cx.new(|cx| InputState::new(window, cx).default_value(c_edit.map(|c| c.cmd.clone()).unwrap_or_default()).placeholder("例如 npm run dev")),
            stop_cmd_input: cx.new(|cx| InputState::new(window, cx).default_value(c_edit.map(|c| c.stop_cmd.clone()).unwrap_or_default()).placeholder("可选优雅停止指令")),
            cwd_input: cx.new(|cx| InputState::new(window, cx).default_value(c_edit.map(|c| c.cwd.clone()).unwrap_or_default()).placeholder("留空默认继承项目目录")),
            shell: c_edit.map(|c| c.shell.clone()).unwrap_or_else(|| "cmd".into()),
            cmd_kind,
            notify_on_error: c_edit.is_some_and(|c| c.notify_on_error),
            env_input: cx.new(|cx| TextareaState::new(window, cx).default_value(env_text).placeholder("KEY=VALUE 每行一条")),
            pipe_repo_dir: cx.new(|cx| InputState::new(window, cx).default_value(pipe.map(|x| x.repo_dir.clone()).unwrap_or_default()).placeholder("/data/repo/app")),
            pipe_git_url: cx.new(|cx| InputState::new(window, cx).default_value(pipe.map(|x| x.git_url.clone()).unwrap_or_default()).placeholder("可选 Git 仓库地址")),
            pipe_git_branch: cx.new(|cx| InputState::new(window, cx).default_value(pipe.map(|x| x.git_branch.clone()).unwrap_or_default()).placeholder("分支名")),
            pipe_image_name: cx.new(|cx| InputState::new(window, cx).default_value(pipe.map(|x| x.image_name.clone()).unwrap_or_default()).placeholder("例如 my-service")),
            pipe_image_tag: cx.new(|cx| InputState::new(window, cx).default_value(pipe.map(|x| x.image_tag.clone()).unwrap_or_else(|| "latest".into())).placeholder("latest")),
            pipe_dockerfile: cx.new(|cx| InputState::new(window, cx).default_value(pipe.map(|x| x.dockerfile_path.clone()).unwrap_or_default()).placeholder("Dockerfile")),
            pipe_context: cx.new(|cx| InputState::new(window, cx).default_value(pipe.map(|x| x.build_context.clone()).unwrap_or_else(|| ".".into())).placeholder(".")),
            pipe_ssh_host: cx.new(|cx| InputState::new(window, cx).default_value(pipe.map(|x| x.ssh_host.clone()).unwrap_or_default()).placeholder("留空继承项目 SSH 主机")),
            pipe_git_tunnel: cx.new(|cx| InputState::new(window, cx).default_value(pipe.map(|x| x.git_tunnel.clone()).unwrap_or_default()).placeholder("留空继承项目隧道")),
            pipe_remote_save_dir: cx.new(|cx| InputState::new(window, cx).default_value(pipe.map(|x| x.remote_save_dir.clone()).unwrap_or_default()).placeholder("远端产物保存目录")),
            pipe_remote_public_url: cx.new(|cx| InputState::new(window, cx).default_value(pipe.map(|x| x.remote_public_url.clone()).unwrap_or_default()).placeholder("远端产物下载前缀")),
            pipe_git_pull: pipe.map(|x| x.git_pull).unwrap_or(true),
            pipe_export_tar: pipe.map(|x| x.export_tar).unwrap_or(true),
            pipe_prune: pipe.map(|x| x.prune_after_build).unwrap_or(true),
            mcp_allowed,
            error_msg: None,
        };
        self.edit_modal = Some(state);
        cx.notify();
    }

    pub fn submit_edit_modal(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.edit_modal.take() else {
            return;
        };
        let name = m.name_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            let mut m = m;
            m.error_msg = Some("名称必填".into());
            self.edit_modal = Some(m);
            cx.notify();
            return;
        }

        let mut env = HashMap::new();
        for raw in m.env_input.read(cx).value().lines() {
            let line = raw.trim();
            if line.is_empty() {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                if !k.trim().is_empty() {
                    env.insert(k.trim().to_owned(), v.trim().to_owned());
                }
            }
        }

        if m.kind == EditKind::Project {
            let dir = m.dir_input.read(cx).value().trim().to_string();
            let save_dir = m.save_dir_input.read(cx).value().trim().to_string();
            let ssh_host = m.ssh_host_input.read(cx).value().trim().to_string();
            let git_tunnel = m.git_tunnel_input.read(cx).value().trim().to_string();
            let remote_save_dir = m.remote_save_dir_input.read(cx).value().trim().to_string();
            let remote_public_url = m.remote_public_url_input.read(cx).value().trim().to_string();

            if m.mode == EditMode::Edit {
                if let Some(pid) = m.project_id.as_deref() {
                    if let Some(p) = xon_core::find_project_mut(&mut self.config, pid) {
                        p.name = name;
                        p.dir = dir;
                        p.save_dir = save_dir;
                        p.ssh_host = ssh_host;
                        p.git_tunnel = git_tunnel;
                        p.remote_save_dir = remote_save_dir;
                        p.remote_public_url = remote_public_url;
                        p.env = env;
                        p.load_dot_env = m.load_dot_env;
                    }
                }
            } else {
                self.config.projects.push(Project {
                    id: gen_id("p"),
                    name,
                    dir,
                    save_dir,
                    ssh_host,
                    git_tunnel,
                    remote_save_dir,
                    remote_public_url,
                    env,
                    load_dot_env: m.load_dot_env,
                    collapsed: false,
                    commands: Vec::new(),
                });
            }
            self.persist_config(cx);
            cx.notify();
            return;
        }

        // Command
        let Some(pid) = m.project_id.clone() else {
            return;
        };
        let is_pipe = m.cmd_kind == "pipeline";
        let cmd_spec = if is_pipe {
            let img = m.pipe_image_name.read(cx).value().trim().to_string();
            let df = m.pipe_dockerfile.read(cx).value().trim().to_string();
            let repo = m.pipe_repo_dir.read(cx).value().trim().to_string();
            if img.is_empty() || df.is_empty() || repo.is_empty() {
                let mut m = m;
                m.error_msg = Some("Pipeline 需填写镜像名、Dockerfile 与远端仓库路径".into());
                self.edit_modal = Some(m);
                cx.notify();
                return;
            }
            let pipe = PipelineSpec {
                repo_dir: repo,
                git_url: m.pipe_git_url.read(cx).value().trim().to_string(),
                git_branch: m.pipe_git_branch.read(cx).value().trim().to_string(),
                image_name: img,
                image_tag: {
                    let t = m.pipe_image_tag.read(cx).value().trim().to_string();
                    if t.is_empty() { "latest".into() } else { t }
                },
                dockerfile_path: df,
                build_context: {
                    let c = m.pipe_context.read(cx).value().trim().to_string();
                    if c.is_empty() { ".".into() } else { c }
                },
                git_pull: m.pipe_git_pull,
                export_tar: m.pipe_export_tar,
                ssh_host: m.pipe_ssh_host.read(cx).value().trim().to_string(),
                git_tunnel: m.pipe_git_tunnel.read(cx).value().trim().to_string(),
                remote_save_dir: m.pipe_remote_save_dir.read(cx).value().trim().to_string(),
                remote_public_url: m.pipe_remote_public_url.read(cx).value().trim().to_string(),
                prune_after_build: m.pipe_prune,
            };
            CommandSpec {
                id: m.command_id.clone().unwrap_or_else(|| gen_id("c")),
                name,
                cmd: format_pipeline_summary(&pipe),
                stop_cmd: String::new(),
                shell: "powershell".into(),
                cwd: String::new(),
                env,
                notify_on_error: m.notify_on_error,
                kind: "pipeline".into(),
                pipeline: Some(pipe),
            }
        } else {
            let cmd_text = m.cmd_input.read(cx).value().trim().to_string();
            if cmd_text.is_empty() {
                let mut m = m;
                m.error_msg = Some("启动命令必填".into());
                self.edit_modal = Some(m);
                cx.notify();
                return;
            }
            CommandSpec {
                id: m.command_id.clone().unwrap_or_else(|| gen_id("c")),
                name,
                cmd: cmd_text,
                stop_cmd: m.stop_cmd_input.read(cx).value().trim().to_string(),
                shell: m.shell.clone(),
                cwd: m.cwd_input.read(cx).value().trim().to_string(),
                env,
                notify_on_error: m.notify_on_error,
                kind: m.cmd_kind.clone(),
                pipeline: None,
            }
        };

        let cid = cmd_spec.id.clone();
        if let Some(p) = xon_core::find_project_mut(&mut self.config, &pid) {
            if m.mode == EditMode::Edit {
                if let Some(slot) = p.commands.iter_mut().find(|c| c.id == cid) {
                    *slot = cmd_spec;
                }
            } else {
                p.commands.push(cmd_spec);
            }
        }
        self.persist_config(cx);
        if m.mode == EditMode::Edit {
            let _guard = self.tokio_rt.enter();
            if let Ok(st) = self
                .mcp_ctrl
                .set_command_allowed(pid.clone(), cid.clone(), m.mcp_allowed)
            {
                self.mcp_status = st;
            }
        }
        self.select_command(&pid, &cid, cx);
    }

    pub fn open_scenario_modal(
        &mut self,
        scenario: Option<Scenario>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut checked = HashSet::new();
        let mut delay_inputs = HashMap::new();
        if let Some(s) = &scenario {
            for it in &s.items {
                let k = command_key(&it.project_id, &it.command_id);
                checked.insert(k.clone());
                let val = it.delay_seconds.to_string();
                delay_inputs.insert(
                    k,
                    cx.new(|cx| InputState::new(window, cx).default_value(val).placeholder("0")),
                );
            }
        }
        for p in self.all_projects_list() {
            for c in &p.commands {
                let k = command_key(&p.id, &c.id);
                delay_inputs.entry(k).or_insert_with(|| {
                    cx.new(|cx| InputState::new(window, cx).default_value("0").placeholder("0"))
                });
            }
        }
        let init_name = scenario.as_ref().map(|s| s.name.clone()).unwrap_or_default();
        self.scenario_modal = Some(ScenarioModalState {
            editing_id: scenario.map(|s| s.id),
            name_input: cx.new(|cx| InputState::new(window, cx).default_value(init_name).placeholder("例如 本地联调全套")),
            search_input: cx.new(|cx| InputState::new(window, cx).placeholder("搜索命令或项目…")),
            checked,
            delay_inputs,
            error_msg: None,
        });
        cx.notify();
    }

    pub fn submit_scenario_modal(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.scenario_modal.take() else {
            return;
        };
        let name = m.name_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            let mut m = m;
            m.error_msg = Some("方案名称必填".into());
            self.scenario_modal = Some(m);
            cx.notify();
            return;
        }
        let mut items = Vec::new();
        for p in self.all_projects_list() {
            for c in &p.commands {
                let k = command_key(&p.id, &c.id);
                if m.checked.contains(&k) {
                    let d = m
                        .delay_inputs
                        .get(&k)
                        .and_then(|inp| inp.read(cx).value().trim().parse::<u32>().ok())
                        .unwrap_or(0);
                    items.push(ScenarioItem {
                        project_id: p.id.clone(),
                        command_id: c.id.clone(),
                        delay_seconds: d,
                    });
                }
            }
        }
        if let Some(sid) = m.editing_id {
            if let Some(s) = self.config.scenarios.iter_mut().find(|s| s.id == sid) {
                s.name = name;
                s.items = items;
            }
        } else {
            self.config.scenarios.push(Scenario {
                id: gen_id("s"),
                name,
                items,
            });
        }
        self.persist_config(cx);
        cx.notify();
    }

    pub fn toggle_launcher(&self) {
        let _ = self.tray_tx.send(crate::tray::TrayAction::ToggleLauncher);
    }

    pub fn open_settings_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let s = &self.config.settings;
        let fonts = available_font_families(cx);
        self.settings_modal = Some(SettingsModalState {
            active_section: "appearance",
            search_input: cx.new(|cx| InputState::new(window, cx).placeholder("搜索设置")),
            dark_mode: self.dark_mode,
            accent_input: cx.new(|cx| InputState::new(window, cx).default_value(s.accent.clone()).placeholder("#3B9AF6")),
            ui_font_input: cx.new(|cx| InputState::new(window, cx).default_value(s.ui_font.clone()).placeholder("IBM Plex Sans")),
            log_font_input: cx.new(|cx| InputState::new(window, cx).default_value(s.log_font.clone()).placeholder("JetBrains Mono")),
            ui_size: s.ui_font_size,
            log_size: s.log_font_size,
            close_action: s.close_action.clone(),
            launcher_enabled: s.launcher_enabled,
            launcher_hotkey_input: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(s.launcher_hotkey.clone())
                    .placeholder("Alt+Space")
            }),
            system_fonts: fonts,
            font_picker_target: None,
            error_msg: None,
        });
        cx.notify();
    }

    pub fn submit_settings_modal(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.settings_modal.take() else {
            return;
        };
        let accent = m.accent_input.read(cx).value().trim().to_string();
        let hex = accent.strip_prefix('#').unwrap_or(&accent);
        if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            let mut m = m;
            m.error_msg = Some("强调色必须是 6 位十六进制颜色，如 #88C0D0".into());
            self.settings_modal = Some(m);
            cx.notify();
            return;
        }
        let hotkey_raw = m.launcher_hotkey_input.read(cx).value().trim().to_string();
        let hotkey = if hotkey_raw.is_empty() {
            "Alt+Space".to_string()
        } else {
            hotkey_raw
        };
        if m.launcher_enabled && crate::hotkey::parse_hotkey(&hotkey).is_none() {
            let mut m = m;
            m.error_msg = Some("快捷键格式无效，示例：Alt+Space、Ctrl+Space、Alt+X、Ctrl+Shift+Space".into());
            self.settings_modal = Some(m);
            cx.notify();
            return;
        }
        self.config.settings.theme = if m.dark_mode { "dark" } else { "light" }.into();
        self.config.settings.accent = format!("#{}", hex.to_ascii_uppercase());
        self.config.settings.ui_font = m.ui_font_input.read(cx).value().trim().to_string();
        self.config.settings.log_font = m.log_font_input.read(cx).value().trim().to_string();
        self.config.settings.ui_font_size = m.ui_size.clamp(11, 18);
        self.config.settings.log_font_size = m.log_size.clamp(10, 18);
        self.config.settings.close_action = m.close_action;
        self.config.settings.launcher_enabled = m.launcher_enabled;
        self.config.settings.launcher_hotkey = hotkey.clone();
        crate::tray::update_launcher_hotkey(m.launcher_enabled, &hotkey);
        self.apply_settings_to_theme(cx);
        self.persist_config(cx);
        cx.notify();
    }

    pub fn toggle_mcp_enabled(&mut self, cx: &mut Context<Self>) {
        let target = !self.mcp_status.enabled;
        let ctrl = Arc::clone(&self.mcp_ctrl);
        let rt = Arc::clone(&self.tokio_rt);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { rt.block_on(ctrl.set_enabled(target)) })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(status) => {
                    app.mcp_status = status;
                    cx.notify();
                }
                Err(e) => {
                    if let Some(m) = &mut app.settings_modal {
                        m.error_msg = Some(e);
                    } else {
                        app.status_toast = Some(e);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn open_grants_modal(&mut self, cx: &mut Context<Self>) {
        let mut checked = HashSet::new();
        for a in &self.mcp_status.authorized {
            checked.insert(command_key(&a.project_id, &a.command_id));
        }
        self.grants_modal = Some(GrantsModalState {
            allow_all: self.mcp_status.allow_all,
            checked,
            error_msg: None,
        });
        cx.notify();
    }

    pub fn submit_grants_modal(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.grants_modal.take() else {
            return;
        };
        let mut cmds = Vec::new();
        if !m.allow_all {
            for p in self.all_projects_list() {
                for c in &p.commands {
                    let k = command_key(&p.id, &c.id);
                    if m.checked.contains(&k) {
                        cmds.push(AuthorizedCommand {
                            project_id: p.id.clone(),
                            command_id: c.id.clone(),
                        });
                    }
                }
            }
        }
        let _guard = self.tokio_rt.enter();
        match self.mcp_ctrl.set_grants(m.allow_all, cmds) {
            Ok(status) => {
                self.mcp_status = status;
            }
            Err(e) => {
                let mut m = m;
                m.error_msg = Some(e);
                self.grants_modal = Some(m);
            }
        }
        cx.notify();
    }

    pub fn open_port_modal(&mut self, default_port: Option<u16>, window: &mut Window, cx: &mut Context<Self>) {
        let init_text = default_port.map(|p| p.to_string()).unwrap_or_default();
        let port_input = cx.new(|cx| InputState::new(window, cx).default_value(init_text).placeholder("输入端口号，如 8080"));
        self.port_modal = Some(PortModalState {
            port_input,
            checked_port: None,
            occupants: Vec::new(),
            error_msg: None,
        });
        if let Some(p) = default_port {
            self.inspect_port_modal(p, cx);
        }
        cx.notify();
    }

    pub fn open_update_modal(&mut self, cx: &mut Context<Self>) {
        if let Some(rel) = self.available_update.clone() {
            self.update_modal = Some(UpdateModalState {
                checking: false,
                installing: false,
                progress_pct: 0,
                downloaded_bytes: 0,
                total_bytes: rel.exe_size.max(rel.zip_size),
                release: Some(rel),
                has_update: true,
                status_text: String::new(),
                error_msg: None,
            });
            cx.notify();
            return;
        }
        self.update_modal = Some(UpdateModalState {
            checking: true,
            installing: false,
            progress_pct: 0,
            downloaded_bytes: 0,
            total_bytes: 0,
            release: None,
            has_update: false,
            status_text: "正在连接 GitHub 检查最新版本…".into(),
            error_msg: None,
        });
        cx.notify();
        self.check_updates_manual(cx);
    }

    pub fn check_updates_manual(&mut self, cx: &mut Context<Self>) {
        if let Some(um) = &mut self.update_modal {
            um.checking = true;
            um.error_msg = None;
            um.status_text = "正在连接 GitHub 检查最新版本…".into();
        }
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { fetch_latest_release() })
                .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(rel) => {
                    let newer = is_newer_version(&rel.version, env!("CARGO_PKG_VERSION"));
                    if newer {
                        app.available_update = Some(rel.clone());
                    } else {
                        app.available_update = None;
                    }
                    if let Some(um) = &mut app.update_modal {
                        um.checking = false;
                        um.has_update = newer;
                        um.status_text = if newer {
                            format!("发现新版本 v{}", rel.version)
                        } else {
                            format!("当前已是最新版本 (v{})", env!("CARGO_PKG_VERSION"))
                        };
                        um.release = Some(rel);
                    }
                    cx.notify();
                }
                Err(e) => {
                    if let Some(um) = &mut app.update_modal {
                        um.checking = false;
                        um.status_text.clear();
                        um.error_msg = Some(e);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn start_install_update(&mut self, cx: &mut Context<Self>) {
        let Some(rel) = self.update_modal.as_ref().and_then(|u| u.release.clone()) else {
            return;
        };
        if let Some(um) = &mut self.update_modal {
            um.installing = true;
            um.progress_pct = 0;
            um.downloaded_bytes = 0;
            um.error_msg = None;
            um.status_text = "正在下载更新包…".into();
        }
        cx.notify();

        let (tx, mut rx) = mpsc::unbounded_channel::<(u64, u64)>();
        let rel_bg = rel.clone();

        cx.spawn(async move |this, cx| {
            let task = cx
                .background_executor()
                .spawn(async move {
                    download_and_prepare_update(&rel_bg, move |dl, total| {
                        let _ = tx.send((dl, total));
                    })
                });

            let mut task_fut = std::pin::pin!(task);
            loop {
                tokio::select! {
                    biased;
                    maybe_prog = rx.recv() => {
                        if let Some((dl, total)) = maybe_prog {
                            let pct = if total > 0 {
                                ((dl.saturating_mul(100)) / total).min(100) as u32
                            } else {
                                0
                            };
                            let _ = this.update(cx, |app, cx| {
                                if let Some(um) = &mut app.update_modal {
                                    um.downloaded_bytes = dl;
                                    um.total_bytes = total;
                                    um.progress_pct = pct;
                                    um.status_text = if total > 0 {
                                        format!("正在下载更新: {pct}%")
                                    } else {
                                        format!("已下载 {:.1} MB…", dl as f64 / (1024.0 * 1024.0))
                                    };
                                }
                                cx.notify();
                            });
                        }
                    }
                    res = &mut task_fut => {
                        let _ = this.update(cx, |app, cx| match res {
                            Ok(prepared) => {
                                if let Some(um) = &mut app.update_modal {
                                    um.progress_pct = 100;
                                    um.status_text = "下载完成，正在替换并重启…".into();
                                }
                                cx.notify();
                                match launch_prepared_update(&prepared) {
                                    Ok(()) => {
                                        app.shutdown();
                                        crate::tray::remove_tray();
                                        cx.quit();
                                    }
                                    Err(e) => {
                                        if let Some(um) = &mut app.update_modal {
                                            um.installing = false;
                                            um.error_msg = Some(e);
                                        }
                                        cx.notify();
                                    }
                                }
                            }
                            Err(e) => {
                                if let Some(um) = &mut app.update_modal {
                                    um.installing = false;
                                    um.status_text.clear();
                                    um.error_msg = Some(e);
                                }
                                cx.notify();
                            }
                        });
                        break;
                    }
                }
            }
        })
        .detach();
    }

    pub fn inspect_port_modal(&mut self, port: u16, cx: &mut Context<Self>) {
        let mgr = Arc::clone(&self.proc_mgr);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { mgr.inspect_port(port) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Some(m) = &mut app.port_modal {
                    match res {
                        Ok(list) => {
                            m.checked_port = Some(port);
                            m.occupants = list;
                            m.error_msg = None;
                        }
                        Err(e) => {
                            m.error_msg = Some(e);
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn execute_confirm_modal(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.confirm_modal.take() else {
            return;
        };
        match m.action {
            ConfirmAction::DeleteProject(pid) => self.delete_project(&pid, cx),
            ConfirmAction::DeleteCommand(pid, cid) => self.delete_command(&pid, &cid, cx),
            ConfirmAction::DeleteScenario(sid) => self.delete_scenario(&sid, cx),
            ConfirmAction::KillExternalPort { port, pid } => {
                match self.proc_mgr.kill_port_process(port, pid) {
                    Ok(()) => {
                        self.status_toast = Some(format!("已结束进程 PID {pid}"));
                        self.inspect_port_modal(port, cx);
                    }
                    Err(e) => {
                        if let Some(pm) = &mut self.port_modal {
                            pm.error_msg = Some(e);
                        } else {
                            self.status_toast = Some(e);
                        }
                    }
                }
            }
        }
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
        Ok(Some(format!("远端产物目录: {trimmed}")))
    } else {
        open_dir_in_explorer(trimmed)?;
        Ok(None)
    }
}
