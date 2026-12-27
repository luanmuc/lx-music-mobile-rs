//! 对应原 `src/core/music/playbackGuard.ts`：播放链路的两道 App 侧形态级判据。
//! 不做网络请求；URL 日志脱敏只保留 `scheme://host/…`。

use std::collections::HashSet;
use std::sync::OnceLock;

use regex::Regex;
use serde_json::{Map, Value};

use crate::utils::js::js_truthy;

pub const SOURCE_DISABLED_CODE: &str = "SOURCE_DISABLED";

fn http_url_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^https?://").unwrap())
}

fn suspect_shape_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^(\s*[<{\[]|https?://[^\s]*\.(?:html?|json|txt|js|css)(?:[?#]|$))").unwrap())
}

/// 候选 URL 是否「看起来能播」；非字符串返回 false。
pub fn is_playable_candidate(url: &Value) -> bool {
    let Value::String(s) = url else { return false };
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return false;
    }
    if !http_url_re().is_match(trimmed) {
        return false;
    }
    !suspect_shape_re().is_match(trimmed)
}

/// 不可用原因：'' 表示可用；其余为 EMPTY_URL / NON_HTTP_URL / NON_AUDIO_URL。
pub fn classify_unusable_url(url: &Value) -> &'static str {
    let Value::String(s) = url else { return "EMPTY_URL" };
    if s.trim().is_empty() {
        return "EMPTY_URL";
    }
    let trimmed = s.trim();
    if !http_url_re().is_match(trimmed) {
        return "NON_HTTP_URL";
    }
    if suspect_shape_re().is_match(trimmed) {
        return "NON_AUDIO_URL";
    }
    ""
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackError {
    pub code: String,
    pub message: String,
}

impl PlaybackError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self { code: code.into(), message: message.into() }
    }
}

impl std::fmt::Display for PlaybackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for PlaybackError {}

pub fn create_source_disabled_error(source: &str) -> PlaybackError {
    PlaybackError::new(
        SOURCE_DISABLED_CODE,
        format!("{SOURCE_DISABLED_CODE}: 音源 {source} 已暂时下线"),
    )
}

fn url_host_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^https?://[^\s/?#]+").unwrap())
}

fn url_in_text_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"(?i)https?://[^\s"'<>)\]]+"#).unwrap())
}

/// 把一条 URL 截成 `scheme://host/…`，避免把带签名的整条地址写进日志。
pub fn sanitize_url_for_log(url: &str) -> String {
    match url_host_re().find(url) {
        Some(m) => format!("{}/…", m.as_str()),
        None => "URL(已隐藏)".to_string(),
    }
}

fn redact_text(text: &str) -> String {
    url_in_text_re()
        .replace_all(text, |caps: &regex::Captures<'_>| sanitize_url_for_log(&caps[0]))
        .into_owned()
}

fn sanitize_value(value: &Value, seen: &mut HashSet<usize>, depth: usize) -> Value {
    if depth >= 6 {
        return Value::String("[已截断]".to_string());
    }
    match value {
        Value::Null | Value::Bool(_) | Value::Number(_) => value.clone(),
        Value::String(s) => Value::String(redact_text(s)),
        Value::Array(items) => {
            let addr = value as *const Value as usize;
            if seen.contains(&addr) {
                return Value::String("[循环引用]".to_string());
            }
            seen.insert(addr);
            let out = Value::Array(items.iter().map(|item| sanitize_value(item, seen, depth + 1)).collect());
            seen.remove(&addr);
            out
        }
        Value::Object(obj) => {
            let addr = value as *const Value as usize;
            if seen.contains(&addr) {
                return Value::String("[循环引用]".to_string());
            }
            seen.insert(addr);
            // Error 对象在日志层用 {name,message,code?} 表示；丢弃 stack 防止栈内 URL 泄漏
            let looks_like_error = obj.get("message").map(Value::is_string).unwrap_or(false)
                && (obj.get("name").map(Value::is_string).unwrap_or(false) || obj.get("code").is_some());
            let mut out = Map::new();
            if looks_like_error {
                out.insert(
                    "name".to_string(),
                    Value::String(redact_text(obj.get("name").and_then(Value::as_str).unwrap_or("Error"))),
                );
                out.insert(
                    "message".to_string(),
                    Value::String(redact_text(obj.get("message").and_then(Value::as_str).unwrap_or(""))),
                );
                if let Some(code) = obj.get("code").filter(|v| !v.is_null()) {
                    out.insert("code".to_string(), sanitize_value(code, seen, depth + 1));
                }
            } else {
                for (key, value) in obj {
                    out.insert(key.clone(), sanitize_value(value, seen, depth + 1));
                }
            }
            seen.remove(&addr);
            Value::Object(out)
        }
    }
}

/// 日志脱敏：保留 code、截断 URL、丢弃 stack；返回普通 JSON 对象。
pub fn sanitize_error(err: &Value) -> Value {
    let mut seen = HashSet::new();
    sanitize_value(err, &mut seen, 0)
}

/// 结构化展示/日志用的错误对象（对应 JS Error 被 JSON 后的形态）。
pub fn sanitize_playback_error(err: &PlaybackError) -> Value {
    let mut obj = Map::new();
    obj.insert("name".to_string(), Value::String("Error".to_string()));
    obj.insert("message".to_string(), Value::String(redact_text(&err.message)));
    if !err.code.is_empty() {
        obj.insert("code".to_string(), Value::String(redact_text(&err.code)));
    }
    Value::Object(obj)
}

fn code_from_fields(code: Option<&str>, message: Option<&str>) -> String {
    if let Some(code) = code.filter(|s| !s.is_empty()) {
        return code.to_uppercase();
    }
    let msg = message.unwrap_or("");
    static PREFIX_RE: OnceLock<Regex> = OnceLock::new();
    let re = PREFIX_RE.get_or_init(|| Regex::new(r"^([A-Z][A-Z0-9_]*):").unwrap());
    re.captures(msg).map(|c| c[1].to_string()).unwrap_or_default()
}

pub fn get_playback_error_code_from_fields(code: Option<&str>, message: Option<&str>) -> String {
    code_from_fields(code, message)
}

/// 从错误 JSON 中取播放失败结构码：优先 `code`（转大写），其次 message 的 `CODE:` 前缀。
pub fn get_playback_error_code(err: &Value) -> String {
    let code = err.get("code").and_then(Value::as_str);
    let message = err.get("message").and_then(Value::as_str);
    code_from_fields(code, message)
}

pub fn get_playback_error_code_from_error(err: &PlaybackError) -> String {
    code_from_fields(Some(err.code.as_str()), Some(err.message.as_str()))
}

/// 限流类错误：可走短延迟重试，由调用方保证最多重试一次。
pub fn is_rate_limit_playback_error_from_fields(code: Option<&str>, message: Option<&str>) -> bool {
    let code = code_from_fields(code, message);
    if code == "RATE_LIMIT" || code == "TOO_MANY_REQUESTS" {
        return true;
    }
    let msg = message.unwrap_or("");
    msg == "服务器繁忙" || msg.contains("RATE_LIMIT:")
}

pub fn is_rate_limit_playback_error(err: &Value) -> bool {
    is_rate_limit_playback_error_from_fields(err.get("code").and_then(Value::as_str), err.get("message").and_then(Value::as_str))
}

pub fn is_rate_limit_playback_error_from_error(err: &PlaybackError) -> bool {
    is_rate_limit_playback_error_from_fields(Some(err.code.as_str()), Some(err.message.as_str()))
}

/// 仅网络/服务端瞬时错误值得立刻再试一次。
pub fn should_retry_playback_error_from_fields(code: Option<&str>, message: Option<&str>) -> bool {
    let code = code_from_fields(code, message);
    code == "NETWORK_ERROR" || code == "SERVER_ERROR"
}

pub fn should_retry_playback_error(err: &Value) -> bool {
    should_retry_playback_error_from_fields(err.get("code").and_then(Value::as_str), err.get("message").and_then(Value::as_str))
}

pub fn should_retry_playback_error_from_error(err: &PlaybackError) -> bool {
    should_retry_playback_error_from_fields(Some(err.code.as_str()), Some(err.message.as_str()))
}

#[allow(dead_code)]
fn _truthy_kept_for_error_values(v: &Value) -> bool {
    js_truthy(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn candidate_and_unusable_classification() {
        assert!(is_playable_candidate(&json!("https://example.com/a.mp3?x=1")));
        assert!(!is_playable_candidate(&json!("")));
        assert!(!is_playable_candidate(&json!("ftp://x/a.mp3")));
        assert!(!is_playable_candidate(&json!("https://example.com/a.json")));
        assert!(!is_playable_candidate(&json!("  {\"url\":\"x\"}")));
        assert!(!is_playable_candidate(&json!(123)));
        assert_eq!(classify_unusable_url(&json!(null)), "EMPTY_URL");
        assert_eq!(classify_unusable_url(&json!("file:///a.mp3")), "NON_HTTP_URL");
        assert_eq!(classify_unusable_url(&json!("https://x/page.html")), "NON_AUDIO_URL");
        assert_eq!(classify_unusable_url(&json!("https://x/a.flac")), "");
    }

    #[test]
    fn error_codes_and_redaction() {
        let err = create_source_disabled_error("au");
        assert_eq!(err.code, "SOURCE_DISABLED");
        assert_eq!(err.message, "SOURCE_DISABLED: 音源 au 已暂时下线");
        assert_eq!(sanitize_url_for_log("https://cdn.example.com/a/b.mp3?sig=secret"), "https://cdn.example.com/…");
        assert_eq!(sanitize_url_for_log("not a url"), "URL(已隐藏)");
        let sanitized = sanitize_error(&json!({
            "name": "Error",
            "message": "failed https://a.b/c?x=1 and http://d.e/f",
            "code": "NETWORK_ERROR",
            "stack": "at https://a.b/x.js"
        }));
        assert_eq!(sanitized["message"], json!("failed https://a.b/… and http://d.e/…"));
        assert_eq!(sanitized["code"], json!("NETWORK_ERROR"));
        assert!(sanitized.get("stack").is_none());
        assert_eq!(get_playback_error_code(&json!({"code": "network_error"})), "NETWORK_ERROR");
        assert_eq!(get_playback_error_code(&json!({"message": "RATE_LIMIT: 慢点"})), "RATE_LIMIT");
        assert!(is_rate_limit_playback_error(&json!({"message": "服务器繁忙"})));
        assert!(should_retry_playback_error(&json!({"message": "SERVER_ERROR: 500"})));
        assert!(!should_retry_playback_error(&json!({"message": "TIMEOUT: x"})));
    }
}