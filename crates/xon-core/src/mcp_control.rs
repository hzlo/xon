use std::{
    collections::{HashMap, HashSet},
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;

use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::task::JoinHandle;

use crate::{
    config::{data_dir, load_config, read_config_raw, with_config_lock, write_config},
    mcp_pipe,
    mcp_wire::{Reply, Request, WireScenarioItem},
    model::{
        all_projects, find_project_mut, fingerprint, gen_id, remove_project_in_config, AppConfig,
        AuthorizedCommand, CommandSpec, CoreEvent, McpStatus, Project, RunIdentity, Scenario,
        ScenarioItem,
    },
    pipeline::{
        format_pipeline_summary, pipeline_from_input, saved_request, validate_command_spec,
        validate_env_keys,
    },
    process::ProcessManager,
};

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

#[derive(Default)]
struct ControlState {
    policy: LocalPolicy,
    listener: Option<JoinHandle<()>>,
    listen_error: Option<String>,
    generation: u64,
    closing: bool,
}

impl ControlState {
    fn stop_listening(&mut self) -> Option<JoinHandle<()>> {
        self.generation = self.generation.wrapping_add(1);
        self.listen_error = None;
        self.listener.take().inspect(|listener| listener.abort())
    }
}

pub struct McpControl {
    state: Mutex<ControlState>,
    scenario_generations: Mutex<HashMap<String, u64>>,
    policy_path: Result<PathBuf, String>,
    load_error: Option<String>,
    proc_mgr: Arc<ProcessManager>,
}

impl McpControl {
    pub fn load(proc_mgr: Arc<ProcessManager>) -> Arc<Self> {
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
        Arc::new(Self {
            state: Mutex::new(ControlState {
                policy,
                ..Default::default()
            }),
            scenario_generations: Mutex::new(HashMap::new()),
            policy_path,
            load_error,
            proc_mgr,
        })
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

    pub fn commit_config(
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

    pub fn save_config(self: &Arc<Self>, config: &AppConfig) -> Result<McpStatus, String> {
        with_config_lock(|| self.commit_config(config, || write_config(config)))?;
        self.proc_mgr.sync_command_alerts(config);
        Ok(self.notify())
    }

    pub fn restore(self: &Arc<Self>) -> McpStatus {
        let mut state = self.state.lock().unwrap();
        if state.policy.enabled {
            self.listen(&mut state);
        }
        drop(state);
        self.notify()
    }

    #[cfg(windows)]
    fn listen(self: &Arc<Self>, state: &mut ControlState) {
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
        let control = Arc::clone(self);
        state.listener = Some(tokio::spawn(async move {
            let handler_ctrl = Arc::clone(&control);
            let result = server
                .serve(move |request| {
                    let ctrl = Arc::clone(&handler_ctrl);
                    async move { dispatch(&ctrl, generation, request).await }
                })
                .await;
            let mut state = control.state.lock().unwrap();
            if state.generation != generation {
                return;
            }
            state.listener = None;
            state.listen_error = Some(result.err().unwrap_or_else(|| "本机 MCP 监听已停止".into()));
            drop(state);
            control.notify();
        }));
    }

    #[cfg(not(windows))]
    fn listen(self: &Arc<Self>, state: &mut ControlState) {
        state.listen_error = Some("MCP 命名管道仅支持 Windows".into());
    }

    pub fn shutdown(&self) {
        self.cancel_all_scenarios();
        let mut state = self.state.lock().unwrap();
        state.closing = true;
        let _ = state.stop_listening();
    }

    pub fn cancel_all_scenarios(&self) {
        let mut gens = self.scenario_generations.lock().unwrap();
        for gen in gens.values_mut() {
            *gen = gen.wrapping_add(1);
        }
    }

    pub fn bump_scenario_generation(&self, scenario_id: &str) -> u64 {
        let mut gens = self.scenario_generations.lock().unwrap();
        let next = gens.get(scenario_id).copied().unwrap_or(0).wrapping_add(1);
        gens.insert(scenario_id.to_owned(), next);
        next
    }

    pub fn is_scenario_current(&self, scenario_id: &str, generation: u64) -> bool {
        let gens = self.scenario_generations.lock().unwrap();
        gens.get(scenario_id).copied() == Some(generation)
    }

    pub fn status(&self) -> McpStatus {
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
        match self.check_profile().and_then(|_| load_config()) {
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

    pub fn notify(&self) -> McpStatus {
        let status = self.status();
        let _ = self.proc_mgr.events_tx().send(CoreEvent::McpStatus(status.clone()));
        status
    }

    pub async fn set_enabled(self: &Arc<Self>, enabled: bool) -> Result<McpStatus, String> {
        let listener = {
            let mut state = self.state.lock().unwrap();
            if state.closing {
                return Err("XON 正在退出".into());
            }
            if state.policy.enabled != enabled {
                let mut policy = state.policy.clone();
                policy.enabled = enabled;
                self.save_policy(&policy)?;
                state.policy = policy;
            }
            if enabled {
                self.listen(&mut state);
                None
            } else {
                state.stop_listening()
            }
        };
        if let Some(listener) = listener {
            let _ = listener.await;
        }
        Ok(self.notify())
    }

    pub fn set_allow_all(self: &Arc<Self>, allow_all: bool) -> Result<McpStatus, String> {
        {
            let mut state = self.state.lock().unwrap();
            if state.closing {
                return Err("XON 正在退出".into());
            }
            self.check_profile()?;
            let mut policy = state.policy.clone();
            policy.allow_all = allow_all;
            policy.grants.clear();
            self.save_policy(&policy)?;
            state.policy = policy;
        }
        Ok(self.notify())
    }

    pub fn set_grants(
        self: &Arc<Self>,
        allow_all: bool,
        commands: Vec<AuthorizedCommand>,
    ) -> Result<McpStatus, String> {
        with_config_lock(|| {
            let config = read_config_raw()?;
            let mut state = self.state.lock().unwrap();
            if state.closing {
                return Err("XON 正在退出".into());
            }
            self.check_profile()?;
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
            self.save_policy(&policy)?;
            state.policy = policy;
            Ok(())
        })?;
        Ok(self.notify())
    }

    pub fn set_command_allowed(
        self: &Arc<Self>,
        project_id: String,
        command_id: String,
        allowed: bool,
    ) -> Result<McpStatus, String> {
        with_config_lock(|| {
            let config = read_config_raw()?;
            let mut state = self.state.lock().unwrap();
            if state.closing {
                return Err("XON 正在退出".into());
            }
            self.check_profile()?;
            let mut policy = state.policy.clone();
            if policy.allow_all {
                if !allowed {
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
            self.save_policy(&policy)?;
            state.policy = policy;
            Ok(())
        })?;
        Ok(self.notify())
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
    for project in all_projects(config) {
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
    for project in all_projects(config) {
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

#[cfg(windows)]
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

#[cfg(not(windows))]
fn policy_path() -> Result<PathBuf, String> {
    Ok(data_dir().join("mcp-policy.json"))
}

fn value(data: impl Serialize) -> Reply {
    serde_json::to_value(data).map_err(|e| format!("无法编码 MCP 结果: {e}"))
}

fn mutate_mcp_config<T>(
    control: &McpControl,
    f: impl FnOnce(&mut AppConfig) -> Result<T, String>,
) -> Result<(AppConfig, T), String> {
    let (config, out) = with_config_lock(|| {
        let mut config = read_config_raw()?;
        let out = f(&mut config)?;
        control.commit_config(&config, || write_config(&config))?;
        Ok((config, out))
    })?;
    control.proc_mgr.sync_command_alerts(&config);
    let _ = control.proc_mgr.events_tx().send(CoreEvent::ConfigChanged);
    control.notify();
    Ok((config, out))
}

fn find_project_snapshot<'a>(config: &'a AppConfig, project_id: &str) -> Result<&'a Project, String> {
    let mut matches = all_projects(config).into_iter().filter(|p| p.id == project_id);
    let project = matches.next().ok_or("未找到已保存的项目")?;
    if matches.next().is_some() {
        return Err("配置含重复的项目 ID".into());
    }
    Ok(project)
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

fn is_run_allowed(allow_all: bool, grants: &[Grant], identity: &RunIdentity) -> bool {
    allow_all
        || grants.iter().any(|grant| {
            grant.has_key(&identity.project_id, &identity.command_id)
                && grant.fingerprint == identity.fingerprint
        })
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
            let authorized =
                is_command_authorized(allow_all, grants, config, &project.id, &command.id);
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

async fn dispatch(control: &Arc<McpControl>, generation: u64, request: Request) -> Reply {
    let proc_mgr = &control.proc_mgr;
    let (allow_all, grants) = {
        let state = control.state.lock().unwrap();
        if state.closing
            || !state.policy.enabled
            || state.generation != generation
            || proc_mgr.is_exiting()
        {
            return Err("本机 MCP 未启用或 XON 正在退出".into());
        }
        control.check_profile()?;
        (state.policy.allow_all, state.policy.grants.clone())
    };
    let grants_arc = Arc::new(grants.clone());
    let allowed_fn: Arc<dyn Fn(&RunIdentity) -> bool + Send + Sync> = {
        let g = Arc::clone(&grants_arc);
        Arc::new(move |id| is_run_allowed(allow_all, &g, id))
    };

    match request {
        Request::ListProjects => {
            let config = load_config()?;
            let projects: Vec<_> = all_projects(&config)
                .into_iter()
                .map(|project| project_to_json(&config, project, allow_all, &grants))
                .collect();
            Ok(json!({ "allowAll": allow_all, "projects": projects }))
        }
        Request::ListRunning => Ok(json!({
            "running": proc_mgr.list_running_filtered(|id| is_run_allowed(allow_all, &grants, id))
        })),
        Request::Start {
            project_id,
            command_id,
        } => {
            let config = load_config()?;
            if !is_command_authorized(allow_all, &grants, &config, &project_id, &command_id) {
                return Err("未授权此命令；请在 XON 中对当前已保存版本授权或开启全局全部允许".into());
            }
            let req = saved_request(&config, &project_id, &command_id)?;
            value(proc_mgr.start_process(req)?)
        }
        Request::Stop { run_id } => {
            let stopped = proc_mgr
                .stop_and_wait_exit(&run_id, |id| is_run_allowed(allow_all, &grants, id))
                .await?;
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
            let config = load_config()?;
            let (target_pid, target_cid, running_run_id) = if let Some(rid) =
                run_id.as_deref().map(str::trim).filter(|s| !s.is_empty())
            {
                if let Some((pid, cid, rid)) = proc_mgr.resolve_run_identity(rid) {
                    (pid, cid, Some(rid))
                } else {
                    match (
                        project_id.as_deref().map(str::trim),
                        command_id.as_deref().map(str::trim),
                    ) {
                        (Some(pid), Some(cid)) if !pid.is_empty() && !cid.is_empty() => {
                            (pid.to_owned(), cid.to_owned(), None)
                        }
                        _ => return Err("未找到运行实例，若实例已退出请改传 projectId 与 commandId".into()),
                    }
                }
            } else {
                let pid = project_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or("请提供 runId 或 projectId + commandId")?;
                let cid = command_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or("请提供 runId 或 projectId + commandId")?;
                let running = proc_mgr.is_command_running(pid, cid);
                (pid.to_owned(), cid.to_owned(), running)
            };

            if !is_command_authorized(allow_all, &grants, &config, &target_pid, &target_cid) {
                return Err("未授权此命令；请在 XON 中对当前已保存版本授权或开启全局全部允许".into());
            }
            let req = saved_request(&config, &target_pid, &target_cid)?;
            let mut restarted = false;
            if let Some(rid) = running_run_id {
                restarted = proc_mgr
                    .stop_and_wait_exit(&rid, |id| is_run_allowed(allow_all, &grants, id))
                    .await?;
            }
            let info = proc_mgr.start_process(req)?;
            Ok(json!({
                "pid": info.pid,
                "runId": info.run_id,
                "startedAtMs": info.started_at_ms,
                "restarted": restarted,
            }))
        }
        Request::StopAll => {
            control.cancel_all_scenarios();
            let run_ids = proc_mgr.run_ids_matching(|id| is_run_allowed(allow_all, &grants, id));
            let stopped_count = proc_mgr.stop_runs_batch(run_ids, allowed_fn).await?;
            Ok(json!({ "stoppedCount": stopped_count }))
        }
        Request::SendInput { run_id, text } => {
            proc_mgr
                .send_input_by_run_id(&run_id, text, |id| is_run_allowed(allow_all, &grants, id))
                .await?;
            Ok(json!({ "sent": true }))
        }
        Request::GetLogs {
            run_id,
            cursor,
            limit,
        } => value(proc_mgr.log_history().page(&run_id, cursor, limit, |id| {
            is_run_allowed(allow_all, &grants, id)
        })?),
        Request::GetErrors { run_id, limit } => {
            value(proc_mgr.log_history().errors(run_id.as_deref(), limit, |id| {
                is_run_allowed(allow_all, &grants, id)
            })?)
        }
        Request::ListPorts { port } => match port {
            Some(p) => {
                let mut occupants = proc_mgr.inspect_port(p)?;
                if !allow_all {
                    let authorized_runs: HashSet<String> = proc_mgr
                        .list_running_filtered(|id| is_run_allowed(allow_all, &grants, id))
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
            None => value(
                proc_mgr.collect_running_ports_filtered(|id| is_run_allowed(allow_all, &grants, id)),
            ),
        },
        Request::KillPortProcess { port, pid } => {
            proc_mgr.kill_port_process(port, pid)?;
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
            mutate_mcp_config(control, |config| {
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
            let (config, updated) = mutate_mcp_config(control, |config| {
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
            mutate_mcp_config(control, |config| {
                if !remove_project_in_config(config, &pid) {
                    return Err("未找到已保存的项目".into());
                }
                Ok(())
            })?;
            let run_ids = proc_mgr.run_ids_matching(|id| id.project_id == pid);
            let stopped_count = proc_mgr
                .stop_runs_batch(run_ids, Arc::new(|_| true))
                .await?;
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
            let (_, created_authorized) = mutate_mcp_config(control, |config| {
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
            let (config, updated) = mutate_mcp_config(control, |config| {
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
            mutate_mcp_config(control, |config| {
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
            let run_ids =
                proc_mgr.run_ids_matching(|id| id.project_id == pid && id.command_id == cid);
            let stopped_count = proc_mgr
                .stop_runs_batch(run_ids, Arc::new(|_| true))
                .await?;
            Ok(json!({ "deleted": true, "stoppedCount": stopped_count }))
        }
        Request::ListScenarios => {
            let config = load_config()?;
            Ok(json!({ "scenarios": config.scenarios }))
        }
        Request::CreateScenario { name, items } => {
            let name = name.trim();
            if name.is_empty() {
                return Err("方案名称不能为空".into());
            }
            let id = gen_id("s");
            let (_, scenario) = mutate_mcp_config(control, |config| {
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
            let (_, scenario) = mutate_mcp_config(control, |config| {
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
            mutate_mcp_config(control, |config| {
                let before = config.scenarios.len();
                config.scenarios.retain(|s| s.id != sid);
                if config.scenarios.len() == before {
                    return Err("未找到指定的运行方案".into());
                }
                Ok(())
            })?;
            let _ = proc_mgr.events_tx().send(CoreEvent::ScenarioState {
                scenario_id: sid,
                active: false,
            });
            Ok(json!({ "deleted": true }))
        }
        Request::StartScenario { scenario_id } => {
            let sid = scenario_id.trim().to_owned();
            let config = load_config()?;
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
            let _ = proc_mgr.events_tx().send(CoreEvent::ScenarioState {
                scenario_id: sid.clone(),
                active: true,
            });
            let total_items = plan.len();
            let ctrl_bg = Arc::clone(control);
            let sid_bg = sid.clone();
            tokio::spawn(async move {
                let mut started = 0_usize;
                for (delay_seconds, req) in plan {
                    if !ctrl_bg.is_scenario_current(&sid_bg, scen_gen) {
                        return;
                    }
                    if ctrl_bg
                        .proc_mgr
                        .is_command_running(&req.project_id, &req.command_id)
                        .is_some()
                    {
                        continue;
                    }
                    if delay_seconds > 0 {
                        let deadline =
                            std::time::Instant::now() + Duration::from_secs(u64::from(delay_seconds));
                        while std::time::Instant::now() < deadline {
                            if !ctrl_bg.is_scenario_current(&sid_bg, scen_gen) {
                                return;
                            }
                            tokio::time::sleep(Duration::from_millis(100)).await;
                        }
                    } else if started > 0 {
                        tokio::time::sleep(Duration::from_millis(400)).await;
                    }
                    if !ctrl_bg.is_scenario_current(&sid_bg, scen_gen) {
                        return;
                    }
                    if ctrl_bg.proc_mgr.start_process(req).is_ok() {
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
            let config = load_config()?;
            let scenario = config
                .scenarios
                .iter()
                .find(|s| s.id == sid)
                .ok_or("未找到指定的运行方案")?;
            control.bump_scenario_generation(&sid);
            let _ = proc_mgr.events_tx().send(CoreEvent::ScenarioState {
                scenario_id: sid.clone(),
                active: false,
            });
            let item_keys: HashSet<(String, String)> = scenario
                .items
                .iter()
                .map(|it| (it.project_id.clone(), it.command_id.clone()))
                .collect();
            let run_ids = proc_mgr.run_ids_matching(|id| {
                item_keys.contains(&(id.project_id.clone(), id.command_id.clone()))
                    && is_run_allowed(allow_all, &grants, id)
            });
            let stopped_count = proc_mgr.stop_runs_batch(run_ids, allowed_fn).await?;
            Ok(json!({ "scenarioId": sid, "stoppedCount": stopped_count }))
        }
        Request::GetSettings => {
            let config = load_config()?;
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
            let (_, settings) = mutate_mcp_config(control, |config| {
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
