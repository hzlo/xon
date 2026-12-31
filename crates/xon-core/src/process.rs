use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::Path,
    process::Command as StdCommand,
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::{ChildStdin, Command},
    sync::{mpsc, Mutex as AsyncMutex},
    task::JoinSet,
    time::timeout,
};

use crate::{
    config::{now_ms, parse_dotenv},
    decoder::LineDecoder,
    error_alert::{ErrorAlert, ErrorAlerts},
    mcp_logs::LogHistory,
    model::{
        fingerprint, AppConfig, CommandErrorAlert, CoreEvent, LogChunk, ProcExit, RunIdentity,
        RunPortSummary, RunningInfo, StartInfo, StartRequest, Stream,
    },
    net_ports::{self, PortOccupant},
};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
const CREATE_SUSPENDED_FLAG: u32 = 0x0000_0004;

const LOG_FLUSH_MS: u64 = 50;
const LOG_CHANNEL_DEPTH: usize = 1024;
const LOG_BATCH_MAX: usize = 512;

const STOP_IDLE: u8 = 0;
const STOP_IN_PROGRESS: u8 = 1;
const STOP_DONE: u8 = 2;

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
    pub fn create_with_kill_on_close() -> Result<Self, String> {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::JobObjects::{
            CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };

        unsafe {
            let handle =
                CreateJobObjectW(None, None).map_err(|e| format!("创建 Job Object 失败: {e}"))?;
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

    pub fn terminate(&self, exit_code: u32) -> Result<(), String> {
        use windows::Win32::System::JobObjects::TerminateJobObject;
        unsafe {
            TerminateJobObject(self.handle, exit_code)
                .map_err(|e| format!("终止 Job Object 失败: {e}"))
        }
    }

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
                    return slice
                        .iter()
                        .filter_map(|&id| u32::try_from(id).ok())
                        .collect();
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

#[cfg(not(windows))]
pub struct JobObject;

#[cfg(not(windows))]
impl JobObject {
    pub fn create_with_kill_on_close() -> Result<Self, String> {
        Ok(Self)
    }
    pub fn assign_process(&self, _pid: u32) -> Result<(), String> {
        Ok(())
    }
    pub fn terminate(&self, _exit_code: u32) -> Result<(), String> {
        Ok(())
    }
    pub fn active_processes(&self) -> u32 {
        0
    }
    pub fn process_ids(&self) -> Vec<u32> {
        Vec::new()
    }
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

pub struct StopTarget {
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
            STOP_IN_PROGRESS,
            STOP_IDLE,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }
}

pub struct ProcessManager {
    processes: Mutex<HashMap<u32, RunningProc>>,
    seq: AtomicU64,
    launch_gate: Mutex<()>,
    exiting: AtomicBool,
    log_history: Arc<LogHistory>,
    events_tx: mpsc::UnboundedSender<CoreEvent>,
}

impl ProcessManager {
    pub fn new(events_tx: mpsc::UnboundedSender<CoreEvent>) -> Arc<Self> {
        Arc::new(Self {
            processes: Mutex::new(HashMap::new()),
            seq: AtomicU64::new(0),
            launch_gate: Mutex::new(()),
            exiting: AtomicBool::new(false),
            log_history: Arc::new(LogHistory::default()),
            events_tx,
        })
    }

    pub fn log_history(&self) -> &Arc<LogHistory> {
        &self.log_history
    }

    pub fn events_tx(&self) -> &mpsc::UnboundedSender<CoreEvent> {
        &self.events_tx
    }

    pub fn is_exiting(&self) -> bool {
        self.exiting.load(Ordering::SeqCst)
    }

    pub fn is_command_running(&self, project_id: &str, command_id: &str) -> Option<String> {
        let guard = self.processes.lock().unwrap();
        guard
            .values()
            .find(|p| p.identity.project_id == project_id && p.identity.command_id == command_id)
            .map(|p| p.run_id.clone())
    }

    pub fn resolve_run_identity(&self, run_id: &str) -> Option<(String, String, String)> {
        let guard = self.processes.lock().unwrap();
        guard
            .values()
            .find(|p| p.run_id == run_id)
            .map(|p| (p.identity.project_id.clone(), p.identity.command_id.clone(), p.run_id.clone()))
    }

    pub fn run_ids_matching(&self, mut pred: impl FnMut(&RunIdentity) -> bool) -> Vec<String> {
        let guard = self.processes.lock().unwrap();
        guard
            .values()
            .filter(|p| pred(&p.identity))
            .map(|p| p.run_id.clone())
            .collect()
    }

    pub fn start_process(self: &Arc<Self>, req: StartRequest) -> Result<StartInfo, String> {
        let identity = RunIdentity {
            fingerprint: fingerprint(&req),
            project_id: req.project_id.clone(),
            command_id: req.command_id.clone(),
        };

        #[cfg(windows)]
        let mut command = if req.shell.eq_ignore_ascii_case("powershell") {
            let mut c = Command::new("powershell");
            c.args([
                "-NoLogo",
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
            ])
            .raw_arg(&req.cmd);
            c
        } else {
            let mut c = Command::new("cmd");
            c.args(["/C"]).raw_arg(&req.cmd);
            c
        };

        #[cfg(not(windows))]
        let mut command = {
            let mut c = Command::new("sh");
            c.args(["-c", &req.cmd]);
            c
        };

        #[cfg(windows)]
        command.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED_FLAG);

        command
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());

        if !req.cwd.is_empty() {
            let cwd_path = Path::new(&req.cwd);
            if !cwd_path.is_dir() {
                return Err(format!("工作目录不存在或不是有效文件夹: {}", req.cwd));
            }
            command.current_dir(cwd_path);
        }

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

        command.env("FORCE_COLOR", "1");
        command.env("CLICOLOR_FORCE", "1");
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        command.env("SPRING_OUTPUT_ANSI_ENABLED", "ALWAYS");

        if req.load_dot_env && !req.cwd.is_empty() {
            let dotenv_path = Path::new(&req.cwd).join(".env");
            if let Ok(content) = std::fs::read_to_string(&dotenv_path) {
                for (k, v) in parse_dotenv(&content) {
                    command.env(k, v);
                }
            }
        }

        for (k, v) in &req.env {
            command.env(k, v);
        }

        let _launch = self.launch_gate.lock().unwrap();
        if self.exiting.load(Ordering::SeqCst) {
            return Err("XON 正在退出".into());
        }
        if self.processes.lock().unwrap().values().any(|p| {
            p.identity.project_id == identity.project_id
                && p.identity.command_id == identity.command_id
        }) {
            return Err("该命令已在运行".into());
        }

        let job = JobObject::create_with_kill_on_close()
            .map_err(|e| format!("初始化 Job Object 失败: {e}"))?;
        let mut child = command
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("启动失败: {e}"))?;
        let pid = child.id().ok_or("启动失败:未获得进程 ID")?;
        let started_at_ms = now_ms();
        let run_id = format!(
            "{}-{started_at_ms}-{}",
            std::process::id(),
            self.seq.fetch_add(1, Ordering::Relaxed)
        );

        job.assign_process(pid)?;
        #[cfg(windows)]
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
        self.processes.lock().unwrap().insert(pid, process);
        self.log_history
            .register(run_id.clone(), identity, command_name.clone());
        let _ = self.events_tx.send(CoreEvent::Started(info));

        let stdout = child.stdout.take().expect("stdout piped");
        let stderr = child.stderr.take().expect("stderr piped");
        let (tx, rx) = mpsc::channel::<(Stream, String, bool)>(LOG_CHANNEL_DEPTH);
        tokio::spawn(read_stream(stdout, Stream::Out, tx.clone()));
        tokio::spawn(read_stream(stderr, Stream::Err, tx.clone()));
        drop(tx);

        let mut log_task = tokio::spawn(batch_writer(
            self.events_tx.clone(),
            Arc::clone(&self.log_history),
            pid,
            run_id.clone(),
            command_name,
            alerts,
            rx,
        ));

        let mgr = Arc::clone(self);
        let exit_run_id = run_id.clone();
        tokio::spawn(async move {
            let code = child.wait().await.ok().and_then(|s| s.code());
            let _ = job_holder.terminate(1);
            let duration_ms = now_ms().saturating_sub(started_at_ms);
            if timeout(Duration::from_millis(500), &mut log_task)
                .await
                .is_err()
            {
                log_task.abort();
            }
            loop {
                let stopping = {
                    let mut processes = mgr.processes.lock().unwrap();
                    match processes.get(&pid).filter(|p| p.run_id == exit_run_id) {
                        Some(p) if p.stop_state.load(Ordering::Acquire) == STOP_IN_PROGRESS => true,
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
            mgr.log_history.finish(&exit_run_id);
            let _ = mgr.events_tx.send(CoreEvent::Exit(ProcExit {
                pid,
                run_id: exit_run_id,
                code,
                duration_ms,
            }));
        });

        Ok(StartInfo {
            pid,
            run_id,
            started_at_ms,
        })
    }

    pub async fn stop_process(&self, run_id: &str) -> Result<bool, String> {
        self.stop_process_filtered(run_id, |_| true).await
    }

    pub async fn stop_process_filtered(
        &self,
        run_id: &str,
        allowed: impl FnOnce(&RunIdentity) -> bool,
    ) -> Result<bool, String> {
        match self.prepare_stop(run_id, allowed)? {
            Some(target) => stop_process_core(target).await,
            None => Ok(false),
        }
    }

    pub async fn stop_and_wait_exit(
        &self,
        run_id: &str,
        allowed: impl FnOnce(&RunIdentity) -> bool,
    ) -> Result<bool, String> {
        let Some(target) = self.prepare_stop(run_id, allowed)? else {
            return Ok(false);
        };
        let stopped = stop_process_core(target).await?;
        if stopped {
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                let still_present = self
                    .processes
                    .lock()
                    .unwrap()
                    .values()
                    .any(|p| p.run_id == run_id);
                if !still_present || Instant::now() >= deadline {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
        Ok(stopped)
    }

    pub async fn stop_runs_batch(
        self: &Arc<Self>,
        run_ids: Vec<String>,
        allowed: Arc<dyn Fn(&RunIdentity) -> bool + Send + Sync>,
    ) -> Result<usize, String> {
        let mut set = JoinSet::new();
        for run_id in run_ids {
            let mgr = Arc::clone(self);
            let allowed = Arc::clone(&allowed);
            set.spawn(async move { mgr.stop_and_wait_exit(&run_id, |id| allowed(id)).await });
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

    fn prepare_stop(
        &self,
        run_id: &str,
        allowed: impl FnOnce(&RunIdentity) -> bool,
    ) -> Result<Option<StopTarget>, String> {
        let processes = self.processes.lock().unwrap();
        if self.exiting.load(Ordering::SeqCst) {
            return Err("XON 正在退出".into());
        }
        let Some(process) = processes.values().find(|p| p.run_id == run_id) else {
            return Ok(None);
        };
        if !allowed(&process.identity) {
            return Ok(None);
        }
        match process.stop_state.compare_exchange(
            STOP_IDLE,
            STOP_IN_PROGRESS,
            Ordering::AcqRel,
            Ordering::Acquire,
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

    pub async fn stop_all_processes(&self) -> Result<(), String> {
        let jobs: Vec<Arc<JobObject>> = {
            let guard = self.processes.lock().unwrap();
            guard
                .values()
                .map(|p| {
                    p.alerts.lock().unwrap().stop();
                    p.job.clone()
                })
                .collect()
        };
        for job in &jobs {
            let _ = job.terminate(1);
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if !jobs.iter().any(|j| j.active_processes() > 0) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Ok(())
    }

    pub fn shutdown_sync(&self) {
        let _launch = self.launch_gate.lock().unwrap();
        if self.exiting.swap(true, Ordering::SeqCst) {
            return;
        }
        let jobs: Vec<Arc<JobObject>> = {
            let mut guard = self.processes.lock().unwrap();
            guard.drain().map(|(_, p)| p.job).collect()
        };
        for job in &jobs {
            let _ = job.terminate(1);
        }
    }

    pub async fn send_input(&self, pid: u32, text: String) -> Result<(), String> {
        let stdin_holder = {
            let guard = self.processes.lock().unwrap();
            guard.get(&pid).map(|p| p.stdin.clone())
        }
        .ok_or_else(|| format!("进程 {pid} 未在运行"))?;
        send_input_to_holder(stdin_holder, text, format!("进程 {pid} 的标准输入已关闭")).await
    }

    pub async fn send_input_by_run_id(
        &self,
        run_id: &str,
        text: String,
        allowed: impl FnOnce(&RunIdentity) -> bool,
    ) -> Result<(), String> {
        let stdin_holder = {
            let guard = self.processes.lock().unwrap();
            guard
                .values()
                .find(|p| p.run_id == run_id)
                .filter(|p| allowed(&p.identity))
                .map(|p| p.stdin.clone())
        }
        .ok_or("未找到可写入的运行实例（可能已退出或未授权）")?;
        send_input_to_holder(stdin_holder, text, "该运行实例的标准输入已关闭".into()).await
    }

    pub fn sync_command_alerts(&self, config: &AppConfig) {
        let mut enabled_keys = HashSet::new();
        for p in crate::model::all_projects(config) {
            for c in &p.commands {
                if c.notify_on_error {
                    enabled_keys.insert((p.id.clone(), c.id.clone()));
                }
            }
        }

        let guard = self.processes.lock().unwrap();
        for process in guard.values() {
            let enabled = enabled_keys.contains(&(
                process.identity.project_id.clone(),
                process.identity.command_id.clone(),
            ));
            process.alerts.lock().unwrap().set_enabled(enabled);
        }
    }

    pub fn list_running(&self) -> Vec<RunningInfo> {
        self.list_running_filtered(|_| true)
    }

    pub fn list_running_filtered(&self, mut allowed: impl FnMut(&RunIdentity) -> bool) -> Vec<RunningInfo> {
        self.processes
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, p)| allowed(&p.identity))
            .map(|(pid, p)| p.info(*pid))
            .collect()
    }

    pub fn collect_running_ports(&self) -> Vec<RunPortSummary> {
        self.collect_running_ports_filtered(|_| true)
    }

    pub fn collect_running_metrics(
        &self,
        sampler: &mut crate::metrics::MetricsSampler,
    ) -> Vec<crate::model::RunResourceMetrics> {
        let entries: Vec<(String, Vec<u32>)> = {
            let guard = self.processes.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .iter()
                .map(|(&root_pid, p)| {
                    let mut pids = p.job.process_ids();
                    if !pids.contains(&root_pid) {
                        pids.push(root_pid);
                    }
                    (p.run_id.clone(), pids)
                })
                .collect()
        };
        if entries.is_empty() {
            return Vec::new();
        }
        sampler.sample_runs(&entries)
    }

    pub fn collect_running_ports_filtered(
        &self,
        mut allowed: impl FnMut(&RunIdentity) -> bool,
    ) -> Vec<RunPortSummary> {
        let entries: Vec<(u32, RunIdentity, String, String, Arc<JobObject>)> = {
            let guard = self.processes.lock().unwrap();
            guard
                .iter()
                .filter(|(_, p)| allowed(&p.identity))
                .map(|(&pid, p)| {
                    (
                        pid,
                        p.identity.clone(),
                        p.run_id.clone(),
                        p.command_name.clone(),
                        p.job.clone(),
                    )
                })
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

    fn managed_pid_maps(&self) -> (HashMap<u32, net_ports::ManagedMeta>, HashSet<u32>) {
        let entries: Vec<(u32, String, String, Arc<JobObject>)> = {
            let guard = self.processes.lock().unwrap();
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

    pub fn inspect_port(&self, port: u16) -> Result<Vec<PortOccupant>, String> {
        let (managed, _) = self.managed_pid_maps();
        net_ports::inspect_port(port, &managed)
    }

    pub fn kill_port_process(&self, port: u16, pid: u32) -> Result<(), String> {
        let (_, managed_pids) = self.managed_pid_maps();
        net_ports::kill_port_occupant(port, pid, &managed_pids)
    }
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

async fn run_stop_command(stop_cmd: &str, shell: &str, cwd: &str, env: &HashMap<String, String>) {
    #[cfg(windows)]
    let mut stop_command = if shell.eq_ignore_ascii_case("powershell") {
        let mut c = Command::new("powershell");
        c.args([
            "-NoLogo",
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
        ])
        .raw_arg(stop_cmd);
        c
    } else {
        let mut c = Command::new("cmd");
        c.args(["/C"]).raw_arg(stop_cmd);
        c
    };

    #[cfg(not(windows))]
    let mut stop_command = {
        let _ = shell;
        let mut c = Command::new("sh");
        c.args(["-c", stop_cmd]);
        c
    };

    #[cfg(windows)]
    stop_command.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED_FLAG);

    stop_command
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
    let job = JobObject::create_with_kill_on_close().ok();
    let mut managed = false;
    #[allow(unused_mut)]
    let mut ready = true;
    if let Some(pid) = child.id() {
        managed = match job {
            Some(ref job) => job.assign_process(pid).is_ok(),
            None => false,
        };
        #[cfg(windows)]
        {
            ready = resume_process_threads(pid).is_ok();
        }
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
        if managed {
            if let Some(ref job) = job {
                let _ = job.terminate(1);
            }
        }
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
}

async fn stop_process_core(target: StopTarget) -> Result<bool, String> {
    let job = &target.job;
    if !target.stop_cmd.trim().is_empty() {
        run_stop_command(&target.stop_cmd, &target.shell, &target.cwd, &target.env).await;
        let drain_deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < drain_deadline {
            if job.active_processes() == 0 {
                target.stop_state.store(STOP_DONE, Ordering::Release);
                return Ok(true);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    job.terminate(1)?;
    let deadline = Instant::now() + Duration::from_secs(3);
    while job.active_processes() > 0 {
        if Instant::now() >= deadline {
            return Err("终止请求已发送，但进程树尚未退出".into());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    target.stop_state.store(STOP_DONE, Ordering::Release);
    Ok(true)
}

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
                        return;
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

async fn batch_writer(
    events_tx: mpsc::UnboundedSender<CoreEvent>,
    log_history: Arc<LogHistory>,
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
            Ok(None) => break,
            Err(_) => {}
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
        flush_chunks(&events_tx, &log_history, pid, &run_id, &mut buf);
        if let Some((_generation, alert)) = alert {
            let _ = events_tx.send(CoreEvent::ErrorAlert(CommandErrorAlert {
                run_id: run_id.clone(),
                command_name: command_name.clone(),
                count: alert.count,
                summary: alert.summary,
            }));
        }
    }
}

fn flush_chunks(
    events_tx: &mpsc::UnboundedSender<CoreEvent>,
    log_history: &LogHistory,
    pid: u32,
    run_id: &str,
    buf: &mut Vec<(Stream, String, bool)>,
) {
    if buf.is_empty() {
        return;
    }
    let ts = now_ms();
    log_history.push(run_id, ts, buf);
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
        let _ = events_tx.send(CoreEvent::Log(LogChunk {
            pid,
            run_id: run_id.to_owned(),
            stream: stream.as_str(),
            ts,
            lines,
            replace_first,
        }));
    }
}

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
                            map.insert(entry[..pos].to_string(), entry[pos + 1..].to_string());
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

pub fn open_terminal(dir: &str) -> Result<(), String> {
    if dir.is_empty() || !Path::new(dir).is_dir() {
        return Err(format!("目录不存在:{dir}"));
    }
    #[cfg(windows)]
    {
        StdCommand::new("cmd")
            .args(["/K"])
            .current_dir(dir)
            .creation_flags(CREATE_NEW_CONSOLE)
            .spawn()
            .map_err(|e| format!("打开终端失败: {e}"))?;
    }
    #[cfg(not(windows))]
    {
        let _ = dir;
    }
    Ok(())
}

pub fn open_dir_in_explorer(dir: &str) -> Result<(), String> {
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

pub fn open_browser(url: &str) -> Result<(), String> {
    let lower = url.trim().to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return Err("只允许打开 http/https 链接".into());
    }
    #[cfg(windows)]
    {
        StdCommand::new("explorer.exe")
            .arg(url.trim())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(not(windows))]
    {
        StdCommand::new("xdg-open")
            .arg(url.trim())
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn list_fonts() -> Vec<String> {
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
                let elf = &*(lf as *const ENUMLOGFONTEXW);
                let face_name = String::from_utf16_lossy(
                    &elf.elfLogFont
                        .lfFaceName
                        .iter()
                        .take_while(|&&c| c != 0)
                        .copied()
                        .collect::<Vec<u16>>(),
                );
                let full_name = String::from_utf16_lossy(
                    &elf.elfFullName
                        .iter()
                        .take_while(|&&c| c != 0)
                        .copied()
                        .collect::<Vec<u16>>(),
                );
                let name = if face_name.chars().count() >= 31
                    && !full_name.is_empty()
                    && (full_name.starts_with(&face_name)
                        || full_name
                            .to_lowercase()
                            .starts_with(&face_name.to_lowercase()))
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
        set.into_iter().collect()
    }
    #[cfg(not(windows))]
    Vec::new()
}
