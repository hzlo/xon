use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex,
    },
    time::{SystemTime, UNIX_EPOCH},
};

use crate::model::AppConfig;

const BACKUP_KEEP: usize = 7;

static CONFIG_IO_LOCK: Mutex<()> = Mutex::new(());
static TMP_FILE_SEQ: AtomicU64 = AtomicU64::new(0);

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn data_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("XON_DATA_DIR") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }

    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            if exe_dir.join("data.json").exists() || exe_dir.join(".portable").exists() {
                return exe_dir.to_path_buf();
            }
        }
    }

    std::env::var("LOCALAPPDATA")
        .or_else(|_| std::env::var("XDG_DATA_HOME"))
        .or_else(|_| std::env::var("HOME").map(|h| format!("{h}/.local/share")))
        .map(|d| PathBuf::from(d).join("xon"))
        .unwrap_or_else(|_| PathBuf::from("."))
}

pub fn with_config_lock<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let _guard = CONFIG_IO_LOCK.lock().unwrap();
    f()
}

pub fn read_config_raw() -> Result<AppConfig, String> {
    let path = data_dir().join("data.json");
    if !path.exists() {
        return Ok(AppConfig::default());
    }
    let text = std::fs::read_to_string(&path).map_err(|e| format!("读取配置失败: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("配置解析失败(文件未被改动): {e}"))
}

pub fn load_config() -> Result<AppConfig, String> {
    with_config_lock(read_config_raw)
}

pub fn save_config(config: &AppConfig) -> Result<(), String> {
    with_config_lock(|| write_config(config))
}

pub fn write_config(config: &AppConfig) -> Result<(), String> {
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

pub fn export_config(path: &Path, config: &AppConfig) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(config).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| format!("导出配置失败: {e}"))
}

pub fn import_config(path: &Path) -> Result<AppConfig, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("读取配置失败: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("配置格式无效: {e}"))
}

fn backup_config(dir: &Path, _new_json: &[u8]) {
    let backups = dir.join("backups");
    if std::fs::create_dir_all(&backups).is_err() {
        return;
    }
    let source = dir.join("data.json");
    let stamp = backup_stamp();
    let dest = backups.join(format!("data.backup-{stamp}.json"));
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

pub fn parse_dotenv(content: &str) -> HashMap<String, String> {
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
        if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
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
