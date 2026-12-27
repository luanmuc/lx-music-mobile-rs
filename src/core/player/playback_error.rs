//! 对应原 `src/core/music/playbackGuard.ts` 的播放链判据与 `core/music/utils.ts::formatPlayError`：
//! 候选 URL 形态判定、错误码提取、限流/瞬时错误分类、失败提示本地化映射。
//! 以及 `utils/message.ts` 中取链相关请求文案常量。

use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;

use crate::lang::I18n;

pub const REQUEST_FAIL: &str = "请求异常😮，可以多试几次，若还是不行就换一首吧。。。";
pub const REQUEST_UNACHIEVABLE: &str = "哦No😱...接口无法访问了！";
pub const REQUEST_TIMEOUT: &str = "请求超时";
pub const REQUEST_NOT_CONNECT_NETWORK: &str = "无法连接到服务器";
pub const REQUEST_CANCEL_REQUEST: &str = "取消http请求";
pub const REQUEST_TOO_MANY_REQUESTS: &str = "服务器繁忙";

pub const SOURCE_DISABLED_CODE: &str = "SOURCE_DISABLED";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnusableUrlReason {
    Usable,
    EmptyUrl,
    NonHttpUrl,
    NonAudioUrl,
}

impl UnusableUrlReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Usable => "",
            Self::EmptyUrl => "EMPTY_URL",
            Self::NonHttpUrl => "NON_HTTP_URL",
            Self::NonAudioUrl => "NON_AUDIO_URL",
        }
    }
}

fn http_url_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^https?://").unwrap())
}

fn suspect_shape_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^(\s*[<{\[]|https?://[^\s]*\.(?:html?|json|txt|js|css)(?:[?#]|$))").unwrap()
    })
}

/// 原版 `isPlayableCandidate`：去首尾空白后必须是 http(s) URL，且不能明显是 HTML/JSON/网页接口。
pub fn is_playable_candidate(url: &Value) -> bool {
    let Value::String(raw) = url else { return false };
    let trimmed = raw.trim();
    if trimmed.is_empty() || !http_url_re().is_match(trimmed) {
        return false;
    }
    !suspect_shape_re().is_match(trimmed)
}

/// 原版 `classifyUnusableUrl`：空串 → EMPTY_URL；非 http(s) → NON_HTTP_URL；网页/接口形态 → NON_AUDIO_URL。
pub fn classify_unusable_url(url: &Value) -> UnusableUrlReason {
    let raw = match url {
        Value::String(s) => s.as_str(),
        _ => return UnusableUrlReason::EmptyUrl,
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return UnusableUrlReason::EmptyUrl;
    }
    if !http_url_re().is_match(trimmed) {
        return UnusableUrlReason::NonHttpUrl;
    }
    if suspect_shape_re().is_match(trimmed) {
        return UnusableUrlReason::NonAudioUrl;
    }
    UnusableUrlReason::Usable
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PlaybackFailure {
    pub code: Option<String>,
    pub message: String,
}

impl PlaybackFailure {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            code: None,
            message: message.into(),
        }
    }

    pub fn with_code(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: Some(code.into()),
            message: message.into(),
        }
    }

    pub fn from_value(err: &Value) -> Self {
        let code = err
            .get("code")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let message = match err.get("message") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Null) | None => String::new(),
            Some(v) => v.to_string(),
        };
        Self { code, message }
    }
}

fn code_prefix_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^([A-Z][A-Z0-9_]*):").unwrap())
}

/// 原版 `getPlaybackErrorCode`：优先非空 `err.code`（转大写）；否则取 message 的 `CODE:` 前缀。
pub fn get_playback_error_code(err: &PlaybackFailure) -> String {
    if let Some(code) = err.code.as_deref().filter(|c| !c.is_empty()) {
        return code.to_uppercase();
    }
    code_prefix_re()
        .captures(&err.message)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
        .unwrap_or_default()
}

/// 限流类错误：RATE_LIMIT / TOO_MANY_REQUESTS，或 message 为“服务器繁忙”/含 `RATE_LIMIT:`。
pub fn is_rate_limit_playback_error(err: &PlaybackFailure) -> bool {
    let code = get_playback_error_code(err);
    if code == "RATE_LIMIT" || code == "TOO_MANY_REQUESTS" {
        return true;
    }
    err.message == REQUEST_TOO_MANY_REQUESTS || err.message.contains("RATE_LIMIT:")
}

/// 仅网络/服务端瞬时错误值得立刻再试一次。
pub fn should_retry_playback_error(err: &PlaybackFailure) -> bool {
    let code = get_playback_error_code(err);
    code == "NETWORK_ERROR" || code == "SERVER_ERROR"
}

pub fn fail_code_i18n_key(code: &str) -> Option<&'static str> {
    Some(match code {
        "NOT_FOUND" => "player_error_not_found",
        "NETWORK_ERROR" => "player_error_network",
        "NETWORK_TIMEOUT" | "TIMEOUT" => "player_error_timeout",
        "PARAM_ERROR" => "player_error_param",
        "CONFIG_ERROR" => "player_error_config",
        "RATE_LIMIT" | "TOO_MANY_REQUESTS" => "player_error_rate_limit",
        "SERVER_ERROR" => "player_error_server",
        "MISMATCH" | "SONG_MISMATCH" => "player_error_song_mismatch",
        "LINK_EXPIRED" => "player_error_link_expired",
        "PREVIEW_FRAGMENT" => "player_error_preview",
        "NOT_AUDIO" => "player_error_not_audio",
        "STREAM_PLAYLIST" => "player_error_stream_playlist",
        "TRUNCATED_MEDIA" => "player_error_truncated",
        "BAD_ENVELOPE" => "player_error_bad_envelope",
        "CONTRACT_ERROR" => "player_error_contract",
        "CANCELED" => "player_error_canceled",
        "BUDGET_EXHAUSTED" => "player_error_budget",
        "SOURCE_DISABLED" => "player_error_source_disabled",
        "UNSUPPORTED_ACTION" => "player_error_unsupported",
        "UNKNOWN" => "player_error_unknown",
        _ => return None,
    })
}

/// 原版 `formatPlayError`：只展示本地化摘要，不拼接源侧 detail。
pub fn format_play_error(err: &PlaybackFailure, i18n: &I18n) -> String {
    let fallback = i18n.t("player__error");
    if err.message.is_empty() {
        return fallback;
    }
    static CODE_RE: OnceLock<Regex> = OnceLock::new();
    let re = CODE_RE.get_or_init(|| Regex::new(r"^([A-Z_]+):\s*(.*)$").unwrap());
    let Some(caps) = re.captures(&err.message) else {
        if err.message.starts_with("source init failed") {
            return i18n.t("player__source_init_failed");
        }
        return fallback;
    };
    let code = caps.get(1).map(|m| m.as_str()).unwrap_or("");
    match fail_code_i18n_key(code) {
        Some(key) => i18n.t(key),
        None => code.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::create_i18n;
    use serde_json::json;

    #[test]
    fn classifies_url_shape_like_baseline() {
        assert!(is_playable_candidate(&json!("https://example.com/a.mp3?x=1")));
        assert!(is_playable_candidate(&json!("  http://a.b/c ")));
        for bad in [
            json!(null),
            json!(1),
            json!(""),
            json!("   "),
            json!("/relative.mp3"),
            json!("ftp://a/b"),
            json!("<html>bad</html>"),
            json!("  { \"code\": 0 }"),
            json!("[1,2]"),
            json!("https://a.com/playlist.html?x=1"),
            json!("https://a.com/api.json#frag"),
            json!("HTTP://A.COM/X.TXT"),
        ] {
            assert!(!is_playable_candidate(&bad), "should reject {bad}");
        }
    }

    #[test]
    fn classify_unusable_matches_candidate_rules() {
        assert_eq!(classify_unusable_url(&json!(null)), UnusableUrlReason::EmptyUrl);
        assert_eq!(classify_unusable_url(&json!("  ")), UnusableUrlReason::EmptyUrl);
        assert_eq!(classify_unusable_url(&json!("/x.mp3")), UnusableUrlReason::NonHttpUrl);
        assert_eq!(
            classify_unusable_url(&json!("https://a.com/a.JS?v=1")),
            UnusableUrlReason::NonAudioUrl
        );
        assert_eq!(
            classify_unusable_url(&json!("https://a.com/a.flac")),
            UnusableUrlReason::Usable
        );
        assert_eq!(UnusableUrlReason::Usable.as_str(), "");
        assert_eq!(UnusableUrlReason::NonHttpUrl.as_str(), "NON_HTTP_URL");
    }

    #[test]
    fn extracts_error_codes_and_classifies_retry() {
        assert_eq!(get_playback_error_code(&PlaybackFailure::with_code("network_error", "x")), "NETWORK_ERROR");
        assert_eq!(get_playback_error_code(&PlaybackFailure::new("RATE_LIMIT: busy")), "RATE_LIMIT");
        assert_eq!(get_playback_error_code(&PlaybackFailure::new("bad request")), "");
        assert_eq!(get_playback_error_code(&PlaybackFailure::from_value(&json!({"code": "server_error", "message": "x"}))), "SERVER_ERROR");
        assert!(is_rate_limit_playback_error(&PlaybackFailure::new("服务器繁忙")));
        assert!(is_rate_limit_playback_error(&PlaybackFailure::new("x RATE_LIMIT: y")));
        assert!(is_rate_limit_playback_error(&PlaybackFailure::with_code("too_many_requests", "")));
        assert!(!is_rate_limit_playback_error(&PlaybackFailure::new("NETWORK_ERROR: boom")));
        assert!(should_retry_playback_error(&PlaybackFailure::new("NETWORK_ERROR: x")));
        assert!(should_retry_playback_error(&PlaybackFailure::new("SERVER_ERROR: x")));
        assert!(!should_retry_playback_error(&PlaybackFailure::new("NETWORK_TIMEOUT: x")));
        assert!(!should_retry_playback_error(&PlaybackFailure::new("BUDGET_EXHAUSTED: x")));
    }

    #[test]
    fn formats_play_error_localized_like_baseline() {
        let zh = create_i18n("zh_cn");
        let en = create_i18n("en_us");
        assert_eq!(format_play_error(&PlaybackFailure::new(""), &zh), zh.t("player__error"));
        assert_eq!(
            format_play_error(&PlaybackFailure::new("source init failed: x"), &zh),
            zh.t("player__source_init_failed")
        );
        assert_eq!(
            format_play_error(&PlaybackFailure::new("plain detail 中文"), &zh),
            zh.t("player__error")
        );
        assert_eq!(
            format_play_error(&PlaybackFailure::new("RATE_LIMIT: 所有源均失败"), &zh),
            zh.t("player_error_rate_limit")
        );
        assert_eq!(
            format_play_error(&PlaybackFailure::new("NETWORK_ERROR: boom"), &en),
            en.t("player_error_network")
        );
        // 未知码原样返回 code（不展示 detail）
        assert_eq!(format_play_error(&PlaybackFailure::new("NEW_CODE: detail"), &zh), "NEW_CODE");
        // 历史兼容码
        assert_eq!(
            format_play_error(&PlaybackFailure::new("TOO_MANY_REQUESTS: x"), &zh),
            zh.t("player_error_rate_limit")
        );
        assert_eq!(
            format_play_error(&PlaybackFailure::new("MISMATCH: x"), &zh),
            zh.t("player_error_song_mismatch")
        );
        // 多行消息：JS 的 `.` 不匹配换行；前缀不完整时走兜底
        assert_eq!(format_play_error(&PlaybackFailure::new("NOT_FOUND:\nmissing"), &zh), zh.t("player_error_not_found"));
    }
}
