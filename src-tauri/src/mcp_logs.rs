use std::{
    collections::{HashMap, VecDeque},
    sync::Mutex,
    time::{Duration, Instant},
};

use serde::Serialize;

use super::{error_alert, RunIdentity, Stream};

const MAX_RUNS: usize = 64;
const MAX_LINES: usize = 1_000;
const MAX_RUN_BYTES: usize = 128 * 1024;
const MAX_LINE_BYTES: usize = 8 * 1024;
const MAX_PAGE_BYTES: usize = 64 * 1024;
const MAX_ERRORS_PER_RUN: usize = 50;
const EXITED_RETENTION: Duration = Duration::from_secs(600);

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LogLine {
    cursor: u64,
    stream: &'static str,
    ts: u64,
    text: String,
    truncated: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ErrorEntry {
    pub run_id: String,
    pub project_id: String,
    pub command_id: String,
    pub command_name: String,
    pub cursor: u64,
    pub stream: &'static str,
    pub ts: u64,
    pub summary: String,
    pub line: String,
    pub repeat_count: usize,
    pub context_before: Vec<String>,
    pub finished: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct LogPage {
    lines: Vec<LogLine>,
    next_cursor: u64,
    truncated: bool,
    has_more: bool,
    finished: bool,
}

struct RunLog {
    identity: RunIdentity,
    command_name: String,
    created: Instant,
    exited: Option<Instant>,
    lines: VecDeque<LogLine>,
    errors: VecDeque<ErrorEntry>,
    bytes: usize,
    next: u64,
}

#[derive(Default)]
pub(super) struct LogHistory(Mutex<HashMap<String, RunLog>>);

impl LogHistory {
    pub(super) fn register(&self, run_id: String, identity: RunIdentity, command_name: String) {
        let mut runs = self.0.lock().unwrap();
        let now = Instant::now();
        retain_recent(&mut runs, now);
        if runs.len() >= MAX_RUNS {
            // 优先淘汰已退出的会话，再淘汰最早的运行会话。
            if let Some(oldest) = runs
                .iter()
                .min_by_key(|(_, log)| (log.exited.is_none(), log.exited.unwrap_or(log.created)))
                .map(|(id, _)| id.clone())
            {
                runs.remove(&oldest);
            }
        }
        runs.insert(
            run_id,
            RunLog {
                identity,
                command_name,
                created: now,
                exited: None,
                lines: VecDeque::new(),
                errors: VecDeque::new(),
                bytes: 0,
                next: 0,
            },
        );
    }

    pub(super) fn push(&self, run_id: &str, ts: u64, lines: &[(Stream, String, bool)]) {
        let mut runs = self.0.lock().unwrap();
        let Some(log) = runs.get_mut(run_id) else {
            return;
        };
        for (stream, text, replace) in lines {
            let mut end = text.len().min(MAX_LINE_BYTES);
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            let slice = &text[..end];
            let truncated = end < text.len();
            let stream_str = stream.as_str();

            let cursor = if *replace
                && log
                    .lines
                    .back()
                    .is_some_and(|last| last.stream == stream_str)
            {
                let last = log.lines.back_mut().unwrap();
                log.bytes = log.bytes.saturating_sub(last.text.len()) + slice.len();
                last.text = slice.to_owned();
                last.ts = ts;
                last.truncated = truncated;
                last.cursor
            } else {
                let cursor = log.next;
                log.lines.push_back(LogLine {
                    cursor,
                    stream: stream_str,
                    ts,
                    text: slice.to_owned(),
                    truncated,
                });
                log.next += 1;
                log.bytes += slice.len();
                cursor
            };

            while log.lines.len() > MAX_LINES || log.bytes > MAX_RUN_BYTES {
                if let Some(old) = log.lines.pop_front() {
                    log.bytes = log.bytes.saturating_sub(old.text.len());
                }
            }

            if !*replace {
                if let Some((clean_line, summary)) = error_alert::extract_error(slice) {
                    if let Some(prev) = log.errors.back_mut().filter(|e| e.summary == summary) {
                        prev.repeat_count += 1;
                        prev.ts = ts;
                        prev.cursor = cursor;
                    } else {
                        let mut context_before: Vec<String> = log
                            .lines
                            .iter()
                            .rev()
                            .skip(1)
                            .take(3)
                            .map(|l| l.text.clone())
                            .collect();
                        context_before.reverse();
                        if log.errors.len() >= MAX_ERRORS_PER_RUN {
                            log.errors.pop_front();
                        }
                        log.errors.push_back(ErrorEntry {
                            run_id: run_id.to_owned(),
                            project_id: log.identity.project_id.clone(),
                            command_id: log.identity.command_id.clone(),
                            command_name: log.command_name.clone(),
                            cursor,
                            stream: stream_str,
                            ts,
                            summary,
                            line: clean_line,
                            repeat_count: 1,
                            context_before,
                            finished: log.exited.is_some(),
                        });
                    }
                }
            }
        }
    }

    pub(super) fn finish(&self, run_id: &str) {
        if let Some(log) = self.0.lock().unwrap().get_mut(run_id) {
            log.exited = Some(Instant::now());
        }
    }

    pub(super) fn page(
        &self,
        run_id: &str,
        cursor: Option<u64>,
        limit: Option<usize>,
        allowed: impl FnOnce(&RunIdentity) -> bool,
    ) -> Result<LogPage, String> {
        let mut runs = self.0.lock().unwrap();
        retain_recent(&mut runs, Instant::now());
        let log = runs
            .get(run_id)
            .filter(|log| allowed(&log.identity))
            .ok_or("未找到可读取的运行日志，或日志已超出保留范围")?;
        let limit = limit.unwrap_or(100).clamp(1, 200);
        let first = log.lines.front().map_or(log.next, |line| line.cursor);
        let mut remaining = MAX_PAGE_BYTES;
        let mut lines = Vec::new();
        let (next_cursor, truncated) = if let Some(cursor) = cursor {
            if cursor > log.next {
                return Err("日志游标超出当前运行的输出范围".into());
            }
            let start = cursor.max(first);
            for line in log.lines.iter().skip((start - first) as usize).take(limit) {
                if line.text.len() > remaining {
                    break;
                }
                remaining -= line.text.len();
                lines.push(line.clone());
            }
            (lines.last().map_or(start, |line| line.cursor + 1), cursor < first)
        } else {
            for line in log.lines.iter().rev().take(limit) {
                if line.text.len() > remaining {
                    break;
                }
                remaining -= line.text.len();
                lines.push(line.clone());
            }
            lines.reverse();
            (log.next, lines.first().is_some_and(|line| line.cursor > 0))
        };
        Ok(LogPage {
            lines,
            next_cursor,
            truncated,
            has_more: next_cursor < log.next,
            finished: log.exited.is_some(),
        })
    }

    pub(super) fn errors(
        &self,
        run_id: Option<&str>,
        limit: Option<usize>,
        mut allowed: impl FnMut(&RunIdentity) -> bool,
    ) -> Result<Vec<ErrorEntry>, String> {
        let mut runs = self.0.lock().unwrap();
        retain_recent(&mut runs, Instant::now());
        let limit = limit.unwrap_or(20).clamp(1, MAX_ERRORS_PER_RUN);
        let mut out = Vec::new();
        if let Some(id) = run_id {
            let log = runs
                .get(id)
                .filter(|log| allowed(&log.identity))
                .ok_or("未找到可读取的运行会话，或会话已超出保留范围")?;
            let finished = log.exited.is_some();
            for entry in log.errors.iter().rev().take(limit) {
                let mut item = entry.clone();
                item.finished = finished;
                out.push(item);
            }
            return Ok(out);
        }
        for log in runs.values() {
            if !allowed(&log.identity) {
                continue;
            }
            let finished = log.exited.is_some();
            for entry in &log.errors {
                let mut item = entry.clone();
                item.finished = finished;
                out.push(item);
            }
        }
        out.sort_by(|a, b| b.ts.cmp(&a.ts).then_with(|| b.cursor.cmp(&a.cursor)));
        out.truncate(limit);
        Ok(out)
    }
}

fn retain_recent(runs: &mut HashMap<String, RunLog>, now: Instant) {
    runs.retain(|_, log| {
        log.exited
            .is_none_or(|exited| now.duration_since(exited) < EXITED_RETENTION)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_reports_evicted_lines_and_does_not_repeat_them() {
        let history = LogHistory::default();
        history.register(
            "run".into(),
            RunIdentity {
                project_id: "p".into(),
                command_id: "c".into(),
                fingerprint: [0; 32],
            },
            "cmd".into(),
        );
        let rows = (0..MAX_LINES + 1)
            .map(|n| (Stream::Out, n.to_string(), false))
            .collect::<Vec<_>>();
        history.push("run", 0, &rows);
        let page = history.page("run", Some(0), Some(1), |_| true).unwrap();
        assert!(page.truncated && page.has_more);
        assert_eq!(page.lines[0].text, "1");
        let page = history
            .page("run", Some(page.next_cursor), Some(1), |_| true)
            .unwrap();
        assert!(!page.truncated);
        assert_eq!(page.lines[0].text, "2");
        assert!(history.page("run", None, None, |_| false).is_err());
    }

    #[test]
    fn aggregates_errors_with_context_and_dedups_consecutive_repeats() {
        let history = LogHistory::default();
        history.register(
            "run-err".into(),
            RunIdentity {
                project_id: "p".into(),
                command_id: "c".into(),
                fingerprint: [0; 32],
            },
            "auth".into(),
        );
        history.push(
            "run-err",
            100,
            &[
                (Stream::Out, "INFO booting".into(), false),
                (Stream::Out, "INFO loading config".into(), false),
                (Stream::Err, "ERROR: port 8080 already in use".into(), false),
                (Stream::Err, "ERROR: port 8080 already in use".into(), false),
            ],
        );
        let errs = history.errors(Some("run-err"), Some(10), |_| true).unwrap();
        assert_eq!(errs.len(), 1);
        assert_eq!(errs[0].repeat_count, 2);
        assert_eq!(errs[0].context_before, vec!["INFO booting", "INFO loading config"]);
        assert!(history.errors(Some("run-err"), None, |_| false).is_err());
    }
}
