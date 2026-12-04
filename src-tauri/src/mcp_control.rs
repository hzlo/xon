use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::ErrorKind,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex, OnceLock,
    },
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::task::{JoinHandle, JoinSet};

use super::{
    collect_running_ports_core, data_dir, inspect_port_core, kill_port_process_core,
    list_running_core, prepare_stop, read_config_raw, send_input_to_holder, start_process_core,
    stop_process_core, sync_command_alerts, with_config_lock, write_config, AppConfig, CommandSpec,
    Group, PipelineSpec, ProcessRegistry, Project, RunIdentity, Scenario, ScenarioItem,
    StartRequest, EXIT_CLEANUP_DONE,
    mcp_logs::LogHistory,
    mcp_pipe,
    mcp_wire::{Reply, Request, WirePipelineInput, WireScenarioItem},
};

const PIPELINE_PS1: &str = include_str!("../../src/utils/pipeline.ps1");
static POLICY_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Grant {
    project_id: String,
    command_id: String,
    fingerprint: [u8; 32],
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct LocalPolicy {
    enabled: bool,
    allow_all: bool,
    grants: Vec<Grant>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct AuthorizedCommand {
    project_id: String,
    command_id: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct McpStatus {
    enabled: bool,
    listening: bool,
    allow_all: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    authorized: Vec<AuthorizedCommand>,
}

#[derive(Default)]
struct ControlState {
    policy: LocalPolicy,
    listener: Option<JoinHandle<()>>,
    listen_error: Option<String>,
    generation: u64,
    closing: bool,
}

pub(super) struct McpControl {
    state: Mutex<ControlState>,
    scenario_generations: Mutex<HashMap<String, u64>>,
    policy_path: Result<PathBuf, String>,
    load_error: Option<String>,
}

impl McpControl {
    pub(super) fn load() -> Self {
        let policy_path = policy_path();
        let loaded = policy_path
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|path| match fs::read(path) {
                Ok(bytes) => serde_json::from_slice(&bytes)
                    .map_err(|e| format!("本机 MCP 设置解析失败（原文件未改动）: {e}")),
                Err(e) if e.kind() == ErrorKind::NotFound => Ok(LocalPolicy::default()),
                Err(e) => Err(format!("无法读取本机 MCP 设置: {e}")),
            });
        let (policy, load_error) = match loaded {
            Ok(policy) => (policy, None),
            Err(error) => (LocalPolicy::default(), Some(error)),
        };
        Self {
            state: Mutex::new(ControlState {
                policy,
                ..Default::default()
            }),
            scenario_generations: Mutex::new(HashMap::new()),
            policy_path,
            load_error,
        }
    }

    fn check_profile(&self) -> Result<(), String> {
        let path = self.policy_path.as_ref().map_err(Clone::clone)?;
        if &policy_path()? != path {
            return Err("XON 数据目录已切换，请重启 XON 后再使用 MCP".into());
        }
        Ok(())
    }

    fn save_policy(&self, policy: &LocalPolicy) -> Result<(), String> {
        if let Some(error) = &self.load_error {
            return Err(error.clone());
        }
        self.check_profile()?;
        let path = self.policy_path.as_ref().map_err(Clone::clone)?;
        let bytes = serde_json::to_vec_pretty(policy).map_err(|e| e.to_string())?;
        let seq = POLICY_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let temp = path.with_extension(format!("json.{}-{seq}.tmp", std::process::id()));
        fs::create_dir_all(path.parent().ok_or("本机 MCP 设置路径无效")?)
            .map_err(|e| format!("无法保存本机 MCP 设置: {e}"))?;
        if let Err(e) = fs::write(&temp, bytes) {
            let _ = fs::remove_file(&temp);
            return Err(format!("无法保存本机 MCP 设置: {e}"));
        }
        if let Err(e) = fs::rename(&temp, path) {
            let _ = fs::remove_file(&temp);
            return Err(format!("无法保存本机 MCP 设置: {e}"));
        }
        Ok(())
    }

    /// 撤权先于配置落盘；任一写入出错时都不能让新执行配置继承旧授权。
    /// 若全局允许开启，则无需撤权。
    pub(super) fn commit_config(
        &self,
        config: &AppConfig,
        save: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let mut state = self.state.lock().unwrap();
        if !state.policy.allow_all && !state.policy.grants.is_empty() {
            let mut policy = state.policy.clone();
            policy.grants.retain(|grant| grant.matches_config(config));
            if policy.grants.len() != state.policy.grants.len() {
                self.save_policy(&policy)?;
                state.policy = policy;
            }
        }
        save()
    }

    pub(super) fn restore(&self, app: &AppHandle) {
        let mut state = self.state.lock().unwrap();
        if state.policy.enabled {
            self.listen(&mut state, app);
        }
        drop(state);
        self.notify(app);
    }

    fn listen(&self, state: &mut ControlState, app: &AppHandle) {
        if state.closing || state.listener.is_some() {
            return;
        }
        let server = match self.check_profile().and_then(|_| mcp_pipe::open_server()) {
            Ok(server) => server,
            Err(error) => {
                state.listen_error = Some(error);
                return;
            }
        };
        state.generation = state.generation.wrapping_add(1);
        state.listen_error = None;
        let generation = state.generation;
        let app = app.clone();
        state.listener = Some(tokio::spawn(async move {
            let handler_app = app.clone();
            let result = server
                .serve(move |request| {
                    let app = handler_app.clone();
                    async move { dispatch(&app, generation, request).await }
                })
                .await;
            let control = app.state::<McpControl>();
            let mut state = control.state.lock().unwrap();
            if state.generation != generation {
                return;
            }
            state.listener = None;
            state.listen_error = Some(result.err().unwrap_or_else(|| "本机 MCP 监听已停止".into()));
            drop(state);
            control.notify(&app);
        }));
    }

    pub(super) fn shutdown(&self) {
        self.cancel_all_scenarios();
        let mut state = self.state.lock().unwrap();
        state.closing = true;
        let _ = state.stop_listening();
    }

    pub(super) fn cancel_all_scenarios(&self) {
        let mut gens = self.scenario_generations.lock().unwrap();
        for gen in gens.values_mut() {
            *gen = gen.wrapping_add(1);
        }
    }

    fn bump_scenario_generation(&self, scenario_id: &str) -> u64 {
        let mut gens = self.scenario_generations.lock().unwrap();
        let next = gens.get(scenario_id).copied().unwrap_or(0).wrapping_add(1);
        gens.insert(scenario_id.to_owned(), next);
        next
    }

    fn is_scenario_current(&self, scenario_id: &str, generation: u64) -> bool {
        let gens = self.scenario_generations.lock().unwrap();
        gens.get(scenario_id).copied() == Some(generation)
    }

    fn status(&self) -> McpStatus {
        let (enabled, listening, allow_all, grants, initial_error) = {
            let state = self.state.lock().unwrap();
            (
                state.policy.enabled,
                state.listener.is_some(),
                state.policy.allow_all,
                state.policy.grants.clone(),
                self.load_error
                    .clone()
                    .or_else(|| state.listen_error.clone()),
            )
        };
        let mut status = McpStatus {
            enabled,
            listening,
            allow_all,
            error: initial_error,
            authorized: Vec::new(),
        };
        if !status.enabled && !status.allow_all && grants.is_empty() {
            return status;
        }
        // 严格先于任何可能持有 state 的地方读取配置，保证锁序与防死锁一致。
        match self.check_profile().and_then(|_| super::load_config()) {
            Ok(config) => {
                if allow_all {
                    status.authorized = all_eligible_commands(&config);
                } else {
                    status.authorized = grants
                        .iter()
                        .filter(|grant| grant.matches_config(&config))
                        .map(|grant| AuthorizedCommand {
                            project_id: grant.project_id.clone(),
                            command_id: grant.command_id.clone(),
                        })
                        .collect();
                }
            }
            Err(error) if status.error.is_none() && status.enabled => status.error = Some(error),
            Err(_) => {}
        }
        status
    }

    pub(super) fn notify(&self, app: &AppHandle) -> McpStatus {
        let status = self.status();
        let _ = app.emit("mcp:status", status.clone());
        status
    }
}

impl ControlState {
    fn stop_listening(&mut self) -> Option<JoinHandle<()>> {
        self.generation = self.generation.wrapping_add(1);
        self.listen_error = None;
        self.listener.take().inspect(|listener| listener.abort())
    }
}

impl Grant {
    fn has_key(&self, project_id: &str, command_id: &str) -> bool {
        self.project_id == project_id && self.command_id == command_id
    }

    fn matches_config(&self, config: &AppConfig) -> bool {
        saved_request(config, &self.project_id, &self.command_id)
            .is_ok_and(|req| self.fingerprint == fingerprint(&req))
    }
}

fn all_eligible_commands(config: &AppConfig) -> Vec<AuthorizedCommand> {
    let mut out = Vec::new();
    for project in projects(config) {
        for command in &project.commands {
            if saved_request(config, &project.id, &command.id).is_ok() {
                out.push(AuthorizedCommand {
                    project_id: project.id.clone(),
                    command_id: command.id.clone(),
                });
            }
        }
    }
    out
}

fn all_eligible_grants(config: &AppConfig, exclude: Option<(&str, &str)>) -> Vec<Grant> {
    let mut out = Vec::new();
    for project in projects(config) {
        for command in &project.commands {
            if exclude.is_some_and(|(pid, cid)| pid == project.id && cid == command.id) {
                continue;
            }
            if let Ok(req) = saved_request(config, &project.id, &command.id) {
                out.push(Grant {
                    project_id: project.id.clone(),
                    command_id: command.id.clone(),
                    fingerprint: fingerprint(&req),
                });
            }
        }
    }
    out
}

fn policy_path() -> Result<PathBuf, String> {
    let local = std::env::var_os("LOCALAPPDATA")
        .filter(|path| !path.is_empty())
        .ok_or("无法定位当前用户的 LOCALAPPDATA")?;
    let path = std::path::absolute(data_dir().join("data.json"))
        .map_err(|e| format!("无法定位 XON 配置文件: {e}"))?;
    let mut digest = Sha256::new();
    for unit in path.as_os_str().encode_wide() {
        digest.update(unit.to_le_bytes());
    }
    Ok(PathBuf::from(local)
        .join("xon")
        .join(format!("mcp-{:x}.json", digest.finalize())))
}

pub(super) fn fingerprint(req: &StartRequest) -> [u8; 32] {
    let shell = if req.shell.eq_ignore_ascii_case("powershell") {
        "powershell"
    } else {
        "cmd"
    };
    let env = req.env.iter().collect::<BTreeMap<_, _>>();
    let bytes = serde_json::to_vec(&(&req.cmd, &req.stop_cmd, shell, &req.cwd, env, req.load_dot_env))
        .expect("只序列化命令字符串和环境变量");
    Sha256::digest(bytes).into()
}

fn projects(config: &AppConfig) -> Vec<&Project> {
    let mut projects: Vec<_> = config.projects.iter().collect();
    let mut groups: Vec<&Group> = config.groups.iter().rev().collect();
    while let Some(group) = groups.pop() {
        projects.extend(&group.projects);
        groups.extend(group.groups.iter().rev());
    }
    projects
}

fn find_project_mut<'a>(config: &'a mut AppConfig, project_id: &str) -> Option<&'a mut Project> {
    fn walk_groups<'a>(groups: &'a mut [Group], id: &str) -> Option<&'a mut Project> {
        for group in groups {
            if let Some(p) = group.projects.iter_mut().find(|p| p.id == id) {
                return Some(p);
            }
            if let Some(p) = walk_groups(&mut group.groups, id) {
                return Some(p);
            }
        }
        None
    }
    if let Some(p) = config.projects.iter_mut().find(|p| p.id == project_id) {
        return Some(p);
    }
    walk_groups(&mut config.groups, project_id)
}

fn remove_project_in_config(config: &mut AppConfig, project_id: &str) -> bool {
    fn walk_groups(groups: &mut [Group], id: &str) -> bool {
        for group in groups {
            let before = group.projects.len();
            group.projects.retain(|p| p.id != id);
            if group.projects.len() != before {
                return true;
            }
            if walk_groups(&mut group.groups, id) {
                return true;
            }
        }
        false
    }
    let before = config.projects.len();
    config.projects.retain(|p| p.id != project_id);
    let removed = config.projects.len() != before || walk_groups(&mut config.groups, project_id);
    if removed {
        for scenario in &mut config.scenarios {
            scenario.items.retain(|it| it.project_id != project_id);
        }
    }
    removed
}

fn is_posix_path(path: &str) -> bool {
    let t = path.trim();
    t.starts_with('/') || t.starts_with('~')
}

fn is_abs_win_path(path: &str) -> bool {
    let t = path.trim();
    let bytes = t.as_bytes();
    (bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/'))
        || t.starts_with(r"\\")
}

fn join_win_path(base_dir: &str, rel_path: &str) -> String {
    let base = base_dir.trim().trim_end_matches(['\\', '/']);
    let raw = rel_path.trim();
    if raw.is_empty() || raw == "." {
        return base.to_owned();
    }
    if is_abs_win_path(raw) {
        return raw.to_owned();
    }
    let cleaned = raw
        .trim_start_matches('.')
        .trim_start_matches(['\\', '/'])
        .replace('/', "\\");
    if base.is_empty() {
        cleaned
    } else {
        format!("{base}\\{cleaned}")
    }
}

fn join_posix_path(base_dir: &str, rel_path: &str) -> String {
    let base = base_dir.trim().trim_end_matches('/');
    let raw = rel_path.trim();
    if raw.is_empty() || raw == "." {
        return base.to_owned();
    }
    if is_posix_path(raw) {
        return raw.to_owned();
    }
    let cleaned = raw
        .trim_start_matches('.')
        .trim_start_matches(['\\', '/'])
        .replace('\\', "/");
    if base.is_empty() {
        cleaned
    } else {
        format!("{base}/{cleaned}")
    }
}

fn format_pipeline_summary(pipeline: &PipelineSpec) -> String {
    let img = pipeline.image_name.trim();
    let tag = if pipeline.image_tag.trim().is_empty() {
        "latest"
    } else {
        pipeline.image_tag.trim()
    };
    if img.is_empty() {
        return "docker build".into();
    }
    let base = if img.contains(':') {
        format!("docker: {img}")
    } else {
        format!("docker: {img}:{tag}")
    };
    let host = pipeline.ssh_host.trim();
    if host.is_empty() {
        base
    } else {
        format!("{base} @ {host}")
    }
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = chunk.get(1).copied().unwrap_or(0) as usize;
        let b2 = chunk.get(2).copied().unwrap_or(0) as usize;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[(n >> 18) & 0x3f] as char);
        out.push(TABLE[(n >> 12) & 0x3f] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(n >> 6) & 0x3f] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[n & 0x3f] as char
        } else {
            '='
        });
    }
    out
}

fn pipeline_bootstrap_cmd() -> &'static str {
    static CMD: OnceLock<String> = OnceLock::new();
    CMD.get_or_init(|| {
        let normalized = PIPELINE_PS1.replace("\r\n", "\n");
        let trimmed = normalized.trim();
        let b64 = base64_encode(trimmed.as_bytes());
        format!(
            "& ([scriptblock]::Create([System.Text.Encoding]::UTF8.GetString([System.Convert]::FromBase64String('{b64}'))))"
        )
    })
}

fn build_pipeline_start_request(
    project: &Project,
    command: &CommandSpec,
) -> Result<StartRequest, String> {
    let pipe = command
        .pipeline
        .as_ref()
        .ok_or("流水线命令缺少 pipeline 配置")?;
    let proj_dir = project.dir.trim();
    let raw_repo = pipe.repo_dir.trim();
    let repo_dir = if raw_repo.is_empty() {
        proj_dir.to_owned()
    } else if is_posix_path(raw_repo) || is_abs_win_path(raw_repo) {
        raw_repo.to_owned()
    } else if is_posix_path(proj_dir) {
        join_posix_path(proj_dir, raw_repo)
    } else {
        join_win_path(proj_dir, raw_repo)
    };
    if repo_dir.is_empty() {
        return Err("流水线缺少远端代码仓库目录 (repoDir)".into());
    }
    if !is_posix_path(&repo_dir) {
        return Err(format!("远端仓库目录必须为 Linux 路径(以 / 或 ~ 开头): {repo_dir}"));
    }
    let ssh_host = if !pipe.ssh_host.trim().is_empty() {
        pipe.ssh_host.trim().to_owned()
    } else {
        project.ssh_host.trim().to_owned()
    };
    if ssh_host.is_empty() {
        return Err("流水线缺少远程 SSH 主机 (sshHost)".into());
    }
    if pipe.image_name.trim().is_empty() {
        return Err("流水线缺少镜像名称 (imageName)".into());
    }
    if pipe.dockerfile_path.trim().is_empty() {
        return Err("流水线缺少 Dockerfile 路径 (dockerfilePath)".into());
    }
    let remote_save_dir = if !pipe.remote_save_dir.trim().is_empty() {
        pipe.remote_save_dir.trim().to_owned()
    } else {
        project.remote_save_dir.trim().to_owned()
    };
    let remote_public_url = if !pipe.remote_public_url.trim().is_empty() {
        pipe.remote_public_url.trim().to_owned()
    } else {
        project.remote_public_url.trim().to_owned()
    };
    let git_tunnel = if !pipe.git_tunnel.trim().is_empty() {
        pipe.git_tunnel.trim().to_owned()
    } else {
        project.git_tunnel.trim().to_owned()
    };
    let image_tag = if pipe.image_tag.trim().is_empty() {
        "latest".to_owned()
    } else {
        pipe.image_tag.trim().to_owned()
    };
    let build_context = if pipe.build_context.trim().is_empty() {
        ".".to_owned()
    } else {
        pipe.build_context.trim().to_owned()
    };

    let mut env = command.env.clone();
    env.insert("XON_PIPE_REPO_DIR".into(), repo_dir);
    env.insert("XON_PIPE_GIT_URL".into(), pipe.git_url.trim().to_owned());
    env.insert("XON_PIPE_GIT_BRANCH".into(), pipe.git_branch.trim().to_owned());
    env.insert("XON_PIPE_IMAGE_NAME".into(), pipe.image_name.trim().to_owned());
    env.insert("XON_PIPE_IMAGE_TAG".into(), image_tag);
    env.insert("XON_PIPE_DOCKERFILE".into(), pipe.dockerfile_path.trim().to_owned());
    env.insert("XON_PIPE_CONTEXT".into(), build_context);
    env.insert("XON_PIPE_GIT_PULL".into(), if pipe.git_pull { "1" } else { "0" }.into());
    env.insert("XON_PIPE_EXPORT_TAR".into(), if pipe.export_tar { "1" } else { "0" }.into());
    env.insert("XON_PIPE_REMOTE_SAVE_DIR".into(), remote_save_dir);
    env.insert("XON_PIPE_REMOTE_PUBLIC_URL".into(), remote_public_url);
    env.insert("XON_PIPE_SSH_HOST".into(), ssh_host);
    env.insert("XON_PIPE_GIT_TUNNEL".into(), git_tunnel);
    env.insert("XON_PIPE_PRUNE".into(), if pipe.prune_after_build { "1" } else { "0" }.into());

    validate_env_keys(&env)?;
    Ok(StartRequest {
        project_id: project.id.clone(),
        command_id: command.id.clone(),
        command_name: command.name.clone(),
        cmd: pipeline_bootstrap_cmd().to_owned(),
        stop_cmd: String::new(),
        shell: "powershell".into(),
        cwd: String::new(),
        env,
        load_dot_env: false,
        notify_on_error: command.notify_on_error,
    })
}

fn validate_env_keys(env: &HashMap<String, String>) -> Result<(), String> {
    let mut keys: Vec<_> = env.keys().map(|key| key.to_uppercase()).collect();
    keys.sort_unstable();
    if keys.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err("Windows 环境变量名存在仅大小写不同的重复项".into());
    }
    Ok(())
}

fn saved_request(
    config: &AppConfig,
    project_id: &str,
    command_id: &str,
) -> Result<StartRequest, String> {
    let mut matches = projects(config).into_iter().filter(|p| p.id == project_id);
    let project = matches.next().ok_or("未找到已保存的项目")?;
    if matches.next().is_some() {
        return Err("配置含重复的项目 ID".into());
    }
    let mut matches = project.commands.iter().filter(|c| c.id == command_id);
    let command = matches.next().ok_or("未找到已保存的命令")?;
    if matches.next().is_some() {
        return Err("项目含重复的命令 ID".into());
    }
    if command.kind == "pipeline" || command.pipeline.is_some() {
        return build_pipeline_start_request(project, command);
    }
    if !matches!(command.kind.as_str(), "" | "service" | "task") {
        return Err(format!("不支持的命令类型: {}", command.kind));
    }
    if command.cmd.trim().is_empty() {
        return Err("命令内容为空".into());
    }
    let mut env = project.env.clone();
    for (k, v) in &command.env {
        env.insert(k.clone(), v.clone());
    }
    if !project.save_dir.is_empty() {
        env.entry("XON_SAVE_DIR".into())
            .or_insert_with(|| project.save_dir.clone());
    }
    validate_env_keys(&env)?;
    Ok(StartRequest {
        project_id: project.id.clone(),
        command_id: command.id.clone(),
        command_name: command.name.clone(),
        cmd: command.cmd.clone(),
        stop_cmd: command.stop_cmd.clone(),
        shell: command.shell.clone(),
        cwd: if command.cwd.is_empty() {
            project.dir.clone()
        } else {
            command.cwd.clone()
        },
        env,
        load_dot_env: project.load_dot_env,
        notify_on_error: command.notify_on_error,
    })
}

pub(super) fn mcp_status(control: State<'_, McpControl>) -> McpStatus {
    control.status()
}

pub(super) async fn mcp_set_enabled(app: AppHandle, enabled: bool) -> Result<McpStatus, String> {
    let control = app.state::<McpControl>();
    let listener = {
        let mut state = control.state.lock().unwrap();
        if state.closing {
            return Err("XON 正在退出".into());
        }
        if state.policy.enabled != enabled {
            let mut policy = state.policy.clone();
            policy.enabled = enabled;
            control.save_policy(&policy)?;
            state.policy = policy;
        }
        if enabled {
            control.listen(&mut state, &app);
            None
        } else {
            state.stop_listening()
        }
    };
    if let Some(listener) = listener {
        let _ = listener.await;
    }
    Ok(control.notify(&app))
}

pub(super) fn mcp_set_allow_all(app: AppHandle, allow_all: bool) -> Result<McpStatus, String> {
    let control = app.state::<McpControl>();
    {
        let mut state = control.state.lock().unwrap();
        if state.closing {
            return Err("XON 正在退出".into());
        }
        control.check_profile()?;
        let mut policy = state.policy.clone();
        policy.allow_all = allow_all;
        policy.grants.clear();
        control.save_policy(&policy)?;
        state.policy = policy;
    }
    Ok(control.notify(&app))
}

pub(super) fn mcp_set_grants(
    app: AppHandle,
    allow_all: bool,
    commands: Vec<AuthorizedCommand>,
) -> Result<McpStatus, String> {
    let control = app.state::<McpControl>();
    with_config_lock(|| {
        let config = read_config_raw()?;
        let mut state = control.state.lock().unwrap();
        if state.closing {
            return Err("XON 正在退出".into());
        }
        control.check_profile()?;
        let mut policy = state.policy.clone();
        policy.allow_all = allow_all;
        policy.grants.clear();
        if !allow_all {
            let mut seen = HashSet::new();
            for cmd in commands {
                if !seen.insert((cmd.project_id.clone(), cmd.command_id.clone())) {
                    continue;
                }
                let req = saved_request(&config, &cmd.project_id, &cmd.command_id)?;
                policy.grants.push(Grant {
                    project_id: cmd.project_id,
                    command_id: cmd.command_id,
                    fingerprint: fingerprint(&req),
                });
            }
        }
        control.save_policy(&policy)?;
        state.policy = policy;
        Ok(())
    })?;
    Ok(control.notify(&app))
}

pub(super) fn mcp_set_command_allowed(
    app: AppHandle,
    project_id: String,
    command_id: String,
    allowed: bool,
) -> Result<McpStatus, String> {
    let control = app.state::<McpControl>();
    // 严格遵守 CONFIG_IO_LOCK -> ControlState 锁序
    with_config_lock(|| {
        let config = read_config_raw()?;
        let mut state = control.state.lock().unwrap();
        if state.closing {
            return Err("XON 正在退出".into());
        }
        control.check_profile()?;
        let mut policy = state.policy.clone();
        if policy.allow_all {
            if !allowed {
                // 从全局全部允许切回按命令白名单，保留除当前命令外的其余有效命令授权。
                policy.allow_all = false;
                policy.grants = all_eligible_grants(&config, Some((&project_id, &command_id)));
            }
        } else {
            policy
                .grants
                .retain(|grant| !grant.has_key(&project_id, &command_id));
            if allowed {
                let req = saved_request(&config, &project_id, &command_id)?;
                policy.grants.push(Grant {
                    project_id,
                    command_id,
                    fingerprint: fingerprint(&req),
                });
            }
        }
        control.save_policy(&policy)?;
        state.policy = policy;
        Ok(())
    })?;
    Ok(control.notify(&app))
}

fn value(data: impl Serialize) -> Reply {
    serde_json::to_value(data).map_err(|e| format!("无法编码 MCP 结果: {e}"))
}

/// MCP 生成配置 ID;与前端 genId 风格无需一致,只保证唯一。
fn gen_id(prefix: &str) -> String {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("{prefix}-{ts:x}-{seq:x}")
}

/// 在持有 CONFIG_IO_LOCK 下读改写配置，并与授权校验及 UI 通知联动。
fn mutate_mcp_config<T>(
    app: &AppHandle,
    control: &McpControl,
    registry: &ProcessRegistry,
    f: impl FnOnce(&mut AppConfig) -> Result<T, String>,
) -> Result<(AppConfig, T), String> {
    let (config, out) = with_config_lock(|| {
        let mut config = read_config_raw()?;
        let out = f(&mut config)?;
        control.commit_config(&config, || write_config(&config))?;
        Ok((config, out))
    })?;
    sync_command_alerts(&config, registry);
    let _ = app.emit("config:changed", ());
    control.notify(app);
    Ok((config, out))
}

fn pipeline_from_input(input: Option<WirePipelineInput>, base: Option<&PipelineSpec>) -> PipelineSpec {
    let input = input.unwrap_or_default();
    let pick_str = |new: Option<String>, old: Option<&str>, default: &str| -> String {
        match new {
            Some(v) => v.trim().to_owned(),
            None => old.unwrap_or(default).to_owned(),
        }
    };
    let pick_bool = |new: Option<bool>, old: Option<bool>, default: bool| -> bool {
        new.unwrap_or_else(|| old.unwrap_or(default))
    };
    PipelineSpec {
        repo_dir: pick_str(input.repo_dir, base.map(|b| b.repo_dir.as_str()), ""),
        git_url: pick_str(input.git_url, base.map(|b| b.git_url.as_str()), ""),
        git_branch: pick_str(input.git_branch, base.map(|b| b.git_branch.as_str()), ""),
        image_name: pick_str(input.image_name, base.map(|b| b.image_name.as_str()), ""),
        image_tag: {
            let tag = pick_str(input.image_tag, base.map(|b| b.image_tag.as_str()), "latest");
            if tag.is_empty() { "latest".into() } else { tag }
        },
        dockerfile_path: pick_str(input.dockerfile_path, base.map(|b| b.dockerfile_path.as_str()), ""),
        build_context: {
            let ctx = pick_str(input.build_context, base.map(|b| b.build_context.as_str()), ".");
            if ctx.is_empty() { ".".into() } else { ctx }
        },
        git_pull: pick_bool(input.git_pull, base.map(|b| b.git_pull), true),
        export_tar: pick_bool(input.export_tar, base.map(|b| b.export_tar), true),
        ssh_host: pick_str(input.ssh_host, base.map(|b| b.ssh_host.as_str()), ""),
        git_tunnel: pick_str(input.git_tunnel, base.map(|b| b.git_tunnel.as_str()), ""),
        remote_save_dir: pick_str(input.remote_save_dir, base.map(|b| b.remote_save_dir.as_str()), ""),
        remote_public_url: pick_str(input.remote_public_url, base.map(|b| b.remote_public_url.as_str()), ""),
        prune_after_build: pick_bool(input.prune_after_build, base.map(|b| b.prune_after_build), true),
    }
}

fn validate_command_spec(project: &Project, command: &CommandSpec) -> Result<(), String> {
    if command.name.trim().is_empty() {
        return Err("命令名称不能为空".into());
    }
    if command.kind == "pipeline" {
        build_pipeline_start_request(project, command).map(|_| ())
    } else {
        if !matches!(command.kind.as_str(), "" | "service" | "task") {
            return Err("kind 仅支持 service、task 或 pipeline".into());
        }
        if command.cmd.trim().is_empty() {
            return Err("命令内容不能为空".into());
        }
        if !matches!(command.shell.as_str(), "cmd" | "powershell") {
            return Err("shell 仅支持 cmd 或 powershell".into());
        }
        validate_env_keys(&command.env)
    }
}

fn find_project_snapshot<'a>(config: &'a AppConfig, project_id: &str) -> Result<&'a Project, String> {
    let mut matches = projects(config).into_iter().filter(|p| p.id == project_id);
    let project = matches.next().ok_or("未找到已保存的项目")?;
    if matches.next().is_some() {
        return Err("配置含重复的项目 ID".into());
    }
    Ok(project)
}

fn project_to_json(
    config: &AppConfig,
    project: &Project,
    allow_all: bool,
    grants: &[Grant],
) -> serde_json::Value {
    let commands: Vec<_> = project
        .commands
        .iter()
        .map(|command| {
            let authorized = is_command_authorized(allow_all, grants, config, &project.id, &command.id);
            json!({
                "commandId": command.id,
                "name": command.name,
                "kind": command.kind,
                "shell": command.shell,
                "cmd": command.cmd,
                "stopCmd": command.stop_cmd,
                "cwd": command.cwd,
                "env": command.env,
                "notifyOnError": command.notify_on_error,
                "pipeline": command.pipeline,
                "authorized": authorized,
            })
        })
        .collect();
    json!({
        "projectId": project.id,
        "name": project.name,
        "dir": project.dir,
        "saveDir": project.save_dir,
        "sshHost": project.ssh_host,
        "gitTunnel": project.git_tunnel,
        "remoteSaveDir": project.remote_save_dir,
        "remotePublicUrl": project.remote_public_url,
        "env": project.env,
        "loadDotEnv": project.load_dot_env,
        "commands": commands,
    })
}

fn is_command_authorized(
    allow_all: bool,
    grants: &[Grant],
    config: &AppConfig,
    project_id: &str,
    command_id: &str,
) -> bool {
    if allow_all {
        saved_request(config, project_id, command_id).is_ok()
    } else {
        grants
            .iter()
            .any(|grant| grant.has_key(project_id, command_id) && grant.matches_config(config))
    }
}

fn is_run_allowed(
    allow_all: bool,
    grants: &[Grant],
    identity: &RunIdentity,
) -> bool {
    allow_all
        || grants.iter().any(|grant| {
            grant.has_key(&identity.project_id, &identity.command_id)
                && grant.fingerprint == identity.fingerprint
        })
}

async fn stop_and_wait_exit(
    registry: &ProcessRegistry,
    run_id: &str,
    allowed: impl FnOnce(&RunIdentity) -> bool,
) -> Result<bool, String> {
    let Some(target) = prepare_stop(registry, run_id, allowed)? else {
        return Ok(false);
    };
    let stopped = stop_process_core(target).await?;
    if stopped {
        // 等待后台退出监控把该 runId 从 ProcessRegistry 中移除，避免紧接着 restart 误报“已在运行”。
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            let still_present = registry
                .0
                .lock()
                .unwrap()
                .values()
                .any(|p| p.run_id == run_id);
            if !still_present || std::time::Instant::now() >= deadline {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
    Ok(stopped)
}

async fn stop_runs_batch(
    app: &AppHandle,
    run_ids: Vec<String>,
    allow_all: bool,
    grants: Vec<Grant>,
) -> Result<usize, String> {
    let mut set = JoinSet::new();
    for run_id in run_ids {
        let app = app.clone();
        let grants = grants.clone();
        set.spawn(async move {
            let registry = app.state::<ProcessRegistry>();
            stop_and_wait_exit(&registry, &run_id, |id| is_run_allowed(allow_all, &grants, id)).await
        });
    }
    let mut stopped_count = 0;
    let mut first_err = None;
    while let Some(res) = set.join_next().await {
        match res {
            Ok(Ok(true)) => stopped_count += 1,
            Ok(Ok(false)) => {}
            Ok(Err(e)) if first_err.is_none() => first_err = Some(e),
            Ok(Err(_)) => {}
            Err(e) if first_err.is_none() => first_err = Some(e.to_string()),
            Err(_) => {}
        }
    }
    if let Some(err) = first_err {
        return Err(err);
    }
    Ok(stopped_count)
}

fn validate_scenario_items(
    config: &AppConfig,
    items: &[WireScenarioItem],
) -> Result<Vec<ScenarioItem>, String> {
    let mut out = Vec::with_capacity(items.len());
    let mut seen = HashSet::new();
    for item in items {
        let pid = item.project_id.trim();
        let cid = item.command_id.trim();
        if pid.is_empty() || cid.is_empty() {
            return Err("方案条目缺少 projectId 或 commandId".into());
        }
        let project = find_project_snapshot(config, pid)?;
        if !project.commands.iter().any(|c| c.id == cid) {
            return Err(format!("项目 {pid} 下未找到命令 {cid}"));
        }
        if seen.insert((pid.to_owned(), cid.to_owned())) {
            out.push(ScenarioItem {
                project_id: pid.to_owned(),
                command_id: cid.to_owned(),
                delay_seconds: item.delay_seconds,
            });
        }
    }
    Ok(out)
}

async fn dispatch(app: &AppHandle, generation: u64, request: Request) -> Reply {
    let control = app.state::<McpControl>();
    let registry = app.state::<ProcessRegistry>();
    let (allow_all, grants) = {
        let state = control.state.lock().unwrap();
        if state.closing
            || !state.policy.enabled
            || state.generation != generation
            || EXIT_CLEANUP_DONE.load(Ordering::SeqCst)
        {
            return Err("本机 MCP 未启用或 XON 正在退出".into());
        }
        control.check_profile()?;
        (state.policy.allow_all, state.policy.grants.clone())
    };
    let allowed = |identity: &RunIdentity| is_run_allowed(allow_all, &grants, identity);

    match request {
        Request::ListProjects => {
            let config = super::load_config()?;
            let projects: Vec<_> = projects(&config)
                .into_iter()
                .map(|project| project_to_json(&config, project, allow_all, &grants))
                .collect();
            Ok(json!({ "allowAll": allow_all, "projects": projects }))
        }
        Request::ListRunning => Ok(json!({ "running": list_running_core(&registry, allowed) })),
        Request::Start {
            project_id,
            command_id,
        } => {
            let config = super::load_config()?;
            if !is_command_authorized(allow_all, &grants, &config, &project_id, &command_id) {
                return Err("未授权此命令；请在 XON 中对当前已保存版本授权或开启全局全部允许".into());
            }
            let req = saved_request(&config, &project_id, &command_id)?;
            value(start_process_core(app, &registry, req)?)
        }
        Request::Stop { run_id } => {
            let stopped = stop_and_wait_exit(&registry, &run_id, allowed).await?;
            if !stopped {
                return Err("未找到可停止的运行实例，或该实例已退出".into());
            }
            Ok(json!({ "stopped": true }))
        }
        Request::Restart {
            run_id,
            project_id,
            command_id,
        } => {
            let config = super::load_config()?;
            let (target_pid, target_cid, running_run_id) = if let Some(rid) = run_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                let found = {
                    let guard = registry.0.lock().unwrap();
                    guard
                        .values()
                        .find(|p| p.run_id == rid)
                        .map(|p| (p.identity.project_id.clone(), p.identity.command_id.clone(), p.run_id.clone()))
                };
                if let Some((pid, cid, rid)) = found {
                    (pid, cid, Some(rid))
                } else {
                    match (project_id.as_deref().map(str::trim), command_id.as_deref().map(str::trim)) {
                        (Some(pid), Some(cid)) if !pid.is_empty() && !cid.is_empty() => (pid.to_owned(), cid.to_owned(), None),
                        _ => return Err("未找到运行实例，若实例已退出请改传 projectId 与 commandId".into()),
                    }
                }
            } else {
                let pid = project_id.as_deref().map(str::trim).filter(|s| !s.is_empty()).ok_or("请提供 runId 或 projectId + commandId")?;
                let cid = command_id.as_deref().map(str::trim).filter(|s| !s.is_empty()).ok_or("请提供 runId 或 projectId + commandId")?;
                let running = {
                    let guard = registry.0.lock().unwrap();
                    guard
                        .values()
                        .find(|p| p.identity.project_id == pid && p.identity.command_id == cid)
                        .map(|p| p.run_id.clone())
                };
                (pid.to_owned(), cid.to_owned(), running)
            };

            if !is_command_authorized(allow_all, &grants, &config, &target_pid, &target_cid) {
                return Err("未授权此命令；请在 XON 中对当前已保存版本授权或开启全局全部允许".into());
            }
            let req = saved_request(&config, &target_pid, &target_cid)?;
            let mut restarted = false;
            if let Some(rid) = running_run_id {
                restarted = stop_and_wait_exit(&registry, &rid, allowed).await?;
            }
            let info = start_process_core(app, &registry, req)?;
            Ok(json!({
                "pid": info.pid,
                "runId": info.run_id,
                "startedAtMs": info.started_at_ms,
                "restarted": restarted,
            }))
        }
        Request::StopAll => {
            control.cancel_all_scenarios();
            let run_ids: Vec<String> = {
                let guard = registry.0.lock().unwrap();
                guard
                    .values()
                    .filter(|p| allowed(&p.identity))
                    .map(|p| p.run_id.clone())
                    .collect()
            };
            let stopped_count = stop_runs_batch(app, run_ids, allow_all, grants).await?;
            Ok(json!({ "stoppedCount": stopped_count }))
        }
        Request::SendInput { run_id, text } => {
            let stdin_holder = {
                let guard = registry.0.lock().unwrap();
                guard
                    .values()
                    .find(|p| p.run_id == run_id && allowed(&p.identity))
                    .map(|p| p.stdin.clone())
            }
            .ok_or("未找到可写入的运行实例（可能已退出或未授权）")?;
            send_input_to_holder(stdin_holder, text, "该运行实例的标准输入已关闭".into()).await?;
            Ok(json!({ "sent": true }))
        }
        Request::GetLogs {
            run_id,
            cursor,
            limit,
        } => value(
            app.state::<LogHistory>()
                .page(&run_id, cursor, limit, allowed)?,
        ),
        Request::GetErrors { run_id, limit } => value(
            app.state::<LogHistory>()
                .errors(run_id.as_deref(), limit, allowed)?,
        ),
        Request::ListPorts { port } => match port {
            Some(p) => {
                let mut occupants = inspect_port_core(&registry, p)?;
                if !allow_all {
                    let authorized_runs: HashSet<String> = list_running_core(&registry, allowed)
                        .into_iter()
                        .map(|r| r.run_id)
                        .collect();
                    for occ in &mut occupants {
                        if occ.managed_by_xon
                            && !occ
                                .run_id
                                .as_ref()
                                .is_some_and(|rid| authorized_runs.contains(rid))
                        {
                            occ.run_id = None;
                            occ.command_name = Some("<未授权的 XON 服务>".into());
                        }
                    }
                }
                Ok(json!({ "port": p, "occupants": occupants }))
            }
            None => value(collect_running_ports_core(&registry, allowed)),
        },
        Request::KillPortProcess { port, pid } => {
            kill_port_process_core(&registry, port, pid)?;
            Ok(json!({ "killed": true, "port": port, "pid": pid }))
        }
        Request::CreateProject {
            name,
            dir,
            save_dir,
            ssh_host,
            git_tunnel,
            remote_save_dir,
            remote_public_url,
            env,
            load_dot_env,
        } => {
            let name = name.trim();
            if name.is_empty() {
                return Err("项目名称不能为空".into());
            }
            validate_env_keys(&env)?;
            let id = gen_id("p");
            let project = Project {
                id: id.clone(),
                name: name.to_owned(),
                dir: dir.trim().to_owned(),
                save_dir: save_dir.trim().to_owned(),
                ssh_host: ssh_host.trim().to_owned(),
                git_tunnel: git_tunnel.trim().to_owned(),
                remote_save_dir: remote_save_dir.trim().to_owned(),
                remote_public_url: remote_public_url.trim().to_owned(),
                env,
                load_dot_env,
                collapsed: false,
                commands: Vec::new(),
            };
            mutate_mcp_config(app, &control, &registry, |config| {
                config.projects.push(project);
                Ok(())
            })?;
            Ok(json!({ "projectId": id }))
        }
        Request::UpdateProject {
            project_id,
            name,
            dir,
            save_dir,
            ssh_host,
            git_tunnel,
            remote_save_dir,
            remote_public_url,
            env,
            load_dot_env,
        } => {
            let (config, updated) = mutate_mcp_config(app, &control, &registry, |config| {
                let project = find_project_mut(config, project_id.trim())
                    .ok_or("未找到已保存的项目")?;
                if let Some(name) = name {
                    let trimmed = name.trim();
                    if trimmed.is_empty() {
                        return Err("项目名称不能为空".into());
                    }
                    project.name = trimmed.to_owned();
                }
                if let Some(v) = dir { project.dir = v.trim().to_owned(); }
                if let Some(v) = save_dir { project.save_dir = v.trim().to_owned(); }
                if let Some(v) = ssh_host { project.ssh_host = v.trim().to_owned(); }
                if let Some(v) = git_tunnel { project.git_tunnel = v.trim().to_owned(); }
                if let Some(v) = remote_save_dir { project.remote_save_dir = v.trim().to_owned(); }
                if let Some(v) = remote_public_url { project.remote_public_url = v.trim().to_owned(); }
                if let Some(v) = env {
                    validate_env_keys(&v)?;
                    project.env = v;
                }
                if let Some(v) = load_dot_env {
                    project.load_dot_env = v;
                }
                Ok(project.clone())
            })?;
            Ok(project_to_json(&config, &updated, allow_all, &grants))
        }
        Request::DeleteProject { project_id } => {
            let pid = project_id.trim().to_owned();
            mutate_mcp_config(app, &control, &registry, |config| {
                if !remove_project_in_config(config, &pid) {
                    return Err("未找到已保存的项目".into());
                }
                Ok(())
            })?;
            let run_ids: Vec<String> = {
                let guard = registry.0.lock().unwrap();
                guard
                    .values()
                    .filter(|p| p.identity.project_id == pid)
                    .map(|p| p.run_id.clone())
                    .collect()
            };
            let stopped_count = stop_runs_batch(app, run_ids, true, Vec::new()).await?;
            Ok(json!({ "deleted": true, "stoppedCount": stopped_count }))
        }
        Request::CreateCommand {
            project_id,
            name,
            cmd,
            stop_cmd,
            shell,
            cwd,
            env,
            notify_on_error,
            kind,
            pipeline,
        } => {
            let pid = project_id.trim().to_owned();
            let id = gen_id("c");
            let (config, created_authorized) = mutate_mcp_config(app, &control, &registry, |config| {
                let project = find_project_mut(config, &pid).ok_or("未找到已保存的项目")?;
                let mut kind = kind.trim().to_owned();
                if kind.is_empty() && pipeline.is_some() {
                    kind = "pipeline".into();
                }
                let spec = if kind == "pipeline" {
                    let pipe = pipeline_from_input(pipeline, None);
                    CommandSpec {
                        id: id.clone(),
                        name: name.trim().to_owned(),
                        cmd: format_pipeline_summary(&pipe),
                        stop_cmd: String::new(),
                        shell: "powershell".into(),
                        cwd: String::new(),
                        env,
                        notify_on_error,
                        kind: "pipeline".into(),
                        pipeline: Some(pipe),
                    }
                } else {
                    let shell = if shell.trim().is_empty() {
                        "cmd".into()
                    } else {
                        shell.trim().to_lowercase()
                    };
                    CommandSpec {
                        id: id.clone(),
                        name: name.trim().to_owned(),
                        cmd: cmd.trim().to_owned(),
                        stop_cmd: stop_cmd.trim().to_owned(),
                        shell,
                        cwd: cwd.trim().to_owned(),
                        env,
                        notify_on_error,
                        kind,
                        pipeline: None,
                    }
                };
                validate_command_spec(project, &spec)?;
                project.commands.push(spec);
                Ok(allow_all)
            })?;
            let _ = config;
            Ok(json!({
                "projectId": pid,
                "commandId": id,
                "authorized": created_authorized,
            }))
        }
        Request::UpdateCommand {
            project_id,
            command_id,
            name,
            cmd,
            stop_cmd,
            shell,
            cwd,
            env,
            notify_on_error,
            kind,
            pipeline,
        } => {
            let pid = project_id.trim().to_owned();
            let cid = command_id.trim().to_owned();
            let (config, updated) = mutate_mcp_config(app, &control, &registry, |config| {
                let project = find_project_mut(config, &pid).ok_or("未找到已保存的项目")?;
                let idx = project
                    .commands
                    .iter()
                    .position(|c| c.id == cid)
                    .ok_or("未找到已保存的命令")?;
                let mut next = project.commands[idx].clone();
                if let Some(v) = name {
                    next.name = v.trim().to_owned();
                }
                if let Some(v) = notify_on_error {
                    next.notify_on_error = v;
                }
                if let Some(v) = env {
                    next.env = v;
                }
                let target_kind = match kind {
                    Some(k) => k.trim().to_owned(),
                    None => next.kind.clone(),
                };
                next.kind = target_kind.clone();
                if target_kind == "pipeline" {
                    let pipe = pipeline_from_input(pipeline, next.pipeline.as_ref());
                    next.cmd = format_pipeline_summary(&pipe);
                    next.stop_cmd.clear();
                    next.shell = "powershell".into();
                    next.cwd.clear();
                    next.pipeline = Some(pipe);
                } else {
                    if let Some(v) = cmd {
                        next.cmd = v.trim().to_owned();
                    } else if next.pipeline.is_some() {
                        // 从 pipeline 切回普通命令时，原摘要不应冒充可执行 cmd。
                        next.cmd.clear();
                    }
                    if let Some(v) = stop_cmd {
                        next.stop_cmd = v.trim().to_owned();
                    }
                    if let Some(v) = shell {
                        next.shell = if v.trim().is_empty() {
                            "cmd".into()
                        } else {
                            v.trim().to_lowercase()
                        };
                    }
                    if let Some(v) = cwd {
                        next.cwd = v.trim().to_owned();
                    }
                    next.pipeline = None;
                }
                validate_command_spec(project, &next)?;
                project.commands[idx] = next.clone();
                Ok(next)
            })?;
            let current_grants = {
                let state = control.state.lock().unwrap();
                (state.policy.allow_all, state.policy.grants.clone())
            };
            let authorized = is_command_authorized(
                current_grants.0,
                &current_grants.1,
                &config,
                &pid,
                &cid,
            );
            Ok(json!({
                "projectId": pid,
                "commandId": updated.id,
                "name": updated.name,
                "kind": updated.kind,
                "shell": updated.shell,
                "cmd": updated.cmd,
                "stopCmd": updated.stop_cmd,
                "cwd": updated.cwd,
                "env": updated.env,
                "notifyOnError": updated.notify_on_error,
                "pipeline": updated.pipeline,
                "authorized": authorized,
            }))
        }
        Request::DeleteCommand {
            project_id,
            command_id,
        } => {
            let pid = project_id.trim().to_owned();
            let cid = command_id.trim().to_owned();
            mutate_mcp_config(app, &control, &registry, |config| {
                let project = find_project_mut(config, &pid).ok_or("未找到已保存的项目")?;
                let before = project.commands.len();
                project.commands.retain(|c| c.id != cid);
                if project.commands.len() == before {
                    return Err("未找到已保存的命令".into());
                }
                for scenario in &mut config.scenarios {
                    scenario
                        .items
                        .retain(|it| !(it.project_id == pid && it.command_id == cid));
                }
                Ok(())
            })?;
            let run_ids: Vec<String> = {
                let guard = registry.0.lock().unwrap();
                guard
                    .values()
                    .filter(|p| p.identity.project_id == pid && p.identity.command_id == cid)
                    .map(|p| p.run_id.clone())
                    .collect()
            };
            let stopped_count = stop_runs_batch(app, run_ids, true, Vec::new()).await?;
            Ok(json!({ "deleted": true, "stoppedCount": stopped_count }))
        }
        Request::ListScenarios => {
            let config = super::load_config()?;
            Ok(json!({ "scenarios": config.scenarios }))
        }
        Request::CreateScenario { name, items } => {
            let name = name.trim();
            if name.is_empty() {
                return Err("方案名称不能为空".into());
            }
            let id = gen_id("s");
            let (_, scenario) = mutate_mcp_config(app, &control, &registry, |config| {
                let items = validate_scenario_items(config, &items)?;
                let scenario = Scenario {
                    id: id.clone(),
                    name: name.to_owned(),
                    items,
                };
                config.scenarios.push(scenario.clone());
                Ok(scenario)
            })?;
            Ok(json!({ "scenario": scenario }))
        }
        Request::UpdateScenario {
            scenario_id,
            name,
            items,
        } => {
            let sid = scenario_id.trim().to_owned();
            let (_, scenario) = mutate_mcp_config(app, &control, &registry, |config| {
                let validated_items = match items {
                    Some(items) => Some(validate_scenario_items(config, &items)?),
                    None => None,
                };
                let scenario = config
                    .scenarios
                    .iter_mut()
                    .find(|s| s.id == sid)
                    .ok_or("未找到指定的运行方案")?;
                if let Some(name) = name {
                    let trimmed = name.trim();
                    if trimmed.is_empty() {
                        return Err("方案名称不能为空".into());
                    }
                    scenario.name = trimmed.to_owned();
                }
                if let Some(items) = validated_items {
                    scenario.items = items;
                }
                Ok(scenario.clone())
            })?;
            Ok(json!({ "scenario": scenario }))
        }
        Request::DeleteScenario { scenario_id } => {
            let sid = scenario_id.trim().to_owned();
            control.bump_scenario_generation(&sid);
            mutate_mcp_config(app, &control, &registry, |config| {
                let before = config.scenarios.len();
                config.scenarios.retain(|s| s.id != sid);
                if config.scenarios.len() == before {
                    return Err("未找到指定的运行方案".into());
                }
                Ok(())
            })?;
            let _ = app.emit("scenario:stopped", json!({ "scenarioId": sid }));
            Ok(json!({ "deleted": true }))
        }
        Request::StartScenario { scenario_id } => {
            let sid = scenario_id.trim().to_owned();
            let config = super::load_config()?;
            let scenario = config
                .scenarios
                .iter()
                .find(|s| s.id == sid)
                .ok_or("未找到指定的运行方案")?
                .clone();
            let mut plan = Vec::with_capacity(scenario.items.len());
            for item in &scenario.items {
                if !is_command_authorized(
                    allow_all,
                    &grants,
                    &config,
                    &item.project_id,
                    &item.command_id,
                ) {
                    return Err(format!(
                        "方案中存在未授权命令 ({}/{}), 请先授权或开启全局全部允许",
                        item.project_id, item.command_id
                    ));
                }
                let req = saved_request(&config, &item.project_id, &item.command_id)?;
                if !req.cwd.is_empty() && !Path::new(&req.cwd).is_dir() {
                    return Err(format!("工作目录不存在或不是有效文件夹: {}", req.cwd));
                }
                plan.push((item.delay_seconds, req));
            }
            let scen_gen = control.bump_scenario_generation(&sid);
            let _ = app.emit("scenario:started", json!({ "scenarioId": sid }));
            let total_items = plan.len();
            let app_bg = app.clone();
            let sid_bg = sid.clone();
            tokio::spawn(async move {
                let control = app_bg.state::<McpControl>();
                let registry = app_bg.state::<ProcessRegistry>();
                let mut started = 0_usize;
                for (delay_seconds, req) in plan {
                    if !control.is_scenario_current(&sid_bg, scen_gen) {
                        return;
                    }
                    let already_running = {
                        let guard = registry.0.lock().unwrap();
                        guard.values().any(|p| {
                            p.identity.project_id == req.project_id
                                && p.identity.command_id == req.command_id
                        })
                    };
                    if already_running {
                        continue;
                    }
                    if delay_seconds > 0 {
                        let deadline =
                            std::time::Instant::now() + Duration::from_secs(u64::from(delay_seconds));
                        while std::time::Instant::now() < deadline {
                            if !control.is_scenario_current(&sid_bg, scen_gen) {
                                return;
                            }
                            tokio::time::sleep(Duration::from_millis(100)).await;
                        }
                    } else if started > 0 {
                        tokio::time::sleep(Duration::from_millis(400)).await;
                    }
                    if !control.is_scenario_current(&sid_bg, scen_gen) {
                        return;
                    }
                    if start_process_core(&app_bg, &registry, req).is_ok() {
                        started += 1;
                    }
                }
            });
            Ok(json!({
                "scenarioId": sid,
                "status": "started",
                "totalItems": total_items,
            }))
        }
        Request::StopScenario { scenario_id } => {
            let sid = scenario_id.trim().to_owned();
            let config = super::load_config()?;
            let scenario = config
                .scenarios
                .iter()
                .find(|s| s.id == sid)
                .ok_or("未找到指定的运行方案")?;
            control.bump_scenario_generation(&sid);
            let _ = app.emit("scenario:stopped", json!({ "scenarioId": sid }));
            let item_keys: HashSet<(&str, &str)> = scenario
                .items
                .iter()
                .map(|it| (it.project_id.as_str(), it.command_id.as_str()))
                .collect();
            let run_ids: Vec<String> = {
                let guard = registry.0.lock().unwrap();
                guard
                    .values()
                    .filter(|p| {
                        item_keys.contains(&(
                            p.identity.project_id.as_str(),
                            p.identity.command_id.as_str(),
                        )) && allowed(&p.identity)
                    })
                    .map(|p| p.run_id.clone())
                    .collect()
            };
            let stopped_count = stop_runs_batch(app, run_ids, allow_all, grants).await?;
            Ok(json!({ "scenarioId": sid, "stoppedCount": stopped_count }))
        }
        Request::GetSettings => {
            let config = super::load_config()?;
            value(config.settings)
        }
        Request::UpdateSettings {
            accent,
            ui_font,
            log_font,
            ui_font_size,
            log_font_size,
            close_action,
        } => {
            let (_, settings) = mutate_mcp_config(app, &control, &registry, |config| {
                if let Some(v) = accent {
                    let trimmed = v.trim();
                    let hex = trimmed.strip_prefix('#').unwrap_or(trimmed);
                    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
                        return Err("强调色必须是 6 位十六进制颜色，例如 #88C0D0".into());
                    }
                    config.settings.accent = format!("#{}", hex.to_ascii_uppercase());
                }
                if let Some(v) = ui_font {
                    config.settings.ui_font = v.trim().to_owned();
                }
                if let Some(v) = log_font {
                    config.settings.log_font = v.trim().to_owned();
                }
                if let Some(v) = ui_font_size {
                    if !(11..=18).contains(&v) {
                        return Err("uiFontSize 必须在 11 到 18 之间".into());
                    }
                    config.settings.ui_font_size = v;
                }
                if let Some(v) = log_font_size {
                    if !(10..=18).contains(&v) {
                        return Err("logFontSize 必须在 10 到 18 之间".into());
                    }
                    config.settings.log_font_size = v;
                }
                if let Some(v) = close_action {
                    let v = v.trim();
                    if !matches!(v, "minimize" | "exit") {
                        return Err("closeAction 仅支持 minimize 或 exit".into());
                    }
                    config.settings.close_action = v.to_owned();
                }
                Ok(config.settings.clone())
            })?;
            value(settings)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approval_uses_effective_execution_fields() {
        let mut config: AppConfig = serde_json::from_value(json!({"projects":[{
            "id":"p", "name":"project", "dir":"parent", "saveDir":"out",
            "commands":[{"id":"c", "name":"command", "cmd":"example", "cwd":"override"}]
        }]}))
        .unwrap();
        let grant = Grant {
            project_id: "p".into(),
            command_id: "c".into(),
            fingerprint: fingerprint(&saved_request(&config, "p", "c").unwrap()),
        };
        config.projects[0].name = "cosmetic".into();
        config.projects[0].dir = "not-used".into();
        assert!(grant.matches_config(&config));
        config.projects[0].save_dir = "new-output".into();
        assert!(!grant.matches_config(&config));
    }

    #[test]
    fn project_env_merges_with_command_override_and_invalidates_grant() {
        let mut config: AppConfig = serde_json::from_value(json!({"projects":[{
            "id":"p", "name":"project", "env": {"SHARED":"from-proj", "PORT":"8080"},
            "loadDotEnv": false,
            "commands":[{"id":"c", "name":"command", "cmd":"run", "env":{"PORT":"9090"}}]
        }]}))
        .unwrap();
        let req = saved_request(&config, "p", "c").unwrap();
        assert_eq!(req.env.get("SHARED").map(String::as_str), Some("from-proj"));
        assert_eq!(req.env.get("PORT").map(String::as_str), Some("9090"));

        let grant = Grant {
            project_id: "p".into(),
            command_id: "c".into(),
            fingerprint: fingerprint(&req),
        };
        assert!(grant.matches_config(&config));
        config.projects[0].load_dot_env = true;
        assert!(!grant.matches_config(&config));
    }

    #[test]
    fn pipeline_commands_produce_valid_start_request_and_fingerprint() {
        let config: AppConfig = serde_json::from_value(json!({
            "projects": [{
                "id": "p1",
                "name": "svc",
                "dir": "/srv/app",
                "sshHost": "prod-builder",
                "commands": [{
                    "id": "c1",
                    "name": "Build Image",
                    "kind": "pipeline",
                    "pipeline": {
                        "imageName": "my-app",
                        "dockerfilePath": "Dockerfile"
                    }
                }]
            }]
        }))
        .unwrap();
        let req = saved_request(&config, "p1", "c1").unwrap();
        assert_eq!(req.shell, "powershell");
        assert_eq!(req.cwd, "");
        assert_eq!(req.env.get("XON_PIPE_REPO_DIR").map(String::as_str), Some("/srv/app"));
        assert_eq!(req.env.get("XON_PIPE_SSH_HOST").map(String::as_str), Some("prod-builder"));
        assert_eq!(req.env.get("XON_PIPE_IMAGE_NAME").map(String::as_str), Some("my-app"));
        assert!(req.cmd.contains("FromBase64String"));
        let list = all_eligible_commands(&config);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].command_id, "c1");
    }

    #[test]
    fn base64_encode_matches_standard_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn allow_all_authorizes_new_commands_automatically() {
        let mut config: AppConfig = serde_json::from_value(json!({
            "projects": [{
                "id": "p1",
                "name": "proj",
                "commands": [{ "id": "c1", "name": "dev", "cmd": "npm run dev" }]
            }]
        }))
        .unwrap();
        assert!(is_command_authorized(true, &[], &config, "p1", "c1"));
        assert!(!is_command_authorized(false, &[], &config, "p1", "c1"));

        config.projects[0].commands.push(CommandSpec {
            id: "c2".into(),
            name: "build".into(),
            cmd: "npm run build".into(),
            stop_cmd: String::new(),
            shell: "cmd".into(),
            cwd: String::new(),
            env: HashMap::new(),
            notify_on_error: false,
            kind: "task".into(),
            pipeline: None,
        });
        assert!(is_command_authorized(true, &[], &config, "p1", "c2"));
        let remaining = all_eligible_grants(&config, Some(("p1", "c1")));
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].command_id, "c2");
    }
}
