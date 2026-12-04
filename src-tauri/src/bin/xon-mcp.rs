// 独立 console bin，不链接 xon_lib。标准输出只写 MCP 的 JSON-RPC 消息。
#[allow(dead_code)] // 桥只用传输模块的客户端部分。
#[path = "../mcp_pipe.rs"]
mod mcp_pipe;
#[path = "../mcp_wire.rs"]
mod mcp_wire;

use mcp_wire::{Reply, Request, WirePipelineInput, WireScenarioItem};
use serde::{Deserialize, Deserializer};
use serde_json::{json, value::RawValue, Value};
use std::{
    collections::HashMap,
    io::{self, BufRead, Write},
};
use tokio::{
    runtime::Builder,
    sync::mpsc,
    task::{JoinSet, LocalSet},
};

const MAX_LINE: usize = 128 * 1024;
const VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2024-11-05"];

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(err) if err.kind() == io::ErrorKind::BrokenPipe => std::process::ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("xon-mcp: {err}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn run() -> io::Result<()> {
    let runtime = Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()?;

    let (line_tx, mut line_rx) = mpsc::channel::<io::Result<Line>>(32);
    std::thread::spawn(move || {
        let mut input = io::stdin().lock();
        loop {
            let mut line = Vec::new();
            match read_line(&mut input, &mut line) {
                Ok(Line::Eof) => {
                    let _ = line_tx.blocking_send(Ok(Line::Eof));
                    break;
                }
                Ok(item) => {
                    if line_tx.blocking_send(Ok(item)).is_err() {
                        break;
                    }
                }
                Err(err) => {
                    let _ = line_tx.blocking_send(Err(err));
                    break;
                }
            }
        }
    });

    let (out_tx, mut out_rx) = mpsc::channel::<Value>(64);
    let writer_handle = std::thread::spawn(move || -> io::Result<()> {
        let mut output = io::stdout().lock();
        while let Some(response) = out_rx.blocking_recv() {
            serde_json::to_writer(&mut output, &response)?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
        Ok(())
    });

    let local = LocalSet::new();
    let loop_res = runtime.block_on(local.run_until(async move {
        let mut session = Session::AwaitInitialize;
        let mut in_flight = JoinSet::new();
        while let Some(item) = line_rx.recv().await {
            match item? {
                Line::Data(bytes) => match session.handle(&bytes) {
                    Action::None => {}
                    Action::Reply(val) => {
                        if out_tx.send(val).await.is_err() {
                            break;
                        }
                    }
                    Action::Call { id, req } => {
                        let tx = out_tx.clone();
                        in_flight.spawn_local(async move {
                            let res = tool_result(mcp_pipe::call(req).await);
                            let _ = tx.send(json!({ "jsonrpc": "2.0", "id": id, "result": res })).await;
                        });
                    }
                },
                Line::Oversize => {
                    if out_tx
                        .send(error(Value::Null, -32700, "MCP message exceeds 128 KiB"))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                Line::Eof => break,
            }
            while let Some(_) = in_flight.try_join_next() {}
        }
        while in_flight.join_next().await.is_some() {}
        drop(out_tx);
        Ok::<(), io::Error>(())
    }));

    let writer_res = writer_handle
        .join()
        .unwrap_or_else(|_| Err(io::Error::other("stdout writer thread panicked")));
    loop_res?;
    writer_res
}

enum Line {
    Data(Vec<u8>),
    Oversize,
    Eof,
}

fn read_line(input: &mut impl BufRead, line: &mut Vec<u8>) -> io::Result<Line> {
    line.clear();
    let mut oversize = false;
    loop {
        let buf = input.fill_buf()?;
        if buf.is_empty() {
            return Ok(if oversize {
                Line::Oversize
            } else if line.is_empty() {
                Line::Eof
            } else {
                Line::Data(std::mem::take(line))
            });
        }
        let newline = buf.iter().position(|&byte| byte == b'\n');
        let len = newline.unwrap_or(buf.len());
        if !oversize && len <= MAX_LINE - line.len() {
            line.extend_from_slice(&buf[..len]);
        } else {
            oversize = true;
        }
        input.consume(len + newline.is_some() as usize);
        if newline.is_some() {
            return Ok(if oversize {
                Line::Oversize
            } else {
                Line::Data(std::mem::take(line))
            });
        }
    }
}

#[derive(Deserialize)]
struct RpcRequest<'a> {
    jsonrpc: String,
    method: String,
    #[serde(default, borrow, deserialize_with = "present")]
    id: Option<&'a RawValue>,
    #[serde(default, borrow, deserialize_with = "present")]
    params: Option<&'a RawValue>,
}

// 缺省与显式 null 不等价；保留原始对象供 serde 检查参数。
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

/// 把显式 null 当作缺省默认值，增强对不同 MCP 客户端的兼容性。
fn null_as_default<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(
    d: D,
) -> Result<T, D::Error> {
    Option::<T>::deserialize(d).map(Option::unwrap_or_default)
}

#[derive(PartialEq)]
enum Session {
    AwaitInitialize,
    AwaitInitialized,
    Ready,
}

enum Action {
    None,
    Reply(Value),
    Call { id: Value, req: Request },
}

enum Dispatch {
    Immediate(Value),
    AsyncCall(Request),
}

impl Session {
    fn handle(&mut self, line: &[u8]) -> Action {
        let raw = match serde_json::from_slice::<&RawValue>(line) {
            Ok(raw) => raw.get(),
            Err(_) => return Action::Reply(error(Value::Null, -32700, "Parse error")),
        };
        let msg: RpcRequest<'_> = match object(raw) {
            Ok(msg) => msg,
            Err(_) => return Action::Reply(error(Value::Null, -32600, "Invalid request")),
        };
        if msg.jsonrpc != "2.0" {
            return Action::Reply(error(Value::Null, -32600, "Invalid JSON-RPC version"));
        }
        let params = msg.params.map(RawValue::get);
        let Some(id) = msg.id else {
            if msg.method == "notifications/initialized"
                && *self == Self::AwaitInitialized
                && params.map_or(true, is_object)
            {
                *self = Self::Ready;
            }
            return Action::None;
        };
        let id: Value = match serde_json::from_str::<Value>(id.get()) {
            Ok(id) if id.is_string() || id.is_i64() || id.is_u64() => id,
            _ => return Action::Reply(error(Value::Null, -32600, "Invalid request id")),
        };
        match self.request(&msg.method, params) {
            Ok(Dispatch::Immediate(result)) => {
                Action::Reply(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
            }
            Ok(Dispatch::AsyncCall(req)) => Action::Call { id, req },
            Err((code, message)) => Action::Reply(error(id, code, message)),
        }
    }

    fn request(&mut self, method: &str, params: Option<&str>) -> Result<Dispatch, (i32, String)> {
        if params.is_some_and(|raw| !is_object(raw)) {
            return Err(invalid_params("Expected an object for params"));
        }
        match method {
            "initialize" => {
                if *self != Self::AwaitInitialize {
                    return Err((-32600, "MCP session is already initialized".into()));
                }
                let params: InitializeParams =
                    object(params.unwrap_or("{}")).map_err(invalid_params)?;
                let version = if VERSIONS.contains(&params.protocol_version.as_str()) {
                    params.protocol_version.as_str()
                } else {
                    VERSIONS[0]
                };
                *self = Self::AwaitInitialized;
                Ok(Dispatch::Immediate(json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": { "name": "xon-mcp", "version": env!("CARGO_PKG_VERSION") }
                })))
            }
            "ping" => Ok(Dispatch::Immediate(json!({}))),
            "tools/list" | "tools/call" if *self != Self::Ready => {
                Err((-32002, "MCP session is not initialized".into()))
            }
            "tools/list" => Ok(Dispatch::Immediate(json!({ "tools": tools() }))),
            "tools/call" => {
                let call: ToolCall<'_> = object(params.unwrap_or("{}")).map_err(invalid_params)?;
                let req = tool_request(&call.name, call.arguments.map_or("{}", RawValue::get))
                    .map_err(invalid_params)?;
                Ok(Dispatch::AsyncCall(req))
            }
            _ => Err((-32601, "Method not found".into())),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InitializeParams {
    protocol_version: String,
    #[serde(rename = "capabilities")]
    _capabilities: serde_json::Map<String, Value>,
    #[serde(rename = "clientInfo")]
    _client_info: ClientInfo,
}

#[derive(Deserialize)]
struct ClientInfo {
    #[serde(rename = "name")]
    _name: String,
    #[serde(rename = "version")]
    _version: String,
}

#[derive(Deserialize)]
struct ToolCall<'a> {
    name: String,
    #[serde(default, borrow)]
    arguments: Option<&'a RawValue>,
}

fn is_object(raw: &str) -> bool {
    raw.starts_with('{')
}

fn object<'a, T: Deserialize<'a>>(raw: &'a str) -> Result<T, String> {
    if !is_object(raw) {
        return Err("Expected a JSON object".into());
    }
    serde_json::from_str(raw).map_err(|err| err.to_string())
}

fn invalid_params(message: impl Into<String>) -> (i32, String) {
    (-32602, message.into())
}

fn error(id: Value, code: i32, message: impl Into<String>) -> Value {
    let message: String = message.into();
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn tool_result(reply: Reply) -> Value {
    let (text, is_error) = match reply {
        Ok(value) => (value.to_string(), false),
        Err(message) => (message, true),
    };
    json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
}

const LIST_PROJECTS: &str = "list_projects";
const CREATE_PROJECT: &str = "create_project";
const UPDATE_PROJECT: &str = "update_project";
const DELETE_PROJECT: &str = "delete_project";
const CREATE_COMMAND: &str = "create_command";
const UPDATE_COMMAND: &str = "update_command";
const DELETE_COMMAND: &str = "delete_command";
const LIST_RUNNING: &str = "list_running";
const START: &str = "start";
const STOP: &str = "stop";
const RESTART: &str = "restart";
const STOP_ALL: &str = "stop_all";
const SEND_INPUT: &str = "send_input";
const GET_LOGS: &str = "get_logs";
const GET_ERRORS: &str = "get_errors";
const LIST_PORTS: &str = "list_ports";
const KILL_PORT_PROCESS: &str = "kill_port_process";
const LIST_SCENARIOS: &str = "list_scenarios";
const CREATE_SCENARIO: &str = "create_scenario";
const UPDATE_SCENARIO: &str = "update_scenario";
const DELETE_SCENARIO: &str = "delete_scenario";
const START_SCENARIO: &str = "start_scenario";
const STOP_SCENARIO: &str = "stop_scenario";
const GET_SETTINGS: &str = "get_settings";
const UPDATE_SETTINGS: &str = "update_settings";

fn tools() -> Vec<Value> {
    fn tool(
        name: &str,
        description: &str,
        properties: Value,
        required: &[&str],
        read_only: bool,
        destructive: bool,
        idempotent: bool,
    ) -> Value {
        json!({
            "name": name,
            "description": description,
            "inputSchema": {
                "type": "object",
                "properties": properties,
                "required": required,
                "additionalProperties": false
            },
            "annotations": {
                "readOnlyHint": read_only,
                "destructiveHint": destructive,
                "idempotentHint": idempotent,
                "openWorldHint": false
            }
        })
    }

    let str_t = json!({ "type": "string" });
    let bool_t = json!({ "type": "boolean" });
    let env_schema = json!({
        "type": "object",
        "additionalProperties": { "type": "string" }
    });
    let pipeline_schema = json!({
        "type": "object",
        "additionalProperties": false,
        "properties": {
            "repoDir": str_t,
            "gitUrl": str_t,
            "gitBranch": str_t,
            "imageName": str_t,
            "imageTag": str_t,
            "dockerfilePath": str_t,
            "buildContext": str_t,
            "gitPull": bool_t,
            "exportTar": bool_t,
            "sshHost": str_t,
            "gitTunnel": str_t,
            "remoteSaveDir": str_t,
            "remotePublicUrl": str_t,
            "pruneAfterBuild": bool_t
        }
    });
    let scenario_items_schema = json!({
        "type": "array",
        "items": {
            "type": "object",
            "additionalProperties": false,
            "required": ["projectId", "commandId"],
            "properties": {
                "projectId": str_t,
                "commandId": str_t,
                "delaySeconds": { "type": "integer", "minimum": 0, "maximum": u32::MAX }
            }
        }
    });

    vec![
        tool(
            LIST_PROJECTS,
            "List all XON projects, full command configurations (including pipeline commands), and authorization state.",
            json!({}),
            &[],
            true,
            false,
            true,
        ),
        tool(
            CREATE_PROJECT,
            "Create an XON project with optional local directory, artifact output directory, shared environment variables, .env loading, and default remote SSH/Docker build fields.",
            json!({
                "name": str_t,
                "dir": str_t,
                "saveDir": str_t,
                "sshHost": str_t,
                "gitTunnel": str_t,
                "remoteSaveDir": str_t,
                "remotePublicUrl": str_t,
                "env": env_schema,
                "loadDotEnv": bool_t
            }),
            &["name"],
            false,
            false,
            false,
        ),
        tool(
            UPDATE_PROJECT,
            "Update fields of an existing XON project (only provided fields are updated).",
            json!({
                "projectId": str_t,
                "name": str_t,
                "dir": str_t,
                "saveDir": str_t,
                "sshHost": str_t,
                "gitTunnel": str_t,
                "remoteSaveDir": str_t,
                "remotePublicUrl": str_t,
                "env": env_schema,
                "loadDotEnv": bool_t
            }),
            &["projectId"],
            false,
            false,
            true,
        ),
        tool(
            DELETE_PROJECT,
            "Delete an XON project, stop any running commands under it, and clean up scenario references.",
            json!({ "projectId": str_t }),
            &["projectId"],
            false,
            true,
            true,
        ),
        tool(
            CREATE_COMMAND,
            "Create a command (service, task, or Docker SSH pipeline) under an existing XON project. Automatically authorized when global Allow All is enabled.",
            json!({
                "projectId": str_t,
                "name": str_t,
                "kind": { "type": "string", "enum": ["service", "task", "pipeline"] },
                "cmd": str_t,
                "stopCmd": str_t,
                "shell": { "type": "string", "enum": ["cmd", "powershell"] },
                "cwd": str_t,
                "env": env_schema,
                "notifyOnError": bool_t,
                "pipeline": pipeline_schema
            }),
            &["projectId", "name"],
            false,
            false,
            false,
        ),
        tool(
            UPDATE_COMMAND,
            "Update an existing command's configuration (service, task, or pipeline). Only provided fields are modified.",
            json!({
                "projectId": str_t,
                "commandId": str_t,
                "name": str_t,
                "kind": { "type": "string", "enum": ["service", "task", "pipeline"] },
                "cmd": str_t,
                "stopCmd": str_t,
                "shell": { "type": "string", "enum": ["cmd", "powershell"] },
                "cwd": str_t,
                "env": env_schema,
                "notifyOnError": bool_t,
                "pipeline": pipeline_schema
            }),
            &["projectId", "commandId"],
            false,
            false,
            true,
        ),
        tool(
            DELETE_COMMAND,
            "Delete a command from an XON project, stop it if running, and clean up scenario references.",
            json!({ "projectId": str_t, "commandId": str_t }),
            &["projectId", "commandId"],
            false,
            true,
            true,
        ),
        tool(
            LIST_RUNNING,
            "List XON-managed running command instances and their runId/pid.",
            json!({}),
            &[],
            true,
            false,
            true,
        ),
        tool(
            START,
            "Start a configured command (service, task, or pipeline) by projectId and commandId.",
            json!({ "projectId": str_t, "commandId": str_t }),
            &["projectId", "commandId"],
            false,
            false,
            false,
        ),
        tool(
            STOP,
            "Stop a running command instance by its XON runId.",
            json!({ "runId": str_t }),
            &["runId"],
            false,
            false,
            true,
        ),
        tool(
            RESTART,
            "Restart a command by runId or by projectId + commandId (stops if running, then starts with the latest saved config).",
            json!({ "runId": str_t, "projectId": str_t, "commandId": str_t }),
            &[],
            false,
            false,
            false,
        ),
        tool(
            STOP_ALL,
            "Stop all XON-managed running commands and cancel pending scenario launches.",
            json!({}),
            &[],
            false,
            true,
            true,
        ),
        tool(
            SEND_INPUT,
            "Write a line of text to the standard input (stdin) of a running XON command.",
            json!({ "runId": str_t, "text": str_t }),
            &["runId", "text"],
            false,
            false,
            false,
        ),
        tool(
            GET_LOGS,
            "Read a page of logs for an XON run.",
            json!({
                "runId": str_t,
                "cursor": { "type": "integer", "minimum": 0, "maximum": u64::MAX },
                "limit": { "type": "integer", "minimum": 0, "maximum": usize::MAX }
            }),
            &["runId"],
            true,
            false,
            true,
        ),
        tool(
            GET_ERRORS,
            "Get aggregated error alerts and recent context lines across authorized XON runs (or for a specific runId).",
            json!({
                "runId": str_t,
                "limit": { "type": "integer", "minimum": 1, "maximum": 50 }
            }),
            &[],
            true,
            false,
            true,
        ),
        tool(
            LIST_PORTS,
            "List listening TCP ports for XON-managed running services, or inspect which process currently occupies a specific TCP port.",
            json!({
                "port": { "type": "integer", "minimum": 1, "maximum": 65535 }
            }),
            &[],
            true,
            false,
            true,
        ),
        tool(
            KILL_PORT_PROCESS,
            "Terminate a stray external (non-XON-managed) Windows process currently listening on the specified TCP port.",
            json!({
                "port": { "type": "integer", "minimum": 1, "maximum": 65535 },
                "pid": { "type": "integer", "minimum": 1, "maximum": u32::MAX }
            }),
            &["port", "pid"],
            false,
            true,
            true,
        ),
        tool(
            LIST_SCENARIOS,
            "List all XON run scenarios and their command items/delays.",
            json!({}),
            &[],
            true,
            false,
            true,
        ),
        tool(
            CREATE_SCENARIO,
            "Create a named XON run scenario for batch launching commands with optional per-item delays.",
            json!({ "name": str_t, "items": scenario_items_schema }),
            &["name", "items"],
            false,
            false,
            false,
        ),
        tool(
            UPDATE_SCENARIO,
            "Update an existing XON run scenario's name and/or items.",
            json!({ "scenarioId": str_t, "name": str_t, "items": scenario_items_schema }),
            &["scenarioId"],
            false,
            false,
            true,
        ),
        tool(
            DELETE_SCENARIO,
            "Delete an XON run scenario.",
            json!({ "scenarioId": str_t }),
            &["scenarioId"],
            false,
            true,
            true,
        ),
        tool(
            START_SCENARIO,
            "Launch all commands in an XON run scenario sequentially according to their configured delays.",
            json!({ "scenarioId": str_t }),
            &["scenarioId"],
            false,
            false,
            false,
        ),
        tool(
            STOP_SCENARIO,
            "Cancel pending delayed launches and stop all running commands belonging to an XON run scenario.",
            json!({ "scenarioId": str_t }),
            &["scenarioId"],
            false,
            false,
            true,
        ),
        tool(
            GET_SETTINGS,
            "Get current XON UI/app settings (accent color, fonts, font sizes, close action).",
            json!({}),
            &[],
            true,
            false,
            true,
        ),
        tool(
            UPDATE_SETTINGS,
            "Update XON UI/app settings (accent, uiFont, logFont, uiFontSize, logFontSize, closeAction).",
            json!({
                "accent": str_t,
                "uiFont": str_t,
                "logFont": str_t,
                "uiFontSize": { "type": "integer", "minimum": 11, "maximum": 18 },
                "logFontSize": { "type": "integer", "minimum": 10, "maximum": 18 },
                "closeAction": { "type": "string", "enum": ["minimize", "exit"] }
            }),
            &[],
            false,
            false,
            true,
        ),
    ]
}

fn tool_request(name: &str, raw: &str) -> Result<Request, String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct NoArgs {}

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct ProjectIdArgs {
        project_id: String,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct CommandKeyArgs {
        project_id: String,
        command_id: String,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct StopArgs {
        run_id: String,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct RestartArgs {
        #[serde(default)]
        run_id: Option<String>,
        #[serde(default)]
        project_id: Option<String>,
        #[serde(default)]
        command_id: Option<String>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct SendInputArgs {
        run_id: String,
        text: String,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct LogsArgs {
        run_id: String,
        #[serde(default)]
        cursor: Option<u64>,
        #[serde(default)]
        limit: Option<usize>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct ErrorsArgs {
        #[serde(default)]
        run_id: Option<String>,
        #[serde(default)]
        limit: Option<usize>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct ListPortsArgs {
        #[serde(default)]
        port: Option<u16>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct KillPortProcessArgs {
        port: u16,
        pid: u32,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct CreateProjectArgs {
        name: String,
        #[serde(default, deserialize_with = "null_as_default")]
        dir: String,
        #[serde(default, deserialize_with = "null_as_default")]
        save_dir: String,
        #[serde(default, deserialize_with = "null_as_default")]
        ssh_host: String,
        #[serde(default, deserialize_with = "null_as_default")]
        git_tunnel: String,
        #[serde(default, deserialize_with = "null_as_default")]
        remote_save_dir: String,
        #[serde(default, deserialize_with = "null_as_default")]
        remote_public_url: String,
        #[serde(default, deserialize_with = "null_as_default")]
        env: HashMap<String, String>,
        #[serde(default, deserialize_with = "null_as_default")]
        load_dot_env: bool,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct UpdateProjectArgs {
        project_id: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        dir: Option<String>,
        #[serde(default)]
        save_dir: Option<String>,
        #[serde(default)]
        ssh_host: Option<String>,
        #[serde(default)]
        git_tunnel: Option<String>,
        #[serde(default)]
        remote_save_dir: Option<String>,
        #[serde(default)]
        remote_public_url: Option<String>,
        #[serde(default)]
        env: Option<HashMap<String, String>>,
        #[serde(default)]
        load_dot_env: Option<bool>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct CreateCommandArgs {
        project_id: String,
        name: String,
        #[serde(default, deserialize_with = "null_as_default")]
        cmd: String,
        #[serde(default, deserialize_with = "null_as_default")]
        stop_cmd: String,
        #[serde(default, deserialize_with = "null_as_default")]
        shell: String,
        #[serde(default, deserialize_with = "null_as_default")]
        cwd: String,
        #[serde(default, deserialize_with = "null_as_default")]
        env: HashMap<String, String>,
        #[serde(default, deserialize_with = "null_as_default")]
        notify_on_error: bool,
        #[serde(default, deserialize_with = "null_as_default")]
        kind: String,
        #[serde(default)]
        pipeline: Option<WirePipelineInput>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct UpdateCommandArgs {
        project_id: String,
        command_id: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        cmd: Option<String>,
        #[serde(default)]
        stop_cmd: Option<String>,
        #[serde(default)]
        shell: Option<String>,
        #[serde(default)]
        cwd: Option<String>,
        #[serde(default)]
        env: Option<HashMap<String, String>>,
        #[serde(default)]
        notify_on_error: Option<bool>,
        #[serde(default)]
        kind: Option<String>,
        #[serde(default)]
        pipeline: Option<WirePipelineInput>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct CreateScenarioArgs {
        name: String,
        items: Vec<WireScenarioItem>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct UpdateScenarioArgs {
        scenario_id: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        items: Option<Vec<WireScenarioItem>>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct ScenarioIdArgs {
        scenario_id: String,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct UpdateSettingsArgs {
        #[serde(default)]
        accent: Option<String>,
        #[serde(default)]
        ui_font: Option<String>,
        #[serde(default)]
        log_font: Option<String>,
        #[serde(default)]
        ui_font_size: Option<u32>,
        #[serde(default)]
        log_font_size: Option<u32>,
        #[serde(default)]
        close_action: Option<String>,
    }

    Ok(match name {
        LIST_PROJECTS => {
            object::<NoArgs>(raw)?;
            Request::ListProjects
        }
        CREATE_PROJECT => {
            let args: CreateProjectArgs = object(raw)?;
            Request::CreateProject {
                name: args.name,
                dir: args.dir,
                save_dir: args.save_dir,
                ssh_host: args.ssh_host,
                git_tunnel: args.git_tunnel,
                remote_save_dir: args.remote_save_dir,
                remote_public_url: args.remote_public_url,
                env: args.env,
                load_dot_env: args.load_dot_env,
            }
        }
        UPDATE_PROJECT => {
            let args: UpdateProjectArgs = object(raw)?;
            Request::UpdateProject {
                project_id: args.project_id,
                name: args.name,
                dir: args.dir,
                save_dir: args.save_dir,
                ssh_host: args.ssh_host,
                git_tunnel: args.git_tunnel,
                remote_save_dir: args.remote_save_dir,
                remote_public_url: args.remote_public_url,
                env: args.env,
                load_dot_env: args.load_dot_env,
            }
        }
        DELETE_PROJECT => {
            let args: ProjectIdArgs = object(raw)?;
            Request::DeleteProject {
                project_id: args.project_id,
            }
        }
        CREATE_COMMAND => {
            let args: CreateCommandArgs = object(raw)?;
            Request::CreateCommand {
                project_id: args.project_id,
                name: args.name,
                cmd: args.cmd,
                stop_cmd: args.stop_cmd,
                shell: args.shell,
                cwd: args.cwd,
                env: args.env,
                notify_on_error: args.notify_on_error,
                kind: args.kind,
                pipeline: args.pipeline,
            }
        }
        UPDATE_COMMAND => {
            let args: UpdateCommandArgs = object(raw)?;
            Request::UpdateCommand {
                project_id: args.project_id,
                command_id: args.command_id,
                name: args.name,
                cmd: args.cmd,
                stop_cmd: args.stop_cmd,
                shell: args.shell,
                cwd: args.cwd,
                env: args.env,
                notify_on_error: args.notify_on_error,
                kind: args.kind,
                pipeline: args.pipeline,
            }
        }
        DELETE_COMMAND => {
            let args: CommandKeyArgs = object(raw)?;
            Request::DeleteCommand {
                project_id: args.project_id,
                command_id: args.command_id,
            }
        }
        LIST_RUNNING => {
            object::<NoArgs>(raw)?;
            Request::ListRunning
        }
        START => {
            let args: CommandKeyArgs = object(raw)?;
            Request::Start {
                project_id: args.project_id,
                command_id: args.command_id,
            }
        }
        STOP => {
            let args: StopArgs = object(raw)?;
            Request::Stop {
                run_id: args.run_id,
            }
        }
        RESTART => {
            let args: RestartArgs = object(raw)?;
            Request::Restart {
                run_id: args.run_id,
                project_id: args.project_id,
                command_id: args.command_id,
            }
        }
        STOP_ALL => {
            object::<NoArgs>(raw)?;
            Request::StopAll
        }
        SEND_INPUT => {
            let args: SendInputArgs = object(raw)?;
            Request::SendInput {
                run_id: args.run_id,
                text: args.text,
            }
        }
        GET_LOGS => {
            let args: LogsArgs = object(raw)?;
            Request::GetLogs {
                run_id: args.run_id,
                cursor: args.cursor,
                limit: args.limit,
            }
        }
        GET_ERRORS => {
            let args: ErrorsArgs = object(raw)?;
            Request::GetErrors {
                run_id: args.run_id,
                limit: args.limit,
            }
        }
        LIST_PORTS => {
            let args: ListPortsArgs = object(raw)?;
            Request::ListPorts { port: args.port }
        }
        KILL_PORT_PROCESS => {
            let args: KillPortProcessArgs = object(raw)?;
            Request::KillPortProcess {
                port: args.port,
                pid: args.pid,
            }
        }
        LIST_SCENARIOS => {
            object::<NoArgs>(raw)?;
            Request::ListScenarios
        }
        CREATE_SCENARIO => {
            let args: CreateScenarioArgs = object(raw)?;
            Request::CreateScenario {
                name: args.name,
                items: args.items,
            }
        }
        UPDATE_SCENARIO => {
            let args: UpdateScenarioArgs = object(raw)?;
            Request::UpdateScenario {
                scenario_id: args.scenario_id,
                name: args.name,
                items: args.items,
            }
        }
        DELETE_SCENARIO => {
            let args: ScenarioIdArgs = object(raw)?;
            Request::DeleteScenario {
                scenario_id: args.scenario_id,
            }
        }
        START_SCENARIO => {
            let args: ScenarioIdArgs = object(raw)?;
            Request::StartScenario {
                scenario_id: args.scenario_id,
            }
        }
        STOP_SCENARIO => {
            let args: ScenarioIdArgs = object(raw)?;
            Request::StopScenario {
                scenario_id: args.scenario_id,
            }
        }
        GET_SETTINGS => {
            object::<NoArgs>(raw)?;
            Request::GetSettings
        }
        UPDATE_SETTINGS => {
            let args: UpdateSettingsArgs = object(raw)?;
            Request::UpdateSettings {
                accent: args.accent,
                ui_font: args.ui_font,
                log_font: args.log_font,
                ui_font_size: args.ui_font_size,
                log_font_size: args.log_font_size,
                close_action: args.close_action,
            }
        }
        _ => return Err("Unknown XON MCP tool".into()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_lifecycle_enforces_initialized_handshake() {
        let mut session = Session::AwaitInitialize;
        let early_call = session.handle(br#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#);
        let Action::Reply(val) = early_call else {
            panic!("expected error reply");
        };
        assert_eq!(val["error"]["code"], -32002);

        let init = session.handle(
            br#"{"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1.0"}}}"#,
        );
        assert!(matches!(init, Action::Reply(_)));

        let notif = session.handle(br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
        assert!(matches!(notif, Action::None));

        let list = session.handle(br#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#);
        let Action::Reply(list_val) = list else {
            panic!("expected tools list");
        };
        assert_eq!(list_val["result"]["tools"].as_array().unwrap().len(), 25);
    }

    #[test]
    fn tool_request_accepts_null_optionals_and_rejects_unknown_fields() {
        let req = tool_request(
            CREATE_COMMAND,
            r#"{"projectId":"p1","name":"build","kind":"pipeline","dir":null}"#,
        );
        assert!(req.is_err()); // dir is unknown field on create_command

        let ok = tool_request(
            CREATE_COMMAND,
            r#"{"projectId":"p1","name":"build","kind":"pipeline","cmd":null,"env":null,"pipeline":{"imageName":"app","dockerfilePath":"Dockerfile","repoDir":"/srv/app","sshHost":"prod","gitPull":null}}"#,
        )
        .unwrap();
        assert!(matches!(ok, Request::CreateCommand { kind, .. } if kind == "pipeline"));

        let scenario = tool_request(
            CREATE_SCENARIO,
            r#"{"name":"dev","items":[{"projectId":"p1","commandId":"c1","delaySeconds":2}]}"#,
        )
        .unwrap();
        assert!(matches!(scenario, Request::CreateScenario { items, .. } if items.len() == 1));
    }
}
