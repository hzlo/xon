use std::{
    io::Write,
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

use hmac::{Hmac, Mac};
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

type HmacSha256 = Hmac<Sha256>;

const RFC3986_SET: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'!')
    .add(b'"')
    .add(b'#')
    .add(b'$')
    .add(b'%')
    .add(b'&')
    .add(b'\'')
    .add(b'(')
    .add(b')')
    .add(b'*')
    .add(b'+')
    .add(b',')
    .add(b'/')
    .add(b':')
    .add(b';')
    .add(b'<')
    .add(b'=')
    .add(b'>')
    .add(b'?')
    .add(b'@')
    .add(b'[')
    .add(b'\\')
    .add(b']')
    .add(b'^')
    .add(b'`')
    .add(b'{')
    .add(b'|')
    .add(b'}');

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranslateConfig {
    #[serde(default = "default_enabled_engines")]
    pub enabled_engines: Vec<String>,
    #[serde(default = "default_engine")]
    pub default_engine: String,
    #[serde(default = "default_target_lang")]
    pub target_lang: String,
    #[serde(default = "default_true")]
    pub auto_translate: bool,
    #[serde(default)]
    pub strip_newlines: bool,
    #[serde(default)]
    pub ali_access_key_id: String,
    #[serde(default)]
    pub ali_access_key_secret: String,
    #[serde(default)]
    pub openai_base_url: String,
    #[serde(default)]
    pub openai_api_key: String,
    #[serde(default)]
    pub openai_model: String,
}

fn default_enabled_engines() -> Vec<String> {
    vec!["google".into(), "ali".into(), "openai".into()]
}

fn default_engine() -> String {
    "google".into()
}

fn default_target_lang() -> String {
    "zh-CN".into()
}

fn default_true() -> bool {
    true
}

impl Default for TranslateConfig {
    fn default() -> Self {
        Self {
            enabled_engines: default_enabled_engines(),
            default_engine: default_engine(),
            target_lang: default_target_lang(),
            auto_translate: true,
            strip_newlines: false,
            ali_access_key_id: String::new(),
            ali_access_key_secret: String::new(),
            openai_base_url: String::new(),
            openai_api_key: String::new(),
            openai_model: String::new(),
        }
    }
}

pub const ALL_ENGINES: &[(&str, &str)] = &[
    ("google", "谷歌翻译"),
    ("ali", "阿里翻译"),
    ("openai", "AI / OpenAI"),
];

pub const LANG_OPTIONS: &[(&str, &str)] = &[
    ("auto", "自动检测"),
    ("zh-CN", "中文-简"),
    ("zh-TW", "中文-繁"),
    ("en", "英语"),
    ("ja", "日语"),
    ("ko", "韩语"),
    ("fr", "法语"),
    ("de", "德语"),
    ("ru", "俄语"),
];

pub fn engine_label(id: &str) -> &'static str {
    ALL_ENGINES
        .iter()
        .find(|(k, _)| *k == id)
        .map(|(_, v)| *v)
        .unwrap_or("翻译")
}

pub fn lang_label(code: &str) -> &'static str {
    LANG_OPTIONS
        .iter()
        .find(|(k, _)| *k == code)
        .map(|(_, v)| *v)
        .unwrap_or("自动")
}

pub fn translate_text(
    cfg: &TranslateConfig,
    engine: &str,
    source_text: &str,
    source_lang: &str,
    target_lang: &str,
) -> Result<String, String> {
    let text = if cfg.strip_newlines {
        source_text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        source_text.trim().to_string()
    };
    if text.is_empty() {
        return Ok(String::new());
    }
    let resolved_target = if source_lang == "auto" && target_lang == "zh-CN" && is_mostly_chinese(&text) {
        "en"
    } else {
        target_lang
    };

    match engine {
        "google" => translate_google(&text, source_lang, resolved_target),
        "ali" => translate_ali(cfg, &text, source_lang, resolved_target),
        "openai" => translate_openai(cfg, &text, resolved_target),
        other => Err(format!("暂不支持的翻译引擎: {other}")),
    }
}

pub fn is_mostly_chinese(text: &str) -> bool {
    let mut cjk = 0usize;
    let mut alpha = 0usize;
    for ch in text.chars() {
        if ('\u{4E00}'..='\u{9FFF}').contains(&ch) {
            cjk += 1;
        } else if ch.is_ascii_alphabetic() {
            alpha += 1;
        }
    }
    cjk > 0 && cjk >= alpha / 2
}

fn hidden_curl() -> Command {
    let mut cmd = Command::new("curl.exe");
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

fn has_env_proxy() -> bool {
    ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy", "HTTP_PROXY", "http_proxy"]
        .iter()
        .any(|k| std::env::var(k).ok().is_some_and(|v| !v.trim().is_empty()))
}

fn is_local_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.contains("://localhost")
        || lower.contains("://127.0.0.1")
        || lower.contains("://[::1]")
        || lower.contains("://192.168.")
        || lower.contains("://10.")
}

fn parse_win_proxy_server(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let picked = if s.contains('=') {
        let mut https_val = None;
        let mut http_val = None;
        let mut socks_val = None;
        for part in s.split(';') {
            let p = part.trim();
            if let Some((k, v)) = p.split_once('=') {
                let kl = k.trim().to_ascii_lowercase();
                let vt = v.trim();
                if vt.is_empty() {
                    continue;
                }
                match kl.as_str() {
                    "https" => https_val = Some(vt.to_string()),
                    "http" => http_val = Some(vt.to_string()),
                    "socks" => socks_val = Some(format!("socks5://{vt}")),
                    _ => {}
                }
            }
        }
        https_val.or(http_val).or(socks_val)?
    } else {
        s.to_string()
    };
    if picked.contains("://") {
        Some(picked)
    } else {
        Some(format!("http://{picked}"))
    }
}

/// 读取 Windows 系统代理（`HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings`），
/// 解决 `curl.exe` 默认不读 WinINet 系统代理的问题。
fn detect_system_proxy(url: &str) -> Option<String> {
    if has_env_proxy() || is_local_url(url) {
        return None;
    }
    #[cfg(windows)]
    {
        let mut cmd = Command::new("reg.exe");
        cmd.creation_flags(CREATE_NO_WINDOW).args([
            "query",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings",
        ]);
        let output = cmd.stdout(Stdio::piped()).stderr(Stdio::null()).output().ok()?;
        if !output.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let mut enabled = false;
        let mut server = String::new();
        for line in text.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("ProxyEnable") {
                let val = rest.split_whitespace().last().unwrap_or_default();
                enabled = val == "0x1" || val == "1";
            } else if let Some(rest) = trimmed.strip_prefix("ProxyServer") {
                // 格式: ProxyServer    REG_SZ    127.0.0.1:7897
                let mut parts = rest.split_whitespace();
                let _reg_type = parts.next();
                if let Some(addr) = parts.next() {
                    server = addr.to_string();
                }
            }
        }
        if enabled {
            return parse_win_proxy_server(&server);
        }
    }
    let _ = url;
    None
}

fn run_curl_get(url: &str, use_system_proxy: bool) -> Result<String, String> {
    let mut cmd = hidden_curl();
    if use_system_proxy {
        if let Some(proxy) = detect_system_proxy(url) {
            cmd.args(["-x", &proxy]);
        }
    }
    let output = cmd
        .args(["-fsSL", "--max-time", "12", "-A", "Mozilla/5.0", url])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("调用 curl.exe 失败: {e}"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if err.is_empty() {
            "网络请求失败，请检查网络或代理设置".into()
        } else {
            format!("请求失败: {err}")
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

fn run_curl_post(
    url: &str,
    headers: &[(&str, String)],
    body: &str,
    use_system_proxy: bool,
) -> Result<String, String> {
    let mut cmd = hidden_curl();
    if use_system_proxy {
        if let Some(proxy) = detect_system_proxy(url) {
            cmd.args(["-x", &proxy]);
        }
    }
    cmd.args(["-sS", "--max-time", "15", "-X", "POST", url]);
    for (k, v) in headers {
        cmd.arg("-H").arg(format!("{k}: {v}"));
    }
    cmd.args(["--data-binary", "@-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("启动 curl.exe 失败: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(body.as_bytes())
            .map_err(|e| format!("发送请求体失败: {e}"))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|e| format!("等待请求响应失败: {e}"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if err.is_empty() {
            "网络请求失败，请检查网络或代理".into()
        } else {
            format!("请求失败: {err}")
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

fn translate_google(text: &str, src: &str, dst: &str) -> Result<String, String> {
    let encoded = utf8_percent_encode(text, RFC3986_SET).to_string();
    // 优先使用 dict-chrome-ex 端点（不易触发 429），失败时依次回退 clients5 与 gtx
    let single_urls = [
        format!(
            "https://translate.googleapis.com/translate_a/single?client=dict-chrome-ex&sl={src}&tl={dst}&dt=t&q={encoded}"
        ),
        format!(
            "https://translate.googleapis.com/translate_a/single?client=gtx&sl={src}&tl={dst}&dt=t&q={encoded}"
        ),
    ];

    let mut last_err = String::new();
    for url in single_urls {
        match run_curl_get(&url, true) {
            Ok(raw) => {
                if let Some(out) = parse_google_single_response(&raw) {
                    return Ok(out);
                }
                if last_err.is_empty() {
                    last_err = "谷歌翻译返回格式异常".into();
                }
            }
            Err(e) => {
                if last_err.is_empty() {
                    last_err = e;
                }
            }
        }
    }

    let c5_url = format!(
        "https://clients5.google.com/translate_a/t?client=dict-chrome-ex&sl={src}&tl={dst}&q={encoded}"
    );
    match run_curl_get(&c5_url, true) {
        Ok(raw) => {
            if let Some(out) = parse_google_clients5_response(&raw) {
                return Ok(out);
            }
            if last_err.is_empty() {
                last_err = "谷歌翻译备用端点返回格式异常".into();
            }
        }
        Err(e) => {
            if last_err.is_empty() {
                last_err = e;
            }
        }
    }

    Err(format!(
        "谷歌翻译连接失败（已尝试自动读取系统代理与多端点）: {last_err}"
    ))
}

fn parse_google_single_response(raw: &str) -> Option<String> {
    let json: Value = serde_json::from_str(raw).ok()?;
    let arr = json.get(0)?.as_array()?;
    let mut out = String::new();
    for seg in arr {
        if let Some(s) = seg.get(0).and_then(Value::as_str) {
            out.push_str(s);
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

fn parse_google_clients5_response(raw: &str) -> Option<String> {
    let json: Value = serde_json::from_str(raw).ok()?;
    let arr = json.as_array()?;
    let mut out = String::new();
    for item in arr {
        if let Some(s) = item.as_str() {
            out.push_str(s);
        } else if let Some(s) = item.get(0).and_then(Value::as_str) {
            out.push_str(s);
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

fn map_ali_lang(code: &str) -> &'static str {
    match code {
        "auto" => "auto",
        "zh-CN" => "zh",
        "zh-TW" => "zh-tw",
        "en" => "en",
        "ja" => "ja",
        "ko" => "ko",
        "fr" => "fr",
        "de" => "de",
        "ru" => "ru",
        _ => "auto",
    }
}

fn translate_ali(
    cfg: &TranslateConfig,
    text: &str,
    src: &str,
    dst: &str,
) -> Result<String, String> {
    let ak = cfg.ali_access_key_id.trim();
    let sk = cfg.ali_access_key_secret.trim();
    if ak.is_empty() || sk.is_empty() {
        return Err("请先在翻译设置中填写阿里翻译 AccessKey ID 和 AccessKey Secret".into());
    }

    let host = "mt.cn-hangzhou.aliyuncs.com";
    let action = "TranslateGeneral";
    let version = "2018-10-12";
    let now_secs = unix_secs();
    let x_acs_date = format_iso8601_utc(now_secs);
    let nonce = format!("xon-{now_secs}-{}", std::process::id());

    let form_body = format!(
        "FormatType=text&Scene=general&SourceLanguage={}&TargetLanguage={}&SourceText={}",
        utf8_percent_encode(map_ali_lang(src), RFC3986_SET),
        utf8_percent_encode(map_ali_lang(dst), RFC3986_SET),
        utf8_percent_encode(text, RFC3986_SET),
    );
    let hashed_payload = sha256_hex(form_body.as_bytes());
    let content_type = "application/x-www-form-urlencoded";
    let signed_headers =
        "content-type;host;x-acs-action;x-acs-content-sha256;x-acs-date;x-acs-signature-nonce;x-acs-version";
    let canonical_headers = format!(
        "content-type:{content_type}\nhost:{host}\nx-acs-action:{action}\nx-acs-content-sha256:{hashed_payload}\nx-acs-date:{x_acs_date}\nx-acs-signature-nonce:{nonce}\nx-acs-version:{version}\n"
    );
    let canonical_request = format!(
        "POST\n/\n\n{canonical_headers}\n{signed_headers}\n{hashed_payload}"
    );
    let string_to_sign = format!(
        "ACS3-HMAC-SHA256\n{}",
        sha256_hex(canonical_request.as_bytes())
    );
    let signature = hmac_sha256_hex(sk.as_bytes(), string_to_sign.as_bytes());
    let authorization = format!(
        "ACS3-HMAC-SHA256 Credential={ak},SignedHeaders={signed_headers},Signature={signature}"
    );

    let headers = [
        ("content-type", content_type.to_string()),
        ("host", host.to_string()),
        ("x-acs-action", action.to_string()),
        ("x-acs-version", version.to_string()),
        ("x-acs-date", x_acs_date),
        ("x-acs-signature-nonce", nonce),
        ("x-acs-content-sha256", hashed_payload),
        ("Authorization", authorization),
    ];
    let resp = run_curl_post(&format!("https://{host}/"), &headers, &form_body, false)?;
    let json: Value =
        serde_json::from_str(&resp).map_err(|e| format!("解析阿里翻译响应失败: {e}"))?;
    if let Some(code) = json.get("Code").and_then(Value::as_str) {
        if code != "200" && !code.is_empty() {
            let msg = json
                .get("Message")
                .and_then(Value::as_str)
                .unwrap_or(code);
            return Err(format!("阿里翻译错误 ({code}): {msg}"));
        }
    }
    json.pointer("/Data/Translated")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .ok_or_else(|| {
            let msg = json
                .get("Message")
                .and_then(Value::as_str)
                .unwrap_or(&resp);
            format!("阿里翻译未返回译文: {msg}")
        })
}

fn translate_openai(cfg: &TranslateConfig, text: &str, dst: &str) -> Result<String, String> {
    let base = cfg.openai_base_url.trim().trim_end_matches('/');
    let api_key = cfg.openai_api_key.trim();
    let model = if cfg.openai_model.trim().is_empty() {
        "gpt-4o-mini"
    } else {
        cfg.openai_model.trim()
    };
    if base.is_empty() {
        return Err("请先在翻译设置中填写 OpenAI 兼容接口地址 (如 https://api.openai.com/v1)".into());
    }
    let url = if base.ends_with("/chat/completions") {
        base.to_string()
    } else {
        format!("{base}/chat/completions")
    };
    let target_name = lang_label(dst);
    let body = serde_json::json!({
        "model": model,
        "temperature": 0.2,
        "messages": [
            {
                "role": "system",
                "content": format!("你是一个专业翻译助手。将用户输入准确、自然地翻译为{target_name}，只输出译文，不要附加解释。")
            },
            {
                "role": "user",
                "content": text
            }
        ]
    })
    .to_string();

    let mut headers = vec![("Content-Type", "application/json".to_string())];
    if !api_key.is_empty() {
        headers.push(("Authorization", format!("Bearer {api_key}")));
    }
    let resp = run_curl_post(&url, &headers, &body, true)?;
    let json: Value =
        serde_json::from_str(&resp).map_err(|e| format!("解析 AI 接口响应失败: {e}"))?;
    if let Some(msg) = json.pointer("/error/message").and_then(Value::as_str) {
        return Err(format!("AI 接口错误: {msg}"));
    }
    json.pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_string())
        .ok_or_else(|| format!("AI 接口未返回译文: {resp}"))
}

fn sha256_hex(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

fn hmac_sha256_bytes(key: &[u8], msg: &[u8]) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(key).expect("hmac key");
    mac.update(msg);
    mac.finalize().into_bytes().to_vec()
}

fn hmac_sha256_hex(key: &[u8], msg: &[u8]) -> String {
    hex::encode(hmac_sha256_bytes(key, msg))
}

fn unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn format_iso8601_utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let h = rem / 3600;
    let min = (rem % 3600) / 60;
    let s = rem % 60;
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{min:02}:{s:02}Z")
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_google_response_variants() {
        let single = r#"[[["你好","hello",null,null,10]],null,"en"]"#;
        assert_eq!(parse_google_single_response(single).as_deref(), Some("你好"));
        let c5 = r#"[["你好","en"]]"#;
        assert_eq!(parse_google_clients5_response(c5).as_deref(), Some("你好"));
    }

    #[test]
    fn parses_windows_proxy_server_formats() {
        assert_eq!(
            parse_win_proxy_server("127.0.0.1:7897").as_deref(),
            Some("http://127.0.0.1:7897")
        );
        assert_eq!(
            parse_win_proxy_server("http=127.0.0.1:1080;https=127.0.0.1:1081").as_deref(),
            Some("http://127.0.0.1:1081")
        );
        assert_eq!(
            parse_win_proxy_server("socks=127.0.0.1:10808").as_deref(),
            Some("socks5://127.0.0.1:10808")
        );
        assert!(is_local_url("http://localhost:11434/v1/chat/completions"));
        assert!(!is_local_url("https://translate.googleapis.com/translate_a/single"));
    }

    #[test]
    fn detects_chinese_and_formats_utc() {
        assert!(is_mostly_chinese("你好世界"));
        assert!(!is_mostly_chinese("hello world"));
        assert_eq!(format_iso8601_utc(0), "1970-01-01T00:00:00Z");
    }
}
