//! 对应原 `src/core/sourceHealthPersistence.ts`：源健康元数据宿主侧持久化（v2 白名单校验）。
//! 只保存健康统计/熔断/档位短路/播放摘除元数据，绝不保存 success URL、歌名、歌手、账号。

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{Map, Value};

use crate::plugins::storage::Storage;
use crate::core::license::verify::now_ms;

pub const HEALTH_STATE_VERSION: i64 = 2;
pub const HEALTH_STATE_ACCEPTED_VERSIONS: &[i64] = &[2];
pub const HEALTH_STATE_TTL_MS: i64 = 7 * 24 * 60 * 60 * 1000;
pub const HEALTH_STATE_FUTURE_TOLERANCE_MS: i64 = 60 * 60 * 1000;
pub const HEALTH_STATE_MAX_BYTES: usize = 256 * 1024;
pub const HEALTH_STATE_KEY_PREFIX: &str = "@___SOURCE_HEALTH___";
pub const HEALTH_STATE_CANONICAL_KEY: &str = "@___SOURCE_HEALTH___global";
pub const HEALTH_CONTROL_VERSION: i64 = 2;
pub const HEALTH_CONTROL_KEY: &str = "@___SOURCE_CONTROL___global";
pub const HEALTH_CONTROL_MAX_BYTES: usize = 64 * 1024;
pub const HEALTH_STATE_LEGACY_SOURCE_IDS: &[&str] = &["kw", "wy", "tx", "mg", "kg"];
const CANONICAL_REFRESH_MS: i64 = 60 * 60 * 1000;

type WriteCache = Mutex<HashMap<usize, (String, i64)>>;

fn canonical_write_cache() -> &'static WriteCache {
    static CACHE: OnceLock<WriteCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn control_write_cache() -> &'static WriteCache {
    static CACHE: OnceLock<WriteCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn state_fingerprint(state: &Value) -> String {
    let mut copy = state.clone();
    if let Some(obj) = copy.as_object_mut() {
        obj.remove("savedAt");
    }
    serde_json::to_string(&copy).unwrap_or_default()
}

fn control_fingerprint(state: &Value) -> String {
    let mut copy = state.clone();
    if let Some(obj) = copy.as_object_mut() {
        obj.insert("savedAt".to_string(), Value::from(0));
    }
    serde_json::to_string(&copy).unwrap_or_default()
}

/// 源健康 API 桥接；返回 None 代表源未导出对应函数（no-action）。
pub trait SourceHealthApi: Send + Sync {
    fn restore_health(&self, _state: &Value) -> Option<Result<Value, String>> {
        None
    }
    fn export_health(&self) -> Option<Result<Value, String>> {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreResult {
    pub restored: i64,
    pub controls_restored: i64,
    pub reason: Option<String>,
}

fn js_truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|x| x != 0.0 && !x.is_nan()).unwrap_or(false),
        Value::String(s) => !s.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

fn js_count(v: Option<&Value>, fallback: i64) -> i64 {
    match v {
        None | Some(Value::Null) => fallback,
        Some(v) => match v.as_f64() {
            Some(n) if n.is_finite() => n as i64,
            _ => 0,
        },
    }
}

const QUALITIES: &[&str] = &["128k", "320k", "flac", "flac24bit"];
const FORBIDDEN_KEYS: &[&str] = &[
    "url", "successurl", "failcache", "successcache", "cache", "songinfo", "musicinfo", "name",
    "singer", "account", "cookie", "token", "headers", "body",
];

fn is_plain_object(v: &Value) -> bool {
    v.is_object()
}

fn is_finite_number(v: &Value) -> bool {
    v.as_f64().map(f64::is_finite).unwrap_or(false)
}

fn is_source_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 {
        return false;
    }
    if !bytes[0].is_ascii_alphabetic() {
        return false;
    }
    bytes[1..].iter().all(|b| b.is_ascii_alphanumeric() || *b == b'_')
}

fn find_forbidden_key(value: &Value, path: &str) -> Option<String> {
    let obj = value.as_object()?;
    for (key, val) in obj {
        if FORBIDDEN_KEYS.iter().any(|f| f.eq_ignore_ascii_case(key)) {
            return Some(format!("{path}.{key}"));
        }
        if let Some(nested) = find_forbidden_key(val, &format!("{path}.{key}")) {
            return Some(nested);
        }
    }
    None
}

fn parse_source_version(version: &str) -> Option<Vec<f64>> {
    let parts: Vec<&str> = version.trim().split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    let mut nums = Vec::with_capacity(3);
    for p in parts {
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let n: f64 = p.parse().ok()?;
        if !n.is_finite() || n.fract() != 0.0 || n < 0.0 {
            return None;
        }
        nums.push(n);
    }
    Some(nums)
}

/// 旧版本数据（结构合法）必须可恢复，同版本可恢复，未来版本拒绝。
pub fn compare_source_version(state_version: &str, current_version: &str) -> &'static str {
    let (Some(a), Some(b)) = (parse_source_version(state_version), parse_source_version(current_version)) else {
        return "unknown";
    };
    for i in 0..3 {
        if a[i] != b[i] {
            return if a[i] < b[i] { "older" } else { "newer" };
        }
    }
    "same"
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn json_len(value: &Value) -> usize {
    serde_json::to_string(value).map(|s| utf16_len(&s)).unwrap_or(0)
}

#[derive(Debug, Clone, Default)]
pub struct SanitizeOpts {
    pub source_version: Option<String>,
    pub known_source_ids: Option<Vec<String>>,
    pub now: Option<i64>,
    pub max_bytes: Option<usize>,
}

/// 白名单校验；合法时返回原对象克隆，非法时返回原版 reason。
pub fn sanitize_source_health_state(input: &Value, opts: &SanitizeOpts) -> Result<Value, String> {
    let now = opts.now.unwrap_or_else(now_ms);
    let obj = input.as_object().ok_or_else(|| "state 必须是对象".to_string())?;
    let version_number = |v: Option<&Value>| -> Option<f64> {
        match v {
            Some(Value::Number(n)) => n.as_f64(),
            Some(Value::String(s)) => s.trim().parse::<f64>().ok(),
            Some(Value::Bool(b)) => Some(if *b { 1.0 } else { 0.0 }),
            Some(Value::Null) | None => Some(0.0),
            _ => None,
        }
    };
    let v_num = version_number(obj.get("v"));
    if !v_num.map(|n| HEALTH_STATE_ACCEPTED_VERSIONS.iter().any(|&v| v as f64 == n)).unwrap_or(false) {
        return Err("schema version 不符".to_string());
    }
    let source_version = match obj.get("sourceVersion").and_then(Value::as_str) {
        Some(s) if !s.is_empty() => s,
        _ => return Err("sourceVersion 非法".to_string()),
    };
    if let Some(expected) = opts.source_version.as_deref() {
        let relation = compare_source_version(source_version, expected);
        if relation == "newer" {
            return Err("sourceVersion 不符（快照来自更新的音源版本）".to_string());
        }
        if relation == "unknown" {
            return Err("sourceVersion 非法".to_string());
        }
    }
    let saved_at = match obj.get("savedAt") {
        Some(v) if is_finite_number(v) => v.as_f64().unwrap(),
        _ => return Err("savedAt 非法".to_string()),
    };
    let age = now as f64 - saved_at;
    if age < -(HEALTH_STATE_FUTURE_TOLERANCE_MS as f64) || age > (HEALTH_STATE_TTL_MS as f64) {
        return Err("savedAt 超出 TTL".to_string());
    }
    let max_bytes = opts.max_bytes.unwrap_or(HEALTH_STATE_MAX_BYTES);
    if json_len(input) > max_bytes {
        return Err("state 超过容量上限".to_string());
    }
    if let Some(forbidden) = find_forbidden_key(input, "state") {
        return Err(format!("禁止字段 {forbidden}"));
    }
    let Some(sources) = obj.get("sources").and_then(Value::as_object) else {
        return Err("sources 为空或非法".to_string());
    };
    if sources.is_empty() {
        return Err("sources 为空或非法".to_string());
    }
    let allowed = opts.known_source_ids.as_ref();
    let quality_short_circuit = match obj.get("qualityShortCircuit") {
        None => Value::Object(Map::new()),
        Some(v) if is_plain_object(v) => v.clone(),
        Some(_) => return Err("qualityShortCircuit 非法".to_string()),
    };
    for (key, at) in quality_short_circuit.as_object().unwrap() {
        let mut segs = key.split(':');
        let id = segs.next().unwrap_or("");
        let quality = segs.next().unwrap_or("");
        let valid = is_source_id(id)
            && allowed.map(|a| a.iter().any(|x| x == id)).unwrap_or(true)
            && QUALITIES.contains(&quality)
            && is_finite_number(at)
            && at.as_f64().unwrap_or(0.0) > 0.0;
        if !valid {
            return Err(format!("qualityShortCircuit.{key} 非法"));
        }
    }

    for (id, item) in sources {
        if !is_source_id(id) {
            return Err(format!("源 ID 非法 {id}"));
        }
        if let Some(allowed) = allowed {
            if !allowed.iter().any(|x| x == id) {
                return Err(format!("未知源 {id}"));
            }
        }
        let Some(item_obj) = item.as_object() else {
            return Err(format!("{id}.breaker 非法"));
        };
        if !item_obj.get("breaker").map(is_plain_object).unwrap_or(false) {
            return Err(format!("{id}.breaker 非法"));
        }
        let Some(by_quality) = item_obj.get("byQuality").and_then(Value::as_object) else {
            return Err(format!("{id}.byQuality 非法"));
        };
        if !item_obj.get("playDead").map(is_plain_object).unwrap_or(false) {
            return Err(format!("{id}.playDead 非法"));
        }
        for (quality, q) in by_quality {
            if !QUALITIES.contains(&quality.as_str()) || !q.is_object() {
                return Err(format!("{id}.byQuality.{quality} 非法"));
            }
            let q_obj = q.as_object().unwrap();
            if let Some(v) = q_obj.get("rateLimited") {
                if !v.is_boolean() {
                    return Err(format!("{id}.byQuality.{quality}.rateLimited 非法"));
                }
            }
            if let Some(v) = q_obj.get("rateLimitCount") {
                if !is_finite_number(v) || v.as_f64().unwrap_or(-1.0) < 0.0 {
                    return Err(format!("{id}.byQuality.{quality}.rateLimitCount 非法"));
                }
            }
            if let Some(v) = q_obj.get("rateLimitUntil") {
                if !is_finite_number(v) || v.as_f64().unwrap_or(-1.0) < 0.0 {
                    return Err(format!("{id}.byQuality.{quality}.rateLimitUntil 非法"));
                }
            }
        }
    }
    Ok(input.clone())
}

/// L0 控制态校验：用户意图是持久配置，不是健康快照。
pub fn sanitize_source_health_controls(input: &Value, now: i64, max_bytes: Option<usize>) -> Result<Value, String> {
    let obj = input.as_object().ok_or_else(|| "control 必须是对象".to_string())?;
    let version_matches = matches!(obj.get("v"), Some(Value::Number(n)) if n.as_f64() == Some(HEALTH_CONTROL_VERSION as f64));
    if !version_matches {
        return Err("control version 不符".to_string());
    }
    let saved_at = match obj.get("savedAt") {
        Some(v) if is_finite_number(v) => v.as_f64().unwrap(),
        _ => return Err("control savedAt 非法".to_string()),
    };
    let age = now as f64 - saved_at;
    if age < -(HEALTH_STATE_FUTURE_TOLERANCE_MS as f64) {
        return Err("control savedAt 在未来".to_string());
    }
    if json_len(input) > max_bytes.unwrap_or(HEALTH_CONTROL_MAX_BYTES) {
        return Err("control 超过容量上限".to_string());
    }
    let Some(controls) = obj.get("controls").and_then(Value::as_object) else {
        return Err("controls 非法".to_string());
    };
    if let Some(forbidden) = find_forbidden_key(input, "control") {
        return Err(format!("禁止字段 {forbidden}"));
    }
    if controls.is_empty() {
        return Err("controls 为空".to_string());
    }
    for (id, c) in controls {
        if !is_source_id(id) {
            return Err(format!("control 源 ID 非法 {id}"));
        }
        let Some(c_obj) = c.as_object() else {
            return Err(format!("controls.{id}.enabled 非法"));
        };
        if !matches!(c_obj.get("enabled"), Some(Value::Bool(_))) {
            return Err(format!("controls.{id}.enabled 非法"));
        }
        if let Some(v) = c_obj.get("manualOff") {
            if !v.is_boolean() {
                return Err(format!("controls.{id}.manualOff 非法"));
            }
        }
        if let Some(v) = c_obj.get("manualOffAt") {
            if !is_finite_number(v) || v.as_f64().unwrap_or(-1.0) < 0.0 {
                return Err(format!("controls.{id}.manualOffAt 非法"));
            }
        }
        if let Some(v) = c_obj.get("autoOff") {
            if !v.is_boolean() {
                return Err(format!("controls.{id}.autoOff 非法"));
            }
        }
        if let Some(v) = c_obj.get("autoOffAt") {
            if !is_finite_number(v) || v.as_f64().unwrap_or(-1.0) < 0.0 {
                return Err(format!("controls.{id}.autoOffAt 非法"));
            }
        }
        if let Some(v) = c_obj.get("autoOffReason") {
            if !v.is_null() && !v.is_string() {
                return Err(format!("controls.{id}.autoOffReason 非法"));
            }
        }
    }
    Ok(input.clone())
}

pub fn source_health_state_key(source_id: &str) -> String {
    format!("{HEALTH_STATE_KEY_PREFIX}{source_id}")
}

fn remove_legacy_keys(storage: &Storage) {
    for id in HEALTH_STATE_LEGACY_SOURCE_IDS {
        let _ = storage.remove_data(&source_health_state_key(id));
    }
}

fn read_canonical(storage: &Storage, source_version: &str, now: i64) -> Option<Value> {
    let raw = storage.get_data_raw(HEALTH_STATE_CANONICAL_KEY);
    let Some(raw_value) = raw else { return None };
    let opts = SanitizeOpts { source_version: Some(source_version.to_string()), now: Some(now), ..Default::default() };
    match sanitize_source_health_state(&raw_value, &opts) {
        Ok(state) => Some(state),
        Err(_) => {
            let _ = storage.remove_data(HEALTH_STATE_CANONICAL_KEY);
            None
        }
    }
}

pub fn read_source_health_controls(storage: &Storage, now: i64) -> Option<Value> {
    let raw = storage.get_data_raw(HEALTH_CONTROL_KEY)?;
    match sanitize_source_health_controls(&raw, now, None) {
        Ok(state) => Some(state),
        Err(_) => {
            let _ = storage.remove_data(HEALTH_CONTROL_KEY);
            None
        }
    }
}

pub fn write_source_health_controls(storage: &Storage, state: &Value, now: i64) -> bool {
    if sanitize_source_health_controls(state, now, None).is_err() {
        return false;
    }
    let fingerprint = control_fingerprint(state);
    let id = storage.backend_identity();
    if let Some((cached_fp, cached_at)) = control_write_cache().lock().unwrap().get(&id) {
        if cached_fp == &fingerprint && now - *cached_at < CANONICAL_REFRESH_MS {
            return true;
        }
    }
    if storage.save_data(HEALTH_CONTROL_KEY, state).is_err() {
        return false;
    }
    control_write_cache().lock().unwrap().insert(id, (fingerprint, now));
    true
}

pub fn read_source_health_state(storage: &Storage, source_id: &str, source_version: &str, now: i64) -> Option<Value> {
    if let Some(canonical) = read_canonical(storage, source_version, now) {
        return Some(canonical);
    }
    let key = source_health_state_key(source_id);
    let raw = storage.get_data_raw(&key)?;
    let opts = SanitizeOpts { source_version: Some(source_version.to_string()), now: Some(now), ..Default::default() };
    match sanitize_source_health_state(&raw, &opts) {
        Ok(state) => {
            // 旧平台键一次性提升为 canonical；只有写成功后才删除旧键，失败则保留可重试。
            if storage.save_data(HEALTH_STATE_CANONICAL_KEY, &state).is_ok() {
                canonical_write_cache()
                    .lock()
                    .unwrap()
                    .insert(storage.backend_identity(), (state_fingerprint(&state), now));
                remove_legacy_keys(storage);
            }
            Some(state)
        }
        Err(_) => {
            let _ = storage.remove_data(&key);
            None
        }
    }
}

pub fn write_source_health_state(storage: &Storage, _source_id: &str, state: &Value, now: i64) -> bool {
    let opts = SanitizeOpts { now: Some(now), ..Default::default() };
    if sanitize_source_health_state(state, &opts).is_err() {
        return false;
    }
    let fingerprint = state_fingerprint(state);
    let id = storage.backend_identity();
    if let Some((cached_fp, cached_at)) = canonical_write_cache().lock().unwrap().get(&id) {
        if cached_fp == &fingerprint && now - *cached_at < CANONICAL_REFRESH_MS {
            return true;
        }
    }
    if storage.save_data(HEALTH_STATE_CANONICAL_KEY, state).is_err() {
        return false;
    }
    canonical_write_cache().lock().unwrap().insert(id, (fingerprint, now));
    remove_legacy_keys(storage);
    true
}

/// 从独立控制 key + 健康快照恢复源状态（原 `restoreSourceHealth`）。
pub fn restore_source_health(
    apis: &HashMap<String, Arc<dyn SourceHealthApi>>,
    source_id: &str,
    source_version: &str,
    storage: &Storage,
    now: i64,
) -> RestoreResult {
    let Some(api) = apis.get(source_id) else {
        return RestoreResult { restored: 0, controls_restored: 0, reason: Some("no-action".to_string()) };
    };
    // no-action 判定等价于源未导出 restoreHealth：调用探针一次，None 即 no-action。
    let control = read_source_health_controls(storage, now);
    let mut controls_restored = 0i64;
    if let Some(control) = control.as_ref() {
        let control_state = {
            let mut obj = Map::new();
            obj.insert("v".to_string(), Value::from(HEALTH_CONTROL_VERSION));
            obj.insert("sourceVersion".to_string(), Value::String(source_version.to_string()));
            obj.insert("savedAt".to_string(), control.get("savedAt").cloned().unwrap_or(Value::Null));
            obj.insert("sources".to_string(), Value::Object(Map::new()));
            obj.insert("qualityShortCircuit".to_string(), Value::Object(Map::new()));
            obj.insert("controls".to_string(), control.get("controls").cloned().unwrap_or_else(|| Value::Object(Map::new())));
            Value::Object(obj)
        };
        match api.restore_health(&control_state) {
            None => {
                return RestoreResult { restored: 0, controls_restored: 0, reason: Some("no-action".to_string()) };
            }
            Some(Ok(res)) => {
                if res.get("ok").map(js_truthy).unwrap_or(false) {
                    let default_count = control.get("controls").and_then(Value::as_object).map(|m| m.len() as i64).unwrap_or(0);
                    controls_restored = js_count(res.get("controlsRestored"), default_count);
                }
            }
            Some(Err(_)) => { /* 控制恢复失败不阻断健康恢复 */ }
        }
    }
    let state = read_source_health_state(storage, source_id, source_version, now);
    let Some(state) = state else {
        return RestoreResult {
            restored: 0,
            controls_restored,
            reason: if control.is_some() { None } else { Some("no-state".to_string()) },
        };
    };
    let mut health = state.clone();
    if let Some(obj) = health.as_object_mut() {
        obj.insert("sourceVersion".to_string(), Value::String(source_version.to_string()));
        obj.remove("controls");
    }
    match api.restore_health(&health) {
        None => RestoreResult { restored: 0, controls_restored: 0, reason: Some("no-action".to_string()) },
        Some(Ok(res)) => {
            if res.get("ok").map(js_truthy).unwrap_or(false) {
                let restored = js_count(res.get("restored"), 1);
                RestoreResult { restored, controls_restored, reason: None }
            } else {
                let reason = match res.get("reason") {
                    None | Some(Value::Null) => "restore-rejected".to_string(),
                    Some(Value::String(s)) => s.clone(),
                    Some(other) => other.to_string(),
                };
                RestoreResult { restored: 0, controls_restored, reason: Some(reason) }
            }
        }
        Some(Err(err)) => RestoreResult { restored: 0, controls_restored, reason: Some(err) },
    }
}

/// 导出源健康 + 控制态并分别写入 canonical key / control key（原 `saveSourceHealth`）。
pub fn save_source_health(
    apis: &HashMap<String, Arc<dyn SourceHealthApi>>,
    source_id: &str,
    storage: &Storage,
    now: i64,
) -> bool {
    let Some(api) = apis.get(source_id) else { return false };
    let state = match api.export_health() {
        Some(Ok(state)) => state,
        _ => return false,
    };
    let controls = state.get("controls").filter(|v| js_truthy(v)).map(|controls| {
        let mut obj = Map::new();
        obj.insert("v".to_string(), Value::from(HEALTH_CONTROL_VERSION));
        obj.insert("savedAt".to_string(), state.get("savedAt").cloned().unwrap_or(Value::Null));
        obj.insert("controls".to_string(), controls.clone());
        Value::Object(obj)
    });
    let mut health = match state {
        Value::Object(obj) => Value::Object(obj),
        _ => Value::Object(Map::new()),
    };
    if let Some(obj) = health.as_object_mut() {
        obj.remove("controls");
    }
    let health_ok = write_source_health_state(storage, source_id, &health, now);
    let control_ok = match controls {
        Some(controls) => write_source_health_controls(storage, &controls, now),
        None => true,
    };
    health_ok && control_ok
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::storage::{MemoryStorage, Storage};
    use serde_json::json;

    fn valid_state(now: i64) -> Value {
        json!({
            "v": 2,
            "sourceVersion": "10.12.0",
            "savedAt": now - 1000,
            "sources": {
                "suyinKuwo": {
                    "breaker": {},
                    "byQuality": {
                        "320k": { "rateLimited": false, "rateLimitCount": 1, "rateLimitUntil": 0 }
                    },
                    "playDead": { "streak": 0, "deadline": 0 }
                }
            },
            "qualityShortCircuit": {
                "suyinKuwo:320k": 123456
            }
        })
    }

    #[test]
    fn sanitize_accepts_old_source_version_and_rejects_future_or_forbidden() {
        let now = 1_700_000_000_000;
        let state = valid_state(now);
        let opts = SanitizeOpts { source_version: Some("10.13.0".into()), now: Some(now), ..Default::default() };
        assert!(sanitize_source_health_state(&state, &opts).is_ok());
        // 旧版本可恢复、同版本可恢复
        assert_eq!(compare_source_version("10.12.0", "10.13.0"), "older");
        assert_eq!(compare_source_version("10.13.0", "10.13.0"), "same");
        // 未来版本拒绝
        let future_opts = SanitizeOpts { source_version: Some("10.11.0".into()), now: Some(now), ..Default::default() };
        assert!(sanitize_source_health_state(&state, &future_opts).unwrap_err().contains("更新的音源版本"));
        // 禁止字段
        let mut bad = state.clone();
        bad["sources"]["suyinKuwo"]["breaker"] = json!({"token": "x"});
        let err = sanitize_source_health_state(&bad, &SanitizeOpts { now: Some(now), ..Default::default() }).unwrap_err();
        assert!(err.contains("禁止字段 state.sources.suyinKuwo.breaker.token"));
        // TTL
        let expired = valid_state(now - HEALTH_STATE_TTL_MS - 1);
        assert!(sanitize_source_health_state(&expired, &SanitizeOpts { now: Some(now), ..Default::default() })
            .unwrap_err()
            .contains("TTL"));
    }

    #[test]
    fn storage_round_trip_and_canonical_promotion() {
        let backend = MemoryStorage::new();
        let storage = Storage::new(backend);
        let now = 1_700_000_000_000;
        let state = valid_state(now);
        // 写入旧槽位 kw，读取时提升到 canonical 并清掉旧 key
        storage.save_data(&source_health_state_key("kw"), &state).unwrap();
        let read = read_source_health_state(&storage, "kw", "10.12.0", now).unwrap();
        assert_eq!(read, state);
        assert!(storage.get_data_raw(&source_health_state_key("kw")).is_none());
        assert_eq!(storage.get_data_raw(HEALTH_STATE_CANONICAL_KEY).unwrap(), state);
        assert!(write_source_health_state(&storage, "kw", &state, now + 10));
        let controls = json!({
            "v": 2,
            "savedAt": now - 10,
            "controls": { "suyinKuwo": { "enabled": true, "manualOff": false, "manualOffAt": 0 } }
        });
        assert!(write_source_health_controls(&storage, &controls, now));
        assert_eq!(read_source_health_controls(&storage, now + 10).unwrap(), controls);
    }
}