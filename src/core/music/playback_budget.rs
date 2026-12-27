//! 对应原 `src/core/music/playbackBudget.ts`：播放取链预算与 attempts 账本（纯逻辑部分）。
//!
//! 异步竞速函数（raceWithBudget / racePlaybackCandidates）在宿主异步运行时接入时
//! 按同一契约实现；此处先固定预算、错误码、错误对象与调用分类口径。

use std::sync::OnceLock;

use regex::Regex;
use serde_json::{Map, Value};

pub const PLAYBACK_BUDGET_MS: i64 = 24_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackStage {
    Primary,
    Fallback,
}

impl PlaybackStage {
    pub fn as_str(self) -> &'static str {
        match self {
            PlaybackStage::Primary => "primary",
            PlaybackStage::Fallback => "fallback",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackOwner {
    Host,
    Source,
}

impl PlaybackOwner {
    pub fn as_str(self) -> &'static str {
        match self {
            PlaybackOwner::Host => "host",
            PlaybackOwner::Source => "source",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackAttempt {
    /// 实际子源/provider id（如 suyinKuwo）；失败时是尝试过的平台 id。
    pub source: String,
    /// 请求所属平台（kw/wy/tx/kg/mg），用于区分「平台失败」与「子源失败」。
    pub platform: Option<String>,
    pub owner: PlaybackOwner,
    pub stage: PlaybackStage,
    pub ok: bool,
    pub code: String,
    pub latency_ms: f64,
    pub requested_quality: Option<String>,
    pub delivered_quality: Option<String>,
}

impl PlaybackAttempt {
    /// 与原版 TypeScript 接口一致的 JSON 形态（省略 undefined 字段）。
    pub fn to_json(&self) -> Value {
        let mut obj = Map::new();
        obj.insert("source".to_string(), Value::String(self.source.clone()));
        if let Some(platform) = &self.platform {
            obj.insert("platform".to_string(), Value::String(platform.clone()));
        }
        obj.insert("owner".to_string(), Value::String(self.owner.as_str().to_string()));
        obj.insert("stage".to_string(), Value::String(self.stage.as_str().to_string()));
        obj.insert("ok".to_string(), Value::Bool(self.ok));
        obj.insert("code".to_string(), Value::String(self.code.clone()));
        obj.insert("latencyMs".to_string(), json_number(self.latency_ms));
        if let Some(q) = &self.requested_quality {
            obj.insert("requestedQuality".to_string(), Value::String(q.clone()));
        }
        if let Some(q) = &self.delivered_quality {
            obj.insert("deliveredQuality".to_string(), Value::String(q.clone()));
        }
        Value::Object(obj)
    }
}

fn json_number(n: f64) -> Value {
    if n.fract() == 0.0 && n >= i64::MIN as f64 && n <= i64::MAX as f64 {
        Value::from(n as i64)
    } else {
        serde_json::Number::from_f64(n).map(Value::Number).unwrap_or(Value::Null)
    }
}

/// 主源归谁：源声明 source 即源内换源；其余（缺省/host）由宿主兜底。
pub fn resolve_playback_owner(fallback_owner: Option<&str>) -> PlaybackOwner {
    if fallback_owner == Some("source") {
        PlaybackOwner::Source
    } else {
        PlaybackOwner::Host
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaybackBudget {
    pub started_at: i64,
    pub deadline: i64,
    pub total_ms: i64,
}

pub fn create_playback_budget(now: i64, total_ms: i64) -> PlaybackBudget {
    PlaybackBudget { started_at: now, deadline: now + total_ms, total_ms }
}

pub fn create_playback_budget_default(now: i64) -> PlaybackBudget {
    create_playback_budget(now, PLAYBACK_BUDGET_MS)
}

pub fn remaining_budget_ms(budget: &PlaybackBudget, now: i64) -> i64 {
    (budget.deadline - now).max(0)
}

pub fn is_budget_exhausted(budget: &PlaybackBudget, now: i64) -> bool {
    remaining_budget_ms(budget, now) <= 0
}

/// `err.code` 优先（非空字符串原样保留），其次 message 前缀 `^([A-Z_]+):`，否则 PLAY_FAIL。
pub fn classify_playback_error_code(err: &Value) -> String {
    if let Some(code) = err.get("code").and_then(Value::as_str).filter(|s| !s.is_empty()) {
        return code.to_string();
    }
    let message = err.get("message").and_then(Value::as_str).unwrap_or("");
    static PREFIX_RE: OnceLock<Regex> = OnceLock::new();
    let re = PREFIX_RE.get_or_init(|| Regex::new(r"^([A-Z_]+):").unwrap());
    re.captures(message).map(|c| c[1].to_string()).unwrap_or_else(|| "PLAY_FAIL".to_string())
}

#[derive(Debug, Clone, PartialEq)]
pub struct BudgetExhaustedError {
    pub message: String,
    pub code: String,
    pub retryable: bool,
    pub attempts: Vec<PlaybackAttempt>,
}

impl std::fmt::Display for BudgetExhaustedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for BudgetExhaustedError {}

pub fn budget_exhausted_message() -> String {
    format!("BUDGET_EXHAUSTED: 取链预算耗尽({}s)", PLAYBACK_BUDGET_MS / 1000)
}

pub fn create_budget_exhausted_error(attempts: Vec<PlaybackAttempt>) -> BudgetExhaustedError {
    BudgetExhaustedError {
        message: budget_exhausted_message(),
        code: "BUDGET_EXHAUSTED".to_string(),
        retryable: true,
        attempts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn budget_and_attempt_json() {
        let budget = create_playback_budget(1000, 5000);
        assert_eq!(remaining_budget_ms(&budget, 2500), 3500);
        assert_eq!(remaining_budget_ms(&budget, 9000), 0);
        assert!(is_budget_exhausted(&budget, 6000));
        assert_eq!(resolve_playback_owner(Some("source")), PlaybackOwner::Source);
        assert_eq!(resolve_playback_owner(None), PlaybackOwner::Host);
        let attempt = PlaybackAttempt {
            source: "suyinKuwo".into(),
            platform: Some("kw".into()),
            owner: PlaybackOwner::Host,
            stage: PlaybackStage::Primary,
            ok: false,
            code: "NETWORK_ERROR".into(),
            latency_ms: 120.0,
            requested_quality: Some("320k".into()),
            delivered_quality: None,
        };
        let v = attempt.to_json();
        assert_eq!(v["latencyMs"], json!(120));
        assert_eq!(v["stage"], json!("primary"));
        assert!(v.get("deliveredQuality").is_none());
        assert_eq!(classify_playback_error_code(&json!({"code": "MY_CODE"})), "MY_CODE");
        assert_eq!(classify_playback_error_code(&json!({"message": "NETWORK_ERROR: x"})), "NETWORK_ERROR");
        assert_eq!(classify_playback_error_code(&json!({"message": "x"})), "PLAY_FAIL");
        let err = create_budget_exhausted_error(vec![attempt]);
        assert_eq!(err.message, "BUDGET_EXHAUSTED: 取链预算耗尽(24s)");
        assert_eq!(err.code, "BUDGET_EXHAUSTED");
        assert!(err.retryable);
    }
}