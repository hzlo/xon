//! 单个进程实例的日志错误提醒；调用方将两条输出流的行交给同一实例。

use std::{
    borrow::Cow,
    collections::{hash_map::DefaultHasher, HashMap},
    hash::{Hash, Hasher},
    time::{Duration, Instant},
};

const WINDOW: Duration = Duration::from_secs(60);
const MAX_TRACKED: usize = 256;
const MAX_LINE_BYTES: usize = 8 * 1024;
const MAX_SUMMARY_CHARS: usize = 160;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ErrorAlert {
    pub count: usize,
    pub summary: String,
}

#[derive(Default)]
pub(crate) struct ErrorAlerts {
    last_alert: Option<Instant>,
    pending: Option<ErrorAlert>,
    seen: HashMap<u64, Instant>,
}

impl ErrorAlerts {
    /// 输入一行日志。若已有汇总到期，优先发出旧汇总，新错误计入下一窗口。
    pub(crate) fn observe(&mut self, raw: &str, now: Instant) -> Option<ErrorAlert> {
        let (line, truncated) = clean_line(raw);
        let signal = log_signal(line.trim_start_matches('\u{feff}').trim());
        if !is_error(signal) {
            return None;
        }

        let due = self.take_due(now);
        let mut hash = DefaultHasher::new();
        signal.hash(&mut hash);
        let key = hash.finish();
        if !self.record(key, now) {
            return due;
        }

        if !self.cooling_down(now) {
            self.last_alert = Some(now);
            return Some(ErrorAlert {
                count: 1,
                summary: summarize(signal, truncated),
            });
        }
        if let Some(ref mut pending) = self.pending {
            pending.count += 1;
        } else {
            self.pending = Some(ErrorAlert {
                count: 1,
                summary: summarize(signal, truncated),
            });
        }
        due
    }

    /// 即使没有继续输出也可取到期汇总。下一窗口从实际取出时开始。
    pub(crate) fn take_due(&mut self, now: Instant) -> Option<ErrorAlert> {
        if self.cooling_down(now) {
            return None;
        }
        let alert = self.pending.take()?;
        self.last_alert = Some(now);
        Some(alert)
    }

    pub(crate) fn deadline(&self) -> Option<Instant> {
        self.pending.as_ref()?;
        self.last_alert?.checked_add(WINDOW)
    }

    fn cooling_down(&self, now: Instant) -> bool {
        self.last_alert
            .is_some_and(|last| now.saturating_duration_since(last) < WINDOW)
    }

    fn record(&mut self, key: u64, now: Instant) -> bool {
        if let Some(last) = self.seen.get_mut(&key) {
            let quiet = now.saturating_duration_since(*last) >= WINDOW;
            *last = now;
            return quiet;
        }
        if self.seen.len() == MAX_TRACKED {
            self.seen
                .retain(|_, last| now.saturating_duration_since(*last) < WINDOW);
            // 不驱逐仍活跃的指纹，否则持续刷屏的错误可能被误判为新错误。
            if self.seen.len() == MAX_TRACKED {
                return false;
            }
        }
        self.seen.insert(key, now);
        true
    }
}

/// 单行错误提取（供 MCP 聚合查询复用）：命中返回 `(清洗后的完整行, 摘要)`。
pub(crate) fn extract_error(raw: &str) -> Option<(String, String)> {
    let (line, truncated) = clean_line(raw);
    let trimmed = line.trim_start_matches('\u{feff}').trim();
    let signal = log_signal(trimmed);
    if !is_error(signal) {
        return None;
    }
    let summary = summarize(signal, truncated);
    Some((line.into_owned(), summary))
}

fn clean_line(raw: &str) -> (Cow<'_, str>, bool) {
    let mut end = raw.len().min(MAX_LINE_BYTES);
    while !raw.is_char_boundary(end) {
        end -= 1;
    }
    let line = &raw[..end];
    if !line.chars().any(|ch| ch.is_control() && ch != '\t') {
        return (Cow::Borrowed(line), end < raw.len());
    }

    let mut clean = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\x1b' => match chars.peek().copied() {
                Some('[') => {
                    chars.next();
                    skip_csi(&mut chars);
                }
                Some(kind @ (']' | 'P' | 'X' | '^' | '_')) => {
                    chars.next();
                    skip_control_string(&mut chars, kind == ']');
                }
                _ => {
                    // ISO 2022 等普通 ESC 序列：若干中间字节及一个结束字节。
                    while matches!(chars.peek(), Some('\x20'..='\x2f')) {
                        chars.next();
                    }
                    if matches!(chars.peek(), Some('\x30'..='\x7e')) {
                        chars.next();
                    }
                }
            },
            '\u{009b}' => skip_csi(&mut chars),
            '\u{009d}' => skip_control_string(&mut chars, true),
            '\u{0090}' | '\u{0098}' | '\u{009e}' | '\u{009f}' => {
                skip_control_string(&mut chars, false);
            }
            '\t' => clean.push(ch),
            _ if !ch.is_control() => clean.push(ch),
            _ => {}
        }
    }
    (Cow::Owned(clean), end < raw.len())
}

fn skip_csi(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    while matches!(chars.peek(), Some('\x20'..='\x3f')) {
        chars.next();
    }
    if matches!(chars.peek(), Some('\x40'..='\x7e')) {
        chars.next();
    }
}

fn skip_control_string(chars: &mut std::iter::Peekable<std::str::Chars<'_>>, osc: bool) {
    while let Some(ch) = chars.next() {
        if ch == '\u{009c}' || (osc && ch == '\x07') {
            return;
        }
        if ch == '\x1b' && chars.next_if_eq(&'\\').is_some() {
            return;
        }
    }
}

fn summarize(line: &str, truncated: bool) -> String {
    let mut chars = line.char_indices();
    let last = chars.nth(MAX_SUMMARY_CHARS - 1).map(|(pos, _)| pos);
    if truncated || chars.next().is_some() {
        let prefix = line[..last.unwrap_or(line.len())].trim_end();
        let mut summary = String::with_capacity(prefix.len() + '…'.len_utf8());
        summary.push_str(prefix);
        summary.push('…');
        summary
    } else {
        line.to_owned()
    }
}

fn log_signal(line: &str) -> &str {
    let line = without_timestamp(line).unwrap_or(line);
    // MSBuild 多项目输出可带 `1>` 或 `1:2>` 前缀。
    let index = line
        .bytes()
        .take_while(|&b| b.is_ascii_digit() || b == b':')
        .count();
    if index > 0 && line.as_bytes()[0].is_ascii_digit() {
        if let Some(rest) = line[index..].strip_prefix('>') {
            return rest.trim_start();
        }
    }
    line
}

fn without_timestamp(line: &str) -> Option<&str> {
    let (text, bracketed) = line.strip_prefix('[').map_or((line, false), |s| (s, true));
    let bytes = text.as_bytes();
    let mut end = 0;
    if digit_pattern(bytes, b"####-##-##") && matches!(bytes.get(10), Some(b'T' | b' ')) {
        end = 11;
    }
    if !digit_pattern(&bytes[end..], b"##:##:##") {
        return None;
    }
    end += 8;
    if matches!(bytes.get(end), Some(b'.' | b',')) {
        end += 1;
        let digits = bytes[end..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if digits == 0 {
            return None;
        }
        end += digits;
    }
    if bytes.get(end) == Some(&b'Z') {
        end += 1;
    } else if matches!(bytes.get(end), Some(b'+' | b'-'))
        && digit_pattern(&bytes[end + 1..], b"##:##")
    {
        end += 6;
    }
    let rest = &text[end..];
    let rest = if bracketed {
        rest.strip_prefix(']')?
    } else if rest.starts_with(char::is_whitespace) {
        rest
    } else {
        return None;
    };
    let rest = rest.trim_start();
    Some(rest.strip_prefix("- ").unwrap_or(rest).trim_start())
}

fn digit_pattern(bytes: &[u8], pattern: &[u8]) -> bool {
    bytes.get(..pattern.len()).is_some_and(|prefix| {
        prefix.iter().zip(pattern).all(|(&byte, &expected)| {
            if expected == b'#' {
                byte.is_ascii_digit()
            } else {
                byte == expected
            }
        })
    })
}

fn prefix_ascii<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    line.get(..prefix.len())
        .filter(|part| part.eq_ignore_ascii_case(prefix))
        .map(|_| &line[prefix.len()..])
}

fn is_error(line: &str) -> bool {
    // 显式 INFO / warning 及堆栈续行不能因后半段像构建诊断而触发。
    const NON_ERROR: &[&str] = &[
        "trace",
        "trce",
        "debug",
        "dbug",
        "info",
        "information",
        "warn",
        "warning",
        "at",
    ];
    if line.starts_with("--")
        || NON_ERROR.iter().any(|level| {
            prefix_ascii(line, level).is_some_and(|rest| rest.starts_with([' ', '\t', ':']))
                || line
                    .strip_prefix('[')
                    .and_then(|rest| prefix_ascii(rest, level))
                    .is_some_and(|rest| rest.starts_with(']'))
        })
    {
        return false;
    }

    if ["[ERROR]", "[FATAL]", "ERROR:", "FATAL:", "fail:"]
        .iter()
        .any(|prefix| prefix_ascii(line, prefix).is_some())
        || ["ERROR", "FATAL"].iter().any(|level| {
            line.strip_prefix(level)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
        })
        || prefix_ascii(line, "Unhandled exception").is_some_and(|rest| {
            rest.is_empty() || rest.starts_with([':', '.']) || rest.starts_with(char::is_whitespace)
        })
        || build_error(line)
    {
        return true;
    }

    line.match_indices(':').any(|(pos, _)| {
        build_error(line[pos + 1..].trim_start()) && build_origin(line[..pos].trim_end())
    })
}

fn build_error(line: &str) -> bool {
    let Some(rest) = prefix_ascii(line, "error") else {
        return false;
    };
    if !rest.starts_with(char::is_whitespace) && !rest.starts_with(':') {
        return false;
    }
    let Some((code, _message)) = rest.split_once(':') else {
        return false;
    };
    let code = code.trim();
    if code.is_empty() {
        return true;
    }
    // .NET 构建诊断代码：CS1002、MSB1009、NU1101、NETSDK1045 等。
    let letters = code.bytes().take_while(u8::is_ascii_alphabetic).count();
    letters > 0 && letters < code.len() && code[letters..].bytes().all(|b| b.is_ascii_digit())
}

fn build_origin(origin: &str) -> bool {
    const TOOLS: &[&str] = &["MSBUILD", "CSC", "VBC", "FSC", "EXEC", "NUGET"];
    if TOOLS.iter().any(|tool| origin.eq_ignore_ascii_case(tool)) {
        return true;
    }
    let source =
        if let Some((path, location)) = origin.strip_suffix(')').and_then(|s| s.rsplit_once('(')) {
            if !location.split(',').all(|part| {
                let part = part.trim();
                !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())
            }) {
                return false;
            }
            path
        } else {
            origin
        };
    let Some((_, ext)) = source.rsplit_once('.') else {
        return false;
    };
    const EXTENSIONS: &[&str] = &[
        "cs", "vb", "fs", "csproj", "vbproj", "fsproj", "proj", "sln", "slnx", "targets", "props",
        "razor", "cshtml", "xaml", "resx", "json",
    ];
    EXTENSIONS
        .iter()
        .any(|known| ext.eq_ignore_ascii_case(known))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_explicit_log_levels_and_real_dotnet_diagnostics() {
        let now = Instant::now();
        for line in [
            "error CS1002: ; expected",
            r"D:\with space\Program.cs(6,12): error CS1002: ; expected [D:\app.csproj]",
            "1:2>src/App.csproj : error NU1101: Unable to find package",
            "MSBUILD : error MSB1009: Project file does not exist.",
            "CSC : error CS2001: Source file not found",
            "/sdk/NuGet.targets(12,5): error : Response status code does not indicate success",
            "fail: Microsoft.AspNetCore.Server.Kestrel[13]",
            "Unhandled exception. System.InvalidOperationException: broken",
            "Unhandled Exception: System.Exception: broken",
            "ERROR:root: startup failed",
            "FATAL cannot open database",
            "[Error] startup failed",
            "[2026-12-01T10:23:45.123+08:00] [ERROR] startup failed",
            "2026-12-01 10:23:45,123 - FATAL startup failed",
        ] {
            let alert = ErrorAlerts::default()
                .observe(line, now)
                .unwrap_or_else(|| panic!("{line}"));
            assert_eq!(alert.count, 1);
        }
    }

    #[test]
    fn ignores_zero_errors_warnings_stack_lines_and_ordinary_text() {
        let now = Instant::now();
        let mut alerts = ErrorAlerts::default();
        for line in [
            "    0 Error(s)",
            "ERRORS: 0",
            "Build succeeded.",
            "Process exited normally",
            "file.cs(5,1): warning CS0618: error handler is obsolete",
            "warn: Hosting startup error handler installed",
            "info: ASP.NET handled an error",
            "[INFO] ERROR: startup check example",
            "INFO: example.cs: error CS1002: quoted diagnostic",
            "2026-12-01 10:23:45 Warning src/App.cs : error CS1002: quoted diagnostic",
            "some text about errors in a file",
            "printed example: error CS1002: ; expected",
            "Error handling is enabled",
            "    at Demo.Main() in C:\\app.cs:line 4",
            "    at app.cs: error CS1002: not a diagnostic",
            " ---> System.InvalidOperationException: error",
            "System.InvalidOperationException: error",
            "--- End of stack trace from previous location ---",
        ] {
            assert_eq!(alerts.observe(line, now), None, "{line}");
        }
        assert_eq!(alerts.deadline(), None);
        assert_eq!(alerts.observe("ERROR real failure", now).unwrap().count, 1);
    }

    #[test]
    fn first_is_immediate_and_distinct_errors_flush_at_deadline_without_output() {
        let now = Instant::now();
        let mut alerts = ErrorAlerts::default();
        assert_eq!(alerts.observe("ERROR first", now).unwrap().count, 1);
        assert_eq!(alerts.deadline(), None);
        for (seconds, line) in [
            (1, "ERROR second"),
            (2, "ERROR third"),
            (59, "ERROR second"),
        ] {
            assert_eq!(
                alerts.observe(line, now + Duration::from_secs(seconds)),
                None
            );
        }
        let deadline = now + WINDOW;
        assert_eq!(alerts.deadline(), Some(deadline));
        assert_eq!(alerts.take_due(deadline - Duration::from_nanos(1)), None);
        assert_eq!(
            alerts.take_due(deadline),
            Some(ErrorAlert {
                count: 2,
                summary: "ERROR second".into()
            })
        );
        assert_eq!(alerts.deadline(), None);
        assert_eq!(alerts.take_due(deadline), None);
    }

    #[test]
    fn delayed_flush_emits_old_window_before_observing_new_error() {
        let now = Instant::now();
        let mut alerts = ErrorAlerts::default();
        assert!(alerts.observe("ERROR first", now).is_some());
        assert!(alerts
            .observe("ERROR second", now + Duration::from_secs(1))
            .is_none());
        let later = now + WINDOW + Duration::from_secs(4);
        assert_eq!(alerts.observe("not an error signal", later), None);
        assert_eq!(
            alerts.observe("ERROR third", later).unwrap().summary,
            "ERROR second"
        );
        assert_eq!(alerts.deadline(), Some(later + WINDOW));
        assert_eq!(
            alerts.take_due(later + WINDOW).unwrap().summary,
            "ERROR third"
        );
    }

    #[test]
    fn repeating_error_stays_quiet_until_sixty_seconds_without_that_error() {
        let now = Instant::now();
        let mut alerts = ErrorAlerts::default();
        assert!(alerts.observe("ERROR repeat", now).is_some());
        for seconds in (10..=180).step_by(10) {
            let at = now + Duration::from_secs(seconds);
            assert_eq!(alerts.observe("ERROR repeat", at), None);
            assert_eq!(alerts.take_due(at), None);
        }
        let last = now + Duration::from_secs(180);
        assert_eq!(alerts.deadline(), None);
        assert_eq!(
            alerts.observe("ERROR repeat", last + WINDOW).unwrap().count,
            1
        );
    }

    #[test]
    fn instances_are_independent_and_repeats_share_one_instance() {
        let now = Instant::now();
        let mut a = ErrorAlerts::default();
        let mut b = ErrorAlerts::default();
        assert!(a.observe("ERROR same", now).is_some());
        assert!(b.observe("ERROR same", now).is_some());
        assert_eq!(a.observe("ERROR same", now), None);
        assert_eq!(a.observe("ERROR only in a", now), None);
        assert_eq!(a.deadline(), Some(now + WINDOW));
        assert_eq!(b.deadline(), None);
    }

    #[test]
    fn strips_ansi_and_ignores_timestamp_differences_for_dedup() {
        let now = Instant::now();
        let mut alerts = ErrorAlerts::default();
        let colored = "\x1b(B\x1b]0;terminal title\x07[12:01:00] \x1b[31mERROR\u{9b}0m: \x1b]8;;https://example.com\x1b\\失败\x1b]8;;\u{9c}\x1bPpayload\x1b\\";
        assert_eq!(alerts.observe(colored, now).unwrap().summary, "ERROR: 失败");
        assert_eq!(alerts.observe("[12:01:01] ERROR: 失败", now), None);
        assert_eq!(alerts.deadline(), None);
        assert_eq!(
            alerts.observe("\x1b]0;ERROR: hidden\x07    \x1b[31m0 Error(s)\x1b[0m", now),
            None
        );
    }

    #[test]
    fn summary_is_unicode_safe_and_shorter_than_dedup_identity() {
        let now = Instant::now();
        let mut alerts = ErrorAlerts::default();
        let common = "中📄".repeat(MAX_SUMMARY_CHARS);
        let first = alerts.observe(&format!("ERROR {common}一"), now).unwrap();
        assert_eq!(first.summary.chars().count(), MAX_SUMMARY_CHARS);
        assert!(first.summary.ends_with('…'));
        assert_eq!(alerts.observe(&format!("ERROR {common}二"), now), None);
        assert_eq!(alerts.take_due(now + WINDOW).unwrap().count, 1);
        let very_long = format!("ERROR {}", "中".repeat(MAX_LINE_BYTES));
        let (clean, truncated) = clean_line(&very_long);
        assert!(truncated && clean.len() <= MAX_LINE_BYTES);
    }

    #[test]
    fn cache_is_bounded_without_evicting_active_errors() {
        let now = Instant::now();
        let mut alerts = ErrorAlerts::default();
        for id in 0..=MAX_TRACKED {
            alerts.observe(&format!("ERROR {id}"), now);
        }
        let halfway = now + WINDOW / 2;
        assert_eq!(alerts.observe("ERROR 0", halfway), None);
        assert_eq!(alerts.seen.len(), MAX_TRACKED);
        let due = now + WINDOW;
        assert_eq!(alerts.take_due(due).unwrap().count, MAX_TRACKED - 1);
        assert_eq!(alerts.observe("ERROR 0", due), None);
        assert_eq!(alerts.deadline(), None);
        assert_eq!(alerts.observe("ERROR new", due), None);
        assert_eq!(alerts.seen.len(), 2);
        assert_eq!(alerts.take_due(due + WINDOW).unwrap().count, 1);
    }
}
