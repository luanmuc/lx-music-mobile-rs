//! 对应原版 `src/utils/log.ts` + `src/utils/logger.ts` 的文件运行时：
//! 四类固定日志（error/source/diagnose/debug）、单类体积上限（写前超限清空）、
//! 公共目录优先/私有目录降级（真实写探针 + 私有→公共迁移），以及查看/清空语义。

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::utils::logger::{format_log_line, LogLevel};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogCategory {
    Error,
    Source,
    Diagnose,
    Debug,
}

impl LogCategory {
    pub const ALL: [Self; 4] = [Self::Error, Self::Source, Self::Diagnose, Self::Debug];

    pub fn key(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Source => "source",
            Self::Diagnose => "diagnose",
            Self::Debug => "debug",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "error" | "global_error" => Some(Self::Error),
            "source" | "source_api" => Some(Self::Source),
            "diagnose" | "play_diagnose" => Some(Self::Diagnose),
            "debug" => Some(Self::Debug),
            _ => None,
        }
    }

    pub fn file_name(self) -> &'static str {
        match self {
            Self::Error => "error.log",
            Self::Source => "source.log",
            Self::Diagnose => "diagnose.log",
            Self::Debug => "lx_debug_log.txt",
        }
    }

    pub fn max_bytes(self) -> u64 {
        match self {
            Self::Error | Self::Source => 1024 * 1024,
            Self::Diagnose | Self::Debug => 512 * 1024,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Error => "全局错误",
            Self::Source => "音源日志",
            Self::Diagnose => "运行诊断",
            Self::Debug => "调试日志",
        }
    }
}

const ALL_FILES: [&str; 4] = ["error.log", "source.log", "diagnose.log", "lx_debug_log.txt"];

#[derive(Debug)]
struct LogState {
    dir: PathBuf,
    using_public: bool,
}

#[derive(Clone)]
pub struct RuntimeLog {
    inner: Arc<Mutex<LogState>>,
    write_lock: Arc<Mutex<()>>,
}

fn local_time_text() -> String {
    chrono::Local::now().format("%Y/%m/%d %H:%M:%S").to_string()
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn dir_size_bytes(path: &Path) -> u64 {
    let mut total = 0u64;
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                total = total.saturating_add(dir_size_bytes(&p));
            } else if let Ok(meta) = entry.metadata() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

/// 对应原版 `testWritePermission`：逐级建目录并真实写 `.perm_test`，只以“能创建”为准。
fn probe_public_writable(root: &Path, logs: &Path) -> bool {
    if fs::create_dir_all(root).is_err() {
        return false;
    }
    if fs::create_dir_all(logs).is_err() {
        return false;
    }
    let probe = logs.join(".perm_test");
    if fs::write(&probe, b"").is_err() {
        return false;
    }
    let _ = fs::remove_file(&probe);
    true
}

fn is_text_log_name(name: &str) -> bool {
    [".log", ".txt", ".jsonl"]
        .iter()
        .any(|suffix| name.ends_with(suffix))
}

/// 对应原版 `copyThenRemove` + `parkPending`：
/// unlink 失败时把残留文件改名成隐藏 `.pending`，避免下次迁移重复追加。
fn copy_then_remove(src: &Path, dest: &Path, src_dir: &Path, name: &str) -> bool {
    if fs::rename(src, dest).is_ok() {
        return true;
    }
    if fs::copy(src, dest).is_err() {
        return false;
    }
    if fs::remove_file(src).is_ok() {
        return true;
    }
    let pending = src_dir.join(format!(".{name}.pending"));
    let _ = fs::rename(src, &pending);
    true
}

/// 公共目录恢复可用时，把无权限期间写在私有目录的日志全部迁回公共目录。
fn migrate_private_logs_to_public(private_dir: &Path, public_dir: &Path) -> usize {
    let Ok(entries) = fs::read_dir(private_dir) else {
        return 0;
    };
    let mut moved = 0usize;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let src = entry.path();
        if !src.is_file() {
            continue;
        }
        let dest = public_dir.join(&name);
        if !dest.exists() {
            if copy_then_remove(&src, &dest, private_dir, &name) {
                moved += 1;
            }
            continue;
        }
        if is_text_log_name(&name) {
            let content = fs::read(&src);
            let appended = content
                .ok()
                .and_then(|bytes| OpenOptions::new().append(true).open(&dest).and_then(|mut f| f.write_all(&bytes)).ok())
                .is_some();
            if appended {
                if fs::remove_file(&src).is_err() {
                    let pending = private_dir.join(format!(".{name}.pending"));
                    let _ = fs::rename(&src, &pending);
                }
                moved += 1;
            }
        } else {
            let migrated = public_dir.join(format!(
                "{name}.migrated-{}",
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0)
            ));
            if copy_then_remove(&src, &migrated, private_dir, &name) {
                moved += 1;
            }
        }
    }
    moved
}

impl RuntimeLog {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            inner: Arc::new(Mutex::new(LogState {
                dir: dir.into(),
                using_public: false,
            })),
            write_lock: Arc::new(Mutex::new(())),
        }
    }

    /// 双通道解析：公共目录真实写探针成功 → 公共目录并迁移私有日志；否则私有目录降级。
    pub fn resolve(public_logs: Option<PathBuf>, private_dir: impl Into<PathBuf>) -> Self {
        let private_dir = private_dir.into();
        let mut using_public = false;
        let mut active = private_dir.clone();
        if let Some(public_dir) = public_logs.clone() {
            let root = public_dir
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| public_dir.clone());
            if probe_public_writable(&root, &public_dir) {
                using_public = true;
                active = public_dir;
                let _ = migrate_private_logs_to_public(&private_dir, &active);
            }
        }
        Self {
            inner: Arc::new(Mutex::new(LogState {
                dir: active,
                using_public,
            })),
            write_lock: Arc::new(Mutex::new(())),
        }
    }

    pub fn dir(&self) -> PathBuf {
        self.inner.lock().unwrap().dir.clone()
    }

    pub fn is_using_public_dir(&self) -> bool {
        self.inner.lock().unwrap().using_public
    }

    pub fn clear_cache_dir_files(&self) -> u64 {
        dir_size_bytes(&self.dir())
    }

    /// 原版 `ensureAllLogFiles`：同一目录下四类固定文件补齐，避免“只有一类文件存在”。
    pub fn ensure_all_files(&self) {
        let dir = self.dir();
        let _ = fs::create_dir_all(&dir);
        for name in ALL_FILES {
            let path = dir.join(name);
            if !path.exists() {
                let _ = fs::write(path, b"");
            }
        }
    }

    fn append_raw(&self, cat: LogCategory, text: &str, ensure_siblings: bool) {
        let _guard = self.write_lock.lock().unwrap();
        let dir = self.dir();
        if fs::create_dir_all(&dir).is_err() {
            return;
        }
        if ensure_siblings {
            for name in ALL_FILES {
                let p = dir.join(name);
                if !p.exists() {
                    let _ = fs::write(&p, b"");
                }
            }
        }
        let path = dir.join(cat.file_name());
        if let Ok(meta) = fs::metadata(&path) {
            if meta.len() > cat.max_bytes() {
                let _ = fs::write(&path, b"");
            }
        }
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
            let _ = file.write_all(text.as_bytes());
        }
    }

    /// 四类固定文本日志统一前缀：`\n----lx log----\n{time} {LEVEL} {msg}`。
    pub fn write_category(&self, cat: LogCategory, level: &str, message: &str) {
        let text = format!(
            "\n----lx log----\n{} {} {}",
            local_time_text(),
            level,
            message
        );
        self.append_raw(cat, &text, true);
    }

    pub fn error(&self, message: &str) {
        self.write_category(LogCategory::Error, "ERROR", message);
    }

    pub fn source(&self, message: &str) {
        self.write_category(LogCategory::Source, "LOG", message);
    }

    pub fn diagnose(&self, message: &str) {
        self.write_category(LogCategory::Diagnose, "LOG", message);
    }

    pub fn debug(&self, level: LogLevel, tag: &str, message: &str) {
        self.debug_at(level, tag, message, now_ms());
    }

    pub fn debug_at(&self, level: LogLevel, tag: &str, message: &str, now_ms_value: i64) {
        let line = format_log_line(level, tag, message, now_ms_value);
        self.append_raw(LogCategory::Debug, &line, false);
    }

    /// 对应原版 `getLogs(category?)`：缺省按 error/source/diagnose/debug 顺序分段拼接。
    pub fn get_logs(&self, category: Option<LogCategory>) -> String {
        let categories: Vec<LogCategory> = match category {
            Some(cat) => vec![cat],
            None => LogCategory::ALL.to_vec(),
        };
        let dir = self.dir();
        let mut parts: Vec<String> = Vec::new();
        for cat in categories {
            let path = dir.join(cat.file_name());
            let Ok(text) = fs::read_to_string(path) else {
                continue;
            };
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                parts.push(format!("==== {} ====\n{}", cat.label(), trimmed));
            }
        }
        parts.join("\n\n")
    }

    /// 对应原版 `clearLogs(category?)`：清空目标分类文件内容（文件保留），缺省清全部四类。
    pub fn clear_logs(&self, category: Option<LogCategory>) -> usize {
        let categories: Vec<LogCategory> = match category {
            Some(cat) => vec![cat],
            None => LogCategory::ALL.to_vec(),
        };
        let dir = self.dir();
        let mut cleared = 0usize;
        for cat in categories {
            let path = dir.join(cat.file_name());
            if path.exists() && fs::write(&path, b"").is_ok() {
                cleared += 1;
            }
        }
        cleared
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "lx-runtime-log-{tag}-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ))
    }

    #[test]
    fn categories_names_limits_labels_follow_b27() {
        assert_eq!(LogCategory::Error.file_name(), "error.log");
        assert_eq!(LogCategory::Source.file_name(), "source.log");
        assert_eq!(LogCategory::Diagnose.file_name(), "diagnose.log");
        assert_eq!(LogCategory::Debug.file_name(), "lx_debug_log.txt");
        assert_eq!(LogCategory::Error.max_bytes(), 1024 * 1024);
        assert_eq!(LogCategory::Source.max_bytes(), 1024 * 1024);
        assert_eq!(LogCategory::Diagnose.max_bytes(), 512 * 1024);
        assert_eq!(LogCategory::Debug.max_bytes(), 512 * 1024);
        assert_eq!(LogCategory::Error.label(), "全局错误");
        assert_eq!(LogCategory::Source.label(), "音源日志");
        assert_eq!(LogCategory::Diagnose.label(), "运行诊断");
        assert_eq!(LogCategory::Debug.label(), "调试日志");
        assert_eq!(LogCategory::from_key("global_error"), Some(LogCategory::Error));
        assert_eq!(LogCategory::from_key("source_api"), Some(LogCategory::Source));
        assert_eq!(LogCategory::from_key("play_diagnose"), Some(LogCategory::Diagnose));
        assert_eq!(LogCategory::from_key("all"), None);
    }

    #[test]
    fn writes_ensure_four_files_and_get_logs_sections_in_fixed_order() {
        let dir = temp_dir("sections");
        let log = RuntimeLog::new(&dir);
        log.error("突破错误\n第二行");
        for name in ALL_FILES {
            assert!(dir.join(name).exists(), "missing {name}");
        }
        log.source("音源日志一");
        log.diagnose("[播放诊断] 获取链接开始");
        log.debug_at(LogLevel::Warn, "PlaySource", "warn message", 1_700_000_000_000);

        let err = log.get_logs(Some(LogCategory::Error));
        assert!(err.starts_with("==== 全局错误 ====\n"));
        assert!(err.contains("ERROR"));
        assert!(err.contains("突破错误\n第二行"));
        assert!(!err.contains("play"));

        let all = log.get_logs(None);
        let i_err = all.find("==== 全局错误 ====").unwrap();
        let i_src = all.find("==== 音源日志 ====").unwrap();
        let i_diag = all.find("==== 运行诊断 ====").unwrap();
        let i_dbg = all.find("==== 调试日志 ====").unwrap();
        assert!(i_err < i_src && i_src < i_diag && i_diag < i_dbg);
        assert!(all.contains("[WARN] [PlaySource] warn message"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_files_return_empty_text_and_clear_truncates_not_deletes() {
        let dir = temp_dir("clear");
        let log = RuntimeLog::new(&dir);
        log.error("a");
        log.source("b");
        log.diagnose("c");
        log.debug_at(LogLevel::Info, "App", "d", 1_700_000_000_000);
        assert_eq!(log.clear_logs(Some(LogCategory::Source)), 1);
        assert!(dir.join("source.log").exists());
        assert_eq!(fs::read_to_string(dir.join("source.log")).unwrap(), "");
        assert!(!log.get_logs(None).contains("==== 音源日志 ===="));
        assert!(fs::metadata(dir.join("error.log")).unwrap().len() > 0);
        assert_eq!(log.clear_logs(None), 4);
        assert_eq!(log.get_logs(None), "");
        assert!(dir.join("lx_debug_log.txt").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_before_over_limit_clears_then_appends_latest() {
        let dir = temp_dir("limit");
        let log = RuntimeLog::new(&dir);
        fs::create_dir_all(&dir).unwrap();
        let oversized = vec![b'x'; (LogCategory::Diagnose.max_bytes() + 1) as usize];
        fs::write(dir.join("diagnose.log"), oversized).unwrap();
        log.diagnose("latest");
        let text = fs::read_to_string(dir.join("diagnose.log")).unwrap();
        assert!(text.len() < 1024);
        assert!(text.contains("latest"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_prefers_writable_public_dir_and_migrates_private_logs() {
        let base = temp_dir("resolve");
        let private_dir = base.join("private/logs");
        let public_root = base.join("public/lx-music");
        let public_logs = public_root.join("logs");
        fs::create_dir_all(&private_dir).unwrap();
        fs::write(private_dir.join("error.log"), "private-error").unwrap();
        fs::write(private_dir.join("source.log"), "private-source").unwrap();
        fs::write(private_dir.join("notes.bin"), "bin").unwrap();
        fs::write(private_dir.join(".hidden"), "skip").unwrap();
        fs::create_dir_all(&public_logs).unwrap();
        fs::write(public_logs.join("error.log"), "public-error").unwrap();
        fs::write(public_logs.join("notes.bin"), "public-bin").unwrap();

        let log = RuntimeLog::resolve(Some(public_logs.clone()), &private_dir);
        assert!(log.is_using_public_dir());
        assert_eq!(log.dir(), public_logs);
        // 文本同名追加合并。
        let err = fs::read_to_string(public_logs.join("error.log")).unwrap();
        assert!(err.contains("public-error") && err.contains("private-error"));
        // 公共不存在时移动。
        assert_eq!(fs::read_to_string(public_logs.join("source.log")).unwrap(), "private-source");
        // 非文本同名冲突改名保留。
        let migrated: Vec<_> = fs::read_dir(&public_logs)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("notes.bin.migrated-"))
            .collect();
        assert_eq!(migrated.len(), 1);
        // 隐藏文件不迁移；已迁移的私有文件被移除。
        assert!(private_dir.join(".hidden").exists());
        assert!(!private_dir.join("error.log").exists());
        assert!(!private_dir.join("source.log").exists());
        assert!(!private_dir.join("notes.bin").exists());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_falls_back_to_private_when_public_probe_fails() {
        let base = temp_dir("fallback");
        let private_dir = base.join("private/logs");
        // 公共候选路径被普通文件占住，create_dir_all 必然失败。
        let blocked_public = base.join("blocked");
        fs::create_dir_all(&base).unwrap();
        fs::write(&blocked_public, b"not a dir").unwrap();
        let log = RuntimeLog::resolve(Some(blocked_public.join("logs")), &private_dir);
        assert!(!log.is_using_public_dir());
        assert_eq!(log.dir(), private_dir);
        log.error("fallback-error");
        assert!(private_dir.join("error.log").exists());
        assert!(private_dir.join("source.log").exists());
        let _ = fs::remove_dir_all(&base);
    }
}
