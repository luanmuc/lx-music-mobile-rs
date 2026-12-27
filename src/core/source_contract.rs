//! 对应原 `src/core/init/userApi/sourceContract.ts`：音源契约 v2 的 action/音质/错误码权威表、
//! envelope 判定、业务否定与 `unwrapSourceResult` 语义、`normalizeSourceInfo`。

use serde_json::{json, Map, Value};

pub const SOURCE_ACTIONS: [&str; 14] = [
    "musicUrl",
    "lyric",
    "pic",
    "health",
    "toggle",
    "probe",
    "probeSource",
    "reportPlayback",
    "config",
    "trend",
    "healthEvents",
    "exportHealthState",
    "restoreHealthState",
    "forceQualityProbe",
];

pub const SOURCE_QUALITIES: [&str; 4] = ["128k", "320k", "flac", "flac24bit"];

pub const SOURCE_ERROR_CODES: [&str; 19] = [
    "NETWORK_TIMEOUT",
    "BUDGET_EXHAUSTED",
    "NETWORK_ERROR",
    "PARAM_ERROR",
    "RATE_LIMIT",
    "SERVER_ERROR",
    "NOT_FOUND",
    "SONG_MISMATCH",
    "CONFIG_ERROR",
    "LINK_EXPIRED",
    "PREVIEW_FRAGMENT",
    "NOT_AUDIO",
    "STREAM_PLAYLIST",
    "TRUNCATED_MEDIA",
    "BAD_ENVELOPE",
    "CONTRACT_ERROR",
    "PLAYBACK_FAILED",
    "UNSUPPORTED_ACTION",
    "CANCELED",
];

const RETRYABLE_ERROR_CODES: [&str; 7] = [
    "NETWORK_ERROR",
    "NETWORK_TIMEOUT",
    "RATE_LIMIT",
    "SERVER_ERROR",
    "LINK_EXPIRED",
    "TRUNCATED_MEDIA",
    "BAD_ENVELOPE",
];

pub const BUSINESS_REJECTION_CODES: [&str; 1] = ["UNSUPPORTED_ACTION"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FallbackOwner {
    Host,
    Source,
}

impl FallbackOwner {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Host => "host",
            Self::Source => "source",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SourceContractError {
    pub code: String,
    pub message: String,
    pub retryable: bool,
    pub stage: Option<String>,
    pub source: Option<String>,
    pub detail: Option<Value>,
}

impl SourceContractError {
    /// 与原版 `new Error(`${code}: ${message}`)` 的 message 一致。
    pub fn display_message(&self) -> String {
        format!("{}: {}", self.code, self.message)
    }
}

impl std::fmt::Display for SourceContractError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for SourceContractError {}

pub fn is_source_action(value: &Value) -> bool {
    value
        .as_str()
        .map(|s| SOURCE_ACTIONS.contains(&s))
        .unwrap_or(false)
}

pub fn is_source_quality(value: &Value) -> bool {
    value
        .as_str()
        .map(|s| SOURCE_QUALITIES.contains(&s))
        .unwrap_or(false)
}

pub fn get_error_retryable(code: &str) -> bool {
    RETRYABLE_ERROR_CODES.contains(&code)
}

pub fn normalize_fallback_owner(value: Option<&Value>) -> FallbackOwner {
    if value.and_then(Value::as_str) == Some("source") {
        FallbackOwner::Source
    } else {
        FallbackOwner::Host
    }
}

/// 只有显式声明 source 所有权的源，App 才不启动自己的换源。
pub fn should_host_fallback(owner: Option<&str>) -> bool {
    owner != Some("source")
}

pub fn is_source_envelope(value: &Value) -> bool {
    let Some(obj) = value.as_object() else {
        return false;
    };
    let Some(ok) = obj.get("ok").and_then(Value::as_bool) else {
        return false;
    };
    if ok {
        obj.contains_key("data")
    } else {
        obj.contains_key("error")
    }
}

pub fn is_business_rejection(value: &Value) -> bool {
    let Some(obj) = value.as_object() else {
        return false;
    };
    if obj.get("ok").and_then(Value::as_bool) != Some(false) {
        return false;
    }
    if obj.contains_key("error") {
        return false;
    }
    obj.get("code")
        .and_then(Value::as_str)
        .map(|c| BUSINESS_REJECTION_CODES.contains(&c))
        .unwrap_or(false)
}

/// 旧音源原样返回；业务否定原样返回；v2 成功取 `data`；v2 失败返回错误（等价抛 Error）。
pub fn unwrap_source_result(value: Value) -> Result<Value, SourceContractError> {
    if is_business_rejection(&value) || !is_source_envelope(&value) {
        return Ok(value);
    }
    let obj = value.as_object().expect("envelope checked object");
    if obj.get("ok").and_then(Value::as_bool) == Some(true) {
        return Ok(obj.get("data").cloned().unwrap_or(Value::Null));
    }
    let error = obj.get("error");
    let error_obj = error.and_then(Value::as_object);
    let code = error_obj
        .and_then(|e| e.get("code"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("INTERNAL")
        .to_string();
    let message = error_obj
        .and_then(|e| e.get("message"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("unknown source error")
        .to_string();
    let retryable = match error_obj.and_then(|e| e.get("retryable")) {
        Some(v) if !v.is_null() => v.as_bool().unwrap_or_else(|| crate::utils::js::js_truthy(v)),
        _ => get_error_retryable(&code),
    };
    let stage = error_obj
        .and_then(|e| e.get("stage"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let source = error_obj
        .and_then(|e| e.get("source"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let detail = error_obj.and_then(|e| e.get("detail")).cloned();
    Err(SourceContractError {
        code,
        message,
        retryable,
        stage,
        source,
        detail,
    })
}

fn unique_filtered(item: Option<&Value>, predicate: impl Fn(&Value) -> bool) -> Vec<Value> {
    let Some(Value::Array(arr)) = item else {
        return Vec::new();
    };
    let mut out: Vec<Value> = Vec::new();
    for v in arr {
        if !predicate(v) {
            continue;
        }
        if !out.iter().any(|existing| existing == v) {
            out.push(v.clone());
        }
    }
    out
}

/// 只保留 music 源，过滤未知 action / 非法音质并去重。
pub fn normalize_source_info(raw: &Value) -> Map<String, Value> {
    let mut output = Map::new();
    let Some(raw_obj) = raw.as_object() else {
        return output;
    };
    for (source, value) in raw_obj {
        let Some(item) = value.as_object() else {
            continue;
        };
        if item.get("type").and_then(Value::as_str) != Some("music") {
            continue;
        }
        let actions = unique_filtered(item.get("actions"), is_source_action);
        let qualitys = unique_filtered(item.get("qualitys"), is_source_quality);
        let name = item
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let owner = normalize_fallback_owner(item.get("fallbackOwner"));
        output.insert(
            source.clone(),
            json!({
                "name": name,
                "type": "music",
                "actions": actions,
                "qualitys": qualitys,
                "fallbackOwner": owner.as_str(),
            }),
        );
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_and_retryable() {
        assert!(is_source_action(&json!("musicUrl")));
        assert!(!is_source_action(&json!("unknown")));
        assert!(is_source_quality(&json!("flac24bit")));
        assert!(!is_source_quality(&json!("999k")));
        assert!(get_error_retryable("NETWORK_TIMEOUT"));
        assert!(!get_error_retryable("PREVIEW_FRAGMENT"));
        assert_eq!(normalize_fallback_owner(Some(&json!("source"))), FallbackOwner::Source);
        assert_eq!(normalize_fallback_owner(None), FallbackOwner::Host);
        assert!(!should_host_fallback(Some("source")));
        assert!(should_host_fallback(None));
    }

    #[test]
    fn unwrap_business_and_envelopes() {
        let raw = json!({"url": "https://x"});
        assert_eq!(unwrap_source_result(raw.clone()).unwrap(), raw);

        let rejection = json!({"ok": false, "code": "UNSUPPORTED_ACTION", "message": "no"});
        assert!(is_business_rejection(&rejection));
        assert_eq!(unwrap_source_result(rejection.clone()).unwrap(), rejection);

        let not_business = json!({"ok": false, "code": "NOT_AUDIO"});
        assert!(!is_business_rejection(&not_business));
        assert_eq!(unwrap_source_result(not_business.clone()).unwrap(), not_business);

        let ok = json!({"ok": true, "data": {"url": "u"}, "meta": {"x": 1}});
        assert_eq!(unwrap_source_result(ok).unwrap(), json!({"url": "u"}));

        let failure = json!({"ok": false, "error": {"code": "RATE_LIMIT", "message": "busy", "stage": "request"}});
        assert!(is_source_envelope(&failure));
        let err = unwrap_source_result(failure).unwrap_err();
        assert_eq!(err.code, "RATE_LIMIT");
        assert_eq!(err.message, "busy");
        assert!(err.retryable);
        assert_eq!(err.display_message(), "RATE_LIMIT: busy");
        assert_eq!(err.stage.as_deref(), Some("request"));

        let explicit = json!({"ok": false, "error": {"code": "NETWORK_ERROR", "message": "", "retryable": false}});
        let err = unwrap_source_result(explicit).unwrap_err();
        assert!(!err.retryable);
        assert_eq!(err.display_message(), "NETWORK_ERROR: unknown source error");
    }

    #[test]
    fn normalize_source_shapes() {
        let raw = json!({
            "kw": {
                "name": "KW",
                "type": "music",
                "actions": ["musicUrl", "bad", "musicUrl", "lyric"],
                "qualitys": ["128k", "999k", "128k", "flac"],
                "fallbackOwner": "source"
            },
            "tx": {"name": 1, "type": "music"},
            "skip": {"type": "lyric", "actions": ["musicUrl"]},
            "bad": "string"
        });
        let out = normalize_source_info(&raw);
        assert_eq!(out.len(), 2);
        assert_eq!(out["kw"]["name"], json!("KW"));
        assert_eq!(out["kw"]["actions"], json!(["musicUrl", "lyric"]));
        assert_eq!(out["kw"]["qualitys"], json!(["128k", "flac"]));
        assert_eq!(out["kw"]["fallbackOwner"], json!("source"));
        assert_eq!(out["tx"]["name"], json!(""));
        assert_eq!(out["tx"]["actions"], json!([]));
        assert_eq!(out["tx"]["fallbackOwner"], json!("host"));
    }
}