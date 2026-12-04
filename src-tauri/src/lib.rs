// XON 后端:进程管理核心(M1)+ 配置持久化(M2 前置)。
// 约定:全部命令字段与 src/api.js 的 JSDoc 一一对应(camelCase)。
//
// 性能要点:
// - stdout/stderr 各一个读取任务,8KB 复用缓冲逐块读取,不做逐字节 syscall;
// - 日志经有界 mpsc(1024)汇入批量写入任务,每 50ms 至多 2 条 IPC 事件(每流 1 条),
//   高频输出进程(如 ping -t、构建日志)不会每行触发一次跨语言事件;
// - 每行零冗余拷贝:行字符串从读取任务 move 到批量任务再到事件 payload;
// - 进程注册表用 std Mutex,临界区内无 await、无 IO,锁持有时间为纳秒级;
// - 日志解码:UTF-8 探测失败即判定 GBK(中文 Windows 控制台默认码页),全程单编码,
//   避免 `ping` 等系统工具输出乱码;判定缓冲有 4KB 上限,内存有界。

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command as StdCommand,
    sync::{atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering}, Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

mod error_alert;
mod mcp_control;
mod mcp_logs;
mod mcp_pipe;
mod mcp_wire;
mod net_ports;

use encoding_rs::{CoderResult, Decoder, GBK, UTF_8};
use error_alert::{ErrorAlert, ErrorAlerts};
use serde::{Deserialize, Serialize};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, State,
};
use tauri_plugin_notification::NotificationExt;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::{ChildStdin, Command},
    sync::{mpsc, Mutex as AsyncMutex},
    time::timeout,
};

/// 后台命令窗口不闪黑框
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// 为 shell 命令新开可见控制台
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
/// 创建后挂起,等挂入 Job Object 后再恢复执行
const CREATE_SUSPENDED_FLAG: u32 = 0x0000_0004;
/// 单行日志未换行时的最大字节数;超出后分片发射,避免 carry 无界增长
const MAX_LOG_LINE_BYTES: usize = 1024 * 1024;
/// 每日备份保留份数
const BACKUP_KEEP: usize = 7;
/// 日志批量发射周期
const LOG_FLUSH_MS: u64 = 50;
/// 日志通道深度:前端停滞时的背压上限
const LOG_CHANNEL_DEPTH: usize = 1024;
/// 单次批量发射的最大行数
const LOG_BATCH_MAX: usize = 512;
/// 编码探测窗口(字节);超过仍无定论则按 UTF-8 收口
const ENCODE_PROBE_WINDOW: usize = 4096;

// ---------------------------------------------------------------- 数据模型

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub groups: Vec<Group>,
    /// 不挂在任何分组下的项目(自由树的根级)
    #[serde(default)]
    pub projects: Vec<Project>,
    /// 运行方案:按场景批量启动的命令集合
    #[serde(default)]
    pub scenarios: Vec<Scenario>,
    #[serde(default)]
    pub settings: AppSettings,
}

fn default_version() -> u32 {
    1
}

fn default_theme() -> String {
    "dark".into()
}

fn default_accent() -> String {
    "#88C0D0".into()
}

fn default_log_size() -> u32 {
    12
}

fn default_ui_size() -> u32 {
    13
}

fn default_close_action() -> String {
    "minimize".into()
}

/// 界面设置(M3:主题派生 / 字体配置 / 关闭行为)
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_accent")]
    pub accent: String,
    /// 界面字体;空 = 默认 IBM Plex Sans
    #[serde(default)]
    pub ui_font: String,
    /// 日志字体;空 = 默认 JetBrains Mono
    #[serde(default)]
    pub log_font: String,
    #[serde(default = "default_log_size")]
    pub log_font_size: u32,
    /// 界面字号(px,全局 rem 基准)
    #[serde(default = "default_ui_size")]
    pub ui_font_size: u32,
    /// 关闭按钮行为:minimize = 最小化到托盘,exit = 完全退出
    #[serde(default = "default_close_action")]
    pub close_action: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: default_theme(),
            accent: default_accent(),
            ui_font: String::new(),
            log_font: String::new(),
            log_font_size: default_log_size(),
            ui_font_size: default_ui_size(),
            close_action: default_close_action(),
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
    /// 子分组:分组树可无限嵌套(与旧版 XProj 一致)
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
    /// 项目级产物默认输出目录或浏览地址(本地路径或 http/https 链接)
    #[serde(default)]
    pub save_dir: String,
    /// 项目级默认远程 SSH 主机
    #[serde(default)]
    pub ssh_host: String,
    /// 项目级默认 Git 反向隧道映射
    #[serde(default)]
    pub git_tunnel: String,
    /// 项目级默认远端产物导出目录
    #[serde(default)]
    pub remote_save_dir: String,
    /// 项目级默认远端产物下载地址前缀
    #[serde(default)]
    pub remote_public_url: String,
    /// 项目级共享环境变量
    #[serde(default)]
    pub env: HashMap<String, String>,
    /// 启动命令时自动读取工作目录中的 .env 文件
    #[serde(default)]
    pub load_dot_env: bool,
    /// 折叠命令列表(纯 UI 状态)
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
    /// "service" | "task" | "pipeline";空 = 由前端按名称/命令推断
    #[serde(default)]
    pub kind: String,
    /// 当 kind == "pipeline" 时的容器构建配置
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pipeline: Option<PipelineSpec>,
}

/// 启动请求(前端 api.js 的 StartRequest)
#[derive(Debug, Deserialize)]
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

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LogChunk {
    pid: u32,
    run_id: String,
    /// "out" | "err"
    stream: &'static str,
    ts: u64,
    lines: Vec<String>,
    #[serde(default)]
    replace_first: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProcExit {
    pid: u32,
    run_id: String,
    /// 程序退出码;被强杀或异常时可能为 null
    code: Option<i32>,
    duration_ms: u64,
}

// ---------------------------------------------------------------- Windows Job Object

#[cfg(windows)]
pub struct JobObject {
    handle: windows::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
unsafe impl Send for JobObject {}
#[cfg(windows)]
unsafe impl Sync for JobObject {}

#[cfg(windows)]
impl JobObject {
    /// 创建绑定了 KILL_ON_JOB_CLOSE 的 Job Object
    /// 当 JobObject 句柄关闭(或主进程崩溃/强退)时, Windows 内核自动强杀该 Job 内全部后代进程
    pub fn create_with_kill_on_close() -> Result<Self, String> {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::JobObjects::{
            CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };

        unsafe {
            let handle = CreateJobObjectW(None, None)
                .map_err(|e| format!("创建 Job Object 失败: {e}"))?;

            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;

            if let Err(e) = SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const std::ffi::c_void,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            ) {
                let _ = CloseHandle(handle);
                return Err(format!("配置 Job Object 失败: {e}"));
            }

            Ok(Self { handle })
        }
    }

    /// 将目标进程加入当前 Job Object
    /// 后续该进程繁衍的所有子孙进程均自动归入此 Job 管理, 内核维护成员表
    pub fn assign_process(&self, pid: u32) -> Result<(), String> {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::JobObjects::AssignProcessToJobObject;
        use windows::Win32::System::Threading::{
            OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
        };

        unsafe {
            let proc_handle = OpenProcess(
                PROCESS_SET_QUOTA | PROCESS_TERMINATE | PROCESS_QUERY_INFORMATION,
                false,
                pid,
            )
            .map_err(|e| format!("打开进程句柄(PID {pid})失败: {e}"))?;

            let res = AssignProcessToJobObject(self.handle, proc_handle);
            let _ = CloseHandle(proc_handle);

            res.map_err(|e| format!("将进程 {pid} 挂入 Job Object 失败: {e}"))
        }
    }

    /// 借助内核级调用原子终止 Job 内所有活跃进程
    pub fn terminate(&self, exit_code: u32) -> Result<(), String> {
        use windows::Win32::System::JobObjects::TerminateJobObject;

        unsafe {
            TerminateJobObject(self.handle, exit_code)
                .map_err(|e| format!("终止 Job Object 失败: {e}"))
        }
    }

    /// 查询 Job 内当前活跃的进程总数
    pub fn active_processes(&self) -> u32 {
        use windows::Win32::System::JobObjects::{
            JobObjectBasicAccountingInformation, QueryInformationJobObject,
            JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
        };

        unsafe {
            let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
            let res = QueryInformationJobObject(
                Some(self.handle),
                JobObjectBasicAccountingInformation,
                &mut info as *mut _ as *mut std::ffi::c_void,
                std::mem::size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                None,
            );
            if res.is_ok() {
                info.ActiveProcesses
            } else {
                0
            }
        }
    }

    /// 枚举当前 Job 内所有活跃进程的 PID
    pub fn process_ids(&self) -> Vec<u32> {
        use windows::Win32::System::JobObjects::{
            JobObjectBasicProcessIdList, QueryInformationJobObject,
            JOBOBJECT_BASIC_PROCESS_ID_LIST,
        };

        unsafe {
            let mut cap: usize = 64;
            for _ in 0..4 {
                let mut words = vec![0usize; 1 + cap];
                let byte_len = std::mem::size_of::<JOBOBJECT_BASIC_PROCESS_ID_LIST>()
                    + (cap.saturating_sub(1)) * std::mem::size_of::<usize>();
                let res = QueryInformationJobObject(
                    Some(self.handle),
                    JobObjectBasicProcessIdList,
                    words.as_mut_ptr().cast(),
                    byte_len as u32,
                    None,
                );
                let header = &*(words.as_ptr() as *const JOBOBJECT_BASIC_PROCESS_ID_LIST);
                let assigned = header.NumberOfAssignedProcesses as usize;
                let listed = header.NumberOfProcessIdsInList as usize;
                if res.is_ok() {
                    if assigned > cap && listed < assigned {
                        cap = assigned.max(cap * 2);
                        continue;
                    }
                    let slice = std::slice::from_raw_parts(
                        header.ProcessIdList.as_ptr(),
                        listed.min(cap),
                    );
                    return slice.iter().filter_map(|&id| u32::try_from(id).ok()).collect();
                }
                if assigned > cap {
                    cap = assigned.max(cap * 2);
                    continue;
                }
                break;
            }
            Vec::new()
        }
    }
}

#[cfg(windows)]
impl Drop for JobObject {
    fn drop(&mut self) {
        use windows::Win32::Foundation::CloseHandle;
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

// ---------------------------------------------------------------- 进程注册表

#[derive(Clone)]
struct RunIdentity {
    project_id: String,
    command_id: String,
    fingerprint: [u8; 32],
}

const STOP_IDLE: u8 = 0;
const STOP_IN_PROGRESS: u8 = 1;
const STOP_DONE: u8 = 2;

struct RunningProc {
    run_id: String,
    identity: RunIdentity,
    command_name: String,
    started_at_ms: u64,
    stdin: Arc<AsyncMutex<Option<ChildStdin>>>,
    job: Arc<JobObject>,
    stop_cmd: String,
    shell: String,
    cwd: String,
    env: HashMap<String, String>,
    alerts: Arc<Mutex<CommandAlerts>>,
    stop_state: Arc<AtomicU8>,
}

#[derive(Default)]
struct CommandAlerts {
    enabled: bool,
    stopping: bool,
    generation: u64,
    errors: ErrorAlerts,
}

impl CommandAlerts {
    fn set_enabled(&mut self, enabled: bool) {
        if self.enabled == enabled || self.stopping {
            return;
        }
        self.enabled = enabled;
        self.generation += 1;
        self.errors = ErrorAlerts::default();
    }

    fn stop(&mut self) {
        self.set_enabled(false);
        self.stopping = true;
    }

    fn collect(
        &mut self,
        lines: &[(Stream, String, bool)],
        now: Instant,
    ) -> Option<(u64, ErrorAlert)> {
        if !self.enabled {
            return None;
        }
        let mut alert = self.errors.take_due(now);
        for (_, line, replace) in lines {
            if *replace {
                continue;
            }
            if let Some(next) = self.errors.observe(line, now) {
                alert = Some(next);
            }
        }
        alert.map(|alert| (self.generation, alert))
    }
}

impl RunningProc {
    fn info(&self, pid: u32) -> RunningInfo {
        RunningInfo {
            pid,
            run_id: self.run_id.clone(),
            project_id: self.identity.project_id.clone(),
            command_id: self.identity.command_id.clone(),
            command_name: self.command_name.clone(),
            started_at_ms: self.started_at_ms,
        }
    }
}

#[derive(Default)]
struct ProcessRegistry(Mutex<HashMap<u32, RunningProc>>, AtomicU64, Mutex<()>);

// ---------------------------------------------------------------- 工具

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 恢复 CREATE_SUSPENDED 创建的进程:枚举其全部线程并逐个 ResumeThread。
/// 进程刚创建时只有主线程,挂入 Job Object 后再调用,可消除"先运行、后纳管"的逃逸窗口。
#[cfg(windows)]
fn resume_process_threads(pid: u32) -> Result<(), String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32,
    };
    use windows::Win32::System::Threading::{OpenThread, ResumeThread, THREAD_SUSPEND_RESUME};

    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0)
            .map_err(|e| format!("枚举线程失败: {e}"))?;
        if snapshot.is_invalid() {
            return Err("枚举线程失败: 无效句柄".into());
        }
        let mut entry = THREADENTRY32 {
            dwSize: std::mem::size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        let mut resumed = 0u32;
        let mut has_entry = Thread32First(snapshot, &mut entry).is_ok();
        while has_entry {
            if entry.th32OwnerProcessID == pid {
                if let Ok(thread) = OpenThread(THREAD_SUSPEND_RESUME, false, entry.th32ThreadID) {
                    let previous = ResumeThread(thread);
                    let _ = CloseHandle(thread);
                    if previous == u32::MAX {
                        let _ = CloseHandle(snapshot);
                        return Err(format!("恢复进程 {pid} 线程失败"));
                    }
                    resumed += 1;
                }
            }
            has_entry = Thread32Next(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
        if resumed == 0 {
            Err(format!("恢复进程 {pid} 失败: 未找到线程"))
        } else {
            Ok(())
        }
    }
}

fn data_dir() -> PathBuf {
    // 1. 环境变量显式指定配置目录
    if let Ok(custom) = std::env::var("XON_DATA_DIR") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }

    // 2. 便携模式探测: 同级目录存在 data.json 或 .portable 标记文件时就地读写
    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            if exe_dir.join("data.json").exists() || exe_dir.join(".portable").exists() {
                return exe_dir.to_path_buf();
            }
        }
    }

    // 3. 默认回退至 %LOCALAPPDATA%\xon
    std::env::var("LOCALAPPDATA")
        .map(|d| PathBuf::from(d).join("xon"))
        .unwrap_or_else(|_| PathBuf::from("."))
}

// ---------------------------------------------------------------- 日志解码

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stream {
    Out,
    Err,
}

impl Stream {
    fn as_str(self) -> &'static str {
        match self {
            Stream::Out => "out",
            Stream::Err => "err",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EncodeVerdict {
    Undecided,
    Utf8,
    Gbk,
}

/// UTF-8 非法即判 GBK;探测窗口内不定论则继续等。
/// 纯 ASCII 前缀不锁定编码(GBK 对 ASCII 兼容),直到出现合法多字节 UTF-8 或超窗。
fn probe_encoding(buf: &[u8]) -> EncodeVerdict {
    match std::str::from_utf8(buf) {
        Ok(s) => {
            if s.bytes().any(|b| b >= 0x80) || buf.len() >= ENCODE_PROBE_WINDOW {
                EncodeVerdict::Utf8
            } else {
                EncodeVerdict::Undecided
            }
        }
        Err(e) => {
            if e.error_len().is_some() {
                EncodeVerdict::Gbk
            } else if buf.len() >= ENCODE_PROBE_WINDOW {
                EncodeVerdict::Utf8
            } else {
                EncodeVerdict::Undecided
            }
        }
    }
}

enum DecodeMode {
    Probe(Vec<u8>),
    Utf8(Decoder),
    Gbk(Decoder),
}

/// 行式解码器:字节块 → 完整行。探测期 ASCII 前缀即时放行,自首个非 ASCII 字节起
/// 持有原始字节(上限 4KB),判定后全程单编码。支持独立 `\r` 进度行原地刷新。
struct LineDecoder {
    mode: DecodeMode,
    carry: String,
    /// 上一次扫描换行的位置,避免每个新块都从头重扫整个 carry
    search_from: usize,
    /// 复用的解码输出缓冲,避免每块重新分配
    scratch: String,
    /// 当前是否处于未换行 `\r` 原地刷新态
    cr_open: bool,
}

impl LineDecoder {
    fn new() -> Self {
        Self {
            mode: DecodeMode::Probe(Vec::new()),
            carry: String::new(),
            search_from: 0,
            scratch: String::new(),
            cr_open: false,
        }
    }

    #[cfg(test)]
    fn feed(&mut self, chunk: &[u8], eof: bool, out: &mut Vec<String>) {
        let mut events = Vec::new();
        self.feed_events(chunk, eof, &mut events);
        out.extend(events.into_iter().map(|(text, _)| text));
    }

    fn feed_events(&mut self, chunk: &[u8], eof: bool, out: &mut Vec<(String, bool)>) {
        if !matches!(self.mode, DecodeMode::Probe(_)) {
            self.decode_chunk(chunk, eof, out);
            return;
        }
        // 探测期:纯 ASCII 前缀在 GBK 与 UTF-8 下解码结果完全一致,立即放行,
        // 只从第一个非 ASCII 字节起进入探测缓冲 —— 低频输出(ping、卡在启动早期的
        // Java 进程)不会因攒不满 4KB 探测窗口而在面板上长时间一行都看不到。
        let mut pending =
            match std::mem::replace(&mut self.mode, DecodeMode::Utf8(UTF_8.new_decoder())) {
                DecodeMode::Probe(p) => p,
                _ => unreachable!("上方已确认处于探测态"),
            };
        if !pending.is_empty() {
            pending.extend_from_slice(chunk);
        } else {
            let ascii_end = chunk.iter().position(|&b| b >= 0x80).unwrap_or(chunk.len());
            let (prefix, rest) = chunk.split_at(ascii_end);
            if !prefix.is_empty() {
                self.decode_chunk(prefix, false, out);
            }
            if !rest.is_empty() {
                pending.extend_from_slice(rest);
            }
        }
        let verdict = probe_encoding(&pending);
        if verdict == EncodeVerdict::Undecided && !eof {
            self.mode = DecodeMode::Probe(pending);
            return;
        }
        // 判定成立或流已结束:按结论收口,之后全程单编码
        let bytes = std::mem::take(&mut pending);
        self.mode = if verdict == EncodeVerdict::Gbk {
            DecodeMode::Gbk(GBK.new_decoder())
        } else {
            DecodeMode::Utf8(UTF_8.new_decoder())
        };
        self.decode_chunk(&bytes, eof, out);
    }

    fn decode_chunk(&mut self, chunk: &[u8], last: bool, out: &mut Vec<(String, bool)>) {
        let dec = match &mut self.mode {
            DecodeMode::Probe(_) => return,
            DecodeMode::Utf8(d) => d,
            DecodeMode::Gbk(d) => d,
        };
        self.scratch.clear();
        self.scratch.reserve(chunk.len() * 3 + 16);
        let mut src = chunk;
        loop {
            let (result, read, _) = dec.decode_to_string(src, &mut self.scratch, last);
            src = &src[read..];
            match result {
                CoderResult::InputEmpty => break,
                CoderResult::OutputFull => self.scratch.reserve(src.len() * 3 + 4096),
            }
            if src.is_empty() {
                break;
            }
        }
        self.carry.push_str(&self.scratch);
        self.split_lines(out);
        if !last {
            self.flush_cr_updates(out);
        }
        // 长时间不换行的输出(如进度条)不能无限占用内存:超过上限就切一段发出去,
        // 剩余部分继续拼接,前端仍能看到持续输出
        if self.carry.len() > MAX_LOG_LINE_BYTES {
            let mut cut = MAX_LOG_LINE_BYTES;
            while cut > 0 && !self.carry.is_char_boundary(cut) {
                cut -= 1;
            }
            if cut > 0 {
                let tail = self.carry.split_off(cut);
                let head = std::mem::replace(&mut self.carry, tail);
                out.push((head, std::mem::take(&mut self.cr_open)));
                self.search_from = 0;
            }
        }
    }

    fn split_lines(&mut self, out: &mut Vec<(String, bool)>) {
        loop {
            let search_from = self.search_from.min(self.carry.len());
            let Some(rel) = self.carry[search_from..].find('\n') else {
                self.search_from = self.carry.len();
                break;
            };
            let pos = search_from + rel;
            let rest = self.carry.split_off(pos + 1);
            let mut line = std::mem::replace(&mut self.carry, rest);
            trim_eol(&mut line);
            if line.contains('\r') {
                line = collapse_cr(&line);
            }
            if self.cr_open && line.is_empty() {
                // 前一块以独立 \r 收尾而紧随其后的 \n 只是完成 CRLF,保留已输出行并结束刷新态
                self.cr_open = false;
            } else {
                out.push((line, std::mem::take(&mut self.cr_open)));
            }
            self.search_from = 0;
        }
    }

    fn flush_cr_updates(&mut self, out: &mut Vec<(String, bool)>) {
        let Some(last_cr) = self.carry.rfind('\r') else {
            return;
        };
        let tail = self.carry.split_off(last_cr + 1);
        let head = std::mem::replace(&mut self.carry, tail);
        let text = collapse_cr(&head);
        if !text.is_empty() {
            out.push((text, self.cr_open));
            self.cr_open = true;
        }
        self.search_from = 0;
    }

    #[cfg(test)]
    fn flush_tail(&mut self, out: &mut Vec<String>) {
        let mut events = Vec::new();
        self.flush_tail_events(&mut events);
        out.extend(events.into_iter().map(|(text, _)| text));
    }

    fn flush_tail_events(&mut self, out: &mut Vec<(String, bool)>) {
        if !self.carry.is_empty() {
            let mut line = std::mem::take(&mut self.carry);
            trim_eol(&mut line);
            if line.contains('\r') {
                line = collapse_cr(&line);
            }
            if !line.is_empty() {
                out.push((line, std::mem::take(&mut self.cr_open)));
            }
        }
        self.cr_open = false;
        self.search_from = 0;
    }
}

fn collapse_cr(raw: &str) -> String {
    raw.rsplit('\r')
        .find(|seg| !seg.is_empty())
        .unwrap_or("")
        .to_owned()
}

fn trim_eol(s: &mut String) {
    while s.ends_with('\n') || s.ends_with('\r') {
        s.pop();
    }
}

/// 单个输出流的读取任务:复用 8KB 缓冲,行文本 move 进有界通道。
async fn read_stream<R: AsyncRead + Unpin>(
    mut reader: R,
    stream: Stream,
    tx: mpsc::Sender<(Stream, String, bool)>,
) {
    let mut raw = vec![0u8; 8192];
    let mut dec = LineDecoder::new();
    let mut lines: Vec<(String, bool)> = Vec::with_capacity(64);
    loop {
        match reader.read(&mut raw).await {
            Ok(0) => break,
            Ok(n) => {
                dec.feed_events(&raw[..n], false, &mut lines);
                for (line, replace) in lines.drain(..) {
                    if tx.send((stream, line, replace)).await.is_err() {
                        return; // 下游(写入任务)已结束:进程退出或前端关闭
                    }
                }
            }
            Err(_) => break,
        }
    }
    dec.feed_events(&[], true, &mut lines);
    dec.flush_tail_events(&mut lines);
    for (line, replace) in lines.drain(..) {
        let _ = tx.send((stream, line, replace)).await;
    }
}

/// 批量写入任务:把一行一行的事件合并成每流一条 IPC 事件。
async fn batch_writer(
    app: AppHandle,
    pid: u32,
    run_id: String,
    command_name: String,
    alerts: Arc<Mutex<CommandAlerts>>,
    mut rx: mpsc::Receiver<(Stream, String, bool)>,
) {
    let mut buf: Vec<(Stream, String, bool)> = Vec::with_capacity(128);
    let mut alert_deadline: Option<Instant> = None;
    loop {
        match timeout(Duration::from_millis(LOG_FLUSH_MS), rx.recv()).await {
            Ok(Some(first)) => {
                buf.push(first);
                while buf.len() < LOG_BATCH_MAX {
                    match rx.try_recv() {
                        Ok(more) => buf.push(more),
                        Err(_) => break,
                    }
                }
            }
            Ok(None) => break, // 两个读取任务都已结束
            Err(_) => {}       // 无新输出时也检查待汇总的错误
        }
        let now = Instant::now();
        let alert = if !buf.is_empty() || alert_deadline.is_some_and(|due| now >= due) {
            let mut state = alerts.lock().unwrap();
            let alert = state.collect(&buf, now);
            alert_deadline = state.errors.deadline();
            alert
        } else {
            None
        };
        flush_chunks(&app, pid, &run_id, &mut buf);
        if let Some((generation, alert)) = alert {
            send_error_alert(&app, &run_id, &command_name, alerts.clone(), generation, alert);
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct CommandErrorAlert {
    run_id: String,
    command_name: String,
    count: usize,
    summary: String,
}

fn send_error_alert(
    app: &AppHandle,
    run_id: &str,
    command_name: &str,
    alerts: Arc<Mutex<CommandAlerts>>,
    generation: u64,
    alert: ErrorAlert,
) {
    let payload = CommandErrorAlert {
        run_id: run_id.to_owned(),
        command_name: command_name.to_owned(),
        count: alert.count,
        summary: alert.summary,
    };
    let app = app.clone();
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        {
            let state = alerts.lock().unwrap();
            if !state.enabled || state.generation != generation {
                return;
            }
        }
        if let Some(main) = handle.get_webview_window("main") {
            if main.is_visible().unwrap_or(false) && main.is_focused().unwrap_or(false) {
                let _ = main.emit("proc:error-alert", payload);
                return;
            }
        }
        let body = if payload.count > 1 {
            format!("收到 {} 条不同的错误，请在 XON 中查看日志。", payload.count)
        } else {
            "命令输出了错误，请在 XON 中查看日志。".into()
        };
        let _ = handle.notification().builder()
            .title(format!("XON · {}", payload.command_name))
            .body(body)
            .show();
    });
}

fn flush_chunks(app: &AppHandle, pid: u32, run_id: &str, buf: &mut Vec<(Stream, String, bool)>) {
    if buf.is_empty() {
        return;
    }
    let ts = now_ms();
    app.state::<mcp_logs::LogHistory>().push(run_id, ts, buf);
    let mut out_lines: Vec<String> = Vec::new();
    let mut out_replace_first = false;
    let mut err_lines: Vec<String> = Vec::new();
    let mut err_replace_first = false;
    for (stream, line, replace) in buf.drain(..) {
        let (target_lines, target_replace_first) = match stream {
            Stream::Out => (&mut out_lines, &mut out_replace_first),
            Stream::Err => (&mut err_lines, &mut err_replace_first),
        };
        if replace {
            if let Some(last) = target_lines.last_mut() {
                *last = line;
            } else {
                *target_replace_first = true;
                target_lines.push(line);
            }
        } else {
            target_lines.push(line);
        }
    }
    for (stream, lines, replace_first) in [
        (Stream::Out, out_lines, out_replace_first),
        (Stream::Err, err_lines, err_replace_first),
    ] {
        if lines.is_empty() {
            continue;
        }
        let _ = app.emit("proc:log", LogChunk {
            pid,
            run_id: run_id.to_owned(),
            stream: stream.as_str(),
            ts,
            lines,
            replace_first,
        });
    }
}

// ---------------------------------------------------------------- 命令

/// 配置读写串行锁：保证 UI 与 MCP 并发读写 data.json 时不发生覆盖竞态。
static CONFIG_IO_LOCK: Mutex<()> = Mutex::new(());
static TMP_FILE_SEQ: AtomicU64 = AtomicU64::new(0);

fn with_config_lock<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let _guard = CONFIG_IO_LOCK.lock().unwrap();
    f()
}

fn read_config_raw() -> Result<AppConfig, String> {
    let path = data_dir().join("data.json");
    if !path.exists() {
        return Ok(AppConfig::default());
    }
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("读取配置失败: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("配置解析失败(文件未被改动): {e}"))
}

#[tauri::command]
fn load_config() -> Result<AppConfig, String> {
    with_config_lock(read_config_raw)
}

/// 原子写入:先写临时文件再改名,写一半崩溃不会损坏旧配置。
/// 每天首次保存时备份一份,保留最近 BACKUP_KEEP 份。
#[tauri::command]
fn save_config(app: AppHandle, config: AppConfig, registry: State<'_, ProcessRegistry>) -> Result<(), String> {
    let control = app.state::<mcp_control::McpControl>();
    let result = with_config_lock(|| control.commit_config(&config, || write_config(&config)));
    control.notify(&app);
    result?;
    sync_command_alerts(&config, &registry);
    Ok(())
}

fn write_config(config: &AppConfig) -> Result<(), String> {
    let dir = data_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建数据目录失败: {e}"))?;
    let json = serde_json::to_vec_pretty(config).map_err(|e| e.to_string())?;
    let seq = TMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!("data.json.{}-{seq}.tmp", std::process::id()));
    let target = dir.join("data.json");
    if target.exists() {
        backup_config(&dir, &json);
    }
    if let Err(e) = std::fs::write(&tmp, &json) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("写入配置失败: {e}"));
    }
    if let Err(e) = std::fs::rename(&tmp, &target) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("替换配置失败: {e}"));
    }
    Ok(())
}

#[tauri::command]
fn mcp_status(control: State<'_, mcp_control::McpControl>) -> mcp_control::McpStatus {
    mcp_control::mcp_status(control)
}

#[tauri::command]
async fn mcp_set_enabled(app: AppHandle, enabled: bool) -> Result<mcp_control::McpStatus, String> {
    mcp_control::mcp_set_enabled(app, enabled).await
}

#[tauri::command]
fn mcp_set_allow_all(app: AppHandle, allow_all: bool) -> Result<mcp_control::McpStatus, String> {
    mcp_control::mcp_set_allow_all(app, allow_all)
}

#[tauri::command]
fn mcp_set_grants(
    app: AppHandle,
    allow_all: bool,
    commands: Vec<mcp_control::AuthorizedCommand>,
) -> Result<mcp_control::McpStatus, String> {
    mcp_control::mcp_set_grants(app, allow_all, commands)
}

#[tauri::command]
fn mcp_set_command_allowed(
    app: AppHandle,
    project_id: String,
    command_id: String,
    allowed: bool,
) -> Result<mcp_control::McpStatus, String> {
    mcp_control::mcp_set_command_allowed(app, project_id, command_id, allowed)
}

fn enabled_command_alerts(config: &AppConfig) -> std::collections::HashSet<(&str, &str)> {
    let mut projects: Vec<_> = config.projects.iter().collect();
    let mut groups: Vec<_> = config.groups.iter().collect();
    while let Some(group) = groups.pop() {
        projects.extend(&group.projects);
        groups.extend(&group.groups);
    }
    projects.into_iter().flat_map(|project| {
        project.commands.iter()
            .filter(|command| command.notify_on_error)
            .map(move |command| (project.id.as_str(), command.id.as_str()))
    }).collect()
}

fn sync_command_alerts(config: &AppConfig, registry: &ProcessRegistry) {
    let enabled = enabled_command_alerts(config);
    for process in registry.0.lock().unwrap().values() {
        let key = (process.identity.project_id.as_str(), process.identity.command_id.as_str());
        process.alerts.lock().unwrap().set_enabled(enabled.contains(&key));
    }
}

/// 导出配置到指定文件(路径由前端系统保存对话框提供)
#[tauri::command]
fn export_config(path: String, config: AppConfig) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(&config).map_err(|e| e.to_string())?;
    std::fs::write(&path, &json).map_err(|e| format!("导出失败: {e}"))
}

/// 从文件导入配置(仅解析与结构校验,由前端决定是否落盘)
#[tauri::command]
fn import_config(path: String) -> Result<AppConfig, String> {
    let text =
        std::fs::read_to_string(&path).map_err(|e| format!("读取导入文件失败: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("导入文件解析失败: {e}"))
}

/// 在新控制台窗口打开目录
#[tauri::command]
fn open_terminal(dir: String) -> Result<(), String> {
    if dir.is_empty() || !Path::new(&dir).is_dir() {
        return Err(format!("目录不存在:{dir}"));
    }
    StdCommand::new("cmd")
        .args(["/K"])
        .current_dir(&dir)
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .map_err(|e| format!("打开终端失败: {e}"))?;
    Ok(())
}

/// 在系统文件管理器中打开目录(支持任意本地盘符与路径,不受 opener 插件白名单限制)
#[tauri::command]
fn open_dir_in_explorer(dir: String) -> Result<(), String> {
    let trimmed = dir.trim();
    if trimmed.is_empty() {
        return Err("目录路径为空".into());
    }
    #[cfg(windows)]
    {
        let normalized = trimmed.replace('/', "\\");
        if !Path::new(&normalized).is_dir() {
            return Err(format!("目录不存在:{trimmed}"));
        }
        StdCommand::new("explorer.exe")
            .arg(&normalized)
            .spawn()
            .map_err(|e| format!("打开目录失败: {e}"))?;
    }
    #[cfg(not(windows))]
    {
        if !Path::new(trimmed).is_dir() {
            return Err(format!("目录不存在:{trimmed}"));
        }
        StdCommand::new("xdg-open")
            .arg(trimmed)
            .spawn()
            .map_err(|e| format!("打开目录失败: {e}"))?;
    }
    Ok(())
}

/// 用系统默认浏览器打开指定 URL (降级保障通道)
/// 只接受 http/https,并作为独立参数交给 explorer.exe;
/// 不经过 cmd /C start,避免 %VAR% 展开与命令拼接。
#[tauri::command]
fn open_browser(url: String) -> Result<(), String> {
    let lower = url.trim().to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return Err("只允许打开 http/https 链接".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        std::process::Command::new("explorer.exe")
            .arg(url.trim())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("xdg-open")
            .arg(url.trim())
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// 枚举系统已安装字体(GDI EnumFontFamiliesExW,DEFAULT_CHARSET 去重排序)。
/// 字体选择框的数据源:Windows 装了什么,这里就能列出什么(跳过 @ 开头的竖排变体)。
#[tauri::command]
fn list_fonts() -> Vec<String> {
    #[cfg(windows)]
    {
        use std::collections::BTreeSet;
        use windows::Win32::Foundation::LPARAM;
        use windows::Win32::Graphics::Gdi::{
            EnumFontFamiliesExW, GetDC, ReleaseDC, DEFAULT_CHARSET, ENUMLOGFONTEXW, LOGFONTW,
            TEXTMETRICW,
        };

        unsafe extern "system" fn font_enum_proc(
            lf: *const LOGFONTW,
            _tm: *const TEXTMETRICW,
            _font_type: u32,
            l_param: LPARAM,
        ) -> i32 {
            unsafe {
                if lf.is_null() {
                    return 1;
                }
                // 回调第一个参数指向 ENUMLOGFONTEXW。
                // Windows GDI 的 LOGFONTW.lfFaceName 只有 32 字节 wchar 缓冲区 (LF_FACESIZE = 32)，
                // 导致超长字体族名在 31 字符处被硬截断 (例如 IoskeleyMonoNL Nerd Font Mono ExtraBold
                // 会被截断为 IoskeleyMonoNL Nerd Font Mono E，Bahnschrift SemiBold SemiCondensed 截为 ...SemiConden)。
                // 而 ENUMLOGFONTEXW.elfFullName 拥有 64 字节缓冲区 (LF_FULLFACESIZE = 64)。
                // 当 face_name 达到 31 字符上限且 full_name 更完整时，采用真实的完整名称，避免数据源截断。
                let elf = &*(lf as *const ENUMLOGFONTEXW);
                let face_name: String = String::from_utf16_lossy(
                    elf.elfLogFont
                        .lfFaceName
                        .iter()
                        .take_while(|&&c| c != 0)
                        .copied()
                        .collect::<Vec<u16>>()
                        .as_slice(),
                );
                let full_name: String = String::from_utf16_lossy(
                    elf.elfFullName
                        .iter()
                        .take_while(|&&c| c != 0)
                        .copied()
                        .collect::<Vec<u16>>()
                        .as_slice(),
                );

                let name = if face_name.chars().count() >= 31
                    && !full_name.is_empty()
                    && (full_name.starts_with(&face_name)
                        || full_name.to_lowercase().starts_with(&face_name.to_lowercase()))
                {
                    full_name
                } else {
                    face_name
                };

                if !name.trim().is_empty() && !name.starts_with('@') {
                    let set = &mut *(l_param.0 as *mut BTreeSet<String>);
                    set.insert(name);
                }
                1
            }
        }

        let mut set: BTreeSet<String> = BTreeSet::new();
        unsafe {
            let hdc = GetDC(None);
            if hdc.is_invalid() {
                return Vec::new();
            }
            let lf = LOGFONTW {
                lfCharSet: DEFAULT_CHARSET,
                ..Default::default()
            };
            let _ = EnumFontFamiliesExW(
                hdc,
                &lf,
                Some(font_enum_proc),
                LPARAM(&mut set as *mut BTreeSet<String> as isize),
                0,
            );
            let _ = ReleaseDC(None, hdc);
        }
        return set.into_iter().collect();
    }
    #[cfg(not(windows))]
    Vec::new()
}

// ---------------------------------------------------------------- 备份

/// 每天首次保存时备份;文件名 data.backup-YYYYMMDD.json;超出保留数裁剪最旧的。
fn backup_config(dir: &Path, _new_json: &[u8]) {
    let backups = dir.join("backups");
    if std::fs::create_dir_all(&backups).is_err() {
        return;
    }
    let source = dir.join("data.json");
    let stamp = backup_stamp();
    let today = format!("data.backup-{stamp}.json");
    let dest = backups.join(&today);
    if !dest.exists() {
        let _ = std::fs::copy(&source, &dest);
        prune_backups(&backups);
    }
}

fn backup_stamp() -> String {
    let days = (now_ms() / 86_400_000) as i64;
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}{m:02}{d:02}")
}

/// 从备份目录保留最近 BACKUP_KEEP 份
fn prune_backups(backups: &Path) {
    let mut stamps: Vec<String> = std::fs::read_dir(backups)
        .map(|entries| {
            entries
                .filter_map(|e| e.ok())
                .filter_map(|e| e.file_name().into_string().ok())
                .filter_map(|name| {
                    name.strip_prefix("data.backup-")
                        .and_then(|s| s.strip_suffix(".json"))
                        .map(str::to_string)
                })
                .collect()
        })
        .unwrap_or_default();
    stamps.sort();
    stamps.reverse();
    for old in stamps.into_iter().skip(BACKUP_KEEP) {
        let _ = std::fs::remove_file(backups.join(format!("data.backup-{old}.json")));
    }
}

/// 天数 → (年, 月, 日),Howard Hinnant 的 civil_from_days 算法,避免引入 chrono
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// 读取 Windows 系统最新的用户与系统环境变量快照 (调用 userenv.dll CreateEnvironmentBlock)
/// 外部修改了 PATH 等环境变量时, 无需重启软件即可在下次启动命令时即时生效
#[cfg(windows)]
fn get_refreshed_environment() -> HashMap<String, String> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::TOKEN_QUERY;
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    #[link(name = "userenv")]
    extern "system" {
        fn CreateEnvironmentBlock(
            lpenvironment: *mut *mut u16,
            htoken: HANDLE,
            binherit: BOOL,
        ) -> BOOL;
        fn DestroyEnvironmentBlock(lpenvironment: *mut u16) -> BOOL;
    }

    let mut map = HashMap::new();
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return map;
        }

        let mut env_ptr: *mut u16 = std::ptr::null_mut();
        if CreateEnvironmentBlock(&mut env_ptr, token, true.into()).as_bool() && !env_ptr.is_null() {
            let mut curr = env_ptr;
            while *curr != 0 {
                let mut len = 0;
                while *curr.add(len) != 0 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(curr, len);
                if let Ok(entry) = String::from_utf16(slice) {
                    if let Some(pos) = entry.find('=') {
                        if pos > 0 {
                            let key = entry[..pos].to_string();
                            let val = entry[pos + 1..].to_string();
                            map.insert(key, val);
                        }
                    }
                }
                curr = curr.add(len + 1);
            }
            let _ = DestroyEnvironmentBlock(env_ptr);
        }
        let _ = CloseHandle(token);
    }
    map
}

fn parse_dotenv(content: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let trimmed_bom = content.strip_prefix('\u{feff}').unwrap_or(content);
    for raw_line in trimmed_bom.lines() {
        let mut line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("export") {
            if rest.starts_with(char::is_whitespace) {
                line = rest.trim_start();
            }
        }
        let Some(eq) = line.find('=') else {
            continue;
        };
        let key = line[..eq].trim();
        if key.is_empty()
            || !key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            continue;
        }
        let raw_val = line[eq + 1..].trim();
        let val = if let Some(first @ ('"' | '\'')) = raw_val.chars().next() {
            if let Some(end_idx) = raw_val[1..].find(first) {
                &raw_val[1..1 + end_idx]
            } else {
                raw_val
            }
        } else if let Some(hash) = raw_val.find(" #").or_else(|| raw_val.find("\t#")) {
            raw_val[..hash].trim_end()
        } else {
            raw_val
        };
        map.insert(key.to_owned(), val.to_owned());
    }
    map
}

#[tauri::command]
async fn start_process(
    app: AppHandle,
    registry: State<'_, ProcessRegistry>,
    req: StartRequest,
) -> Result<StartInfo, String> {
    start_process_core(&app, &registry, req)
}

fn start_process_core(
    app: &AppHandle,
    registry: &ProcessRegistry,
    req: StartRequest,
) -> Result<StartInfo, String> {
    let identity = RunIdentity {
        fingerprint: mcp_control::fingerprint(&req),
        project_id: req.project_id.clone(),
        command_id: req.command_id.clone(),
    };
    // 0. Shell 分支: 支持 Cmd 与 PowerShell (带 Bypass 策略)
    let mut command = if req.shell.eq_ignore_ascii_case("powershell") {
        let mut c = Command::new("powershell");
        c.args(["-NoLogo", "-NoProfile", "-ExecutionPolicy", "Bypass", "-Command"])
            .raw_arg(&req.cmd);
        c
    } else {
        let mut c = Command::new("cmd");
        c.args(["/C"]).raw_arg(&req.cmd);
        c
    };

    // 先挂起创建:进程在进入 Job Object 之前不能执行任何指令,子进程也不可能抢先逃逸
    command
        .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED_FLAG)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());

    // 1. 工作目录有效性强校验
    if !req.cwd.is_empty() {
        let cwd_path = Path::new(&req.cwd);
        if !cwd_path.is_dir() {
            return Err(format!("工作目录不存在或不是有效文件夹: {}", req.cwd));
        }
        command.current_dir(cwd_path);
    }

    // 2. 动态读取并注入 Windows 最新环境变量快照 (PATH 修改即时生效)
    #[cfg(windows)]
    {
        let refreshed = get_refreshed_environment();
        if !refreshed.is_empty() {
            command.env_clear();
            for (k, v) in refreshed {
                command.env(k, v);
            }
        }
    }

    // 强制主流 CLI 工具启用 ANSI 彩色输出(即便作为子进程管道重定向)
    command.env("FORCE_COLOR", "1");
    command.env("CLICOLOR_FORCE", "1");
    command.env("TERM", "xterm-256color");
    command.env("COLORTERM", "truecolor");
    command.env("SPRING_OUTPUT_ANSI_ENABLED", "ALWAYS");

    // 3. 可选加载工作目录 .env 文件 (优先级低于项目/命令显式配置)
    if req.load_dot_env && !req.cwd.is_empty() {
        let dotenv_path = Path::new(&req.cwd).join(".env");
        if let Ok(content) = std::fs::read_to_string(&dotenv_path) {
            for (k, v) in parse_dotenv(&content) {
                command.env(k, v);
            }
        }
    }

    // 4. 自定义环境变量覆盖 (允许用户配置覆盖默认行为)
    for (k, v) in &req.env {
        command.env(k, v);
    }

    // 启动与退出清理共用闸门；不在进程表锁内执行 Windows 进程创建。
    let _launch = registry.2.lock().unwrap();
    if EXIT_CLEANUP_DONE.load(Ordering::SeqCst) {
        return Err("XON 正在退出".into());
    }
    if registry.0.lock().unwrap().values().any(|p| {
        p.identity.project_id == identity.project_id && p.identity.command_id == identity.command_id
    }) {
        return Err("该命令已在运行".into());
    }

    let job = JobObject::create_with_kill_on_close()
        .map_err(|e| format!("初始化 Job Object 失败: {e}"))?;

    let mut child = command.kill_on_drop(true).spawn()
        .map_err(|e| format!("启动失败: {e}"))?;
    let pid = child.id().ok_or("启动失败:未获得进程 ID")?;
    let started_at_ms = now_ms();
    let run_id = format!("{}-{started_at_ms}-{}", std::process::id(), registry.1.fetch_add(1, Ordering::Relaxed));

    // 进程仍处于挂起状态,先纳管再放行,确保从第一条指令起就受 Job 约束
    // 出错时 Job 和 kill_on_drop 回收仍挂起的进程。
    job.assign_process(pid)?;
    resume_process_threads(pid)?;
    let job_holder = Arc::new(job);

    let stdin = child.stdin.take();
    let stdin_holder = Arc::new(AsyncMutex::new(stdin));
    let alerts = Arc::new(Mutex::new(CommandAlerts {
        enabled: req.notify_on_error,
        ..CommandAlerts::default()
    }));
    let command_name = req.command_name.clone();
    let process = RunningProc {
        run_id: run_id.clone(),
        identity: identity.clone(),
        command_name: req.command_name,
        started_at_ms,
        stdin: stdin_holder,
        job: job_holder.clone(),
        stop_cmd: req.stop_cmd,
        shell: req.shell,
        cwd: req.cwd,
        env: req.env,
        alerts: alerts.clone(),
        stop_state: Arc::new(AtomicU8::new(STOP_IDLE)),
    };
    let info = process.info(pid);
    registry.0.lock().unwrap().insert(pid, process);
    app.state::<mcp_logs::LogHistory>().register(run_id.clone(), identity, command_name.clone());
    let _ = app.emit("proc:started", info);

    let stdout = child.stdout.take().expect("stdout 已声明为 piped");
    let stderr = child.stderr.take().expect("stderr 已声明为 piped");
    let (tx, rx) = mpsc::channel::<(Stream, String, bool)>(LOG_CHANNEL_DEPTH);
    tokio::spawn(read_stream(stdout, Stream::Out, tx.clone()));
    tokio::spawn(read_stream(stderr, Stream::Err, tx.clone()));
    drop(tx);

    let mut log_task = tokio::spawn(batch_writer(app.clone(), pid, run_id.clone(), command_name, alerts, rx));

    // 先清理 Job 残留并等待日志尾批，再发布退出，避免最后一批日志落到下一次运行。
    let app2 = app.clone();
    let exit_run_id = run_id.clone();
    tokio::spawn(async move {
        let code = child.wait().await.ok().and_then(|s| s.code());
        let _ = job_holder.terminate(1);
        let duration_ms = now_ms().saturating_sub(started_at_ms);
        if timeout(Duration::from_millis(500), &mut log_task).await.is_err() {
            log_task.abort();
        }
        let state = app2.state::<ProcessRegistry>();
        loop {
            let stopping = {
                let mut processes = state.0.lock().unwrap();
                match processes.get(&pid).filter(|p| p.run_id == exit_run_id) {
                    // 停止脚本可能按名称清理服务；它结束前不允许启动同一命令。
                    Some(process) if process.stop_state.load(Ordering::Acquire) == STOP_IN_PROGRESS => true,
                    Some(_) => {
                        processes.remove(&pid);
                        false
                    }
                    None => false,
                }
            };
            if !stopping {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        app2.state::<mcp_logs::LogHistory>().finish(&exit_run_id);
        let _ = app2.emit("proc:exit", ProcExit { pid, run_id: exit_run_id, code, duration_ms });
    });

    Ok(StartInfo { pid, run_id, started_at_ms })
}

/// 执行自定义停止命令:挂起创建 → 挂入独立 Job → 恢复。
/// 超时(或脚本失败)时终止整个 Job,保证停止脚本及其子进程不会在后台继续运行。
async fn run_stop_command(stop_cmd: &str, shell: &str, cwd: &str, env: &HashMap<String, String>) {
    let mut stop_command = if shell.eq_ignore_ascii_case("powershell") {
        let mut c = Command::new("powershell");
        c.args(["-NoLogo", "-NoProfile", "-ExecutionPolicy", "Bypass", "-Command"])
            .raw_arg(stop_cmd);
        c
    } else {
        let mut c = Command::new("cmd");
        c.args(["/C"]).raw_arg(stop_cmd);
        c
    };
    stop_command
        .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED_FLAG)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    if !cwd.is_empty() {
        let cwd_path = Path::new(cwd);
        if cwd_path.is_dir() {
            stop_command.current_dir(cwd_path);
        }
    }
    for (k, v) in env {
        stop_command.env(k, v);
    }
    stop_command.kill_on_drop(true);

    let mut child = match stop_command.spawn() {
        Ok(child) => child,
        Err(_) => return,
    };
    // 挂起创建的进程必须恢复,否则停止脚本会一直卡住直到超时被杀
    let job = JobObject::create_with_kill_on_close().ok();
    let mut managed = false;
    let mut ready = false;
    if let Some(pid) = child.id() {
        // 拿不到 Job 也要继续执行停止脚本:优雅退出的尝试不能因为纳管失败而取消
        managed = match job {
            Some(ref job) => job.assign_process(pid).is_ok(),
            None => false,
        };
        ready = resume_process_threads(pid).is_ok();
    }
    if !ready {
        if let Some(ref job) = job {
            let _ = job.terminate(1);
        }
        let _ = child.kill().await;
        let _ = child.wait().await;
        return;
    }
    let finished = timeout(Duration::from_secs(5), child.wait()).await.is_ok();
    if !finished {
        // 超时:先杀 Job(含子孙),再兜底杀根进程并回收,避免遗留僵尸
        if managed {
            if let Some(ref job) = job {
                let _ = job.terminate(1);
            }
        }
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
}

#[tauri::command]
async fn stop_process(registry: State<'_, ProcessRegistry>, run_id: String) -> Result<bool, String> {
    match prepare_stop(&registry, &run_id, |_| true)? {
        Some(target) => stop_process_core(target).await,
        None => Ok(false),
    }
}

struct StopTarget {
    job: Arc<JobObject>,
    stop_cmd: String,
    shell: String,
    cwd: String,
    env: HashMap<String, String>,
    stop_state: Arc<AtomicU8>,
}

impl Drop for StopTarget {
    fn drop(&mut self) {
        let _ = self.stop_state.compare_exchange(
            STOP_IN_PROGRESS, STOP_IDLE, Ordering::AcqRel, Ordering::Acquire,
        );
    }
}

fn prepare_stop(
    registry: &ProcessRegistry,
    run_id: &str,
    allowed: impl FnOnce(&RunIdentity) -> bool,
) -> Result<Option<StopTarget>, String> {
    let processes = registry.0.lock().unwrap();
    if EXIT_CLEANUP_DONE.load(Ordering::SeqCst) {
        return Err("XON 正在退出".into());
    }
    let Some(process) = processes.values().find(|p| p.run_id == run_id) else {
        return Ok(None);
    };
    if !allowed(&process.identity) {
        return Ok(None);
    }
    match process.stop_state.compare_exchange(
        STOP_IDLE, STOP_IN_PROGRESS, Ordering::AcqRel, Ordering::Acquire,
    ) {
        Ok(_) => {}
        Err(STOP_DONE) => return Ok(None),
        Err(_) => return Err("该实例已在停止中".into()),
    }
    process.alerts.lock().unwrap().stop();
    Ok(Some(StopTarget {
        job: process.job.clone(),
        stop_cmd: process.stop_cmd.clone(),
        shell: process.shell.clone(),
        cwd: process.cwd.clone(),
        env: process.env.clone(),
        stop_state: process.stop_state.clone(),
    }))
}

async fn stop_process_core(target: StopTarget) -> Result<bool, String> {
    let job = &target.job;
    // 如果指定了自定义停止命令, 优先执行析构指令(如 docker compose down)
    if !target.stop_cmd.trim().is_empty() {
        run_stop_command(&target.stop_cmd, &target.shell, &target.cwd, &target.env).await;

        // 等待原进程树自然排空(最多 3 秒)
        let drain_deadline = std::time::Instant::now() + Duration::from_secs(3);
        while std::time::Instant::now() < drain_deadline {
            if job.active_processes() == 0 {
                target.stop_state.store(STOP_DONE, Ordering::Release);
                return Ok(true);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    // 1. 内核级 TerminateJobObject: 原子终止整棵作业进程树(含所有深层后代进程)
    job.terminate(1)?;

    // 2. 排空等待(Drain): 轮询 ActiveProcesses 直到归零(上限 3s)
    // 保证 node.exe/webpack 等完全死透并释放网络端口/文件锁, 彻底杜绝重启时的 EADDRINUSE
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while job.active_processes() > 0 {
        if std::time::Instant::now() >= deadline {
            return Err("终止请求已发送，但进程树尚未退出".into());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    target.stop_state.store(STOP_DONE, Ordering::Release);
    Ok(true)
}

#[tauri::command]
async fn stop_all_processes(app: AppHandle, registry: State<'_, ProcessRegistry>) -> Result<(), String> {
    app.state::<mcp_control::McpControl>().cancel_all_scenarios();
    let jobs: Vec<Arc<JobObject>> = {
        let guard = registry.0.lock().unwrap();
        guard.values().map(|p| {
            p.alerts.lock().unwrap().stop();
            p.job.clone()
        }).collect()
    };
    for job in &jobs {
        let _ = job.terminate(1);
    }
    // 等待所有任务排空
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < deadline {
        if !jobs.iter().any(|j| j.active_processes() > 0) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Ok(())
}

async fn send_input_to_holder(
    stdin_holder: Arc<AsyncMutex<Option<ChildStdin>>>,
    text: String,
    closed_msg: String,
) -> Result<(), String> {
    let mut lock = stdin_holder.lock().await;
    if let Some(stdin) = lock.as_mut() {
        let mut data = text.into_bytes();
        if !data.ends_with(b"\n") {
            data.push(b'\n');
        }
        stdin
            .write_all(&data)
            .await
            .map_err(|e| format!("写入输入失败: {e}"))?;
        stdin
            .flush()
            .await
            .map_err(|e| format!("冲刷输入失败: {e}"))?;
        Ok(())
    } else {
        Err(closed_msg)
    }
}

/// 向运行中的进程写入一行标准输入并冲刷(末尾自动补换行)
#[tauri::command]
async fn send_input(
    registry: State<'_, ProcessRegistry>,
    pid: u32,
    text: String,
) -> Result<(), String> {
    let stdin_holder = {
        let guard = registry.0.lock().unwrap();
        guard.get(&pid).map(|p| p.stdin.clone())
    }
    .ok_or_else(|| format!("进程 {pid} 未在运行"))?;
    send_input_to_holder(stdin_holder, text, format!("进程 {pid} 的标准输入已关闭")).await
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

fn collect_running_ports_core(
    registry: &ProcessRegistry,
    mut allowed: impl FnMut(&RunIdentity) -> bool,
) -> Vec<RunPortSummary> {
    let entries: Vec<(u32, RunIdentity, String, String, Arc<JobObject>)> = {
        let guard = registry.0.lock().unwrap();
        guard
            .iter()
            .filter(|(_, p)| allowed(&p.identity))
            .map(|(&pid, p)| (pid, p.identity.clone(), p.run_id.clone(), p.command_name.clone(), p.job.clone()))
            .collect()
    };
    if entries.is_empty() {
        return Vec::new();
    }
    let tcp_by_pid = net_ports::list_listening_tcp_by_pid();
    entries
        .into_iter()
        .map(|(root_pid, identity, run_id, command_name, job)| {
            let mut ports = BTreeSet::new();
            let mut pids = job.process_ids();
            if !pids.contains(&root_pid) {
                pids.push(root_pid);
            }
            for pid in pids {
                if let Some(list) = tcp_by_pid.get(&pid) {
                    ports.extend(list.iter().copied());
                }
            }
            RunPortSummary {
                run_id,
                project_id: identity.project_id,
                command_id: identity.command_id,
                command_name,
                pid: root_pid,
                ports: ports.into_iter().collect(),
            }
        })
        .collect()
}

fn managed_pid_maps(registry: &ProcessRegistry) -> (HashMap<u32, net_ports::ManagedMeta>, HashSet<u32>) {
    let entries: Vec<(u32, String, String, Arc<JobObject>)> = {
        let guard = registry.0.lock().unwrap();
        guard
            .iter()
            .map(|(&pid, p)| (pid, p.run_id.clone(), p.command_name.clone(), p.job.clone()))
            .collect()
    };
    let mut meta_map = HashMap::new();
    let mut pids_set = HashSet::new();
    for (root_pid, run_id, command_name, job) in entries {
        let meta = net_ports::ManagedMeta {
            run_id,
            command_name,
        };
        let mut pids = job.process_ids();
        if !pids.contains(&root_pid) {
            pids.push(root_pid);
        }
        for pid in pids {
            pids_set.insert(pid);
            meta_map.insert(pid, meta.clone());
        }
    }
    (meta_map, pids_set)
}

fn inspect_port_core(
    registry: &ProcessRegistry,
    port: u16,
) -> Result<Vec<net_ports::PortOccupant>, String> {
    let (managed, _) = managed_pid_maps(registry);
    net_ports::inspect_port(port, &managed)
}

fn kill_port_process_core(
    registry: &ProcessRegistry,
    port: u16,
    pid: u32,
) -> Result<(), String> {
    let (_, managed_pids) = managed_pid_maps(registry);
    net_ports::kill_port_occupant(port, pid, &managed_pids)
}

#[tauri::command]
async fn get_running_ports(registry: State<'_, ProcessRegistry>) -> Result<HashMap<String, Vec<u16>>, String> {
    let reg = registry.inner();
    let summaries = collect_running_ports_core(reg, |_| true);
    Ok(summaries
        .into_iter()
        .map(|s| (s.run_id, s.ports))
        .collect())
}

#[tauri::command]
async fn inspect_port(
    registry: State<'_, ProcessRegistry>,
    port: u16,
) -> Result<Vec<net_ports::PortOccupant>, String> {
    inspect_port_core(&registry, port)
}

#[tauri::command]
async fn kill_port_process(
    registry: State<'_, ProcessRegistry>,
    port: u16,
    pid: u32,
) -> Result<(), String> {
    kill_port_process_core(&registry, port, pid)
}

#[tauri::command]
fn list_running(registry: State<'_, ProcessRegistry>) -> Vec<RunningInfo> {
    list_running_core(&registry, |_| true)
}

fn list_running_core(
    registry: &ProcessRegistry,
    mut allowed: impl FnMut(&RunIdentity) -> bool,
) -> Vec<RunningInfo> {
    registry.0.lock().unwrap().iter()
        .filter(|(_, process)| allowed(&process.identity))
        .map(|(pid, process)| process.info(*pid))
        .collect()
}

// ---------------------------------------------------------------- 入口

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_alert_config_round_trip() {
        let config: AppConfig = serde_json::from_value(serde_json::json!({
            "projects": [{ "id": "legacy", "name": "旧项目", "commands": [
                { "id": "watch", "name": "Watch" }
            ] }],
            "groups": [{ "id": "outer", "name": "外层", "groups": [{ "id": "inner", "name": "内层", "projects": [
                { "id": "project", "name": "项目", "commands": [
                    { "id": "watch", "name": "Watch", "notifyOnError": true },
                    { "id": "build", "name": "Build", "notifyOnError": false }
                ] }
            ] }] }]
        })).unwrap();
        assert!(!config.projects[0].commands[0].notify_on_error);
        assert_eq!(enabled_command_alerts(&config), [("project", "watch")].into());

        let json = serde_json::to_value(&config).unwrap();
        let commands = &json["groups"][0]["groups"][0]["projects"][0]["commands"];
        assert_eq!(commands[0]["notifyOnError"], true);
        assert_eq!(commands[1]["notifyOnError"], false);
        let restored: AppConfig = serde_json::from_value(json).unwrap();
        assert_eq!(enabled_command_alerts(&restored), enabled_command_alerts(&config));
    }

    #[test]
    fn error_alert_can_be_changed_while_running_and_stops_cleanly() {
        let mut state = CommandAlerts::default();
        let now = Instant::now();
        let first = [(Stream::Out, "error CS1002: ; expected".to_owned(), false)];
        let next = [(Stream::Err, "Unhandled exception. Test exception".to_owned(), false)];
        assert!(state.collect(&first, now).is_none());
        state.set_enabled(true);
        let (generation, alert) = state.collect(&first, now).unwrap();
        assert_eq!(alert.count, 1);
        assert!(state.collect(&next, now).is_none());
        assert!(state.errors.deadline().is_some());

        state.set_enabled(false);
        assert_ne!(state.generation, generation);
        assert!(state.errors.deadline().is_none());
        assert!(state.collect(&[], now + Duration::from_secs(60)).is_none());

        state.set_enabled(true);
        assert!(state.collect(&next, now).is_some());
        state.stop();
        state.set_enabled(true);
        assert!(state.collect(&first, now).is_none());
    }

    fn lines_from(chunks: &[&[u8]]) -> Vec<String> {
        let mut dec = LineDecoder::new();
        let mut out = Vec::new();
        for chunk in chunks {
            dec.feed(chunk, false, &mut out);
        }
        dec.feed(b"", true, &mut out);
        dec.flush_tail(&mut out);
        out
    }

    /// 面板空白问题的回归:纯 ASCII 低频输出必须逐块立即出行,不得攒到 4KB 探测窗口。
    /// feed 返回的 out 非空即代表前端能当块收到日志行。
    #[test]
    fn ascii_lines_stream_immediately_without_probe_window() {
        let mut dec = LineDecoder::new();
        let mut out = Vec::new();
        dec.feed(b"14:37:41 [main] INFO line-1\n", false, &mut out);
        assert_eq!(out, vec!["14:37:41 [main] INFO line-1"]);
        out.clear();
        dec.feed(b"line-2\n", false, &mut out);
        assert_eq!(out, vec!["line-2"]);
        out.clear();
        // 结尾无换行的残行留在 carry,EOF 收口
        dec.feed(b"partial-tail", false, &mut out);
        assert!(out.is_empty());
        dec.feed(b"", true, &mut out);
        dec.flush_tail(&mut out);
        assert_eq!(out, vec!["partial-tail"]);
    }

    /// 多字节未完整到达前不得出行(避免把半个字符拆进两行)
    #[test]
    fn incomplete_multibyte_is_held_not_emitted() {
        let mut dec = LineDecoder::new();
        let mut out = Vec::new();
        let text = "日志中文行 ok\n".as_bytes();
        dec.feed(&text[..4], false, &mut out);
        assert!(out.is_empty(), "多字节未完整前不得出行");
        dec.feed(&text[4..], false, &mut out);
        assert_eq!(out, vec!["日志中文行 ok"]);
    }

    /// 同一行内 ASCII 与多字节混排、多字节跨块拆分:不丢字、不乱码
    #[test]
    fn mixed_ascii_and_multibyte_across_chunks() {
        let line = "abc中文def\n".as_bytes();
        let lines = lines_from(&[&line[..5], &line[5..]]);
        assert_eq!(lines, vec!["abc中文def".to_string()]);
    }

    /// GBK 双字节跨块拆分:第二字节也要正确重组
    #[test]
    fn gbk_multibyte_split_across_chunks() {
        let (raw, _, had_errors) = GBK.encode("中ab\n");
        assert!(!had_errors);
        let lines = lines_from(&[&raw[..1], &raw[1..]]);
        assert_eq!(lines, vec!["中ab".to_string()]);
    }

    #[test]
    fn gbk_output_decodes_to_readable_lines() {
        // 中文 Windows 控制台(ping 等)默认 GBK:UTF-8 非法序列应判定 GBK 而非乱码
        let (bytes, _, _) = GBK.encode("来自 127.0.0.1 的回复: 字节=32");
        let lines = lines_from(&[&bytes]);
        assert_eq!(lines, vec!["来自 127.0.0.1 的回复: 字节=32".to_string()]);
    }

    #[test]
    fn ascii_prefix_then_gbk_still_gbk() {
        // 纯 ASCII 前缀不锁定编码,后续 GBK 中文仍正确判定
        let (bytes, _, _) = GBK.encode("回复来自");
        let mut chunk = b"Pinging 127.0.0.1 with ".to_vec();
        chunk.extend_from_slice(&bytes);
        let lines = lines_from(&[&chunk]);
        assert_eq!(lines, vec!["Pinging 127.0.0.1 with 回复来自".to_string()]);
    }

    #[test]
    fn utf8_multibyte_commits_utf8() {
        let lines = lines_from(&["npm warn 包名已存在".as_bytes()]);
        assert_eq!(lines, vec!["npm warn 包名已存在".to_string()]);
    }

    #[test]
    fn lines_split_across_chunk_boundaries() {
        let lines = lines_from(&[b"hello ", b"world\nnext\n"]);
        assert_eq!(lines, vec!["hello world".to_string(), "next".to_string()]);
    }

    #[test]
    fn tail_without_newline_is_flushed_at_eof() {
        let lines = lines_from(&[b"abc"]);
        assert_eq!(lines, vec!["abc".to_string()]);
    }

    #[test]
    fn crlf_is_trimmed() {
        let lines = lines_from(&[b"a\r\nb\r\n"]);
        assert_eq!(lines, vec!["a".to_string(), "b".to_string()]);
    }

    #[test]
    fn cr_progress_updates_overwrite_in_place_without_breaking_split_crlf() {
        let mut dec = LineDecoder::new();
        let mut events = Vec::new();
        dec.feed_events(b"10%\r", false, &mut events);
        dec.feed_events(b"20%\r", false, &mut events);
        dec.feed_events(b"Done\n", false, &mut events);
        assert_eq!(
            events,
            vec![
                ("10%".to_string(), false),
                ("20%".to_string(), true),
                ("Done".to_string(), true),
            ]
        );

        let mut split_crlf = LineDecoder::new();
        let mut crlf_events = Vec::new();
        split_crlf.feed_events(b"a\r", false, &mut crlf_events);
        split_crlf.feed_events(b"\nb\r\n", false, &mut crlf_events);
        assert_eq!(
            crlf_events,
            vec![("a".to_string(), false), ("b".to_string(), false)]
        );
    }

    #[test]
    fn parses_dotenv_comments_quotes_and_export() {
        let parsed = parse_dotenv("\u{feff}# comment\nexport PORT=8080\nNAME=\"hello world\" # inline\nEMPTY=\nINVALID KEY=1\n");
        assert_eq!(parsed.get("PORT").map(String::as_str), Some("8080"));
        assert_eq!(parsed.get("NAME").map(String::as_str), Some("hello world"));
        assert_eq!(parsed.get("EMPTY").map(String::as_str), Some(""));
        assert!(!parsed.contains_key("INVALID KEY"));
    }

    #[tokio::test]
    async fn read_stream_captures_process_output() {
        let mut child = Command::new("cmd")
            .args(["/C"])
            .raw_arg("echo line1&echo line2")
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, mut rx) = mpsc::channel(16);
        tokio::spawn(read_stream(stdout, Stream::Out, tx));
        let mut lines = Vec::new();
        while let Some((_, line, _)) = rx.recv().await {
            lines.push(line);
        }
        child.wait().await.unwrap();
        assert_eq!(lines, vec!["line1", "line2"]);
    }

    #[tokio::test]
    async fn raw_arg_with_quotes_and_ascii_stream() {
        let cmd = "echo \"15:21:45.166 [main] INFO auth\"";
        let mut child = Command::new("cmd")
            .args(["/C"])
            .raw_arg(cmd)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, mut rx) = mpsc::channel(16);
        tokio::spawn(read_stream(stdout, Stream::Out, tx));
        let mut lines = Vec::new();
        while let Some((_, line, _)) = rx.recv().await {
            lines.push(line);
        }
        child.wait().await.unwrap();
        assert_eq!(lines, vec!["\"15:21:45.166 [main] INFO auth\""]);
    }

    /// 管道持活: 只要 stdin 句柄保持打开, 依赖输入的交互式命令就不会因 EOF 提前退出
    #[tokio::test]
    async fn piped_stdin_kept_open_prevents_premature_exit() {
        let mut child = Command::new("cmd")
            .args(["/C"])
            .raw_arg("set /p test_in=")
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();

        let stdin = child.stdin.take().unwrap();
        // 验证: 在 stdin 未关闭期间, 进程正常阻塞等待, 不会瞬间秒退
        let exit_check = timeout(Duration::from_millis(150), child.wait()).await;
        assert!(exit_check.is_err(), "held open stdin must keep the process waiting");

        // 主动释放 stdin(发送 EOF), 进程得以正常结束
        drop(stdin);
        let exit_res = timeout(Duration::from_millis(1500), child.wait()).await;
        assert!(exit_res.is_ok(), "closing stdin allows the process to finish");
    }

    /// Windows Job Object 治理: 挂入 Job 的进程及其子孙进程会被原子终止且排空
    #[tokio::test]
    async fn job_object_manages_and_terminates_process_tree() {
        let job = JobObject::create_with_kill_on_close().unwrap();

        // 启动一个双层 cmd 进程树: cmd /C "cmd /C set /p nested="
        let child = Command::new("cmd")
            .args(["/C"])
            .raw_arg("cmd /C set /p nested=")
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();

        let pid = child.id().unwrap();
        job.assign_process(pid).unwrap();

        // 等待子进程树生成
        tokio::time::sleep(Duration::from_millis(100)).await;

        // 验证 Job 中至少有活跃进程
        assert!(job.active_processes() >= 1);

        // 调用 terminate(1) 原子终止整棵树
        job.terminate(1).unwrap();

        // 验证排空: ActiveProcesses 应归零
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        let mut drained = false;
        while std::time::Instant::now() < deadline {
            if job.active_processes() == 0 {
                drained = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(drained, "Job Object 内所有进程必须排空清零");
    }

    // 诊断字体枚举输出(跑:npm run tauri 之外的 cargo test list_fonts -- --nocapture)
    #[test]
    fn list_fonts_diagnostic() {
        let fonts = list_fonts();
        println!("font count = {}", fonts.len());
        for name in fonts.iter().filter(|f| f.contains("Ioskeley") || f.contains("Bahnschrift")) {
            println!("verified font: {:?}", name);
        }
    }
}

// ---------------------------------------------------------------- 窗口 / 托盘 / 退出

fn show_main(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
    }
}

/// 从磁盘读关闭行为设置;读不到时按"最小化到托盘"处理
fn current_close_action() -> String {
    let path = data_dir().join("data.json");
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<AppConfig>(&text).ok())
        .map(|c| c.settings.close_action)
        .unwrap_or_else(default_close_action)
}

/// 去浏览器味:直调 WebView2 Settings,关闭原生右键菜单、自动填充、缩放、
/// 滑动导航与浏览器加速键(发布版);dev 保留加速键(F12/F5 调试不受影响)。
#[cfg(windows)]
fn harden_webview(webview: tauri::webview::PlatformWebview) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Settings, ICoreWebView2Settings2, ICoreWebView2Settings3,
        ICoreWebView2Settings4, ICoreWebView2Settings5, ICoreWebView2Settings6,
    };
    use windows_core::Interface;

    unsafe {
        let controller = webview.controller();
        let Ok(core) = controller.CoreWebView2() else { return };
        let Ok(settings) = core.Settings() else { return };
        let s: ICoreWebView2Settings = settings.cast().expect("webview settings");

        let _ = s.SetAreDefaultContextMenusEnabled(false);
        let _ = s.SetIsStatusBarEnabled(false);
        if let Ok(s2) = settings.cast::<ICoreWebView2Settings2>() {
            let _ = s2.SetIsZoomControlEnabled(false); // Ctrl+滚轮缩放
        }
        if let Ok(s3) = settings.cast::<ICoreWebView2Settings3>() {
            // F5/Ctrl+R/Ctrl+P 等浏览器加速键:发布版关闭,开发版保留以便调试
            let _ = s3.SetAreBrowserAcceleratorKeysEnabled(cfg!(debug_assertions));
        }
        if let Ok(s4) = settings.cast::<ICoreWebView2Settings4>() {
            let _ = s4.SetIsGeneralAutofillEnabled(false); // 表单自动填充
        }
        if let Ok(s5) = settings.cast::<ICoreWebView2Settings5>() {
            let _ = s5.SetIsPinchZoomEnabled(false); // 触控板捏合缩放
        }
        if let Ok(s6) = settings.cast::<ICoreWebView2Settings6>() {
            let _ = s6.SetIsSwipeNavigationEnabled(false); // 滑动前进/后退
        }
    }
}

/// 退出清理只执行一次:托盘退出后 app.exit 还会再触发 ExitRequested,
/// 重复执行会把停止脚本跑两遍并额外阻塞退出。
static EXIT_CLEANUP_DONE: AtomicBool = AtomicBool::new(false);

/// 退出前停掉所有运行中的进程树(同步:原子调用内核 TerminateJobObject)
fn stop_all_sync(app: &AppHandle) {
    if EXIT_CLEANUP_DONE.swap(true, Ordering::SeqCst) {
        return;
    }
    app.state::<mcp_control::McpControl>().shutdown();
    let registry = app.state::<ProcessRegistry>();
    let (jobs, stop_cmds): (
        Vec<Arc<JobObject>>,
        Vec<(String, String, String, HashMap<String, String>)>,
    ) = {
        let _launch = registry.2.lock().unwrap();
        let guard = registry.0.lock().unwrap();
        let jobs = guard.values().map(|p| {
            p.alerts.lock().unwrap().stop();
            p.job.clone()
        }).collect();
        let stop_cmds = guard
            .values()
            .filter(|p| !p.stop_cmd.trim().is_empty() && p.stop_state.load(Ordering::Acquire) == STOP_IDLE)
            .map(|p| (p.stop_cmd.clone(), p.shell.clone(), p.cwd.clone(), p.env.clone()))
            .collect();
        (jobs, stop_cmds)
    };

    // 退出前若有配置 stop_cmd 的进程, 先同步触发析构。
    // 每条脚本最多等 3 秒,总预算 6 秒;超时直接杀掉,不能因为停止脚本卡住而让应用无法退出。
    let overall_deadline = std::time::Instant::now() + Duration::from_secs(6);
    for (stop_cmd, shell, cwd, env) in stop_cmds {
        let remaining = overall_deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        let budget = remaining.min(Duration::from_secs(3));
        let mut c = if shell.eq_ignore_ascii_case("powershell") {
            let mut sc = StdCommand::new("powershell");
            sc.args(["-NoLogo", "-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &stop_cmd]);
            sc
        } else {
            let mut sc = StdCommand::new("cmd");
            sc.args(["/C", &stop_cmd]);
            sc
        };
        c.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED_FLAG);
        if !cwd.is_empty() {
            let p = Path::new(&cwd);
            if p.is_dir() {
                c.current_dir(p);
            }
        }
        for (k, v) in env {
            c.env(k, v);
        }
        if let Ok(mut child) = c.spawn() {
            // 停止脚本自身也放进独立 Job:超时后能连同它派生的子进程一起回收
            let stop_job = JobObject::create_with_kill_on_close().ok();
            let mut managed = false;
            // std::process::Child::id() 直接返回 u32(不同于 tokio 的 Option)
            let pid = child.id();
            if let Some(ref job) = stop_job {
                managed = job.assign_process(pid).is_ok();
            }
            let ready = resume_process_threads(pid).is_ok();
            if !ready {
                let _ = child.kill();
                let _ = child.wait();
                continue;
            }
            let deadline = std::time::Instant::now() + budget;
            loop {
                match child.try_wait() {
                    Ok(Some(_)) => break,
                    Ok(None) if std::time::Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    _ => {
                        if managed {
                            if let Some(ref job) = stop_job {
                                let _ = job.terminate(1);
                            }
                        }
                        let _ = child.kill();
                        let _ = child.wait();
                        break;
                    }
                }
            }
        }
    }

    for job in jobs {
        let _ = job.terminate(1);
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // 单实例:二次启动时唤起已有窗口(M2)
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main(app);
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(ProcessRegistry::default())
        .manage(mcp_control::McpControl::load())
        .manage(mcp_logs::LogHistory::default())
        .invoke_handler(tauri::generate_handler![
            load_config,
            save_config,
            mcp_status,
            mcp_set_enabled,
            mcp_set_allow_all,
            mcp_set_grants,
            mcp_set_command_allowed,
            export_config,
            import_config,
            start_process,
            stop_process,
            stop_all_processes,
            list_running,
            open_terminal,
            open_dir_in_explorer,
            open_browser,
            list_fonts,
            send_input,
            get_running_ports,
            inspect_port,
            kill_port_process
        ])
        .setup(|app| {
            // 品牌图标: 显式从打包内联资源解码 PNG, 规避 Windows 开发环境 PE 资源表查询失败导致 None
            let app_icon = tauri::image::Image::from_bytes(include_bytes!("../icons/128x128.png"))
                .ok()
                .or_else(|| app.default_window_icon().cloned());
            let tray_icon = tauri::image::Image::from_bytes(include_bytes!("../icons/32x32.png"))
                .ok()
                .or_else(|| app_icon.clone());

            // 去浏览器味(Windows:直调 WebView2 Settings)并显式设置窗口与任务栏图标
            if let Some(main) = app.get_webview_window("main") {
                #[cfg(windows)]
                let _ = main.with_webview(harden_webview);
                if let Some(ref icon) = app_icon {
                    let _ = main.set_icon(icon.clone());
                }
                let _ = &main;
            }

            // 系统托盘:左键唤起主窗口,菜单提供显示/完全退出
            let show = MenuItem::with_id(app, "show", "显示 XON", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "完全退出", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &quit])?;
            let mut tray = TrayIconBuilder::with_id("xon-tray")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .tooltip("XON")
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => show_main(app),
                    "quit" => {
                        stop_all_sync(app);
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        show_main(tray.app_handle());
                    }
                });
            if let Some(ref icon) = tray_icon {
                tray = tray.icon(icon.clone());
            }
            tray.build(app)?;
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                handle.state::<mcp_control::McpControl>().restore(&handle);
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            // 关闭行为:最小化到托盘(默认)或完全退出
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" && current_close_action() != "exit" {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            if let tauri::RunEvent::ExitRequested { .. } = event {
                stop_all_sync(app);
            }
        });
}
