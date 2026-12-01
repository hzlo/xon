use crate::mcp_wire::{Reply, Request};
use serde::Serialize;
use std::{
    future::Future,
    io::{self, Write},
    mem::size_of,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::windows::named_pipe::{ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions},
    sync::Semaphore,
    time::timeout,
};
use windows::{
    core::{PCWSTR, PWSTR},
    Win32::{
        Foundation::{
            LocalFree, ERROR_BROKEN_PIPE, ERROR_INSUFFICIENT_BUFFER, ERROR_NO_DATA,
            ERROR_PIPE_BUSY, ERROR_PIPE_NOT_CONNECTED, HANDLE, HLOCAL,
        },
        Security::{
            Authorization::{
                ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
                GetSecurityInfo, SDDL_REVISION_1, SE_KERNEL_OBJECT,
            },
            GetTokenInformation, TokenUser, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
            PSID, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
        },
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    },
};

const REQUEST_MAX: usize = 64 * 1024;
const REPLY_MAX: usize = 8 * 1024 * 1024;
const MAX_IN_FLIGHT: usize = 8;
const IO_TIMEOUT: Duration = Duration::from_secs(5);
const CALL_TIMEOUT: Duration = Duration::from_secs(30);

pub struct Server {
    endpoint: Endpoint,
    listener: NamedPipeServer,
}

/// 在启用了 I/O 和 timer 的 Tokio 上下文创建首个实例；创建失败不降级。
pub fn open_server() -> Result<Server, String> {
    let endpoint = Endpoint::current()?;
    let listener = endpoint.create(true).map_err(|err| {
        format!("Cannot open the XON MCP pipe (it may already be open or draining): {err}")
    })?;
    Ok(Server { endpoint, listener })
}

impl Server {
    /// abort 本监听任务不会取消已经交给独立任务的连接或业务请求。
    pub async fn serve<H, F>(self, handler: H) -> Result<(), String>
    where
        H: Fn(Request) -> F + Send + Sync + 'static,
        F: Future<Output = Reply> + Send + 'static,
    {
        let Self { endpoint, mut listener } = self;
        let handler = Arc::new(handler);
        let slots = Arc::new(Semaphore::new(MAX_IN_FLIGHT));
        loop {
            let permit = slots
                .clone()
                .acquire_owned()
                .await
                .map_err(|err| err.to_string())?;
            if let Err(err) = listener.connect().await {
                // 客户端可能在 accept 被轮询前就关闭；复用此实例继续监听。
                let code = err.raw_os_error();
                if code == Some(ERROR_NO_DATA.0 as i32) || code == Some(ERROR_BROKEN_PIPE.0 as i32) {
                    match listener.disconnect() {
                        Ok(()) => continue,
                        Err(err) if err.raw_os_error() == Some(ERROR_PIPE_NOT_CONNECTED.0 as i32) => {
                            continue;
                        }
                        Err(err) => return Err(format!("Cannot reset the XON MCP pipe: {err}")),
                    }
                }
                return Err(format!("Cannot accept an XON MCP connection: {err}"));
            }

            // accept 完成到 spawn 之间没有 await；换监听实例失败也不丢掉已接收连接。
            let handler = Arc::clone(&handler);
            let next_listener = endpoint.create(false);
            drop(tokio::spawn(async move {
                let _permit = permit;
                serve_one(listener, handler).await;
            }));
            listener = next_listener.map_err(|err| format!("Cannot renew the XON MCP listener: {err}"))?;
        }
    }
}

async fn serve_one<H, F>(mut pipe: NamedPipeServer, handler: Arc<H>)
where
    H: Fn(Request) -> F,
    F: Future<Output = Reply>,
{
    let reply = match timeout(IO_TIMEOUT, read_frame(&mut pipe, REQUEST_MAX)).await {
        Ok(Ok(bytes)) => match serde_json::from_slice::<Request>(&bytes) {
            Ok(request) => handler(request).await,
            Err(_) => Err("Invalid XON MCP request".into()),
        },
        Ok(Err(err)) => Err(format!("Cannot read the XON MCP request: {err}")),
        Err(_) => Err("Timed out reading the XON MCP request".into()),
    };
    let bytes = match encode(&reply, REPLY_MAX) {
        Ok(bytes) => bytes,
        Err(_) => match encode(&Reply::Err("XON MCP reply exceeds the 8 MiB limit".into()), REPLY_MAX) {
            Ok(bytes) => bytes,
            Err(_) => return,
        },
    };
    if let Ok(Ok(())) = timeout(IO_TIMEOUT, write_frame(&mut pipe, &bytes)).await {
        // 客户端读取完整回复后关闭；在关闭前保留实例，避免丢弃未读的尾部。
        let _ = timeout(IO_TIMEOUT, pipe.read(&mut [0_u8; 1])).await;
    }
}

/// 只连接及发送一次。若写入后失联，不假定 Start/Stop 未执行，也不重试。
#[allow(dead_code)] // 由独立桥接程序使用。
pub async fn call(request: Request) -> Reply {
    let mutating = matches!(&request, Request::Start { .. } | Request::Stop { .. });
    let endpoint = Endpoint::current()?;
    let bytes = encode(&request, REQUEST_MAX).map_err(|err| format!("Cannot encode the XON MCP request: {err}"))?;
    // Tokio 默认使用 SECURITY_IDENTIFICATION，不允许管道服务端以客户端身份执行操作。
    let mut pipe = ClientOptions::new().open(&endpoint.name).map_err(|err| {
        if err.kind() == io::ErrorKind::NotFound {
            "XON is not running or MCP is disabled. Open XON and enable MCP.".to_owned()
        } else if err.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) {
            "The XON MCP pipe is busy or MCP has stopped accepting connections.".to_owned()
        } else {
            format!("Cannot connect to the XON MCP pipe: {err}")
        }
    })?;
    endpoint.verify_owner(&pipe)?;

    let after_send = |err: String| {
        if mutating {
            format!("{err}; the operation may already have executed. Check XON before trying again.")
        } else {
            err
        }
    };
    let received = timeout(CALL_TIMEOUT, async {
        write_frame(&mut pipe, &bytes).await?;
        read_frame(&mut pipe, REPLY_MAX).await
    })
    .await
    .map_err(|_| after_send("Timed out waiting for the XON MCP reply".into()))?
    .map_err(|err| after_send(format!("XON MCP pipe I/O failed: {err}")))?;
    serde_json::from_slice::<Reply>(&received)
        .map_err(|_| after_send("Invalid XON MCP reply".into()))?
}

struct Endpoint {
    name: String,
    sid: String,
}

impl Endpoint {
    fn current() -> Result<Self, String> {
        let sid = current_user_sid()?;
        Ok(Self { name: format!(r"\\.\pipe\xon-mcp-v1-{sid}"), sid })
    }

    fn create(&self, first: bool) -> io::Result<NamedPipeServer> {
        // DACL 仅授权当前 TokenUser；显式 owner 可供客户端在发送前核对。
        let sddl: Vec<u16> = format!("O:{}D:P(A;;GA;;;{})", self.sid, self.sid)
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut sd = PSECURITY_DESCRIPTOR::default();
        // SAFETY: 指针在调用期间有效，sddl 以 NUL 结尾；返回的描述符由 LocalFree 释放。
        unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl.as_ptr()), SDDL_REVISION_1, &mut sd, None,
        ) }
        .map_err(io::Error::other)?;
        let _sd = LocalAllocation(HLOCAL(sd.0));
        if sd.0.is_null() {
            return Err(io::Error::other("Windows returned no named-pipe security descriptor"));
        }
        let mut attrs = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: false.into(),
        };
        // SAFETY: attrs 及其描述符在同步 CreateNamedPipeW 返回前保持有效。
        unsafe {
            ServerOptions::new()
                .first_pipe_instance(first)
                .reject_remote_clients(true)
                .create_with_security_attributes_raw(&self.name, std::ptr::from_mut(&mut attrs).cast())
        }
    }

    fn verify_owner(&self, pipe: &NamedPipeClient) -> Result<(), String> {
        let mut owner = PSID::default();
        let mut sd = PSECURITY_DESCRIPTOR::default();
        // SAFETY: pipe 拥有有效句柄，输出指针有效；owner 指向随 sd 释放的内存。
        let status = unsafe {
            GetSecurityInfo(
                HANDLE(pipe.as_raw_handle()),
                SE_KERNEL_OBJECT,
                OWNER_SECURITY_INFORMATION,
                Some(&mut owner),
                None,
                None,
                None,
                Some(&mut sd),
            )
        };
        if status.0 != 0 {
            return Err(format!("Cannot verify the XON MCP pipe owner: {}", io::Error::from_raw_os_error(status.0 as i32)));
        }
        let _sd = LocalAllocation(HLOCAL(sd.0));
        if sid_string(owner)? != self.sid {
            return Err("The XON MCP pipe is not owned by the current Windows user".into());
        }
        Ok(())
    }
}

struct LocalAllocation(HLOCAL);

impl Drop for LocalAllocation {
    fn drop(&mut self) {
        // SAFETY: 此类型只包装 Win32 分配且必须由 LocalFree 释放的内存。
        unsafe { let _ = LocalFree(Some(self.0)); }
    }
}

fn current_user_sid() -> Result<String, String> {
    let mut token = HANDLE::default();
    // SAFETY: 使用当前进程的伪句柄，成功时返回一个需要关闭的 token 句柄。
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }
        .map_err(|err| format!("Cannot open the current Windows token: {err}"))?;
    // SAFETY: 现在由 OwnedHandle 独占 token 句柄的关闭责任。
    let _token = unsafe { OwnedHandle::from_raw_handle(token.0) };
    let mut size = 0;
    // SAFETY: 无缓冲的查询只写入所需大小。
    let probe = unsafe { GetTokenInformation(token, TokenUser, None, 0, &mut size) };
    if probe.as_ref().err().map(|err| err.code()) != Some(ERROR_INSUFFICIENT_BUFFER.to_hresult())
        || (size as usize) < size_of::<TOKEN_USER>()
    {
        return Err(format!("Cannot determine the size of the current Windows TokenUser: {probe:?}"));
    }
    // 按指针宽度分配，确保读取 TOKEN_USER 的对齐。
    let mut buffer = vec![0_usize; (size as usize).div_ceil(size_of::<usize>())];
    // SAFETY: buffer 的大小、对齐和生命周期满足 GetTokenInformation 和 TOKEN_USER 的要求。
    unsafe {
        GetTokenInformation(token, TokenUser, Some(buffer.as_mut_ptr().cast()), size, &mut size)
    }
    .map_err(|err| format!("Cannot read the current Windows TokenUser: {err}"))?;
    // SAFETY: 成功输出的 TOKEN_USER 及其 SID 在 buffer 生命周期内有效。
    let user = unsafe { &*buffer.as_ptr().cast::<TOKEN_USER>() };
    sid_string(user.User.Sid)
}

fn sid_string(sid: PSID) -> Result<String, String> {
    if sid.0.is_null() {
        return Err("A required Windows SID was not returned".into());
    }
    let mut text = PWSTR::null();
    // SAFETY: 两个调用方均持有含有效 SID 的 Win32 缓冲；返回的 NUL 字符串由 LocalFree 释放。
    unsafe { ConvertSidToStringSidW(sid, &mut text) }
        .map_err(|err| format!("Cannot format the Windows SID: {err}"))?;
    let _text = LocalAllocation(HLOCAL(text.0.cast()));
    unsafe { text.to_string() }.map_err(|err| format!("Invalid Windows SID text: {err}"))
}

// 每条连接仅交换一个请求和一个回复，帧为 u32 LE 长度 + UTF-8 JSON。
async fn read_frame<R: AsyncRead + Unpin>(reader: &mut R, max: usize) -> io::Result<Vec<u8>> {
    let mut head = [0_u8; 4];
    reader.read_exact(&mut head).await?;
    let len = u32::from_le_bytes(head) as usize;
    if len == 0 || len > max {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("invalid frame length (maximum {max} bytes)")));
    }
    let mut bytes = vec![0_u8; len];
    reader.read_exact(&mut bytes).await?;
    Ok(bytes)
}

async fn write_frame<W: AsyncWrite + Unpin>(writer: &mut W, bytes: &[u8]) -> io::Result<()> {
    writer.write_all(&(bytes.len() as u32).to_le_bytes()).await?;
    writer.write_all(bytes).await
}

fn encode<T: Serialize>(value: &T, max: usize) -> serde_json::Result<Vec<u8>> {
    struct BoundedBuffer(Vec<u8>, usize);
    impl Write for BoundedBuffer {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if bytes.len() > self.1 - self.0.len() {
                return Err(io::Error::other(format!("frame exceeds {} bytes", self.1)));
            }
            self.0.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut buf = BoundedBuffer(Vec::new(), max);
    serde_json::to_writer(&mut buf, value)?;
    Ok(buf.0)
}
