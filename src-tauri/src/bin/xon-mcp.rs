// 独立 console bin，不链接 xon_lib。标准输出只写 MCP 的 JSON-RPC 消息。
#[allow(dead_code)] // 桥只用传输模块的客户端部分。
#[path = "../mcp_pipe.rs"]
mod mcp_pipe;
#[path = "../mcp_wire.rs"]
mod mcp_wire;

use mcp_wire::{Reply, Request};
use serde::{Deserialize, Deserializer};
use serde_json::{json, value::RawValue, Value};
use std::io::{self, BufRead, Write};
use tokio::runtime::{Builder, Runtime};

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
    let runtime = Builder::new_current_thread().enable_io().enable_time().build()?;
    let mut session = Session::AwaitInitialize;
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut line = Vec::new();
    loop {
        let response = match read_line(&mut input, &mut line)? {
            Line::Data => session.handle(&line, &runtime),
            Line::Oversize => Some(error(Value::Null, -32700, "MCP message exceeds 128 KiB")),
            Line::Eof => return Ok(()),
        };
        if let Some(response) = response {
            serde_json::to_writer(&mut output, &response)?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
    }
}

enum Line {
    Data,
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
                Line::Data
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
            return Ok(if oversize { Line::Oversize } else { Line::Data });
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

// 缺省与显式 null 不等价；保留原始对象供 serde 检查参数的重复及未知字段。
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(PartialEq)]
enum Session {
    AwaitInitialize,
    AwaitInitialized,
    Ready,
}

impl Session {
    fn handle(&mut self, line: &[u8], runtime: &Runtime) -> Option<Value> {
        let raw = match serde_json::from_slice::<&RawValue>(line) {
            Ok(raw) => raw.get(),
            Err(_) => return Some(error(Value::Null, -32700, "Parse error")),
        };
        let msg: RpcRequest<'_> = match object(raw) {
            Ok(msg) => msg,
            Err(_) => return Some(error(Value::Null, -32600, "Invalid request")),
        };
        if msg.jsonrpc != "2.0" {
            return Some(error(Value::Null, -32600, "Invalid JSON-RPC version"));
        }
        let params = msg.params.map(RawValue::get);
        let Some(id) = msg.id else {
            if msg.method == "notifications/initialized"
                && *self == Self::AwaitInitialized
                && params.map_or(true, is_object)
            {
                *self = Self::Ready;
            }
            return None;
        };
        let id: Value = match serde_json::from_str::<Value>(id.get()) {
            Ok(id) if id.is_string() || id.is_i64() || id.is_u64() => id,
            _ => return Some(error(Value::Null, -32600, "Invalid request id")),
        };
        Some(match self.request(&msg.method, params, runtime) {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err((code, message)) => error(id, code, message),
        })
    }

    fn request(&mut self, method: &str, params: Option<&str>, runtime: &Runtime) -> RpcResult {
        if params.is_some_and(|raw| !is_object(raw)) {
            return Err(invalid_params("Expected an object for params"));
        }
        match method {
            "initialize" => {
                if *self != Self::AwaitInitialize {
                    return Err((-32600, "MCP session is already initialized".into()));
                }
                let params: InitializeParams = object(params.unwrap_or("{}")).map_err(invalid_params)?;
                let version = if VERSIONS.contains(&params.protocol_version.as_str()) {
                    params.protocol_version.as_str()
                } else {
                    VERSIONS[0]
                };
                *self = Self::AwaitInitialized;
                Ok(json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": { "name": "xon-mcp", "version": env!("CARGO_PKG_VERSION") }
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" | "tools/call" if *self != Self::Ready => {
                Err((-32002, "MCP session is not initialized".into()))
            }
            "tools/list" => Ok(json!({ "tools": tools() })),
            "tools/call" => {
                let call: ToolCall<'_> = object(params.unwrap_or("{}")).map_err(invalid_params)?;
                let req = tool_request(&call.name, call.arguments.map_or("{}", RawValue::get))
                    .map_err(invalid_params)?;
                Ok(tool_result(runtime.block_on(mcp_pipe::call(req))))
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
    #[serde(default, borrow, deserialize_with = "present")]
    arguments: Option<&'a RawValue>,
}

type RpcResult = Result<Value, (i32, String)>;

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
const LIST_RUNNING: &str = "list_running";
const START: &str = "start";
const STOP: &str = "stop";
const GET_LOGS: &str = "get_logs";
const CREATE_PROJECT: &str = "create_project";
const CREATE_COMMAND: &str = "create_command";

fn tools() -> [Value; 7] {
    fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
        json!({
            "name": name, "description": description,
            "inputSchema": {
                "type": "object", "properties": properties, "required": required,
                "additionalProperties": false
            }
        })
    }
    let run_id = json!({ "type": "string" });
    [
        tool(LIST_PROJECTS, "List configured XON projects and commands.", json!({}), &[]),
        tool(LIST_RUNNING, "List XON-managed running commands.", json!({}), &[]),
        tool(START, "Start a configured command by project and command ID.", json!({
            "projectId": { "type": "string" }, "commandId": { "type": "string" }
        }), &["projectId", "commandId"]),
        tool(STOP, "Stop a run by its XON run ID.", json!({ "runId": run_id }), &["runId"]),
        tool(GET_LOGS, "Read a page of logs for an XON run.", json!({
            "runId": run_id,
            "cursor": { "type": "integer", "minimum": 0, "maximum": u64::MAX },
            "limit": { "type": "integer", "minimum": 0, "maximum": usize::MAX }
        }), &["runId"]),
        tool(CREATE_PROJECT, "Create an XON project. The AI cannot run commands until the user grants them in XON.", json!({
            "name": { "type": "string" }, "dir": { "type": "string" }
        }), &["name"]),
        tool(CREATE_COMMAND, "Create a local command under an existing XON project. It stays unauthorized until the user grants it in XON.", json!({
            "projectId": { "type": "string" },
            "name": { "type": "string" },
            "cmd": { "type": "string" },
            "stopCmd": { "type": "string" },
            "shell": { "type": "string", "enum": ["cmd", "powershell"] },
            "cwd": { "type": "string" },
            "kind": { "type": "string", "enum": ["service", "task"] }
        }), &["projectId", "name", "cmd"]),
    ]
}

fn tool_request(name: &str, raw: &str) -> Result<Request, String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct NoArgs {}

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct StartArgs {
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
    struct LogsArgs {
        run_id: String,
        #[serde(default, deserialize_with = "present")]
        cursor: Option<u64>,
        #[serde(default, deserialize_with = "present")]
        limit: Option<usize>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct CreateProjectArgs {
        name: String,
        #[serde(default)]
        dir: String,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct CreateCommandArgs {
        project_id: String,
        name: String,
        cmd: String,
        #[serde(default)]
        stop_cmd: String,
        #[serde(default)]
        shell: String,
        #[serde(default)]
        cwd: String,
        #[serde(default)]
        kind: String,
    }

    Ok(match name {
        LIST_PROJECTS => {
            object::<NoArgs>(raw)?;
            Request::ListProjects
        }
        LIST_RUNNING => {
            object::<NoArgs>(raw)?;
            Request::ListRunning
        }
        START => {
            let StartArgs { project_id, command_id } = object(raw)?;
            Request::Start { project_id, command_id }
        }
        STOP => {
            let StopArgs { run_id } = object(raw)?;
            Request::Stop { run_id }
        }
        GET_LOGS => {
            let LogsArgs { run_id, cursor, limit } = object(raw)?;
            Request::GetLogs { run_id, cursor, limit }
        }
        CREATE_PROJECT => {
            let CreateProjectArgs { name, dir } = object(raw)?;
            Request::CreateProject { name, dir }
        }
        CREATE_COMMAND => {
            let CreateCommandArgs { project_id, name, cmd, stop_cmd, shell, cwd, kind } = object(raw)?;
            Request::CreateCommand { project_id, name, cmd, stop_cmd, shell, cwd, kind }
        }
        _ => return Err("Unknown XON MCP tool".into()),
    })
}
