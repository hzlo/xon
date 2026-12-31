use std::{
    collections::{BTreeMap, HashMap},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub groups: Vec<Group>,
    #[serde(default)]
    pub projects: Vec<Project>,
    #[serde(default)]
    pub scenarios: Vec<Scenario>,
    #[serde(default)]
    pub settings: AppSettings,
}

fn default_version() -> u32 {
    2
}

fn default_theme() -> String {
    "graphite".into()
}

fn default_accent() -> String {
    "#4DA3FF".into()
}

fn default_log_size() -> u32 {
    12
}

fn default_ui_size() -> u32 {
    13
}

fn default_log_line_height() -> u32 {
    164
}

fn default_density() -> String {
    "normal".into()
}

fn default_radius() -> String {
    "ios".into()
}

fn default_close_action() -> String {
    "minimize".into()
}

fn default_text_rendering() -> String {
    "subpixel".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_accent")]
    pub accent: String,
    #[serde(default)]
    pub custom_log_bg: String,
    #[serde(default)]
    pub ui_font: String,
    #[serde(default)]
    pub log_font: String,
    #[serde(default = "default_log_size")]
    pub log_font_size: u32,
    #[serde(default = "default_ui_size")]
    pub ui_font_size: u32,
    #[serde(default = "default_log_line_height")]
    pub log_line_height: u32,
    #[serde(default = "default_density")]
    pub density: String,
    #[serde(default = "default_radius")]
    pub radius: String,
    #[serde(default = "default_close_action")]
    pub close_action: String,
    #[serde(default = "default_text_rendering")]
    pub text_rendering: String,
    #[serde(default)]
    pub log_persist: bool,
    #[serde(default = "default_true")]
    pub crash_snapshot: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: default_theme(),
            accent: default_accent(),
            custom_log_bg: String::new(),
            ui_font: String::new(),
            log_font: String::new(),
            log_font_size: default_log_size(),
            ui_font_size: default_ui_size(),
            log_line_height: default_log_line_height(),
            density: default_density(),
            radius: default_radius(),
            close_action: default_close_action(),
            text_rendering: default_text_rendering(),
            log_persist: false,
            crash_snapshot: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Scenario {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub items: Vec<ScenarioItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScenarioItem {
    pub project_id: String,
    pub command_id: String,
    #[serde(default)]
    pub delay_seconds: u32,
    #[serde(default)]
    pub wait_for: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            version: default_version(),
            groups: Vec::new(),
            projects: Vec::new(),
            scenarios: Vec::new(),
            settings: AppSettings::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default)]
    pub groups: Vec<Group>,
    #[serde(default)]
    pub projects: Vec<Project>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub dir: String,
    #[serde(default)]
    pub save_dir: String,
    #[serde(default)]
    pub ssh_host: String,
    #[serde(default)]
    pub git_tunnel: String,
    #[serde(default)]
    pub remote_save_dir: String,
    #[serde(default)]
    pub remote_public_url: String,
    #[serde(default)]
    pub env: HashMap<String, String>,
    #[serde(default)]
    pub load_dot_env: bool,
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default)]
    pub commands: Vec<CommandSpec>,
}

fn default_shell() -> String {
    "cmd".into()
}

fn default_image_tag() -> String {
    "latest".into()
}

fn default_build_context() -> String {
    ".".into()
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PipelineSpec {
    #[serde(default)]
    pub repo_dir: String,
    #[serde(default)]
    pub git_url: String,
    #[serde(default)]
    pub git_branch: String,
    #[serde(default)]
    pub image_name: String,
    #[serde(default = "default_image_tag")]
    pub image_tag: String,
    #[serde(default)]
    pub dockerfile_path: String,
    #[serde(default = "default_build_context")]
    pub build_context: String,
    #[serde(default = "default_true")]
    pub git_pull: bool,
    #[serde(default = "default_true")]
    pub export_tar: bool,
    #[serde(default)]
    pub ssh_host: String,
    #[serde(default)]
    pub git_tunnel: String,
    #[serde(default)]
    pub remote_save_dir: String,
    #[serde(default)]
    pub remote_public_url: String,
    #[serde(default = "default_true")]
    pub prune_after_build: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandSpec {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub cmd: String,
    #[serde(default)]
    pub stop_cmd: String,
    #[serde(default = "default_shell")]
    pub shell: String,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub env: HashMap<String, String>,
    #[serde(default)]
    pub notify_on_error: bool,
    #[serde(default)]
    pub auto_restart: bool,
    #[serde(default)]
    pub ready_rule: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pipeline: Option<PipelineSpec>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartRequest {
    pub project_id: String,
    pub command_id: String,
    pub command_name: String,
    pub cmd: String,
    #[serde(default)]
    pub stop_cmd: String,
    #[serde(default = "default_shell")]
    pub shell: String,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub env: HashMap<String, String>,
    #[serde(default)]
    pub load_dot_env: bool,
    #[serde(default)]
    pub notify_on_error: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartInfo {
    pub pid: u32,
    pub run_id: String,
    pub started_at_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunningInfo {
    pub pid: u32,
    pub run_id: String,
    pub project_id: String,
    pub command_id: String,
    pub command_name: String,
    pub started_at_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    Out,
    Err,
}

impl Stream {
    pub fn as_str(self) -> &'static str {
        match self {
            Stream::Out => "out",
            Stream::Err => "err",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogChunk {
    pub pid: u32,
    pub run_id: String,
    pub stream: &'static str,
    pub ts: u64,
    pub lines: Vec<String>,
    #[serde(default)]
    pub replace_first: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcExit {
    pub pid: u32,
    pub run_id: String,
    pub code: Option<i32>,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandErrorAlert {
    pub run_id: String,
    pub command_name: String,
    pub count: usize,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunPortSummary {
    pub run_id: String,
    pub project_id: String,
    pub command_id: String,
    pub command_name: String,
    pub pid: u32,
    pub ports: Vec<u16>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunResourceMetrics {
    pub run_id: String,
    pub cpu_percent: f32,
    pub mem_mb: u64,
    pub active_procs: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthorizedCommand {
    pub project_id: String,
    pub command_id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpStatus {
    pub enabled: bool,
    pub listening: bool,
    pub allow_all: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub authorized: Vec<AuthorizedCommand>,
}

#[derive(Debug, Clone)]
pub enum CoreEvent {
    Started(RunningInfo),
    Log(LogChunk),
    Exit(ProcExit),
    ErrorAlert(CommandErrorAlert),
    McpStatus(McpStatus),
    ConfigChanged,
    ScenarioState { scenario_id: String, active: bool },
}

#[derive(Clone, Debug)]
pub struct RunIdentity {
    pub project_id: String,
    pub command_id: String,
    pub fingerprint: [u8; 32],
}

pub fn fingerprint(req: &StartRequest) -> [u8; 32] {
    let shell = if req.shell.eq_ignore_ascii_case("powershell") {
        "powershell"
    } else {
        "cmd"
    };
    let env = req.env.iter().collect::<BTreeMap<_, _>>();
    let bytes = serde_json::to_vec(&(&req.cmd, &req.stop_cmd, shell, &req.cwd, env, req.load_dot_env))
        .expect("serializing command fingerprint");
    Sha256::digest(bytes).into()
}

pub fn gen_id(prefix: &str) -> String {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("{prefix}-{ts:x}-{seq:x}")
}

pub fn effective_cwd(project: &Project, cmd: &CommandSpec) -> String {
    if !cmd.cwd.trim().is_empty() {
        cmd.cwd.trim().to_owned()
    } else {
        project.dir.trim().to_owned()
    }
}

pub fn merged_env(project: &Project, cmd: &CommandSpec) -> HashMap<String, String> {
    let mut env = project.env.clone();
    for (k, v) in &cmd.env {
        env.insert(k.clone(), v.clone());
    }
    env
}

pub fn command_key(project_id: &str, command_id: &str) -> String {
    format!("{project_id}::{command_id}")
}

pub fn is_pipeline_command(cmd: &CommandSpec) -> bool {
    cmd.kind == "pipeline" || cmd.pipeline.is_some()
}

pub fn is_task_command(cmd: &CommandSpec) -> bool {
    if cmd.kind == "task" || cmd.kind == "pipeline" {
        return true;
    }
    if cmd.kind == "service" {
        return false;
    }
    let text = format!("{} {}", cmd.name, cmd.cmd).to_ascii_lowercase();
    ["build", "package", "clean", "shutdown", "deploy", "copy", "打包", "编译", "关机", "发布"]
        .iter()
        .any(|kw| text.contains(kw))
}

pub fn effective_save_dir(project: &Project, command: &CommandSpec) -> String {
    if command.kind == "pipeline" {
        if let Some(p) = &command.pipeline {
            for cand in [
                p.remote_public_url.trim(),
                project.remote_public_url.trim(),
                p.remote_save_dir.trim(),
                project.remote_save_dir.trim(),
            ] {
                if !cand.is_empty() {
                    return cand.to_owned();
                }
            }
        }
    }
    if !project.remote_public_url.trim().is_empty() {
        project.remote_public_url.trim().to_owned()
    } else {
        project.save_dir.trim().to_owned()
    }
}

pub fn guess_ports_from_cmd(cmd: &str) -> Vec<u16> {
    let bytes = cmd.as_bytes();
    let lower = cmd.to_ascii_lowercase();
    let prefixes = ["--port=", "--port ", "-p ", "port=", ":"];
    let mut out = Vec::new();
    for pat in prefixes {
        let mut start = 0;
        while let Some(rel) = lower[start..].find(pat) {
            let num_start = start + rel + pat.len();
            if pat == ":" {
                if num_start > 1
                    && bytes[num_start - 2].is_ascii_alphabetic()
                    && bytes.get(num_start) == Some(&b'\\')
                {
                    start = num_start;
                    continue;
                }
            }
            let digits: String = cmd[num_start..]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if (2..=5).contains(&digits.len()) {
                if let Ok(port) = digits.parse::<u16>() {
                    if port > 0 && !out.contains(&port) {
                        out.push(port);
                    }
                }
            }
            start = num_start;
        }
    }
    out
}

pub fn clean_cmd_snippet(cmd: &str, spec: Option<&CommandSpec>) -> String {
    if let Some(c) = spec {
        if c.kind == "pipeline" {
            if let Some(p) = &c.pipeline {
                return crate::pipeline::format_pipeline_summary(p);
            }
        }
    }
    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some(pos) = lower.find("-jar ") {
        let rest = trimmed[pos + 5..].trim_start().trim_matches('"').trim_matches('\'');
        let token = rest.split_whitespace().next().unwrap_or("");
        if token.to_ascii_lowercase().ends_with(".jar") {
            let name = token.rsplit(['\\', '/']).next().unwrap_or(token);
            return format!("jar: {name}");
        }
    }
    for runner in ["pnpm ", "npm ", "yarn ", "bun "] {
        if lower.starts_with(runner) {
            let parts: Vec<&str> = trimmed.split_whitespace().collect();
            if parts.len() >= 3 && parts[1].eq_ignore_ascii_case("run") {
                return format!("{} {}", parts[0], parts[2]);
            }
            if parts.len() >= 2 {
                return format!("{} {}", parts[0], parts[1]);
            }
        }
    }
    trimmed.to_owned()
}

pub fn all_projects(config: &AppConfig) -> Vec<&Project> {
    let mut projects: Vec<&Project> = config.projects.iter().collect();
    let mut groups: Vec<&Group> = config.groups.iter().rev().collect();
    while let Some(group) = groups.pop() {
        projects.extend(&group.projects);
        groups.extend(group.groups.iter().rev());
    }
    projects
}

pub fn locate_command<'a>(
    config: &'a AppConfig,
    project_id: &str,
    command_id: &str,
) -> Option<(&'a Project, &'a CommandSpec)> {
    for p in all_projects(config) {
        if p.id == project_id {
            if let Some(c) = p.commands.iter().find(|c| c.id == command_id) {
                return Some((p, c));
            }
        }
    }
    None
}

pub fn find_project_mut<'a>(config: &'a mut AppConfig, project_id: &str) -> Option<&'a mut Project> {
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

pub fn remove_project_in_config(config: &mut AppConfig, project_id: &str) -> bool {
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
