use std::{
    collections::BTreeMap, fs, io::ErrorKind, os::windows::ffi::OsStrExt, path::PathBuf,
    sync::Mutex,
};

use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::task::JoinHandle;

use super::{
    data_dir, list_running_core, load_config, sync_command_alerts, write_config,
    mcp_logs::LogHistory,
    mcp_pipe,
    mcp_wire::{Reply, Request},
    prepare_stop, start_process_core, stop_process_core, AppConfig, CommandSpec, Group,
    ProcessRegistry, Project, RunIdentity, StartRequest, EXIT_CLEANUP_DONE,
};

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
    grants: Vec<Grant>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct AuthorizedCommand {
    project_id: String,
    command_id: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct McpStatus {
    enabled: bool,
    listening: bool,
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
    policy_path: Result<PathBuf, String>,
    load_error: Option<String>,
}

impl McpControl {
    pub(super) fn load() -> Self {
        let policy_path = policy_path();
        let loaded =
            policy_path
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
        let temp = path.with_extension("json.tmp");
        fs::create_dir_all(path.parent().ok_or("本机 MCP 设置路径无效")?)
            .and_then(|_| fs::write(&temp, bytes))
            .and_then(|_| fs::rename(&temp, path))
            .map_err(|e| format!("无法保存本机 MCP 设置: {e}"))
    }

    /// 撤权先于配置落盘；任一写入出错时都不能让新执行配置继承旧授权。
    pub(super) fn commit_config(
        &self,
        config: &AppConfig,
        save: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let mut state = self.state.lock().unwrap();
        if !state.policy.grants.is_empty() {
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
        let mut state = self.state.lock().unwrap();
        state.closing = true;
        let _ = state.stop_listening();
    }

    fn status(&self) -> McpStatus {
        let state = self.state.lock().unwrap();
        let mut status = McpStatus {
            enabled: state.policy.enabled,
            listening: state.listener.is_some(),
            error: self
                .load_error
                .clone()
                .or_else(|| state.listen_error.clone()),
            authorized: Vec::new(),
        };
        if !status.enabled && state.policy.grants.is_empty() {
            return status;
        }
        match self.check_profile().and_then(|_| load_config()) {
            Ok(config) => {
                status.authorized = state
                    .policy
                    .grants
                    .iter()
                    .filter(|grant| grant.matches_config(&config))
                    .map(|grant| AuthorizedCommand {
                        project_id: grant.project_id.clone(),
                        command_id: grant.command_id.clone(),
                    })
                    .collect();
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
    let bytes = serde_json::to_vec(&(&req.cmd, &req.stop_cmd, shell, &req.cwd, env))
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
    if !matches!(command.kind.as_str(), "" | "service" | "task") || command.pipeline.is_some() {
        return Err("本机 MCP 首版只支持普通服务和任务，不支持流水线".into());
    }
    if command.cmd.trim().is_empty() {
        return Err("命令内容为空".into());
    }
    let mut env = command.env.clone();
    if !project.save_dir.is_empty() {
        env.entry("XON_SAVE_DIR".into())
            .or_insert_with(|| project.save_dir.clone());
    }
    let mut keys: Vec<_> = env.keys().map(|key| key.to_uppercase()).collect();
    keys.sort_unstable();
    if keys.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err("Windows 环境变量名存在仅大小写不同的重复项".into());
    }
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

pub(super) fn mcp_set_command_allowed(
    app: AppHandle,
    project_id: String,
    command_id: String,
    allowed: bool,
) -> Result<McpStatus, String> {
    let control = app.state::<McpControl>();
    {
        let mut state = control.state.lock().unwrap();
        if state.closing {
            return Err("XON 正在退出".into());
        }
        control.check_profile()?;
        let mut policy = state.policy.clone();
        policy
            .grants
            .retain(|grant| !grant.has_key(&project_id, &command_id));
        if allowed {
            let config = load_config()?;
            let req = saved_request(&config, &project_id, &command_id)?;
            policy.grants.push(Grant {
                project_id,
                command_id,
                fingerprint: fingerprint(&req),
            });
        }
        control.save_policy(&policy)?;
        state.policy = policy;
    }
    Ok(control.notify(&app))
}

fn value(data: impl Serialize) -> Reply {
    serde_json::to_value(data).map_err(|e| format!("无法编码 MCP 结果: {e}"))
}

/// MCP 生成配置 ID;与前端 genId 风格无需一致,只保证唯一。
fn gen_id(prefix: &str) -> String {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("{prefix}-{ts:x}-{seq:x}")
}

fn find_project_mut(config: &mut AppConfig, project_id: &str) -> Option<&mut Project> {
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

/// MCP 侧配置写入:走与 UI 保存相同的落盘函数,随后广播 config:changed 让界面重载。
fn commit_mcp_config(app: &AppHandle, registry: &ProcessRegistry, config: &AppConfig) -> Result<(), String> {
    write_config(config)?;
    sync_command_alerts(config, registry);
    let _ = app.emit("config:changed", ());
    Ok(())
}

async fn dispatch(app: &AppHandle, generation: u64, request: Request) -> Reply {
    let control = app.state::<McpControl>();
    let registry = app.state::<ProcessRegistry>();
    let mut config = load_config()?;
    // 克隆授权快照后立即释放锁,避免创建分支里再入 McpControl 的互斥锁。
    let grants: Vec<_> = {
        let state = control.state.lock().unwrap();
        if state.closing
            || !state.policy.enabled
            || state.generation != generation
            || EXIT_CLEANUP_DONE.load(std::sync::atomic::Ordering::SeqCst)
        {
            return Err("本机 MCP 未启用或 XON 正在退出".into());
        }
        control.check_profile()?;
        state
            .policy
            .grants
            .iter()
            .filter(|grant| grant.matches_config(&config))
            .cloned()
            .collect()
    };
    let allowed = |identity: &RunIdentity| {
        grants.iter().any(|grant| {
            grant.has_key(&identity.project_id, &identity.command_id)
                && grant.fingerprint == identity.fingerprint
        })
    };
    match request {
        Request::ListProjects => {
            let projects: Vec<_> = projects(&config)
                .into_iter()
                .filter_map(|project| {
                    let commands: Vec<_> = project
                        .commands
                        .iter()
                        .filter(|command| {
                            grants
                                .iter()
                                .any(|grant| grant.has_key(&project.id, &command.id))
                        })
                        .map(|command| json!({ "commandId": command.id, "name": command.name }))
                        .collect();
                    (!commands.is_empty()).then(|| {
                        json!({
                            "projectId": project.id, "name": project.name, "commands": commands,
                        })
                    })
                })
                .collect();
            return Ok(json!({"projects": projects}));
        }
        Request::ListRunning => {
            return Ok(json!({"running": list_running_core(&registry, allowed)}))
        }
        Request::Start {
            project_id,
            command_id,
        } => {
            if !grants
                .iter()
                .any(|grant| grant.has_key(&project_id, &command_id))
            {
                return Err("未授权此命令；请在 XON 中对当前已保存版本授权".into());
            }
            let req = saved_request(&config, &project_id, &command_id)?;
            return value(start_process_core(app, &registry, req)?);
        }
        Request::GetLogs {
            run_id,
            cursor,
            limit,
        } => {
            return value(
                app.state::<LogHistory>()
                    .page(&run_id, cursor, limit, allowed)?,
            );
        }
        Request::CreateProject { name, dir } => {
            let name = name.trim();
            if name.is_empty() {
                return Err("项目名称不能为空".into());
            }
            let id = gen_id("p");
            config.projects.push(Project {
                id: id.clone(),
                name: name.to_owned(),
                dir: dir.trim().to_owned(),
                save_dir: String::new(),
                ssh_host: String::new(),
                git_tunnel: String::new(),
                remote_save_dir: String::new(),
                remote_public_url: String::new(),
                collapsed: false,
                commands: Vec::new(),
            });
            commit_mcp_config(app, &registry, &config)?;
            return Ok(json!({ "projectId": id }));
        }
        Request::CreateCommand {
            project_id,
            name,
            cmd,
            stop_cmd,
            shell,
            cwd,
            kind,
        } => {
            let name = name.trim();
            let cmd = cmd.trim();
            if name.is_empty() {
                return Err("命令名称不能为空".into());
            }
            if cmd.is_empty() {
                return Err("命令内容不能为空".into());
            }
            let kind = kind.trim();
            if !matches!(kind, "" | "service" | "task") {
                return Err("MCP 暂不支持创建流水线命令".into());
            }
            let shell = if shell.is_empty() {
                "cmd".to_owned()
            } else {
                shell.to_lowercase()
            };
            if !matches!(shell.as_str(), "cmd" | "powershell") {
                return Err("shell 仅支持 cmd 或 powershell".into());
            }
            let Some(project) = find_project_mut(&mut config, &project_id) else {
                return Err("未找到已保存的项目".into());
            };
            let id = gen_id("c");
            project.commands.push(CommandSpec {
                id: id.clone(),
                name: name.to_owned(),
                cmd: cmd.to_owned(),
                stop_cmd: stop_cmd.trim().to_owned(),
                shell,
                cwd: cwd.trim().to_owned(),
                env: Default::default(),
                notify_on_error: false,
                kind: kind.to_owned(),
                pipeline: None,
            });
            drop(project);
            commit_mcp_config(app, &registry, &config)?;
            return Ok(json!({ "projectId": project_id, "commandId": id }));
        }
        Request::Stop { run_id } => prepare_stop(&registry, &run_id, allowed)?,
    };
    let target = target.ok_or("未找到可停止的运行实例，或该实例已退出")?;
    let stopped = stop_process_core(target).await?;
    Ok(json!({ "stopped": stopped }))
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
        config.projects[0].commands[0].kind = "pipeline".into();
        assert!(saved_request(&config, "p", "c").is_err());
    }
}
