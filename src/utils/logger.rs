//! 对应原 `src/utils/logger.ts` 的纯格式化部分：
//! `toLogText` 与调试日志行/路径/大小上限（实际文件写入在平台层接入）。

use chrono::{Datelike, Local, TimeZone, Timelike};
use serde_json::Value;

pub const LOG_FILE_NAME: &str = "lx_debug_log.txt";
pub const MAX_LOG_SIZE: usize = 512 * 1024;
pub const DEBUG_LOG_TIMESTAMP_WIDTH: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Warn,
    Error,
    Debug,
}

impl LogLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
            Self::Debug => "DEBUG",
        }
    }
}

pub fn get_log_path(download_directory: &str) -> String {
    format!("{download_directory}/lx-music/logs/{LOG_FILE_NAME}")
}

pub fn get_private_log_path(temporary_directory: &str) -> String {
    format!("{temporary_directory}/lx-music/logs/{LOG_FILE_NAME}")
}

pub fn format_time(ms: i64) -> String {
    let Some(dt) = Local.timestamp_millis_opt(ms).single() else {
        return String::new();
    };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        dt.year(),
        dt.month(),
        dt.day(),
        dt.hour(),
        dt.minute(),
        dt.second(),
        dt.nanosecond() / 1_000_000
    )
}

pub fn format_log_line(level: LogLevel, tag: &str, message: &str, now_ms: i64) -> String {
    format!(
        "[{}] [{}] [{}] {}\n",
        format_time(now_ms),
        level.as_str(),
        tag,
        message
    )
}

/// 对应 `logger.musicResolve` 的文本拼装（不依赖具体写入通道）。
pub fn format_music_resolve_message(
    source: &str,
    music_id: &str,
    name: &str,
    singer: &str,
    url: Option<&str>,
    quality: &str,
    error: Option<&str>,
) -> String {
    if let Some(err) = error {
        format!(
            "[{source}] {name} - {singer} (id={music_id}, quality={quality}) 解析失败: {err}"
        )
    } else {
        let url_part = match url {
            Some(u) => format!("{}...", &u.chars().take(80).collect::<String>()),
            None => "无URL".to_string(),
        };
        format!(
            "[{source}] {name} - {singer} (id={music_id}, quality={quality}) 解析成功: {url_part}"
        )
    }
}

/// 对应 `logger.player` 的文本拼装。
pub fn format_player_message(action: &str, music_name: Option<&str>, extra: Option<&str>) -> String {
    let msg = match music_name {
        Some(name) if !name.is_empty() => format!(
            "{}{}",
            name,
            extra.filter(|e| !e.is_empty()).map(|e| format!(" | {e}")).unwrap_or_default()
        ),
        _ => extra.unwrap_or("").to_string(),
    };
    if msg.is_empty() {
        action.to_string()
    } else {
        format!("{action}: {msg}")
    }
}

/// R74：日志序列化安全字符串化，避免 `[object Object]` 丢光信息。
pub fn to_log_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::Array(_) | Value::Object(_) => {
            serde_json::to_string(value).unwrap_or_else(|_| value.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn formats_logs_and_to_log_text() {
        let line = format_log_line(LogLevel::Info, "PlaySource", "hello", 1_700_000_000_000);
        assert!(line.starts_with('['));
        assert!(line.contains("[INFO] [PlaySource] hello\n"));
        assert_eq!(format_time(1_700_000_000_000).len(), 23);
        assert_eq!(to_log_text(&json!("x")), "x");
        assert_eq!(to_log_text(&json!(null)), "null");
        assert_eq!(to_log_text(&json!({"a": 1})), "{\"a\":1}");
        assert_eq!(
            format_player_message("play", Some("Song"), Some("quality=320k")),
            "play: Song | quality=320k"
        );
        assert_eq!(format_player_message("play", None, None), "play");
        assert!(format_music_resolve_message("kw", "1", "歌", "手", None, "128k", None).contains("无URL"));
        assert!(format_music_resolve_message("kw", "1", "歌", "手", None, "128k", Some("bad")).contains("解析失败"));
        assert_eq!(get_log_path("/down"), "/down/lx-music/logs/lx_debug_log.txt");
        assert_eq!(get_private_log_path("/tmp"), "/tmp/lx-music/logs/lx_debug_log.txt");
        assert_eq!(MAX_LOG_SIZE, 524288);
    }
}