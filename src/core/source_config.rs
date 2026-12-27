//! 对应原 `src/core/sourceConfig.ts`：音源配置契约（键表/默认值/上下限/校验/注入过滤）。
//! 这是 App 侧唯一一份配置键表，Health 面板与启动注入都从这里读。

use std::collections::BTreeMap;
use serde_json::{Map, Number, Value};

pub type SourceConfigValue = Value;

pub const NUMERIC_CONFIG_KEYS: &[&str] = &[
    "cacheTtlMs", "cacheTtlHighQualityMs", "failCacheNotFoundMs", "failCacheExpiredMs",
    "breakerThreshold", "breakerCooldownMs", "rateLimitBackoffMs", "maxConcurrency",
    "rateWindowMs", "rateWindowMax", "healthCheckIntervalMs", "healthCheckJitterRatio",
    "healthCheckPauseRetryMs", "raceBudgetMs", "raceBudgetFloorMs", "raceBatchSize",
    "raceBatchStaggerMs", "raceMatchWaitMs", "coldStartTimeoutMs", "coldStartProbeTimeoutMs",
    "coldStartWarmTtlMs", "qualityShortCircuitSamples", "qualityShortCircuitProbeMs",
    "verifyTimeoutMs", "verifyMinOriginalSec", "verifyDurRatio", "verifyDurGapSec",
    "verifyDurMaxRatio", "verifyDurMaxGapSec", "allFailShortTtlMs", "playDeadReviveMs",
    "memoryMapMax",
];

pub const BOOL_CONFIG_KEYS: &[&str] = &[
    "verifyDelivery", "truthfulQuality", "qualityFloor", "verifyOnCacheHit", "previewUrlPreFilter",
    "fragmentFallback", "qualityShortCircuit", "coldStartWarmEnabled", "crossPlatformEnabled",
];

pub const SECRET_CONFIG_KEYS: &[&str] = &["cxzjaWyToken", "yunmgeKwToken"];
pub const SECRET_VALUE_MAX_LEN: usize = 512;
pub const SECRET_MASK: &str = "***已设置***";

pub const ZERO_ALLOWED_KEYS: &[&str] = &["verifyDurRatio", "verifyDurGapSec"];

pub const CONFIG_LABEL_PREFIX: &str = "health_cfg_label_";
pub const CONFIG_DESC_PREFIX: &str = "health_cfg_desc_";

#[derive(Debug, Clone, Copy)]
pub struct NumericConfigSpec {
    pub unit: &'static str,
    pub ms_per_unit: Option<f64>,
    pub presets: &'static [f64],
    pub default: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct ParamLimits {
    pub min: Option<f64>,
    pub max: Option<f64>,
}

pub fn config_label_key(key: &str) -> String {
    format!("{CONFIG_LABEL_PREFIX}{key}")
}

pub fn config_desc_key(key: &str) -> String {
    format!("{CONFIG_DESC_PREFIX}{key}")
}

pub fn numeric_config_spec(key: &str) -> Option<NumericConfigSpec> {
    let spec = match key {
        "cacheTtlMs" => NumericConfigSpec { unit: "health_unit_hours", ms_per_unit: Some(3_600_000.0), presets: &[1.0, 6.0, 12.0, 24.0, 168.0], default: 6.0 },
        "cacheTtlHighQualityMs" => NumericConfigSpec { unit: "health_unit_minutes", ms_per_unit: Some(60_000.0), presets: &[10.0, 30.0, 60.0, 120.0], default: 30.0 },
        "failCacheNotFoundMs" => NumericConfigSpec { unit: "health_unit_minutes", ms_per_unit: Some(60_000.0), presets: &[1.0, 5.0, 60.0, 360.0], default: 60.0 },
        "failCacheExpiredMs" => NumericConfigSpec { unit: "health_unit_seconds", ms_per_unit: Some(1000.0), presets: &[30.0, 60.0, 300.0], default: 60.0 },
        "breakerThreshold" => NumericConfigSpec { unit: "health_unit_times", ms_per_unit: None, presets: &[2.0, 3.0, 5.0, 10.0], default: 3.0 },
        "breakerCooldownMs" => NumericConfigSpec { unit: "health_unit_minutes", ms_per_unit: Some(60_000.0), presets: &[0.5, 1.0, 3.0, 10.0], default: 3.0 },
        "rateLimitBackoffMs" => NumericConfigSpec { unit: "health_unit_seconds", ms_per_unit: Some(1000.0), presets: &[5.0, 10.0, 30.0, 60.0], default: 30.0 },
        "maxConcurrency" => NumericConfigSpec { unit: "health_unit_items", ms_per_unit: None, presets: &[1.0, 2.0, 3.0, 5.0], default: 2.0 },
        "rateWindowMs" => NumericConfigSpec { unit: "health_unit_seconds", ms_per_unit: Some(1000.0), presets: &[1.0, 3.0, 5.0], default: 3.0 },
        "rateWindowMax" => NumericConfigSpec { unit: "health_unit_times", ms_per_unit: None, presets: &[3.0, 5.0, 10.0, 20.0], default: 5.0 },
        "healthCheckIntervalMs" => NumericConfigSpec { unit: "health_unit_minutes", ms_per_unit: Some(60_000.0), presets: &[1.0, 5.0, 10.0, 30.0], default: 10.0 },
        "healthCheckJitterRatio" => NumericConfigSpec { unit: "health_unit_ratio", ms_per_unit: None, presets: &[0.05, 0.1, 0.2, 0.3], default: 0.1 },
        "healthCheckPauseRetryMs" => NumericConfigSpec { unit: "health_unit_seconds", ms_per_unit: Some(1000.0), presets: &[30.0, 60.0, 120.0, 300.0], default: 60.0 },
        "raceBudgetMs" => NumericConfigSpec { unit: "health_unit_seconds", ms_per_unit: Some(1000.0), presets: &[5.0, 8.0, 12.0, 15.0], default: 12.0 },
        "raceBudgetFloorMs" => NumericConfigSpec { unit: "health_unit_seconds", ms_per_unit: Some(1000.0), presets: &[1.0, 2.0, 3.0, 5.0], default: 3.0 },
        "raceBatchSize" => NumericConfigSpec { unit: "health_unit_items", ms_per_unit: None, presets: &[1.0, 2.0, 3.0, 5.0], default: 3.0 },
        "raceBatchStaggerMs" => NumericConfigSpec { unit: "health_unit_ms", ms_per_unit: None, presets: &[100.0, 300.0, 500.0], default: 300.0 },
        "raceMatchWaitMs" => NumericConfigSpec { unit: "health_unit_seconds", ms_per_unit: Some(1000.0), presets: &[0.3, 0.6, 1.0, 2.0], default: 0.6 },
        "coldStartTimeoutMs" => NumericConfigSpec { unit: "health_unit_seconds", ms_per_unit: Some(1000.0), presets: &[2.0, 5.0, 8.0, 15.0], default: 5.0 },
        "coldStartProbeTimeoutMs" => NumericConfigSpec { unit: "health_unit_seconds", ms_per_unit: Some(1000.0), presets: &[10.0, 20.0, 30.0, 60.0], default: 30.0 },
        "coldStartWarmTtlMs" => NumericConfigSpec { unit: "health_unit_minutes", ms_per_unit: Some(60_000.0), presets: &[1.0, 5.0, 10.0, 30.0], default: 5.0 },
        "qualityShortCircuitSamples" => NumericConfigSpec { unit: "health_unit_times", ms_per_unit: None, presets: &[2.0, 3.0, 5.0, 10.0], default: 3.0 },
        "qualityShortCircuitProbeMs" => NumericConfigSpec { unit: "health_unit_minutes", ms_per_unit: Some(60_000.0), presets: &[30.0, 60.0, 180.0, 360.0], default: 60.0 },
        "verifyTimeoutMs" => NumericConfigSpec { unit: "health_unit_ms", ms_per_unit: None, presets: &[1000.0, 2000.0, 3000.0, 5000.0], default: 3000.0 },
        "verifyMinOriginalSec" => NumericConfigSpec { unit: "health_unit_seconds", ms_per_unit: None, presets: &[30.0, 60.0, 90.0, 120.0], default: 90.0 },
        "verifyDurRatio" => NumericConfigSpec { unit: "health_unit_ratio", ms_per_unit: None, presets: &[0.4, 0.5, 0.6, 0.8], default: 0.6 },
        "verifyDurGapSec" => NumericConfigSpec { unit: "health_unit_seconds", ms_per_unit: None, presets: &[5.0, 10.0, 15.0, 30.0], default: 15.0 },
        "verifyDurMaxRatio" => NumericConfigSpec { unit: "health_unit_ratio", ms_per_unit: None, presets: &[1.2, 1.5, 2.0, 3.0], default: 1.5 },
        "verifyDurMaxGapSec" => NumericConfigSpec { unit: "health_unit_seconds", ms_per_unit: None, presets: &[60.0, 180.0, 300.0, 600.0], default: 180.0 },
        "allFailShortTtlMs" => NumericConfigSpec { unit: "health_unit_minutes", ms_per_unit: Some(60_000.0), presets: &[0.5, 1.0, 5.0], default: 0.5 },
        "playDeadReviveMs" => NumericConfigSpec { unit: "health_unit_minutes", ms_per_unit: Some(60_000.0), presets: &[5.0, 10.0, 30.0, 60.0], default: 5.0 },
        "memoryMapMax" => NumericConfigSpec { unit: "health_unit_rows", ms_per_unit: None, presets: &[500.0, 1000.0, 2000.0, 5000.0], default: 2000.0 },
        _ => return None,
    };
    Some(spec)
}

pub fn param_limits(key: &str) -> Option<ParamLimits> {
    let limits = match key {
        "cacheTtlMs" => ParamLimits { min: None, max: Some(604_800_000.0) },
        "cacheTtlHighQualityMs" => ParamLimits { min: None, max: Some(604_800_000.0) },
        "failCacheNotFoundMs" => ParamLimits { min: None, max: Some(86_400_000.0) },
        "failCacheExpiredMs" => ParamLimits { min: None, max: Some(3_600_000.0) },
        "breakerThreshold" => ParamLimits { min: None, max: Some(20.0) },
        "breakerCooldownMs" => ParamLimits { min: None, max: Some(1_800_000.0) },
        "rateLimitBackoffMs" => ParamLimits { min: None, max: Some(300_000.0) },
        "maxConcurrency" => ParamLimits { min: None, max: Some(5.0) },
        "rateWindowMs" => ParamLimits { min: None, max: Some(10_000.0) },
        "rateWindowMax" => ParamLimits { min: None, max: Some(20.0) },
        "healthCheckIntervalMs" => ParamLimits { min: Some(60_000.0), max: None },
        "healthCheckJitterRatio" => ParamLimits { min: Some(0.0), max: Some(0.5) },
        "healthCheckPauseRetryMs" => ParamLimits { min: Some(1000.0), max: Some(300_000.0) },
        "raceBudgetMs" => ParamLimits { min: None, max: Some(15_000.0) },
        "raceBudgetFloorMs" => ParamLimits { min: None, max: Some(15_000.0) },
        "raceBatchSize" => ParamLimits { min: None, max: Some(10.0) },
        "raceBatchStaggerMs" => ParamLimits { min: None, max: Some(2000.0) },
        "raceMatchWaitMs" => ParamLimits { min: None, max: Some(5000.0) },
        "coldStartTimeoutMs" => ParamLimits { min: None, max: Some(30_000.0) },
        "coldStartProbeTimeoutMs" => ParamLimits { min: None, max: Some(60_000.0) },
        "coldStartWarmTtlMs" => ParamLimits { min: None, max: Some(3_600_000.0) },
        "qualityShortCircuitSamples" => ParamLimits { min: None, max: Some(20.0) },
        "qualityShortCircuitProbeMs" => ParamLimits { min: None, max: Some(86_400_000.0) },
        "verifyTimeoutMs" => ParamLimits { min: Some(500.0), max: Some(10_000.0) },
        "verifyMinOriginalSec" => ParamLimits { min: None, max: Some(3600.0) },
        "verifyDurRatio" => ParamLimits { min: None, max: Some(1.0) },
        "verifyDurGapSec" => ParamLimits { min: None, max: Some(300.0) },
        "verifyDurMaxRatio" => ParamLimits { min: Some(1.0), max: Some(3.0) },
        "verifyDurMaxGapSec" => ParamLimits { min: Some(1.0), max: Some(1800.0) },
        "allFailShortTtlMs" => ParamLimits { min: None, max: Some(600_000.0) },
        "playDeadReviveMs" => ParamLimits { min: None, max: Some(7_200_000.0) },
        "memoryMapMax" => ParamLimits { min: Some(1.0), max: Some(20_000.0) },
        _ => return None,
    };
    Some(limits)
}

pub fn bool_config_default(key: &str) -> Option<bool> {
    match key {
        "verifyDelivery" => Some(true),
        "truthfulQuality" => Some(true),
        "qualityFloor" => Some(true),
        "verifyOnCacheHit" => Some(true),
        "previewUrlPreFilter" => Some(false),
        "fragmentFallback" => Some(true),
        "qualityShortCircuit" => Some(true),
        "coldStartWarmEnabled" => Some(true),
        "crossPlatformEnabled" => Some(true),
        _ => None,
    }
}

pub fn is_numeric_key(key: &str) -> bool {
    NUMERIC_CONFIG_KEYS.contains(&key)
}
pub fn is_bool_key(key: &str) -> bool {
    BOOL_CONFIG_KEYS.contains(&key)
}
pub fn is_secret_key(key: &str) -> bool {
    SECRET_CONFIG_KEYS.contains(&key)
}
pub fn is_source_key(key: &str) -> bool {
    is_numeric_key(key) || is_bool_key(key)
}
fn is_zero_allowed_key(key: &str) -> bool {
    ZERO_ALLOWED_KEYS.contains(&key)
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn has_control_char(text: &str) -> bool {
    text.chars().any(|c| (c as u32) < 32 || (c as u32) == 127)
}

fn is_valid_secret_token(token: &str) -> bool {
    !token.chars().any(|c| c.is_whitespace()) && !has_control_char(token)
}

fn within_limits(key: &str, value: f64) -> bool {
    match param_limits(key) {
        None => true,
        Some(limits) => {
            if let Some(min) = limits.min {
                if value < min {
                    return false;
                }
            }
            if let Some(max) = limits.max {
                if value > max {
                    return false;
                }
            }
            true
        }
    }
}

fn is_allowed_number(key: &str, value: f64) -> bool {
    if !value.is_finite() {
        return false;
    }
    if value < 0.0 {
        return false;
    }
    if value == 0.0 && !is_zero_allowed_key(key) {
        return false;
    }
    within_limits(key, value)
}

fn json_number(value: f64) -> Value {
    if value.is_finite() && value.fract() == 0.0 && value >= i64::MIN as f64 && value <= i64::MAX as f64 {
        Value::Number(Number::from(value as i64))
    } else {
        Value::Number(Number::from_f64(value).unwrap_or_else(|| Number::from(0)))
    }
}

fn json_value_strict_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        _ => a == b,
    }
}

/// 启动注入：只把音源契约内的合法键写进 __lxSourceConfig。
pub fn filter_config_for_injection(saved: &Value) -> Map<String, Value> {
    let mut out = Map::new();
    let Some(obj) = saved.as_object() else { return out };
    for (key, value) in obj {
        if is_secret_key(key) {
            let Some(raw) = value.as_str() else { continue };
            let token = raw.trim();
            if token.is_empty() || utf16_len(token) > SECRET_VALUE_MAX_LEN {
                continue;
            }
            if !is_valid_secret_token(token) {
                continue;
            }
            out.insert(key.clone(), Value::String(token.to_string()));
            continue;
        }
        if !is_source_key(key) {
            continue;
        }
        if is_bool_key(key) {
            if let Value::Bool(b) = value {
                out.insert(key.clone(), Value::Bool(*b));
            }
            continue;
        }
        if is_numeric_key(key) {
            if let Some(num) = value.as_f64() {
                if value.is_number() && is_allowed_number(key, num) {
                    out.insert(key.clone(), value.clone());
                }
            }
        }
    }
    out
}

fn js_math_round(value: f64) -> f64 {
    if !value.is_finite() {
        value
    } else {
        (value + 0.5).floor()
    }
}

pub fn ms_to_display(key: &str, ms_value: f64) -> f64 {
    match numeric_config_spec(key).and_then(|spec| spec.ms_per_unit) {
        None => ms_value,
        Some(ms_per_unit) => js_math_round(ms_value / ms_per_unit * 100.0) / 100.0,
    }
}

pub fn display_to_ms(key: &str, display_value: f64) -> f64 {
    match numeric_config_spec(key).and_then(|spec| spec.ms_per_unit) {
        None => display_value,
        Some(ms_per_unit) => js_math_round(display_value * ms_per_unit),
    }
}

#[derive(Debug, Clone, Default)]
pub struct ConfigUpdateResult {
    pub updates: Map<String, Value>,
    pub errors: Map<String, Value>,
}

fn parse_js_number(text: &str) -> Option<f64> {
    let t = text.trim();
    if t.is_empty() {
        return Some(0.0);
    }
    let lower = t.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("0x") {
        return u64::from_str_radix(rest, 16).ok().map(|n| n as f64);
    }
    if let Some(rest) = lower.strip_prefix("0o") {
        return u64::from_str_radix(rest, 8).ok().map(|n| n as f64);
    }
    if let Some(rest) = lower.strip_prefix("0b") {
        return u64::from_str_radix(rest, 2).ok().map(|n| n as f64);
    }
    match lower.as_str() {
        "infinity" | "+infinity" | "-infinity" => {
            return Some(if lower.starts_with('-') { f64::NEG_INFINITY } else { f64::INFINITY })
        }
        _ => {}
    }
    t.parse::<f64>().ok()
}

/// 从全量校验结果中筛出真正变化的键。
pub fn pick_changed_updates(
    config_data: Option<&Map<String, Value>>,
    updates: &Map<String, Value>,
) -> Map<String, Value> {
    let mut changed = Map::new();
    for (key, value) in updates {
        if is_secret_key(key) {
            let was_set = config_data
                .and_then(|c| c.get(key))
                .and_then(Value::as_str)
                .map(|s| s == SECRET_MASK)
                .unwrap_or(false);
            if was_set || value.as_str() != Some("") {
                changed.insert(key.clone(), value.clone());
            }
            continue;
        }
        let same = config_data
            .and_then(|c| c.get(key))
            .map(|current| json_value_strict_eq(current, value))
            .unwrap_or(false);
        if !same {
            changed.insert(key.clone(), value.clone());
        }
    }
    changed
}

/// 保存校验：存在任一错误就整次不提交，由 UI 逐项提示。
pub fn build_config_updates(
    config_data: Option<&Map<String, Value>>,
    inputs: &BTreeMap<String, String>,
    bools: &Map<String, Value>,
    secrets: &BTreeMap<String, String>,
) -> ConfigUpdateResult {
    let mut updates = Map::new();
    let mut errors = Map::new();
    let Some(config_data) = config_data else {
        errors.insert("__form".to_string(), Value::String("not-in-source".to_string()));
        return ConfigUpdateResult { updates, errors };
    };
    let error = |errors: &mut Map<String, Value>, key: &str, code: &str| {
        errors.insert(key.to_string(), Value::String(code.to_string()));
    };

    for (key, raw) in inputs {
        if !is_numeric_key(key) {
            error(&mut errors, key, "not-in-source");
            continue;
        }
        if !config_data.contains_key(key) {
            error(&mut errors, key, "not-in-source");
            continue;
        }
        let text = raw.trim();
        if text.is_empty() {
            error(&mut errors, key, "empty");
            continue;
        }
        let Some(num) = parse_js_number(text) else {
            error(&mut errors, key, "not-number");
            continue;
        };
        if !num.is_finite() {
            error(&mut errors, key, "not-number");
            continue;
        }
        if num < 0.0 {
            error(&mut errors, key, "negative");
            continue;
        }
        let value = display_to_ms(key, num);
        if value == 0.0 && !is_zero_allowed_key(key) {
            error(&mut errors, key, "zero-not-allowed");
            continue;
        }
        if let Some(limits) = param_limits(key) {
            if let Some(min) = limits.min {
                if value < min {
                    error(&mut errors, key, "below-min");
                    continue;
                }
            }
            if let Some(max) = limits.max {
                if value > max {
                    error(&mut errors, key, "above-max");
                    continue;
                }
            }
        }
        updates.insert(key.to_string(), json_number(value));
    }

    // 跨字段校验：冷启动单源超时不得超过竞速总预算
    let effective_ms = |key: &str| -> Option<f64> {
        let text = inputs.get(key).map(|s| s.trim()).unwrap_or("");
        if !text.is_empty() {
            if let Some(num) = parse_js_number(text) {
                if num.is_finite() && num >= 0.0 {
                    return Some(display_to_ms(key, num));
                }
            }
        }
        config_data.get(key).and_then(Value::as_f64)
    };
    if !errors.contains_key("raceBudgetMs") && !errors.contains_key("coldStartTimeoutMs") {
        if let (Some(total), Some(cold)) = (effective_ms("raceBudgetMs"), effective_ms("coldStartTimeoutMs")) {
            if cold > total {
                error(&mut errors, "coldStartTimeoutMs", "above-total-budget");
            }
        }
    }

    for key in BOOL_CONFIG_KEYS {
        if !config_data.contains_key(*key) {
            continue;
        }
        let Some(value) = bools.get(*key) else {
            error(&mut errors, key, "missing");
            continue;
        };
        match value {
            Value::Bool(b) => {
                updates.insert((*key).to_string(), Value::Bool(*b));
            }
            _ => error(&mut errors, key, "not-boolean"),
        }
    }

    for (key, raw) in secrets {
        if !is_secret_key(key) {
            error(&mut errors, key, "not-in-source");
            continue;
        }
        if !config_data.contains_key(key) {
            error(&mut errors, key, "not-in-source");
            continue;
        }
        let token = raw.trim();
        if utf16_len(token) > SECRET_VALUE_MAX_LEN {
            error(&mut errors, key, "token-too-long");
            continue;
        }
        if !token.is_empty() && !is_valid_secret_token(token) {
            error(&mut errors, key, "token-invalid");
            continue;
        }
        updates.insert(key.to_string(), Value::String(token.to_string()));
    }

    if !errors.is_empty() {
        return ConfigUpdateResult { updates: Map::new(), errors };
    }
    ConfigUpdateResult { updates, errors }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn key_sets_match_count() {
        assert_eq!(NUMERIC_CONFIG_KEYS.len(), 32);
        assert_eq!(BOOL_CONFIG_KEYS.len(), 9);
        assert_eq!(SECRET_CONFIG_KEYS.len(), 2);
        assert_eq!(numeric_config_spec("verifyDurRatio").unwrap().default, 0.6);
    }

    #[test]
    fn filter_injection_drops_invalid_and_keeps_secrets() {
        let saved = json!({
            "cacheTtlMs": 21600000,
            "verifyDelivery": true,
            "cxzjaWyToken": "  abc  ",
            "yunmgeKwToken": "bad token",
            "deadKey": 1,
            "maxConcurrency": 0,
            "verifyDurRatio": 0
        });
        let out = filter_config_for_injection(&saved);
        assert_eq!(out.get("cacheTtlMs"), Some(&json!(21600000)));
        assert_eq!(out.get("verifyDelivery"), Some(&json!(true)));
        assert_eq!(out.get("cxzjaWyToken"), Some(&json!("abc")));
        assert_eq!(out.get("yunmgeKwToken"), None);
        assert_eq!(out.get("deadKey"), None);
        assert_eq!(out.get("maxConcurrency"), None);
        assert_eq!(out.get("verifyDurRatio"), Some(&json!(0)));
    }

    #[test]
    fn build_updates_validates_each_field_and_cross_field() {
        let config = json!({
            "cacheTtlMs": 21600000,
            "raceBudgetMs": 12000,
            "coldStartTimeoutMs": 5000,
            "verifyDelivery": true,
            "cxzjaWyToken": "***已设置***"
        });
        let config = config.as_object().unwrap();
        let mut inputs = BTreeMap::new();
        inputs.insert("cacheTtlMs".into(), "6".into());
        inputs.insert("raceBudgetMs".into(), "10".into());
        inputs.insert("coldStartTimeoutMs".into(), "12".into());
        let mut bools = Map::new();
        bools.insert("verifyDelivery".into(), json!(true));
        let mut secrets = BTreeMap::new();
        secrets.insert("cxzjaWyToken".into(), "".into());
        let res = build_config_updates(Some(config), &inputs, &bools, &secrets);
        assert_eq!(res.errors.get("coldStartTimeoutMs"), Some(&json!("above-total-budget")));
        assert!(res.updates.is_empty());

        inputs.insert("coldStartTimeoutMs".into(), "5".into());
        bools.insert("previewUrlPreFilter".into(), json!(true)); // config 中无该键，跳过
        let res = build_config_updates(Some(config), &inputs, &bools, &secrets);
        assert!(res.errors.is_empty(), "errors={:?}", res.errors);
        assert_eq!(res.updates.get("cacheTtlMs"), Some(&json!(21600000)));
        assert_eq!(res.updates.get("coldStartTimeoutMs"), Some(&json!(5000)));
        assert_eq!(res.updates.get("cxzjaWyToken"), Some(&json!("")));

        let changed = pick_changed_updates(Some(config), &res.updates);
        assert_eq!(changed.len(), 2);
        assert_eq!(changed.get("raceBudgetMs"), Some(&json!(10000)));
        assert_eq!(changed.get("cxzjaWyToken"), Some(&json!("")));
    }
}