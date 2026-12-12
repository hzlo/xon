use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::Duration,
};

use serde_json::Value;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub const GITHUB_RELEASES_LATEST_URL: &str =
    "https://api.github.com/repos/hzlo/xon/releases/latest";
pub const GITHUB_RELEASES_PAGE_URL: &str = "https://github.com/hzlo/xon/releases";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub tag: String,
    pub version: String,
    pub body: String,
    pub html_url: String,
    pub exe_url: Option<String>,
    pub exe_size: u64,
    pub zip_url: Option<String>,
    pub zip_size: u64,
}

#[derive(Clone, Debug)]
pub struct PreparedUpdate {
    pub script_path: PathBuf,
}

pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let clean = raw.trim().trim_start_matches(['v', 'V']);
    let core = clean.split(['-', '+']).next().unwrap_or(clean);
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(latest: &str, current: &str) -> bool {
    match (parse_semver(latest), parse_semver(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

fn hidden_command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

pub fn fetch_latest_release() -> Result<ReleaseInfo, String> {
    let body = fetch_url_text(GITHUB_RELEASES_LATEST_URL)?;
    let json: Value =
        serde_json::from_str(&body).map_err(|e| format!("解析 GitHub Release 响应失败: {e}"))?;

    let tag = json
        .get("tag_name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    if tag.is_empty() {
        return Err("未在 GitHub Release 中找到 tag_name".into());
    }

    let version = tag.trim_start_matches(['v', 'V']).to_string();
    let release_body = json
        .get("body")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    let html_url = json
        .get("html_url")
        .and_then(Value::as_str)
        .unwrap_or(GITHUB_RELEASES_PAGE_URL)
        .to_string();

    let mut exe_url = None;
    let mut exe_size = 0u64;
    let mut zip_url = None;
    let mut zip_size = 0u64;

    if let Some(assets) = json.get("assets").and_then(Value::as_array) {
        for asset in assets {
            let name = asset
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let dl = asset
                .get("browser_download_url")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            let sz = asset.get("size").and_then(Value::as_u64).unwrap_or(0);
            if name.eq_ignore_ascii_case("xon-windows-x64.exe") {
                exe_url = dl;
                exe_size = sz;
            } else if name.eq_ignore_ascii_case("xon-portable-windows-x64.zip") {
                zip_url = dl;
                zip_size = sz;
            }
        }
    }

    Ok(ReleaseInfo {
        tag,
        version,
        body: release_body,
        html_url,
        exe_url,
        exe_size,
        zip_url,
        zip_size,
    })
}

pub fn check_latest_release(current_version: &str) -> Result<Option<ReleaseInfo>, String> {
    let info = fetch_latest_release()?;
    if is_newer_version(&info.version, current_version) {
        Ok(Some(info))
    } else {
        Ok(None)
    }
}

pub fn download_and_prepare_update<F>(
    release: &ReleaseInfo,
    on_progress: F,
) -> Result<PreparedUpdate, String>
where
    F: Fn(u64, u64) + Send,
{
    let current_exe =
        std::env::current_exe().map_err(|e| format!("无法获取当前程序路径: {e}"))?;
    let exe_dir = current_exe
        .parent()
        .ok_or_else(|| "无法确定程序所在目录".to_string())?;
    let has_sibling_mcp = exe_dir.join("xon-mcp.exe").exists();

    let (dl_url, expected_size, is_zip) = if has_sibling_mcp && release.zip_url.is_some() {
        (
            release.zip_url.as_deref().unwrap_or_default(),
            release.zip_size,
            true,
        )
    } else if let Some(url) = release.exe_url.as_deref() {
        (url, release.exe_size, false)
    } else if let Some(url) = release.zip_url.as_deref() {
        (url, release.zip_size, true)
    } else {
        return Err("当前 Release 未附带 Windows 更新包，请前往 GitHub 手动下载".into());
    };

    let stage_dir = std::env::temp_dir().join(format!("xon_update_{}", std::process::id()));
    if stage_dir.exists() {
        let _ = fs::remove_dir_all(&stage_dir);
    }
    fs::create_dir_all(&stage_dir).map_err(|e| format!("创建临时更新目录失败: {e}"))?;

    let artifact_name = if is_zip {
        "xon-update.zip"
    } else {
        "xon-update.exe"
    };
    let artifact_path = stage_dir.join(artifact_name);

    download_file_with_progress(dl_url, &artifact_path, expected_size, &on_progress)?;

    let script_path = stage_dir.join("apply_update.ps1");
    let script_body = build_apply_script(
        std::process::id(),
        &current_exe,
        exe_dir,
        &stage_dir,
        &artifact_path,
        is_zip,
    );
    fs::write(&script_path, script_body)
        .map_err(|e| format!("写入更新脚本失败: {e}"))?;

    Ok(PreparedUpdate { script_path })
}

pub fn launch_prepared_update(prepared: &PreparedUpdate) -> Result<(), String> {
    let mut cmd = hidden_command("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-ExecutionPolicy",
        "Bypass",
        "-File",
        &prepared.script_path.to_string_lossy(),
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null());

    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("启动更新替换进程失败: {e}"))
}

fn fetch_url_text(url: &str) -> Result<String, String> {
    if let Ok(out) = hidden_command("curl.exe")
        .args([
            "-fsSL",
            "--connect-timeout",
            "10",
            "--max-time",
            "25",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            "User-Agent: xon-updater",
            url,
        ])
        .output()
    {
        if out.status.success() {
            return String::from_utf8(out.stdout)
                .map_err(|e| format!("响应编码无效: {e}"));
        }
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if !err.is_empty() {
            return Err(format!("请求 GitHub 失败: {err}"));
        }
    }

    let ps_cmd = format!(
        "[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; \
         (Invoke-WebRequest -UseBasicParsing -Uri '{}' -Headers @{{'User-Agent'='xon-updater'; 'Accept'='application/vnd.github+json'}} -TimeoutSec 25).Content",
        url.replace('\'', "''")
    );
    let out = hidden_command("powershell.exe")
        .args(["-NoProfile", "-Command", &ps_cmd])
        .output()
        .map_err(|e| format!("请求 GitHub 失败: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            "请求 GitHub 超时或网络不可达".into()
        } else {
            format!("请求 GitHub 失败: {err}")
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn download_file_with_progress<F>(
    url: &str,
    dest: &Path,
    expected_size: u64,
    on_progress: &F,
) -> Result<(), String>
where
    F: Fn(u64, u64),
{
    let dest_str = dest.to_string_lossy().to_string();
    let mut child = hidden_command("curl.exe")
        .args([
            "-fSL",
            "--connect-timeout",
            "15",
            "-A",
            "xon-updater",
            "-o",
            &dest_str,
            url,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("启动下载失败: {e}"))?;

    on_progress(0, expected_size);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let downloaded = fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
                on_progress(downloaded, expected_size.max(downloaded));
                if status.success() && downloaded > 0 {
                    return Ok(());
                }
                let mut err_buf = String::new();
                if let Some(mut se) = child.stderr.take() {
                    let _ = std::io::Read::read_to_string(&mut se, &mut err_buf);
                }
                let detail = err_buf.trim();
                return Err(if detail.is_empty() {
                    format!("下载更新包失败 (退出码 {:?})", status.code())
                } else {
                    format!("下载更新包失败: {detail}")
                });
            }
            Ok(None) => {
                let downloaded = fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
                on_progress(downloaded, expected_size);
                thread::sleep(Duration::from_millis(120));
            }
            Err(e) => {
                let _ = child.kill();
                return Err(format!("轮询下载状态失败: {e}"));
            }
        }
    }
}

fn ps_escape(path: &Path) -> String {
    path.to_string_lossy().replace('\'', "''")
}

fn build_apply_script(
    pid: u32,
    current_exe: &Path,
    exe_dir: &Path,
    stage_dir: &Path,
    artifact_path: &Path,
    is_zip: bool,
) -> String {
    let cur_s = ps_escape(current_exe);
    let dir_s = ps_escape(exe_dir);
    let stage_s = ps_escape(stage_dir);
    let art_s = ps_escape(artifact_path);

    if is_zip {
        format!(
            "$ErrorActionPreference = 'Stop'\n\
             $targetPid = {pid}\n\
             for ($i = 0; $i -lt 80; $i++) {{\n\
               if (-not (Get-Process -Id $targetPid -ErrorAction SilentlyContinue)) {{ break }}\n\
               Start-Sleep -Milliseconds 150\n\
             }}\n\
             $extractDir = Join-Path '{stage_s}' 'extracted'\n\
             Expand-Archive -LiteralPath '{art_s}' -DestinationPath $extractDir -Force\n\
             $newGui = Join-Path $extractDir 'xon.exe'\n\
             if (-not (Test-Path $newGui)) {{ $newGui = Join-Path $extractDir 'xon-gpui.exe' }}\n\
             $newMcp = Join-Path $extractDir 'xon-mcp.exe'\n\
             for ($i = 0; $i -lt 20; $i++) {{\n\
               try {{\n\
                 if (Test-Path $newGui) {{ Copy-Item -LiteralPath $newGui -Destination '{cur_s}' -Force }}\n\
                 if (Test-Path $newMcp) {{ Copy-Item -LiteralPath $newMcp -Destination (Join-Path '{dir_s}' 'xon-mcp.exe') -Force }}\n\
                 break\n\
               }} catch {{ Start-Sleep -Milliseconds 200 }}\n\
             }}\n\
             Start-Process -FilePath '{cur_s}'\n\
             Start-Sleep -Seconds 2\n\
             Remove-Item -LiteralPath '{stage_s}' -Recurse -Force -ErrorAction SilentlyContinue\n"
        )
    } else {
        format!(
            "$ErrorActionPreference = 'Stop'\n\
             $targetPid = {pid}\n\
             for ($i = 0; $i -lt 80; $i++) {{\n\
               if (-not (Get-Process -Id $targetPid -ErrorAction SilentlyContinue)) {{ break }}\n\
               Start-Sleep -Milliseconds 150\n\
             }}\n\
             for ($i = 0; $i -lt 20; $i++) {{\n\
               try {{\n\
                 Copy-Item -LiteralPath '{art_s}' -Destination '{cur_s}' -Force\n\
                 break\n\
               }} catch {{ Start-Sleep -Milliseconds 200 }}\n\
             }}\n\
             Start-Process -FilePath '{cur_s}'\n\
             Start-Sleep -Seconds 2\n\
             Remove-Item -LiteralPath '{stage_s}' -Recurse -Force -ErrorAction SilentlyContinue\n"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{is_newer_version, parse_semver};

    #[test]
    fn compares_semver_versions_correctly() {
        assert_eq!(parse_semver("v0.2.1"), Some((0, 2, 1)));
        assert_eq!(parse_semver("0.2.0-beta.1"), Some((0, 2, 0)));
        assert!(is_newer_version("v0.2.1", "0.2.0"));
        assert!(is_newer_version("1.0.0", "0.9.9"));
        assert!(!is_newer_version("v0.2.0", "0.2.0"));
        assert!(!is_newer_version("0.1.9", "0.2.0"));
    }
}
