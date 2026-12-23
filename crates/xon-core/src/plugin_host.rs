use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

use serde::{Deserialize, Serialize};

use crate::config::data_dir;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 外部分仓插件清单（放置于 `%LOCALAPPDATA%/xon/plugins/<id>/plugin.json`）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_version")]
    pub version: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    /// 插件可执行文件或脚本路径（相对于插件目录）
    pub entry: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(skip)]
    pub dir: PathBuf,
}

fn default_version() -> String {
    "0.1.0".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginRequest {
    pub query: String,
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub payload: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginResponse {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub items: Vec<PluginListItem>,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginListItem {
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub copy_text: String,
    #[serde(default)]
    pub value: String,
}

pub fn plugins_dir() -> PathBuf {
    data_dir().join("plugins")
}

pub fn scan_external_plugins() -> Vec<PluginManifest> {
    let root = plugins_dir();
    let Ok(entries) = fs::read_dir(&root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let manifest_path = dir.join("plugin.json");
        let Ok(text) = fs::read_to_string(&manifest_path) else {
            continue;
        };
        if let Ok(mut manifest) = serde_json::from_str::<PluginManifest>(&text) {
            if !manifest.id.trim().is_empty() && !manifest.entry.trim().is_empty() {
                manifest.dir = dir;
                out.push(manifest);
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

pub fn invoke_external_plugin(
    manifest: &PluginManifest,
    req: &PluginRequest,
) -> Result<PluginResponse, String> {
    let entry_path = manifest.dir.join(&manifest.entry);
    if !entry_path.exists() {
        return Err(format!("插件入口不存在: {}", entry_path.display()));
    }
    let mut cmd = Command::new(&entry_path);
    cmd.args(&manifest.args)
        .current_dir(&manifest.dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("启动插件 {} 失败: {e}", manifest.name))?;
    let body = serde_json::to_vec(req).map_err(|e| e.to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(&body);
    }
    let output = child
        .wait_with_output()
        .map_err(|e| format!("读取插件 {} 输出失败: {e}", manifest.name))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if err.is_empty() {
            format!("插件 {} 执行失败 ({})", manifest.name, output.status)
        } else {
            err
        });
    }
    let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if raw.is_empty() {
        return Ok(PluginResponse::default());
    }
    match serde_json::from_str::<PluginResponse>(&raw) {
        Ok(resp) => Ok(resp),
        Err(_) => Ok(PluginResponse {
            title: manifest.name.clone(),
            text: raw,
            ..Default::default()
        }),
    }
}
