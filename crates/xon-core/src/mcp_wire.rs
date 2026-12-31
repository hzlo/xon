use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WirePipelineInput {
    pub repo_dir: Option<String>,
    pub git_url: Option<String>,
    pub git_branch: Option<String>,
    pub image_name: Option<String>,
    pub image_tag: Option<String>,
    pub dockerfile_path: Option<String>,
    pub build_context: Option<String>,
    pub git_pull: Option<bool>,
    pub export_tar: Option<bool>,
    pub ssh_host: Option<String>,
    pub git_tunnel: Option<String>,
    pub remote_save_dir: Option<String>,
    pub remote_public_url: Option<String>,
    pub prune_after_build: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WireScenarioItem {
    pub project_id: String,
    pub command_id: String,
    #[serde(default)]
    pub delay_seconds: u32,
}

/// 版本化命名管道的请求。外部标签使无参请求没有可忽略的字段。
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum Request {
    ListProjects,
    CreateProject {
        name: String,
        #[serde(default)]
        dir: String,
        #[serde(default)]
        save_dir: String,
        #[serde(default)]
        ssh_host: String,
        #[serde(default)]
        git_tunnel: String,
        #[serde(default)]
        remote_save_dir: String,
        #[serde(default)]
        remote_public_url: String,
        #[serde(default)]
        env: HashMap<String, String>,
        #[serde(default)]
        load_dot_env: bool,
    },
    UpdateProject {
        project_id: String,
        name: Option<String>,
        dir: Option<String>,
        save_dir: Option<String>,
        ssh_host: Option<String>,
        git_tunnel: Option<String>,
        remote_save_dir: Option<String>,
        remote_public_url: Option<String>,
        env: Option<HashMap<String, String>>,
        load_dot_env: Option<bool>,
    },
    DeleteProject {
        project_id: String,
    },
    CreateCommand {
        project_id: String,
        name: String,
        #[serde(default)]
        cmd: String,
        #[serde(default)]
        stop_cmd: String,
        #[serde(default)]
        shell: String,
        #[serde(default)]
        cwd: String,
        #[serde(default)]
        env: HashMap<String, String>,
        #[serde(default)]
        notify_on_error: bool,
        /// "service" | "task" | "pipeline"; 空 = 由 XON 推断
        #[serde(default)]
        kind: String,
        #[serde(default)]
        pipeline: Option<WirePipelineInput>,
    },
    UpdateCommand {
        project_id: String,
        command_id: String,
        name: Option<String>,
        cmd: Option<String>,
        stop_cmd: Option<String>,
        shell: Option<String>,
        cwd: Option<String>,
        env: Option<HashMap<String, String>>,
        notify_on_error: Option<bool>,
        kind: Option<String>,
        pipeline: Option<WirePipelineInput>,
    },
    DeleteCommand {
        project_id: String,
        command_id: String,
    },
    ListRunning,
    Start {
        project_id: String,
        command_id: String,
    },
    Stop {
        run_id: String,
    },
    Restart {
        run_id: Option<String>,
        project_id: Option<String>,
        command_id: Option<String>,
    },
    StopAll,
    SendInput {
        run_id: String,
        text: String,
    },
    GetLogs {
        run_id: String,
        cursor: Option<u64>,
        limit: Option<usize>,
    },
    GetErrors {
        run_id: Option<String>,
        limit: Option<usize>,
    },
    ListPorts {
        port: Option<u16>,
    },
    KillPortProcess {
        port: u16,
        pid: u32,
    },
    ListScenarios,
    CreateScenario {
        name: String,
        items: Vec<WireScenarioItem>,
    },
    UpdateScenario {
        scenario_id: String,
        name: Option<String>,
        items: Option<Vec<WireScenarioItem>>,
    },
    DeleteScenario {
        scenario_id: String,
    },
    StartScenario {
        scenario_id: String,
    },
    StopScenario {
        scenario_id: String,
    },
    GetSettings,
    UpdateSettings {
        accent: Option<String>,
        ui_font: Option<String>,
        log_font: Option<String>,
        ui_font_size: Option<u32>,
        log_font_size: Option<u32>,
        close_action: Option<String>,
    },
}

impl Request {
    #[allow(dead_code)]
    pub fn is_read_only(&self) -> bool {
        matches!(
            self,
            Self::ListProjects
                | Self::ListRunning
                | Self::GetLogs { .. }
                | Self::GetErrors { .. }
                | Self::ListPorts { .. }
                | Self::ListScenarios
                | Self::GetSettings
        )
    }
}

pub type Reply = Result<serde_json::Value, String>;
