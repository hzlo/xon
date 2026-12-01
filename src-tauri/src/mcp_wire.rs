use serde::{Deserialize, Serialize};

/// 版本化命名管道的请求。外部标签使无参请求没有可忽略的字段。
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum Request {
    ListProjects,
    ListRunning,
    Start {
        project_id: String,
        command_id: String,
    },
    Stop {
        run_id: String,
    },
    GetLogs {
        run_id: String,
        cursor: Option<u64>,
        limit: Option<usize>,
    },
}

pub type Reply = Result<serde_json::Value, String>;
