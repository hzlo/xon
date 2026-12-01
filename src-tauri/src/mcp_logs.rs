use std::{
    collections::{HashMap, VecDeque},
    sync::Mutex,
    time::{Duration, Instant},
};

use serde::Serialize;

use super::{RunIdentity, Stream};

const MAX_RUNS: usize = 64;
const MAX_LINES: usize = 1_000;
const MAX_RUN_BYTES: usize = 128 * 1024;
const MAX_LINE_BYTES: usize = 8 * 1024;
const MAX_PAGE_BYTES: usize = 64 * 1024;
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
    created: Instant,
    exited: Option<Instant>,
    lines: VecDeque<LogLine>,
    bytes: usize,
    next: u64,
}

#[derive(Default)]
pub(super) struct LogHistory(Mutex<HashMap<String, RunLog>>);

impl LogHistory {
    pub(super) fn register(&self, run_id: String, identity: RunIdentity) {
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
                created: now,
                exited: None,
                lines: VecDeque::new(),
                bytes: 0,
                next: 0,
            },
        );
    }

    pub(super) fn push(&self, run_id: &str, ts: u64, lines: &[(Stream, String)]) {
        let mut runs = self.0.lock().unwrap();
        let Some(log) = runs.get_mut(run_id) else {
            return;
        };
        for (stream, text) in lines {
            let mut end = text.len().min(MAX_LINE_BYTES);
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            log.lines.push_back(LogLine {
                cursor: log.next,
                stream: stream.as_str(),
                ts,
                text: text[..end].to_owned(),
                truncated: end < text.len(),
            });
            log.next += 1;
            log.bytes += end;
            while log.lines.len() > MAX_LINES || log.bytes > MAX_RUN_BYTES {
                if let Some(old) = log.lines.pop_front() {
                    log.bytes -= old.text.len();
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
        let mut truncated = false;
        let next_cursor = if let Some(cursor) = cursor {
            if cursor > log.next {
                return Err("日志游标超出当前运行的输出范围".into());
            }
            truncated = cursor < first;
            let start = cursor.max(first);
            for line in log.lines.iter().skip((start - first) as usize).take(limit) {
                if line.text.len() > remaining {
                    break;
                }
                remaining -= line.text.len();
                lines.push(line.clone());
            }
            lines.last().map_or(start, |line| line.cursor + 1)
        } else {
            for line in log.lines.iter().rev().take(limit) {
                if line.text.len() > remaining {
                    break;
                }
                remaining -= line.text.len();
                lines.push(line.clone());
            }
            lines.reverse();
            truncated = lines.first().is_some_and(|line| line.cursor > 0);
            log.next
        };
        Ok(LogPage {
            lines,
            next_cursor,
            truncated,
            has_more: next_cursor < log.next,
            finished: log.exited.is_some(),
        })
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
        );
        let rows = (0..MAX_LINES + 1)
            .map(|n| (Stream::Out, n.to_string()))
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
}
