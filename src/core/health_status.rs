//! 对应原 `src/core/healthStatus.ts`：音源健康状态分类、摘要与质量档矩阵（纯逻辑）。
//! 单一状态模型：4 主状态 + reason，表格与摘要共用 `classify_health_main_state`。

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::utils::js::{number_or_zero, value_to_number};

pub const HEALTH_MAIN_STATES: [HealthMainState; 4] = [
    HealthMainState::Available,
    HealthMainState::Degraded,
    HealthMainState::Paused,
    HealthMainState::Off,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HealthMainState {
    Available,
    Degraded,
    Paused,
    Off,
}

impl HealthMainState {
    pub fn as_str(self) -> &'static str {
        match self {
            HealthMainState::Available => "available",
            HealthMainState::Degraded => "degraded",
            HealthMainState::Paused => "paused",
            HealthMainState::Off => "off",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HealthTone {
    Ok,
    Warn,
    Bad,
    Muted,
}

impl HealthTone {
    pub fn as_str(self) -> &'static str {
        match self {
            HealthTone::Ok => "ok",
            HealthTone::Warn => "warn",
            HealthTone::Bad => "bad",
            HealthTone::Muted => "muted",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HealthMainReason {
    Eligible,
    PendingSample,
    Degraded,
    PlaybackFailed,
    ResolveFailed,
    RateLimited,
    QualityOpen,
    QualityHalfOpen,
    FaultDomainOpen,
    QualityShortCircuit,
    PreviewCooldown,
    ChainBlocked,
    SourceSleeping,
    AutoOffProbe,
    UserOff,
    DefaultOff,
}

impl HealthMainReason {
    pub fn as_str(self) -> &'static str {
        match self {
            HealthMainReason::Eligible => "ELIGIBLE",
            HealthMainReason::PendingSample => "PENDING_SAMPLE",
            HealthMainReason::Degraded => "DEGRADED",
            HealthMainReason::PlaybackFailed => "PLAYBACK_FAILED",
            HealthMainReason::ResolveFailed => "RESOLVE_FAILED",
            HealthMainReason::RateLimited => "RATE_LIMITED",
            HealthMainReason::QualityOpen => "QUALITY_OPEN",
            HealthMainReason::QualityHalfOpen => "QUALITY_HALF_OPEN",
            HealthMainReason::FaultDomainOpen => "FAULT_DOMAIN_OPEN",
            HealthMainReason::QualityShortCircuit => "QUALITY_SHORT_CIRCUIT",
            HealthMainReason::PreviewCooldown => "PREVIEW_COOLDOWN",
            HealthMainReason::ChainBlocked => "CHAIN_BLOCKED",
            HealthMainReason::SourceSleeping => "SOURCE_SLEEPING",
            HealthMainReason::AutoOffProbe => "AUTO_OFF_PROBE",
            HealthMainReason::UserOff => "USER_OFF",
            HealthMainReason::DefaultOff => "DEFAULT_OFF",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HealthMainResult {
    pub state: HealthMainState,
    pub reason: HealthMainReason,
    pub tone: HealthTone,
    pub key: &'static str,
}

/// 原版 `HealthStatusItem` 的 JSON 兼容反序列化形态。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HealthStatusItem {
    pub enabled: bool,
    pub sleeping: bool,
    pub state: String,
    pub success_rate: Option<f64>,
    pub health_score: f64,
    pub req_count: Option<f64>,
    pub probe_count: Option<f64>,
    pub play_dead: Option<bool>,
    pub resolve_dead: Option<bool>,
    pub rate_limited: Option<bool>,
    pub rate_limit_active: Option<bool>,
    pub user_enabled: Option<bool>,
    pub auto_off: Option<bool>,
    pub off_reason: Option<String>,
    pub off_at: Option<f64>,
    /// 音源 v10.x 快照的权威只读裁决：带时必须优先于页面自行推断。
    pub eligible: Option<bool>,
    pub eligibility_reason: Option<String>,
    pub eligibility_code: Option<String>,
    pub platform_eligibility: Option<Map<String, Value>>,
}

pub fn has_health_sample(item: &HealthStatusItem) -> bool {
    (item.req_count.unwrap_or(0.0)) > 0.0 || (item.probe_count.unwrap_or(0.0)) > 0.0
}

fn make(state: HealthMainState, reason: HealthMainReason, key: &'static str, tone: HealthTone) -> HealthMainResult {
    HealthMainResult { state, reason, tone, key }
}

fn classify_ineligible_reason(reason: Option<&str>) -> Option<HealthMainResult> {
    let r = reason.unwrap_or("").to_lowercase();
    let result = match r.as_str() {
        "user-off" => make(HealthMainState::Off, HealthMainReason::UserOff, "health_main_off", HealthTone::Muted),
        "default-off" => make(HealthMainState::Off, HealthMainReason::DefaultOff, "health_main_off", HealthTone::Muted),
        "auto-off" => make(HealthMainState::Paused, HealthMainReason::AutoOffProbe, "health_main_paused", HealthTone::Muted),
        "sleeping" => make(HealthMainState::Paused, HealthMainReason::SourceSleeping, "health_main_paused", HealthTone::Muted),
        "play-dead" => make(HealthMainState::Paused, HealthMainReason::PlaybackFailed, "health_main_paused", HealthTone::Muted),
        "resolve-dead" => make(HealthMainState::Paused, HealthMainReason::ResolveFailed, "health_main_paused", HealthTone::Muted),
        "fault-domain-open" => make(HealthMainState::Degraded, HealthMainReason::FaultDomainOpen, "health_main_degraded", HealthTone::Warn),
        "quality-short-circuit" => make(HealthMainState::Degraded, HealthMainReason::QualityShortCircuit, "health_main_degraded", HealthTone::Warn),
        "preview_cooldown" | "preview-cooldown" => make(HealthMainState::Degraded, HealthMainReason::PreviewCooldown, "health_main_degraded", HealthTone::Warn),
        "rate-limited" => make(HealthMainState::Degraded, HealthMainReason::RateLimited, "health_main_degraded", HealthTone::Warn),
        "open" => make(HealthMainState::Degraded, HealthMainReason::QualityOpen, "health_main_degraded", HealthTone::Warn),
        "half-open" => make(HealthMainState::Degraded, HealthMainReason::QualityHalfOpen, "health_main_degraded", HealthTone::Warn),
        _ => return None,
    };
    Some(result)
}

/// 单一裁决：关闭/暂停优先，其次待采样、降级、可用。
pub fn classify_health_main_state(item: &HealthStatusItem, sampled: bool) -> HealthMainResult {
    let off_reason = item.off_reason.as_deref();
    if off_reason == Some("USER_OFF") {
        return make(HealthMainState::Off, HealthMainReason::UserOff, "health_main_off", HealthTone::Muted);
    }
    if off_reason == Some("DEFAULT_OFF") {
        return make(HealthMainState::Off, HealthMainReason::DefaultOff, "health_main_off", HealthTone::Muted);
    }
    if off_reason == Some("AUTO_OFF_PROBE") || item.auto_off == Some(true) {
        return make(HealthMainState::Paused, HealthMainReason::AutoOffProbe, "health_main_paused", HealthTone::Muted);
    }
    if off_reason == Some("SLEEPING") {
        return make(HealthMainState::Paused, HealthMainReason::SourceSleeping, "health_main_paused", HealthTone::Muted);
    }
    if off_reason == Some("PLAY_DEAD") || item.play_dead == Some(true) {
        return make(HealthMainState::Paused, HealthMainReason::PlaybackFailed, "health_main_paused", HealthTone::Muted);
    }
    if item.resolve_dead == Some(true) {
        return make(HealthMainState::Paused, HealthMainReason::ResolveFailed, "health_main_paused", HealthTone::Muted);
    }
    if item.eligible == Some(false) {
        if let Some(blocked) = classify_ineligible_reason(item.eligibility_reason.as_deref()) {
            return blocked;
        }
        return make(HealthMainState::Degraded, HealthMainReason::ChainBlocked, "health_main_degraded", HealthTone::Warn);
    }
    if !sampled {
        return make(HealthMainState::Available, HealthMainReason::PendingSample, "health_main_available", HealthTone::Ok);
    }
    if item.rate_limit_active == Some(true) || item.rate_limited == Some(true) {
        return make(HealthMainState::Degraded, HealthMainReason::RateLimited, "health_main_degraded", HealthTone::Warn);
    }
    if item.state == "open" {
        return make(HealthMainState::Degraded, HealthMainReason::QualityOpen, "health_main_degraded", HealthTone::Warn);
    }
    if item.state == "half-open" {
        return make(HealthMainState::Degraded, HealthMainReason::QualityHalfOpen, "health_main_degraded", HealthTone::Warn);
    }
    if item.success_rate == Some(0.0) && item.health_score < 0.0 {
        return make(HealthMainState::Degraded, HealthMainReason::Degraded, "health_main_degraded", HealthTone::Warn);
    }
    make(HealthMainState::Available, HealthMainReason::Eligible, "health_main_available", HealthTone::Ok)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockedPlatform {
    pub platform: String,
    pub reason: Option<String>,
    pub code: Option<String>,
}

/// 多平台源被逐平台资格门挡下的平台列表（按平台名排序）。
pub fn get_blocked_platforms(item: &HealthStatusItem) -> Vec<BlockedPlatform> {
    let Some(map) = item.platform_eligibility.as_ref() else {
        return Vec::new();
    };
    let mut out: Vec<BlockedPlatform> = map
        .iter()
        .filter_map(|(platform, v)| {
            let obj = v.as_object()?;
            if obj.get("eligible") != Some(&Value::Bool(false)) {
                return None;
            }
            Some(BlockedPlatform {
                platform: platform.clone(),
                reason: obj.get("reason").and_then(Value::as_str).map(str::to_string),
                code: obj.get("code").and_then(Value::as_str).map(str::to_string),
            })
        })
        .collect();
    out.sort_by(|a, b| a.platform.cmp(&b.platform));
    out
}

/// 状态胶囊点击目标：关闭/暂停态点击即恢复启用，可用/降级态点击停用。
pub fn resolve_toggle_enabled(item: &HealthStatusItem, sampled: Option<bool>) -> bool {
    let sampled = sampled.unwrap_or_else(|| has_health_sample(item));
    let status = classify_health_main_state(item, sampled);
    matches!(status.state, HealthMainState::Off | HealthMainState::Paused)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub struct HealthSummary {
    pub available: usize,
    pub degraded: usize,
    pub paused: usize,
    pub off: usize,
}

pub fn empty_health_summary() -> HealthSummary {
    HealthSummary::default()
}

impl HealthSummary {
    pub fn add(&mut self, state: HealthMainState) {
        match state {
            HealthMainState::Available => self.available += 1,
            HealthMainState::Degraded => self.degraded += 1,
            HealthMainState::Paused => self.paused += 1,
            HealthMainState::Off => self.off += 1,
        }
    }
}

/// 摘要按 4 主状态统计；每个源只落一个状态，合计等于源数。
pub fn build_health_summary(items: &[HealthStatusItem]) -> HealthSummary {
    let mut summary = empty_health_summary();
    for item in items {
        summary.add(classify_health_main_state(item, has_health_sample(item)).state);
    }
    summary
}

pub const HEALTH_QUALITIES: [&str; 4] = ["128k", "320k", "flac", "flac24bit"];

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthQualityCell {
    pub quality: String,
    pub req: f64,
    pub success: f64,
    pub fail: f64,
    pub business_fail: f64,
    pub definitive_fail: f64,
    pub link_expired: f64,
    pub rate: Option<f64>,
    pub avg_time: Option<f64>,
    pub state: String,
    pub rate_limited: bool,
    pub has_sample: bool,
}

/// F16：质量档矩阵。固定四档顺序，逐档给出请求/成功/失败/耗时/熔断/限流。
pub fn build_quality_matrix_rows(item: &Value) -> Vec<HealthQualityCell> {
    let by_quality = item.get("byQuality").and_then(Value::as_object);
    HEALTH_QUALITIES
        .iter()
        .map(|&quality| {
            let empty = Map::new();
            let q = by_quality
                .and_then(|map| map.get(quality))
                .and_then(Value::as_object)
                .unwrap_or(&empty);
            let req = number_or_zero(q.get("req"));
            let success = number_or_zero(q.get("success"));
            let fail = number_or_zero(q.get("fail"));
            let business_fail = number_or_zero(q.get("businessFail"));
            let definitive_fail = number_or_zero(q.get("definitiveFail"));
            let link_expired = number_or_zero(q.get("linkExpired"));
            let optional_number = |key: &str| -> Option<f64> {
                match q.get(key) {
                    None | Some(Value::Null) => None,
                    Some(v) => {
                        let n = value_to_number(Some(v));
                        if n.is_finite() { Some(n) } else { None }
                    }
                }
            };
            let state = match q.get("state").and_then(Value::as_str) {
                Some("open") => "open",
                Some("half-open") => "half-open",
                _ => "closed",
            };
            HealthQualityCell {
                quality: quality.to_string(),
                req,
                success,
                fail,
                business_fail,
                definitive_fail,
                link_expired,
                rate: optional_number("rate"),
                avg_time: optional_number("avgTime"),
                state: state.to_string(),
                rate_limited: q.get("rateLimited") == Some(&Value::Bool(true)),
                has_sample: req > 0.0 || success > 0.0 || fail > 0.0 || definitive_fail > 0.0 || link_expired > 0.0,
            }
        })
        .collect()
}

/// R71：`loadHealth` 的 loading 归属判定。
pub fn should_clear_health_loading(silent: bool, seq: u64, owner_seq: u64) -> bool {
    !silent && seq == owner_seq
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn item(v: Value) -> HealthStatusItem {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn classification_precedence_and_summary() {
        let pending = item(json!({"enabled": true, "sleeping": false, "state": "closed", "successRate": null, "healthScore": 0}));
        let r = classify_health_main_state(&pending, has_health_sample(&pending));
        assert_eq!(r.state, HealthMainState::Available);
        assert_eq!(r.reason, HealthMainReason::PendingSample);
        let off = item(json!({"offReason": "USER_OFF", "eligible": false, "eligibilityReason": "rate-limited"}));
        assert_eq!(classify_health_main_state(&off, true).reason, HealthMainReason::UserOff);
        let ineligible = item(json!({"eligible": false, "eligibilityReason": "quality-short-circuit"}));
        let r = classify_health_main_state(&ineligible, true);
        assert_eq!(r.state, HealthMainState::Degraded);
        assert_eq!(r.reason, HealthMainReason::QualityShortCircuit);
        let blocked = item(json!({"eligible": false, "eligibilityReason": "weird"}));
        assert_eq!(classify_health_main_state(&blocked, true).reason, HealthMainReason::ChainBlocked);
        let bad = item(json!({"state": "open", "reqCount": 3, "successRate": 0.0, "healthScore": -1.0}));
        assert_eq!(classify_health_main_state(&bad, true).reason, HealthMainReason::QualityOpen);
        let degraded = item(json!({"reqCount": 3, "successRate": 0.0, "healthScore": -1.0}));
        assert_eq!(classify_health_main_state(&degraded, true).reason, HealthMainReason::Degraded);
        let summary = build_health_summary(&[pending.clone(), off, ineligible, degraded]);
        assert_eq!(summary, HealthSummary { available: 1, degraded: 2, paused: 0, off: 1 });
        assert!(!resolve_toggle_enabled(&pending, None));
        let user_off = item(json!({"offReason": "USER_OFF"}));
        assert!(resolve_toggle_enabled(&user_off, Some(true)));
        let ok = item(json!({"reqCount": 1, "state": "closed", "successRate": 1.0, "healthScore": 100.0}));
        assert!(!resolve_toggle_enabled(&ok, None));
    }

    #[test]
    fn blocked_platforms_and_quality_matrix() {
        let it = item(json!({
            "platformEligibility": {
                "wy": {"eligible": false, "reason": "USER_OFF", "code": "X"},
                "kw": {"eligible": true},
                "tx": {"eligible": false, "reason": null, "code": null}
            }
        }));
        let blocked = get_blocked_platforms(&it);
        assert_eq!(blocked.iter().map(|b| b.platform.as_str()).collect::<Vec<_>>(), vec!["tx", "wy"]);
        assert_eq!(blocked[1].reason.as_deref(), Some("USER_OFF"));
        let rows = build_quality_matrix_rows(&json!({
            "byQuality": {
                "320k": {"req": "4", "success": 3, "fail": 1, "rate": 0.75, "state": "open", "rateLimited": true},
                "flac": {"req": 0, "rate": null, "state": "bad"}
            }
        }));
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].quality, "128k");
        assert!(!rows[0].has_sample);
        assert_eq!(rows[1].req, 4.0);
        assert_eq!(rows[1].rate, Some(0.75));
        assert!(rows[1].rate_limited);
        assert_eq!(rows[1].state, "open");
        assert!(rows[1].has_sample);
        assert_eq!(rows[2].rate, None);
        assert_eq!(rows[2].state, "closed");
        assert!(should_clear_health_loading(false, 2, 2));
        assert!(!should_clear_health_loading(true, 2, 2));
        assert!(!should_clear_health_loading(false, 1, 2));
    }
}