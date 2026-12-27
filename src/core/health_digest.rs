//! 对应原 `src/core/healthDigest.ts`：真机健康摘要（纯函数，v8.17 阶段 3）。
//! 只做「事件 → 摘要」：不含网络、不含存储；隐私边界只统计次数与错误码。
//! 输入事件采用原版 healthLog 的 JSON 字段（camelCase）。

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::core::license::verify::now_ms;
use crate::utils::js::{js_string, math_round, utf16_truncate, value_to_number};

pub const DIGEST_SCHEMA: &str = "lx-health-digest/1";
pub const DIGEST_WINDOW_HOURS: i64 = 24;
pub const DIGEST_RECENT_EVENTS_MAX: usize = 200;

#[derive(Debug, Clone, Default)]
pub struct DigestMeta {
    pub device_id: String,
    pub model: Option<String>,
    pub android: Option<String>,
    pub app_version: String,
    pub build: Option<i64>,
    pub source_version: Option<String>,
    pub now: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DigestSourceCount {
    pub total: i64,
    pub ok: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DigestBucket {
    pub total: i64,
    pub ok: i64,
    pub by_source: Map<String, Value>,
    pub by_quality: Map<String, Value>,
}

impl DigestBucket {
    fn new() -> Self {
        Self { total: 0, ok: 0, by_source: Map::new(), by_quality: Map::new() }
    }
}

fn increment(map: &mut Map<String, Value>, key: &str, ok: bool) {
    if !map.contains_key(key) {
        map.insert(
            key.to_string(),
            serde_json::to_value(DigestSourceCount { total: 0, ok: 0 }).unwrap(),
        );
    }
    let row = map.get_mut(key).and_then(Value::as_object_mut).unwrap();
    let total = row.get("total").and_then(Value::as_i64).unwrap_or(0) + 1;
    row.insert("total".to_string(), Value::from(total));
    if ok {
        let ok_count = row.get("ok").and_then(Value::as_i64).unwrap_or(0) + 1;
        row.insert("ok".to_string(), Value::from(ok_count));
    }
}

fn count(target: &mut DigestBucket, src: Option<&Value>, quality: Option<&Value>, ok: bool) {
    let src_key = clip_value(src, 40).unwrap_or_else(|| "unknown".to_string());
    increment(&mut target.by_source, &src_key, ok);
    let q_key = clip_value(quality, 12).unwrap_or_else(|| "unknown".to_string());
    increment(&mut target.by_quality, &q_key, ok);
}

fn clip_value(value: Option<&Value>, max: usize) -> Option<String> {
    match value {
        Some(Value::String(s)) => Some(utf16_truncate(s, max)),
        _ => None,
    }
}

fn clip_str(value: &str, max: usize) -> String {
    utf16_truncate(value, max)
}

fn non_null<'a>(obj: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    obj.get(key).filter(|v| !v.is_null())
}

fn nullish_or<'a>(obj: &'a Map<String, Value>, key1: &str, key2: &str) -> Option<&'a Value> {
    non_null(obj, key1).or_else(|| non_null(obj, key2))
}

fn iso_from_ms(ts_ms: f64) -> String {
    let millis = ts_ms as i64;
    match DateTime::<Utc>::from_timestamp_millis(millis) {
        Some(dt) => dt.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string(),
        None => String::new(),
    }
}

fn js_num_string(n: f64) -> String {
    if n.is_nan() {
        "NaN".to_string()
    } else if n == f64::INFINITY {
        "Infinity".to_string()
    } else if n == f64::NEG_INFINITY {
        "-Infinity".to_string()
    } else if n.fract() == 0.0 && n >= i64::MIN as f64 && n <= i64::MAX as f64 {
        (n as i64).to_string()
    } else {
        format!("{n}")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DigestDevice {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub android: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DigestApp {
    pub version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DigestSource {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DigestChainFailure {
    pub source: String,
    pub code: String,
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DigestChain {
    pub total: i64,
    pub ok: i64,
    pub failures: Vec<DigestChainFailure>,
    pub by_context: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DigestRecentEvent {
    pub at: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub q: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthDigest {
    pub schema: String,
    pub device: DigestDevice,
    pub app: DigestApp,
    pub source: DigestSource,
    pub generated_at: String,
    pub window_hours: i64,
    pub probe: DigestBucket,
    pub play: DigestBucket,
    pub preview: DigestBucket,
    pub chain: DigestChain,
    pub recent_events: Vec<DigestRecentEvent>,
}

fn event_ok(obj: &Map<String, Value>) -> bool {
    obj.get("ok").map(crate::utils::js::js_truthy).unwrap_or(false)
}

pub fn build_digest(events: &Value, meta: &DigestMeta) -> HealthDigest {
    let now = meta.now.unwrap_or_else(now_ms);
    let from = now - DIGEST_WINDOW_HOURS * 3600 * 1000;
    let upper = now + 60 * 1000;
    let items: Vec<&Map<String, Value>> = match events.as_array() {
        Some(arr) => arr
            .iter()
            .filter_map(|e| e.as_object())
            .filter(|e| match e.get("ts").and_then(Value::as_f64) {
                Some(ts) if ts >= from as f64 && ts <= upper as f64 => true,
                _ => false,
            })
            .collect(),
        None => Vec::new(),
    };

    let mut probe = DigestBucket::new();
    let mut play = DigestBucket::new();
    let mut preview = DigestBucket::new();
    let mut chain = DigestChain { total: 0, ok: 0, failures: Vec::new(), by_context: Map::new() };

    for e in &items {
        let src_raw = nullish_or(e, "sourceId", "platform");
        let event_name = e.get("event").and_then(Value::as_str);
        match event_name {
            Some("probe_result") => {
                probe.total += 1;
                if event_ok(e) {
                    probe.ok += 1;
                }
                count(&mut probe, src_raw, e.get("quality"), event_ok(e));
            }
            Some("play_result") => {
                if e.get("context").and_then(Value::as_str) == Some("probe") {
                    continue;
                }
                if e.get("fragment") == Some(&Value::Bool(true)) {
                    preview.total += 1;
                    if event_ok(e) {
                        preview.ok += 1;
                    }
                    count(&mut preview, src_raw, e.get("quality"), event_ok(e));
                    continue;
                }
                play.total += 1;
                if event_ok(e) {
                    play.ok += 1;
                }
                count(&mut play, src_raw, e.get("quality"), event_ok(e));
            }
            Some("chain_result") => {
                chain.total += 1;
                let ok = event_ok(e);
                if ok {
                    chain.ok += 1;
                }
                let ctx_key = clip_value(e.get("context"), 20).unwrap_or_else(|| "unknown".to_string());
                increment(&mut chain.by_context, &ctx_key, ok);
                if !ok && chain.failures.len() < 200 {
                    let source = clip_value(nullish_or(e, "sourceId", "platform"), 40)
                        .unwrap_or_else(|| "unknown".to_string());
                    let code = clip_value(e.get("code"), 40).unwrap_or_else(|| "UNKNOWN".to_string());
                    let ts = e.get("ts").and_then(Value::as_f64).unwrap_or(0.0);
                    let at = clip_str(&iso_from_ms(ts), 40);
                    chain.failures.push(DigestChainFailure { source, code, at });
                }
            }
            _ => {}
        }
    }

    let mut sorted_fail_events: Vec<&Map<String, Value>> = items
        .iter()
        .copied()
        .filter(|e| e.get("ok") == Some(&Value::Bool(false)))
        .filter(|e| e.get("event").and_then(Value::as_str) != Some("cache_hit"))
        .collect();
    sorted_fail_events.sort_by(|a, b| {
        let ta = a.get("ts").and_then(Value::as_f64).unwrap_or(0.0);
        let tb = b.get("ts").and_then(Value::as_f64).unwrap_or(0.0);
        tb.partial_cmp(&ta).unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut seen_failure_keys: HashSet<String> = HashSet::new();
    let mut failures: Vec<DigestRecentEvent> = Vec::new();
    for e in sorted_fail_events {
        let ts = e.get("ts").and_then(Value::as_f64).unwrap_or(0.0);
        let ts_str = js_string(e.get("ts"));
        let event_val = e.get("event");
        let event_str = js_string(event_val);
        let src_key = match non_null(e, "sourceId").or_else(|| non_null(e, "platform")) {
            Some(v) => js_string(Some(v)),
            None => String::new(),
        };
        let quality_key = match non_null(e, "quality") {
            Some(v) => js_string(Some(v)),
            None => String::new(),
        };
        let code_key = match non_null(e, "code") {
            Some(v) => js_string(Some(v)),
            None => String::new(),
        };
        let latency_num = match non_null(e, "latencyMs") {
            Some(v) => {
                if let Value::Number(n) = v {
                    n.as_f64().unwrap_or(f64::NAN)
                } else {
                    value_to_number(Some(v))
                }
            }
            None => 0.0,
        };
        let latency_rounded = math_round(latency_num);
        let key = format!(
            "{ts_str}|{event_str}|{src_key}|{quality_key}|{code_key}|{}",
            js_num_string(latency_rounded)
        );
        if !seen_failure_keys.insert(key) {
            continue;
        }
        let at = clip_str(&iso_from_ms(ts), 40);
        let kind = match event_val {
            Some(Value::String(s)) => clip_str(s, 40),
            _ => "unknown".to_string(),
        };
        let source = clip_value(nullish_or(e, "sourceId", "platform"), 40);
        let code = clip_value(e.get("code"), 40);
        let q = clip_value(e.get("quality"), 12);
        let ms = match e.get("latencyMs") {
            Some(Value::Number(n)) => {
                let raw = n.as_f64().unwrap_or(f64::NAN);
                let rounded = math_round(raw);
                if rounded.is_finite() {
                    Some(rounded.max(0.0).min(999_999.0) as i64)
                } else {
                    None
                }
            }
            _ => None,
        };
        failures.push(DigestRecentEvent { at, kind, source, code, q, ms });
        if failures.len() >= DIGEST_RECENT_EVENTS_MAX {
            break;
        }
    }

    HealthDigest {
        schema: DIGEST_SCHEMA.to_string(),
        device: DigestDevice {
            id: meta.device_id.clone(),
            model: meta.model.as_deref().map(|s| clip_str(s, 80)),
            android: meta.android.as_deref().map(|s| clip_str(s, 40)),
        },
        app: DigestApp {
            version: Some(clip_str(&meta.app_version, 32)).unwrap_or_else(|| "unknown".to_string()),
            build: meta.build,
        },
        source: DigestSource { version: meta.source_version.as_deref().map(|s| clip_str(s, 32)) },
        generated_at: iso_from_ms(now as f64),
        window_hours: DIGEST_WINDOW_HOURS,
        probe,
        play,
        preview,
        chain,
        recent_events: failures,
    }
}

/// 距上次成功上报是否已满 20h（启动/回前台时判断即可）。
pub fn should_upload_digest(last_upload_at: Option<i64>, now: i64) -> bool {
    match last_upload_at {
        None => true,
        Some(last) => now - last >= 20 * 3600 * 1000,
    }
}

/// 队列最多留 7 天，超期直接丢；最多保留最后 7 条。
pub fn prune_digest_queue<T: Clone>(queue: &[T], now: i64, at_of: impl Fn(&T) -> Option<f64>) -> Vec<T> {
    let kept: Vec<T> = queue
        .iter()
        .filter(|item| match at_of(item) {
            Some(at) if at.is_finite() => (now as f64) - at <= 7.0 * 864e5,
            _ => false,
        })
        .cloned()
        .collect();
    if kept.len() > 7 {
        kept[kept.len() - 7..].to_vec()
    } else {
        kept
    }
}

pub fn digest_issue_title(digest: &HealthDigest) -> String {
    format!(
        "[digest] {} {}",
        digest.device.id,
        utf16_truncate(&digest.generated_at, 10)
    )
}

pub fn digest_issue_body(digest: &HealthDigest) -> String {
    let json = serde_json::to_string(digest).unwrap_or_default();
    format!("```json\n{json}\n```\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn meta(now: i64) -> DigestMeta {
        DigestMeta {
            device_id: "0123456789abcdef".into(),
            model: Some("Pixel".into()),
            android: Some("15".into()),
            app_version: "1.9.4-b24".into(),
            build: Some(24),
            source_version: Some("10.12.0".into()),
            now: Some(now),
        }
    }

    #[test]
    fn builds_digest_buckets_and_failures() {
        let now = 1_700_000_000_000i64;
        let events = json!([
            {"ts": now - 1000, "event": "probe_result", "sourceId": "suyinKw", "quality": "320k", "ok": true},
            {"ts": now - 2000, "event": "play_result", "sourceId": "suyinKw", "quality": "flac", "ok": true, "context": "probe"},
            {"ts": now - 3000, "event": "play_result", "sourceId": "suyinWy", "quality": "320k", "ok": false, "context": "user"},
            {"ts": now - 4000, "event": "play_result", "sourceId": "suyinWy", "quality": "128k", "ok": true, "fragment": true},
            {"ts": now - 5000, "event": "chain_result", "sourceId": "suyinWy", "platform": "wy", "ok": false, "code": "NETWORK_ERROR", "context": "user"},
            {"ts": now - 5000, "event": "chain_result", "sourceId": "suyinWy", "platform": "wy", "ok": false, "code": "NETWORK_ERROR", "context": "user"},
            {"ts": now - 30 * 3600 * 1000, "event": "probe_result", "sourceId": "old", "ok": false}
        ]);
        let d = build_digest(&events, &meta(now));
        assert_eq!(d.schema, "lx-health-digest/1");
        assert_eq!(d.probe.total, 1);
        assert_eq!(d.probe.ok, 1);
        assert_eq!(d.play.total, 1);
        assert_eq!(d.play.ok, 0);
        assert_eq!(d.play.by_source["suyinWy"]["total"], 1);
        assert_eq!(d.preview.total, 1);
        assert_eq!(d.preview.by_quality["128k"]["ok"], 1);
        assert_eq!(d.chain.total, 2);
        assert_eq!(d.chain.ok, 0);
        assert_eq!(d.chain.failures.len(), 2);
        assert_eq!(d.chain.by_context["user"]["total"], 2);
        // recent_events 去重：两条重复 chain 事件只留一条
        assert_eq!(d.recent_events.len(), 2);
        assert_eq!(d.recent_events[0].kind, "play_result");
        assert_eq!(d.recent_events[1].kind, "chain_result");
        // 链事件没有 latencyMs，对应原版 typeof !== number -> undefined（JSON 中省略）
        assert_eq!(d.recent_events[1].ms, None);
        assert_eq!(digest_issue_title(&d), "[digest] 0123456789abcdef 2023-11-14");
        assert!(digest_issue_body(&d).starts_with("```json\n{"));
        assert!(!d.to_json().contains("old"));
    }

    impl HealthDigest {
        fn to_json(&self) -> String {
            serde_json::to_string(self).unwrap()
        }
    }

    #[test]
    fn upload_window_and_queue_prune() {
        let now = 1_700_000_000_000i64;
        assert!(should_upload_digest(None, now));
        assert!(!should_upload_digest(Some(now - 19 * 3600 * 1000), now));
        assert!(should_upload_digest(Some(now - 20 * 3600 * 1000), now));
        let q: Vec<Value> = (0..10)
            .map(|i| json!({"at": now - (10 - i) * 3600 * 1000, "i": i}))
            .chain(std::iter::once(json!({"at": now - 8 * 864_000_000, "i": 99})))
            .collect();
        let pruned = prune_digest_queue(&q, now, |v| v.get("at").and_then(Value::as_f64));
        assert_eq!(pruned.len(), 7);
        assert_eq!(pruned[0]["i"], json!(3));
        assert_eq!(pruned[6]["i"], json!(9));
    }
}