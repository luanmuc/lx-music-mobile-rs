//! 对应原 `src/core/healthDiagnostics.ts` 与 `src/core/healthDiagnosticsView.ts`。
//! 纯函数、零网络、零文件依赖：事件聚合、异常规则、人话报告、诊断视图。
//! 事件与报告以 JSON Value 表示，便于直接消费原版 healthLog 事件。

use std::collections::{HashMap, HashSet};

use serde_json::{json, Map, Value};

use crate::utils::js::{js_string, js_truthy, math_round, utf16_truncate, value_to_number};

pub const EVIDENCE_MAX_EVENTS: usize = 1000;
pub const EVIDENCE_MAX_LOG_BYTES: usize = 64 * 1024;
pub const EVIDENCE_MAX_BYTES: usize = 2 * 1024 * 1024;
pub const EVIDENCE_MAX_TREND: usize = 200;
const HOUR: f64 = 60.0 * 60.0 * 1000.0;
const DAY: f64 = 24.0 * HOUR;

fn ev_ts(e: &Value) -> Option<f64> {
    e.as_object()?.get("ts")?.as_f64()
}

fn prop<'a>(e: &'a Value, key: &str) -> Option<&'a Value> {
    e.as_object()?.get(key)
}

fn prop_str<'a>(e: &'a Value, key: &str) -> Option<&'a str> {
    prop(e, key).and_then(Value::as_str)
}

fn is_nullish(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => true,
        _ => false,
    }
}

fn string_of(v: &Value) -> String {
    js_string(Some(v))
}

fn event_is(e: &Value, name: &str) -> bool {
    prop_str(e, "event") == Some(name)
}

fn is_chain_outcome(e: &Value) -> bool {
    (event_is(e, "chain_result") || event_is(e, "source_result"))
        && prop(e, "ok").map(Value::is_boolean).unwrap_or(false)
}

fn is_play_outcome(e: &Value) -> bool {
    event_is(e, "play_result") && prop(e, "ok").map(Value::is_boolean).unwrap_or(false)
}

fn is_probe_outcome(e: &Value) -> bool {
    event_is(e, "probe_result") && prop(e, "ok").map(Value::is_boolean).unwrap_or(false)
}

fn is_playback_start(e: &Value) -> bool {
    event_is(e, "playback_start") && prop(e, "ok").and_then(Value::as_bool) == Some(true)
}

fn is_preload_chain(e: &Value) -> bool {
    event_is(e, "chain_result") && prop_str(e, "context") == Some("preload")
}

fn is_legacy_chain(e: &Value) -> bool {
    if !event_is(e, "chain_result") {
        return false;
    }
    match prop(e, "context") {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s == "legacy",
        _ => false,
    }
}

fn is_user_chain_outcome(e: &Value) -> bool {
    if event_is(e, "source_result") {
        return prop(e, "ok").map(Value::is_boolean).unwrap_or(false);
    }
    if !event_is(e, "chain_result") {
        return false;
    }
    matches!(prop_str(e, "context"), Some("user") | Some("refresh"))
}

fn is_outcome(e: &Value) -> bool {
    is_chain_outcome(e) || is_play_outcome(e)
}

fn is_ok_true(e: &Value) -> bool {
    prop(e, "ok").and_then(Value::as_bool) == Some(true)
}

fn is_ok_false(e: &Value) -> bool {
    prop(e, "ok").and_then(Value::as_bool) == Some(false)
}

fn normalize_legacy_chain_contexts(events: &[Value]) -> (Vec<Value>, usize) {
    let mut played_trace_ids: HashSet<String> = HashSet::new();
    for e in events {
        if is_play_outcome(e) {
            if let Some(v) = prop(e, "traceId").filter(|v| !is_nullish(Some(v))) {
                let text = string_of(v);
                if !text.is_empty() {
                    played_trace_ids.insert(text);
                }
            }
        }
    }
    let mut migrated = 0usize;
    let normalized = events
        .iter()
        .map(|e| {
            if !event_is(e, "chain_result") || !is_nullish(prop(e, "context")) {
                return e.clone();
            }
            let trace_id = prop(e, "traceId")
                .filter(|v| !is_nullish(Some(v)))
                .map(string_of)
                .unwrap_or_default();
            if trace_id.is_empty() || !played_trace_ids.contains(&trace_id) {
                return e.clone();
            }
            migrated += 1;
            let mut obj = e.as_object().cloned().unwrap_or_default();
            obj.insert("context".to_string(), Value::String("user".to_string()));
            Value::Object(obj)
        })
        .collect();
    (normalized, migrated)
}

fn in_window(e: &Value, now: f64, ms: f64) -> bool {
    let Some(ts) = ev_ts(e) else { return false };
    ts <= now && ts > now - ms
}

fn p95(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let idx = ((sorted.len() as f64 * 0.95).ceil() - 1.0).max(0.0) as usize;
    Some(math_round(sorted[idx.min(sorted.len() - 1)]))
}

fn weight_of(e: &Value) -> f64 {
    let w = value_to_number(prop(e, "sampleWeight"));
    if w.is_finite() && w > 0.0 { w } else { 1.0 }
}

fn json_round_int(n: f64) -> Value {
    if n.is_finite() {
        Value::from(math_round(n) as i64)
    } else {
        Value::Null
    }
}

fn stats_of(list: &[&Value], covered: bool) -> Value {
    let total_f: f64 = list.iter().map(|e| weight_of(e)).sum();
    let ok_f: f64 = list.iter().filter(|e| is_ok_true(e)).map(|e| weight_of(e)).sum();
    let total = math_round(total_f) as i64;
    let ok = math_round(ok_f) as i64;
    let failed = total - ok;
    let latencies: Vec<f64> = list
        .iter()
        .map(|e| value_to_number(prop(e, "latencyMs")))
        .filter(|n| n.is_finite() && *n >= 0.0)
        .collect();
    let success_rate = if total != 0 {
        Value::from(ok as f64 / total as f64)
    } else {
        Value::Null
    };
    let p95_val = match p95(&latencies) {
        Some(v) => json_round_int(v),
        None => Value::Null,
    };
    json!({
        "total": total,
        "ok": ok,
        "failed": failed,
        "successRate": success_rate,
        "p95": p95_val,
        "covered": covered,
    })
}

fn covers_window(outcomes: &[&Value], now: f64, ms: f64) -> bool {
    if outcomes.is_empty() {
        return false;
    }
    let oldest = outcomes
        .iter()
        .filter_map(|e| ev_ts(e))
        .fold(f64::INFINITY, f64::min);
    oldest <= now - ms
}

fn source_of(e: &Value) -> String {
    if let Some(v) = prop(e, "sourceId") {
        if !v.is_null() && !(v.is_string() && v.as_str() == Some("")) {
            return string_of(v);
        }
    }
    if let Some(v) = prop(e, "platform") {
        if js_truthy(v) {
            return string_of(v);
        }
    }
    "unknown".to_string()
}

fn aggregate_kind(outcomes: &[Value], now: f64) -> Value {
    let refs: Vec<&Value> = outcomes.iter().collect();
    let window_of = |ms: f64| {
        let list: Vec<&Value> = refs
            .iter()
            .copied()
            .filter(|e| in_window(e, now, ms))
            .collect();
        stats_of(&list, covers_window(&refs, now, ms))
    };
    let windows = json!({
        "h1": window_of(HOUR),
        "h24": window_of(DAY),
        "d7": window_of(7.0 * DAY),
    });

    let mut counts: HashMap<String, i64> = HashMap::new();
    for e in outcomes {
        if is_ok_false(e) {
            if let Some(code) = prop(e, "code").filter(|v| js_truthy(v)) {
                *counts.entry(string_of(code)).or_insert(0) += 1;
            }
        }
    }
    let mut code_entries: Vec<(String, i64)> = counts.into_iter().collect();
    code_entries.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let top_codes: Vec<Value> = code_entries
        .into_iter()
        .take(8)
        .map(|(code, count)| json!({"code": code, "count": count}))
        .collect();

    struct Group {
        source_key: String,
        platform: String,
        quality: String,
        total: f64,
        ok: f64,
    }
    let mut group_order: Vec<String> = Vec::new();
    let mut groups: HashMap<String, Group> = HashMap::new();
    for e in outcomes {
        let source_key = source_of(e);
        let platform = prop(e, "platform")
            .filter(|v| js_truthy(v))
            .map(string_of)
            .unwrap_or_default();
        let quality = prop(e, "quality")
            .filter(|v| js_truthy(v))
            .map(string_of)
            .unwrap_or_default();
        let key = format!("{source_key}|{platform}|{quality}");
        if !groups.contains_key(&key) {
            group_order.push(key.clone());
            groups.insert(
                key.clone(),
                Group {
                    source_key: source_key.clone(),
                    platform,
                    quality,
                    total: 0.0,
                    ok: 0.0,
                },
            );
        }
        let row = groups.get_mut(&key).unwrap();
        row.total += weight_of(e);
        if is_ok_true(e) {
            row.ok += weight_of(e);
        }
    }
    let mut breakdown: Vec<Value> = group_order
        .iter()
        .map(|key| {
            let row = &groups[key];
            let total = math_round(row.total) as i64;
            let ok = math_round(row.ok) as i64;
            json!({
                "sourceKey": row.source_key,
                "platform": row.platform,
                "quality": row.quality,
                "total": total,
                "failed": total - ok,
                "successRate": if total != 0 { Value::from(ok as f64 / total as f64) } else { Value::Null },
            })
        })
        .collect();
    breakdown.sort_by(|a, b| {
        let at = a["total"].as_i64().unwrap_or(0);
        let bt = b["total"].as_i64().unwrap_or(0);
        bt.cmp(&at).then_with(|| {
            a["sourceKey"]
                .as_str()
                .unwrap_or("")
                .cmp(b["sourceKey"].as_str().unwrap_or(""))
        })
    });
    breakdown.truncate(10);
    json!({
        "windows": windows,
        "topCodes": top_codes,
        "breakdown": breakdown,
    })
}

fn is_fragment_play(e: &Value) -> bool {
    event_is(e, "play_result")
        && is_ok_true(e)
        && prop(e, "fragment").and_then(Value::as_bool) == Some(true)
}

/// 对应原 `aggregateHealthEvents`。
pub fn aggregate_health_events(events: &[Value], now: f64) -> Value {
    let raw: Vec<Value> = events
        .iter()
        .filter(|e| ev_ts(e).is_some())
        .cloned()
        .collect();
    let (safe, _) = normalize_legacy_chain_contexts(&raw);
    let fragments_of = |ms: f64| {
        safe.iter()
            .filter(|e| is_fragment_play(e) && in_window(e, now, ms))
            .count() as i64
    };
    let chain: Vec<Value> = safe.iter().filter(|e| is_user_chain_outcome(e)).cloned().collect();
    let play: Vec<Value> = safe
        .iter()
        .filter(|e| is_play_outcome(e) && !is_fragment_play(e))
        .cloned()
        .collect();
    let probe: Vec<Value> = safe.iter().filter(|e| is_probe_outcome(e)).cloned().collect();
    let preload: Vec<Value> = safe.iter().filter(|e| is_preload_chain(e)).cloned().collect();
    let playback: Vec<Value> = safe.iter().filter(|e| is_playback_start(e)).cloned().collect();
    let kinds = json!({
        "chain": aggregate_kind(&chain, now),
        "play": aggregate_kind(&play, now),
        "probe": aggregate_kind(&probe, now),
        "preload": aggregate_kind(&preload, now),
        "playback": aggregate_kind(&playback, now),
    });
    json!({
        "windows": kinds["chain"]["windows"],
        "topCodes": kinds["chain"]["topCodes"],
        "breakdown": kinds["chain"]["breakdown"],
        "kinds": kinds,
        "fragments": {
            "h1": fragments_of(HOUR),
            "h24": fragments_of(DAY),
            "d7": fragments_of(7.0 * DAY),
        },
    })
}

fn pct(n: Option<f64>) -> String {
    match n {
        None => "-".to_string(),
        Some(v) => format!("{}%", math_round(v * 100.0) as i64),
    }
}

fn pct_value(v: &Value) -> String {
    pct(v.as_f64())
}

fn trim_trace(ids: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for id in ids {
        if !id.is_empty() && seen.insert(id.clone()) {
            out.push(id);
            if out.len() >= 6 {
                break;
            }
        }
    }
    out
}

fn trace_ids_of(list: &[&Value]) -> Vec<String> {
    trim_trace(
        list.iter()
            .map(|e| match prop(e, "traceId") {
                None | Some(Value::Null) => String::new(),
                Some(v) => string_of(v),
            })
            .collect::<Vec<_>>(),
    )
}

fn samples_of(list: &[&Value], limit: usize) -> Vec<Value> {
    list.iter()
        .take(limit)
        .map(|e| {
            let mut sample = Map::new();
            if let Some(v) = prop(e, "traceId").filter(|v| !is_nullish(Some(v))) {
                sample.insert("traceId".to_string(), Value::String(string_of(v)));
            }
            if let Some(ts) = ev_ts(e) {
                sample.insert("ts".to_string(), json_round_int(ts));
            }
            sample.insert("source".to_string(), Value::String(source_of(e)));
            if let Some(v) = prop(e, "code").filter(|v| !is_nullish(Some(v))) {
                sample.insert("code".to_string(), Value::String(string_of(v)));
            }
            let latency = value_to_number(prop(e, "latencyMs"));
            if latency.is_finite() {
                sample.insert("latencyMs".to_string(), json_round_int(latency));
            }
            Value::Object(sample)
        })
        .collect()
}

fn push_finding(
    findings: &mut Vec<Value>,
    id: &str,
    level: &str,
    title: &str,
    detail: &str,
    evidence: &str,
    suggestion: &str,
    i18n: Value,
    trace_ids: Vec<String>,
    samples: Vec<Value>,
) {
    findings.push(json!({
        "id": id,
        "level": level,
        "title": title,
        "detail": detail,
        "evidence": evidence,
        "suggestion": suggestion,
        "i18n": i18n,
        "traceIds": trace_ids,
        "samples": samples,
    }));
}

fn num_param(n: f64) -> Value {
    if n.is_finite() && n.fract() == 0.0 {
        Value::from(n as i64)
    } else if n.is_finite() {
        Value::from(n)
    } else {
        Value::Null
    }
}

/// 对应原 `detectHealthAnomalies`。
pub fn detect_health_anomalies(
    input_events: &[Value],
    snapshot: Option<&Value>,
    trend: Option<&[Value]>,
    now: f64,
) -> Vec<Value> {
    let raw: Vec<Value> = input_events
        .iter()
        .filter(|e| {
            e.as_object().is_some() && matches!(prop(e, "ts"), Some(Value::Number(_)))
        })
        .cloned()
        .collect();
    let (events, _) = normalize_legacy_chain_contexts(&raw);
    let chain_outcomes: Vec<Value> = events
        .iter()
        .filter(|e| is_user_chain_outcome(e))
        .cloned()
        .collect();
    let play_outcomes: Vec<Value> = events.iter().filter(|e| is_play_outcome(e)).cloned().collect();
    let probe_outcomes: Vec<Value> = events.iter().filter(|e| is_probe_outcome(e)).cloned().collect();
    let outcomes = &chain_outcomes;
    let empty_map = Map::new();
    let snapshot_obj = snapshot.and_then(Value::as_object).unwrap_or(&empty_map);
    let mut findings: Vec<Value> = Vec::new();

    // 1) 本地 0% 但快照健康
    for (source_id, snap) in snapshot_obj {
        let recent: Vec<&Value> = outcomes
            .iter()
            .filter(|e| &source_of(e) == source_id && in_window(e, now, DAY))
            .collect();
        let snap_rate = snap.as_object().and_then(|o| o.get("successRate")).and_then(Value::as_f64);
        let all_false = !recent.is_empty() && recent.iter().all(|e| is_ok_false(e));
        if recent.len() >= 3 && all_false && matches!(snap_rate, Some(rate) if rate >= 0.6) {
            let rate = snap_rate.unwrap();
            let rate_text = pct(Some(rate));
            let failing: Vec<&Value> = recent.iter().copied().filter(|e| is_ok_false(e)).collect();
            push_finding(
                &mut findings,
                "local_zero_snapshot_healthy",
                "warn",
                &format!("{source_id} 本地 0% 但音源快照 {rate_text}"),
                "本地记录与音源自评冲突，可能是端内取链失败、缓存命中失败或音源上报时间窗不同。",
                &format!("近 24h 本地 0/{}，音源快照成功率 {rate_text}", recent.len()),
                "先看同 traceId 的 source_attempt/source_skip，确认是取链失败还是被熔断/限速跳过；不要直接关闭音源。",
                json!({
                    "titleKey": "health_finding_local_zero_title",
                    "titleParams": {"source": source_id, "rate": rate_text},
                    "detailKey": "health_finding_local_zero_detail",
                    "evidenceKey": "health_finding_local_zero_evidence",
                    "evidenceParams": {"total": recent.len(), "rate": rate_text},
                    "suggestionKey": "health_finding_local_zero_suggestion",
                }),
                trace_ids_of(&recent),
                samples_of(&failing, 5),
            );
        }
    }

    let mut source_ids: Vec<String> = Vec::new();
    let mut seen_sources = HashSet::new();
    for e in outcomes {
        let s = source_of(e);
        if seen_sources.insert(s.clone()) {
            source_ids.push(s);
        }
    }

    // 2) 近 24h 成功率比前 24h 跌 ≥20pp
    for source_id in &source_ids {
        let recent: Vec<&Value> = outcomes
            .iter()
            .filter(|e| &source_of(e) == source_id && in_window(e, now, DAY))
            .collect();
        let prev: Vec<&Value> = outcomes
            .iter()
            .filter(|e| {
                &source_of(e) == source_id
                    && ev_ts(e).map(|ts| ts <= now - DAY && ts > now - 2.0 * DAY).unwrap_or(false)
            })
            .collect();
        if recent.len() >= 5 && prev.len() >= 5 {
            let recent_stats = stats_of(&recent, true);
            let prev_stats = stats_of(&prev, true);
            let recent_rate = recent_stats["successRate"].as_f64().unwrap_or(0.0);
            let prev_rate = prev_stats["successRate"].as_f64().unwrap_or(0.0);
            if prev_rate - recent_rate >= 0.2 {
                let drop_pp = math_round((prev_rate - recent_rate) * 100.0) as i64;
                let failing: Vec<&Value> = recent.iter().copied().filter(|e| is_ok_false(e)).collect();
                push_finding(
                    &mut findings,
                    "rate_drop",
                    "warn",
                    &format!("{source_id} 成功率下跌 {drop_pp}pp"),
                    "近 24h 与前 24h 对比出现明显下滑。",
                    &format!(
                        "前 24h {}（约 {} 次）→ 近 24h {}（约 {} 次）",
                        pct(Some(prev_rate)),
                        prev_stats["total"],
                        pct(Some(recent_rate)),
                        recent_stats["total"]
                    ),
                    "看近期失败码是否集中在同一类；若伴随 P95 翻倍，优先怀疑上游变慢或风控。",
                    json!({
                        "titleKey": "health_finding_rate_drop_title",
                        "titleParams": {"source": source_id, "drop": drop_pp},
                        "detailKey": "health_finding_rate_drop_detail",
                        "evidenceKey": "health_finding_rate_drop_evidence",
                        "evidenceParams": {
                            "prevRate": pct(Some(prev_rate)),
                            "prevTotal": prev_stats["total"],
                            "recentRate": pct(Some(recent_rate)),
                            "recentTotal": recent_stats["total"],
                        },
                        "suggestionKey": "health_finding_rate_drop_suggestion",
                    }),
                    trace_ids_of(&recent),
                    samples_of(&failing, 5),
                );
            }
        }
    }

    // 3) P95 翻倍
    for source_id in &source_ids {
        let recent: Vec<&Value> = outcomes
            .iter()
            .filter(|e| &source_of(e) == source_id && in_window(e, now, DAY))
            .collect();
        let prev: Vec<&Value> = outcomes
            .iter()
            .filter(|e| {
                &source_of(e) == source_id
                    && ev_ts(e).map(|ts| ts <= now - DAY && ts > now - 2.0 * DAY).unwrap_or(false)
            })
            .collect();
        if recent.len() >= 5 && prev.len() >= 5 {
            let recent_lat: Vec<f64> = recent
                .iter()
                .map(|e| value_to_number(prop(e, "latencyMs")))
                .filter(|n| n.is_finite())
                .collect();
            let prev_lat: Vec<f64> = prev
                .iter()
                .map(|e| value_to_number(prop(e, "latencyMs")))
                .filter(|n| n.is_finite())
                .collect();
            let recent_p95 = p95(&recent_lat);
            let prev_p95 = p95(&prev_lat);
            if let (Some(rp), Some(pp)) = (recent_p95, prev_p95) {
                if rp >= 500.0 && rp >= pp * 2.0 {
                    let ratio = if pp == 0.0 { f64::INFINITY } else { math_round(rp / pp) };
                    let ratio_text = if ratio.is_finite() { format!("{}", ratio as i64) } else { "Infinity".to_string() };
                    push_finding(
                        &mut findings,
                        "p95_spike",
                        "warn",
                        &format!("{source_id} P95 翻倍"),
                        "近 24h 取链尾延迟明显高于前 24h。",
                        &format!("P95 {}ms → {}ms（{ratio_text} 倍）", pp as i64, rp as i64),
                        "结合 source_result 的 latencyMs 分布看是否某一子源拖尾；必要时在音源配置里降低该源并发或缩短预算。",
                        json!({
                            "titleKey": "health_finding_p95_spike_title",
                            "titleParams": {"source": source_id},
                            "detailKey": "health_finding_p95_spike_detail",
                            "evidenceKey": "health_finding_p95_spike_evidence",
                            "evidenceParams": {"prev": num_param(pp), "recent": num_param(rp), "ratio": num_param(ratio)},
                            "suggestionKey": "health_finding_p95_spike_suggestion",
                        }),
                        trace_ids_of(&recent),
                        samples_of(&recent, 5),
                    );
                }
            }
        }
    }

    // 4) 新错误码
    let mut recent_codes: Vec<String> = Vec::new();
    let mut recent_codes_seen = HashSet::new();
    for e in outcomes {
        if in_window(e, now, DAY) && is_ok_false(e) {
            if let Some(code) = prop(e, "code").filter(|v| js_truthy(v)) {
                let s = string_of(code);
                if recent_codes_seen.insert(s.clone()) {
                    recent_codes.push(s);
                }
            }
        }
    }
    let baseline: Vec<&Value> = outcomes
        .iter()
        .filter(|e| ev_ts(e).map(|ts| ts <= now - DAY && ts > now - 7.0 * DAY).unwrap_or(false))
        .collect();
    let baseline_oldest = baseline.iter().filter_map(|e| ev_ts(e)).fold(f64::INFINITY, f64::min);
    let baseline_span = if baseline.is_empty() || !baseline_oldest.is_finite() {
        0.0
    } else {
        (now - DAY - baseline_oldest).max(0.0)
    };
    let baseline_text = if baseline_span >= DAY {
        format!("{} 天", (math_round(baseline_span / DAY) as i64).max(1))
    } else {
        format!("{} 小时", (math_round(baseline_span / HOUR) as i64).max(1))
    };
    let mut prior_codes: HashSet<String> = HashSet::new();
    for e in &baseline {
        if is_ok_false(e) {
            if let Some(code) = prop(e, "code").filter(|v| js_truthy(v)) {
                prior_codes.insert(string_of(code));
            }
        }
    }
    let mut new_codes: Vec<String> = if baseline.is_empty() {
        Vec::new()
    } else {
        recent_codes
            .into_iter()
            .filter(|c| !prior_codes.contains(c))
            .collect()
    };
    new_codes.sort_by(|a, b| {
        let ca = outcomes
            .iter()
            .filter(|e| prop_str(e, "code") == Some(a.as_str()))
            .count();
        let cb = outcomes
            .iter()
            .filter(|e| prop_str(e, "code") == Some(b.as_str()))
            .count();
        cb.cmp(&ca)
    });
    new_codes.truncate(3);
    let mut emitted_new_codes: HashSet<String> = HashSet::new();
    for code in &new_codes {
        let hit: Vec<&Value> = outcomes
            .iter()
            .filter(|e| in_window(e, now, DAY) && prop_str(e, "code") == Some(code.as_str()))
            .collect();
        push_finding(
            &mut findings,
            "new_code",
            "info",
            &format!("出现新错误码 {code}"),
            &format!("该错误码在此前基线（{baseline_text}）未出现过，可能是上游策略变化或新链路问题；不能仅凭本地窗口推断 7 天结论。"),
            &format!("近 24h {} 次 {code}，此前 {baseline_text}未见", hit.len()),
            "把该错误码与同 traceId 的事件一起看；若是持续出现，再考虑临时降权该源。",
            json!({
                "titleKey": "health_finding_new_code_title",
                "titleParams": {"code": code},
                "detailKey": "health_finding_new_code_detail",
                "detailParams": {"baseline": baseline_text},
                "evidenceKey": "health_finding_new_code_evidence",
                "evidenceParams": {"count": hit.len(), "code": code, "baseline": baseline_text},
                "suggestionKey": "health_finding_new_code_suggestion",
            }),
            trace_ids_of(&hit),
            samples_of(&hit, 5),
        );
        emitted_new_codes.insert(code.clone());
    }

    // 5) 近期失败按错误码聚合
    let recent_fails: Vec<&Value> = outcomes
        .iter()
        .filter(|e| in_window(e, now, DAY) && is_ok_false(e))
        .collect();
    let mut fail_order: Vec<String> = Vec::new();
    let mut by_code: HashMap<String, Vec<&Value>> = HashMap::new();
    for e in &recent_fails {
        let code = match prop(e, "code") {
            Some(v) if !v.is_null() && !(v.is_string() && v.as_str() == Some("")) => string_of(v),
            _ => "UNKNOWN".to_string(),
        };
        if !by_code.contains_key(&code) {
            fail_order.push(code.clone());
        }
        by_code.entry(code).or_default().push(e);
    }
    fail_order.sort_by(|a, b| by_code[b].len().cmp(&by_code[a].len()));
    fail_order.truncate(3);
    for code in fail_order {
        if emitted_new_codes.contains(&code) {
            continue;
        }
        let list = &by_code[&code];
        let mut sources: Vec<String> = Vec::new();
        for e in list.iter() {
            let s = source_of(e);
            if !sources.contains(&s) {
                sources.push(s);
            }
        }
        push_finding(
            &mut findings,
            "recent_failure",
            "info",
            &format!("近 24h {} 次 {code}", list.len()),
            "近期失败样本，按错误码聚合。",
            &format!("涉及 {}", sources.join("、")),
            "点开对应 traceId 看第几次尝试、哪一步失败；若集中在同一源再考虑换源。",
            json!({
                "titleKey": "health_finding_recent_failure_title",
                "titleParams": {"count": list.len(), "code": code},
                "detailKey": "health_finding_recent_failure_detail",
                "evidenceKey": "health_finding_recent_failure_evidence",
                "evidenceParams": {"sources": sources.join(", ")},
                "suggestionKey": "health_finding_recent_failure_suggestion",
            }),
            trace_ids_of(list),
            samples_of(list, 5),
        );
    }

    // 5b) 播放/探测失败单列
    let play_fail: Vec<&Value> = play_outcomes
        .iter()
        .filter(|e| in_window(e, now, DAY) && is_ok_false(e))
        .collect();
    let probe_fail: Vec<&Value> = probe_outcomes
        .iter()
        .filter(|e| {
            in_window(e, now, DAY)
                && is_ok_false(e)
                && match prop(e, "code") {
                    None | Some(Value::Null) => "".to_string(),
                    Some(v) => string_of(v),
                } != "UNKNOWN"
        })
        .collect();
    let blocks: [(&str, &str, Vec<&Value>); 2] = [
        ("play_failure", "播放", play_fail),
        ("probe_failure", "探测", probe_fail),
    ];
    for (block_id, label, list) in blocks {
        let mut order: Vec<String> = Vec::new();
        let mut grouped: HashMap<String, Vec<&Value>> = HashMap::new();
        for e in &list {
            let code = match prop(e, "code") {
                Some(v) if !v.is_null() && !(v.is_string() && v.as_str() == Some("")) => string_of(v),
                _ => "UNKNOWN".to_string(),
            };
            if !grouped.contains_key(&code) {
                order.push(code.clone());
            }
            grouped.entry(code).or_default().push(e);
        }
        order.sort_by(|a, b| grouped[b].len().cmp(&grouped[a].len()));
        order.truncate(2);
        for code in order {
            let group = &grouped[&code];
            let mut sources: Vec<String> = Vec::new();
            for e in group.iter() {
                let s = source_of(e);
                if !sources.contains(&s) {
                    sources.push(s);
                }
            }
            let is_play = block_id == "play_failure";
            let suggestion = if is_play {
                "看同 traceId 的取链结果与播放器日志，区分上游链失效和端内播放失败。"
            } else {
                "探测失败只代表探测目标不可达；本地断网会记 UNKNOWN，不据此关闭音源。"
            };
            let i18n = if is_play {
                json!({
                    "titleKey": "health_finding_play_title",
                    "titleParams": {"count": group.len(), "code": code},
                    "detailKey": "health_finding_play_detail",
                    "evidenceKey": "health_finding_play_evidence",
                    "evidenceParams": {"sources": sources.join(", ")},
                    "suggestionKey": "health_finding_play_suggestion",
                })
            } else {
                json!({
                    "titleKey": "health_finding_probe_title",
                    "titleParams": {"count": group.len(), "code": code},
                    "detailKey": "health_finding_probe_detail",
                    "evidenceKey": "health_finding_probe_evidence",
                    "evidenceParams": {"sources": sources.join(", ")},
                    "suggestionKey": "health_finding_probe_suggestion",
                })
            };
            push_finding(
                &mut findings,
                block_id,
                "info",
                &format!("近 24h {label} {} 次 {code}", group.len()),
                &format!("{label}失败独立统计，不影响取链成功率；缓存命中不计异常。"),
                &format!("涉及 {}", sources.join("、")),
                suggestion,
                i18n,
                trace_ids_of(group),
                samples_of(group, 5),
            );
        }
    }

    // 6) 快照趋势连续下降
    if let Some(trend) = trend {
        if trend.len() >= 4 {
            let mut points: Vec<&Value> = trend
                .iter()
                .filter(|p| {
                    p.as_object().is_some()
                        && matches!(prop(p, "timestamp"), Some(Value::Number(_)))
                        && prop(p, "sources").map(js_truthy).unwrap_or(false)
                })
                .collect();
            points.sort_by(|a, b| {
                prop(a, "timestamp")
                    .and_then(Value::as_f64)
                    .partial_cmp(&prop(b, "timestamp").and_then(Value::as_f64))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            if points.len() > 4 {
                points = points[points.len() - 4..].to_vec();
            }
            let mut ids: Vec<String> = Vec::new();
            let mut seen_ids = HashSet::new();
            for p in &points {
                if let Some(src) = prop(p, "sources").and_then(Value::as_object) {
                    for key in src.keys() {
                        if seen_ids.insert(key.clone()) {
                            ids.push(key.clone());
                        }
                    }
                }
            }
            for source_id in ids {
                let series: Vec<Option<f64>> = points
                    .iter()
                    .map(|p| {
                        prop(p, "sources")
                            .and_then(Value::as_object)
                            .and_then(|s| s.get(&source_id))
                            .and_then(Value::as_object)
                            .and_then(|s| s.get("successRate"))
                            .and_then(Value::as_f64)
                    })
                    .collect();
                if series.iter().any(Option::is_none) {
                    continue;
                }
                let nums: Vec<f64> = series.into_iter().map(Option::unwrap).collect();
                let declining = nums.iter().enumerate().all(|(i, v)| i == 0 || *v < nums[i - 1]);
                let drop = nums[0] - nums[nums.len() - 1];
                if !declining || drop < 0.15 {
                    continue;
                }
                let local: Vec<&Value> = outcomes
                    .iter()
                    .filter(|e| source_of(e) == source_id && in_window(e, now, DAY))
                    .collect();
                let failing: Vec<&Value> = local.iter().copied().filter(|e| is_ok_false(e)).collect();
                let rates = nums.iter().map(|v| pct(Some(*v))).collect::<Vec<_>>().join(" → ");
                push_finding(
                    &mut findings,
                    "trend_decline",
                    if drop >= 0.2 { "warn" } else { "info" },
                    &format!("{source_id} 成功率连续下降 {}pp", math_round(drop * 100.0) as i64),
                    "最近 4 次音源快照的成功率逐次下降，可能是上游变慢/风控或本地网络变化。",
                    &format!("最近 4 次探测：{rates}"),
                    "结合近 24h 本地日志与失败码确认；单看一次探测不下结论，也不要直接关闭音源。",
                    json!({
                        "titleKey": "health_finding_trend_decline_title",
                        "titleParams": {"source": source_id, "drop": math_round(drop * 100.0) as i64},
                        "detailKey": "health_finding_trend_decline_detail",
                        "evidenceKey": "health_finding_trend_decline_evidence",
                        "evidenceParams": {"rates": rates},
                        "suggestionKey": "health_finding_trend_decline_suggestion",
                    }),
                    trace_ids_of(&local),
                    samples_of(&failing, 5),
                );
            }
        }
    }

    findings.truncate(12);
    findings
}

pub fn span_text(ms: f64) -> String {
    if !ms.is_finite() || ms <= 0.0 {
        return "0 小时".to_string();
    }
    if ms < HOUR {
        return format!("{} 分钟", (math_round(ms / 60000.0) as i64).max(1));
    }
    if ms < DAY {
        return format!("{} 小时", math_round(ms / HOUR) as i64);
    }
    format!("{} 天", math_round(ms / DAY) as i64)
}

/// 对应原 `buildHealthReport`。
pub fn build_health_report(
    events: &[Value],
    snapshot: Option<&Value>,
    trend: Option<&[Value]>,
    now: f64,
    truncated_flag: bool,
) -> Value {
    let raw: Vec<Value> = events
        .iter()
        .filter(|e| {
            e.as_object().is_some()
                && matches!(prop(e, "ts"), Some(Value::Number(_)))
        })
        .cloned()
        .collect();
    let (safe, legacy_migrated) = normalize_legacy_chain_contexts(&raw);
    let agg = aggregate_health_events(&safe, now);
    let findings = detect_health_anomalies(&safe, snapshot, trend, now);
    let timestamps: Vec<f64> = safe.iter().filter_map(ev_ts).collect();
    let oldest_ts = timestamps.iter().cloned().fold(f64::INFINITY, f64::min);
    let newest_ts = timestamps.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let has_times = !timestamps.is_empty();
    let legacy_chain = safe.iter().filter(|e| is_legacy_chain(e)).count();
    let unweighted_successes = safe
        .iter()
        .filter(|e| is_outcome(e) && is_ok_true(e) && weight_of(e) == 1.0)
        .count();
    let covered_ms = if has_times { (newest_ts - oldest_ts).max(0.0) } else { 0.0 };
    let coverage = json!({
        "eventCount": safe.len(),
        "oldestTs": if has_times { json_round_int(oldest_ts) } else { Value::Null },
        "newestTs": if has_times { json_round_int(newest_ts) } else { Value::Null },
        "coveredMs": math_round(covered_ms) as i64,
        "truncated": truncated_flag,
        "unweightedSuccesses": unweighted_successes,
        "legacyChain": legacy_chain,
        "legacyMigrated": legacy_migrated,
    });
    let windows = &agg["windows"];
    let h1 = &windows["h1"];
    let h24 = &windows["h24"];
    let play_win = &agg["kinds"]["play"]["windows"];
    let play24 = &play_win["h24"];
    let playback24 = &agg["kinds"]["playback"]["windows"]["h24"];
    let probe24 = &agg["kinds"]["probe"]["windows"]["h24"];
    let preload24 = &agg["kinds"]["preload"]["windows"]["h24"];
    let frag24 = agg["fragments"]["h24"].as_i64().unwrap_or(0);
    let frag_note = if frag24 > 0 {
        format!("，另有 {frag24} 次为试听片段（不计入成功率）")
    } else {
        String::new()
    };
    let play_total = play24["total"].as_i64().unwrap_or(0);
    let play_ok = play24["ok"].as_i64().unwrap_or(0);
    let play_rate = pct_value(&play24["successRate"]);
    let play_note = if play_total != 0 {
        format!(
            "；播放请求近 24 小时 {play_total} 次、成功 {play_ok}（{play_rate}）{frag_note}"
        )
    } else {
        String::new()
    };
    let play_sentence = if play_total != 0 {
        format!("播放请求近 24 小时 {play_total} 次、成功 {play_ok}（{play_rate}）{frag_note}。")
    } else {
        String::new()
    };
    let playback_note = {
        let total = playback24["total"].as_i64().unwrap_or(0);
        if total != 0 {
            format!("；实际起播近 24 小时 {total} 次")
        } else {
            String::new()
        }
    };
    let probe_note = {
        let total = probe24["total"].as_i64().unwrap_or(0);
        if total != 0 {
            format!(
                "；探测近 24 小时 {total} 次、成功 {}（{}）",
                probe24["ok"].as_i64().unwrap_or(0),
                pct_value(&probe24["successRate"])
            )
        } else {
            String::new()
        }
    };
    let preload_note = {
        let total = preload24["total"].as_i64().unwrap_or(0);
        if total != 0 {
            format!(
                "；后台预加载取链 {total} 次、成功 {}（{}，不计入用户异常）",
                preload24["ok"].as_i64().unwrap_or(0),
                pct_value(&preload24["successRate"])
            )
        } else {
            String::new()
        }
    };
    let legacy_note = if legacy_migrated != 0 || legacy_chain != 0 {
        format!(
            "{}{}",
            if legacy_migrated != 0 {
                format!("；{legacy_migrated} 条旧口径取链已按 traceId 回填为用户取链")
            } else {
                String::new()
            },
            if legacy_chain != 0 {
                format!("；{legacy_chain} 条无法判定来源的旧记录仅计数、不参与异常判断")
            } else {
                String::new()
            }
        )
    } else {
        String::new()
    };
    let cache_hits = json!({
        "h1": safe.iter().filter(|e| event_is(e, "cache_hit") && in_window(e, now, HOUR)).count(),
        "h24": safe.iter().filter(|e| event_is(e, "cache_hit") && in_window(e, now, DAY)).count(),
        "d7": safe.iter().filter(|e| event_is(e, "cache_hit") && in_window(e, now, 7.0 * DAY)).count(),
    });
    let cache24 = cache_hits["h24"].as_i64().unwrap_or(0);
    let cache_note = if cache24 != 0 {
        format!("近 24 小时缓存命中 {cache24} 次（不计入取链）。")
    } else {
        String::new()
    };
    let weighting_note = if unweighted_successes != 0 {
        format!("成功按 1/1 全量记录；其中 {unweighted_successes} 条成功为升级前未加权样本，成功率仅供参考。")
    } else {
        "成功按 1/1 全量记录，数值为实测。".to_string()
    };
    let d7_covered = windows["d7"]["covered"].as_bool().unwrap_or(false);
    let coverage_note = if d7_covered {
        String::new()
    } else {
        format!(" 本地日志仅覆盖最近 {}，7 天结论仅供参考。", span_text(covered_ms))
    };
    let h24_total = h24["total"].as_i64().unwrap_or(0);
    let h1_total = h1["total"].as_i64().unwrap_or(0);
    let h1_ok = h1["ok"].as_i64().unwrap_or(0);
    let h24_ok = h24["ok"].as_i64().unwrap_or(0);
    let h1_rate = pct_value(&h1["successRate"]);
    let h24_rate = pct_value(&h24["successRate"]);
    let preload_sentence = if !preload_note.is_empty() {
        format!("{}；", preload_note.chars().skip(1).collect::<String>())
    } else {
        String::new()
    };
    let summary = if h24_total != 0 {
        format!(
            "取链近 1 小时约 {h1_total} 次、成功 {h1_ok} 次（{h1_rate}）；近 24 小时约 {h24_total} 次、成功 {h24_ok} 次（{h24_rate}）{play_note}{playback_note}{probe_note}{preload_note}{legacy_note}；{cache_note}{weighting_note}发现 {} 项异常/线索。{coverage_note}",
            findings.len()
        )
    } else if cache24 != 0 {
        format!(
            "近 24 小时没有本地用户取链记录，缓存命中 {cache24} 次；{play_sentence}{preload_sentence}要判断音源健康，播放一首未缓存的歌，或到音源健康页点一次探测。{coverage_note}"
        )
    } else {
        format!(
            "近 24 小时还没有本地用户取链记录。{play_sentence}{preload_sentence}播放一首未缓存的歌，或到音源健康页点一次探测，再回来导出。{coverage_note}"
        )
    };
    let all_trace_ids: Vec<String> = findings
        .iter()
        .flat_map(|f| {
            f["traceIds"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
        .collect();
    let trace_ids = trim_trace(all_trace_ids);
    let mut recommendations: Vec<String> = Vec::new();
    for f in &findings {
        if let Some(s) = f["suggestion"].as_str() {
            if !s.is_empty() && !recommendations.iter().any(|x| x == s) {
                recommendations.push(s.to_string());
            }
        }
    }
    recommendations.truncate(6);
    json!({
        "schema": 1,
        "generatedAt": math_round(now) as i64,
        "summary": summary,
        "windows": agg["windows"],
        "playWindows": agg["kinds"]["play"]["windows"],
        "fragments": agg["fragments"],
        "playbackWindows": agg["kinds"]["playback"]["windows"],
        "probeWindows": agg["kinds"]["probe"]["windows"],
        "preloadWindows": agg["kinds"]["preload"]["windows"],
        "coverage": coverage,
        "cacheHits": cache_hits,
        "breakdown": agg["breakdown"],
        "playBreakdown": agg["kinds"]["play"]["breakdown"],
        "playbackBreakdown": agg["kinds"]["playback"]["breakdown"],
        "probeBreakdown": agg["kinds"]["probe"]["breakdown"],
        "preloadBreakdown": agg["kinds"]["preload"]["breakdown"],
        "findings": findings,
        "recommendations": recommendations,
        "traceIds": trace_ids,
    })
}

/// 对应原 `redactDiagnosticText`：移除 URL/歌名/歌手/搜索词。
pub fn redact_diagnostic_text(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    use regex::Regex;
    use std::sync::OnceLock;
    static URL_RE: OnceLock<Regex> = OnceLock::new();
    let url_re = URL_RE.get_or_init(|| Regex::new(r#"(?i)(?:https?|ftp|file)://[^\s'"]+"#).unwrap());
    let result = url_re.replace_all(text, "[url]").into_owned();
    let result = Regex::new(r"歌=[^\s]+").unwrap().replace_all(&result, "歌=[已脱敏]").into_owned();
    let result = Regex::new(r"singer=[^\s]+").unwrap().replace_all(&result, "singer=[已脱敏]").into_owned();
    Regex::new(r"搜索词=[^\s]+")
        .unwrap()
        .replace_all(&result, "搜索词=[已脱敏]")
        .into_owned()
}

fn redact_value(value: &Value, depth: usize) -> Value {
    match value {
        Value::String(s) => Value::String(redact_diagnostic_text(s)),
        Value::Array(arr) => {
            if depth >= 4 {
                return Value::Array(Vec::new());
            }
            Value::Array(arr.iter().take(200).map(|v| redact_value(v, depth + 1)).collect())
        }
        Value::Object(obj) => {
            if depth >= 4 {
                return Value::String("[truncated]".to_string());
            }
            let mut out = Map::new();
            for (k, v) in obj.iter().take(50) {
                out.insert(k.clone(), redact_value(v, depth + 1));
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

/// 对应原 `buildEvidencePackage`。
pub fn build_evidence_package(
    report: &Value,
    events: &[Value],
    snapshot: Option<&Value>,
    trend: Option<&[Value]>,
    log_tail: Option<&str>,
    app_version: Option<&str>,
    source_version: Option<&str>,
) -> Value {
    let raw_events = events;
    let truncated_events = raw_events.len() > EVIDENCE_MAX_EVENTS;
    let start = raw_events.len().saturating_sub(EVIDENCE_MAX_EVENTS);
    let redacted_events: Vec<Value> = raw_events[start..]
        .iter()
        .map(|e| redact_value(e, 0))
        .collect();
    let mut attempts: Vec<Value> = Vec::new();
    for e in &redacted_events {
        if attempts.len() >= 50 {
            break;
        }
        if prop_str(e, "event") != Some("source_events") {
            continue;
        }
        let Some(source_events) = prop(e, "sourceEvents").and_then(Value::as_array) else {
            continue;
        };
        for raw in source_events {
            if attempts.len() >= 50 {
                break;
            }
            let Some(row) = raw.as_object() else { continue };
            let mut attempt = Map::new();
            if let Some(v) = prop(e, "traceId").filter(|v| !is_nullish(Some(v))) {
                attempt.insert("traceId".to_string(), Value::String(string_of(v)));
            }
            let source_id = match row.get("sourceId") {
                Some(v) if !v.is_null() => Some(string_of(v)),
                _ => match row.get("source") {
                    Some(v) if !v.is_null() => Some(string_of(v)),
                    _ => None,
                },
            };
            if let Some(v) = source_id {
                attempt.insert("sourceId".to_string(), Value::String(v));
            }
            if let Some(v) = row.get("ok").and_then(Value::as_bool) {
                attempt.insert("ok".to_string(), Value::Bool(v));
            }
            if let Some(v) = row.get("code").filter(|v| !v.is_null()) {
                attempt.insert("code".to_string(), Value::String(string_of(v)));
            }
            let latency = value_to_number(row.get("latencyMs"));
            if latency.is_finite() {
                attempt.insert("latencyMs".to_string(), json_round_int(latency));
            }
            attempts.push(Value::Object(attempt));
        }
    }
    let raw_log = log_tail.unwrap_or("");
    let mut log_text = redact_diagnostic_text(raw_log);
    let mut truncated_log = false;
    if log_text.as_bytes().len() > EVIDENCE_MAX_LOG_BYTES {
        truncated_log = true;
        while !log_text.is_empty() && log_text.as_bytes().len() > EVIDENCE_MAX_LOG_BYTES {
            let chars: Vec<char> = log_text.chars().collect();
            let cut = ((chars.len() as f64 / 8.0).ceil() as usize).max(1).min(chars.len());
            log_text = chars[cut..].iter().collect();
        }
    }
    let raw_trend = trend.unwrap_or(&[]);
    let mut truncated_trend = false;
    let trend_slice: &[Value] = if raw_trend.len() > EVIDENCE_MAX_TREND {
        truncated_trend = true;
        &raw_trend[raw_trend.len() - EVIDENCE_MAX_TREND..]
    } else {
        raw_trend
    };
    let generated_at = report
        .get("generatedAt")
        .and_then(Value::as_i64)
        .unwrap_or_else(|| chrono::Utc::now().timestamp_millis());
    let findings_len = report
        .get("findings")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0);
    let mut truncated_total = false;
    let mut manifest = json!({
        "format": "lx-health-evidence",
        "version": 2,
        "generatedAt": generated_at,
        "redacted": true,
        "localOnly": true,
        "counts": {
            "events": redacted_events.len(),
            "attempts": attempts.len(),
            "findings": findings_len,
            "trend": trend_slice.len(),
            "logTailBytes": log_text.as_bytes().len(),
        },
        "limits": {
            "events": EVIDENCE_MAX_EVENTS,
            "logTailBytes": EVIDENCE_MAX_LOG_BYTES,
            "totalBytes": EVIDENCE_MAX_BYTES,
        },
        "truncated": {
            "events": truncated_events,
            "logTail": truncated_log,
            "trend": truncated_trend,
            "total": false,
        },
        "estimatedBytes": 0,
    });
    if let Some(v) = app_version {
        if !v.is_empty() {
            manifest["appVersion"] = Value::String(v.to_string());
        }
    }
    if let Some(v) = source_version {
        if !v.is_empty() {
            manifest["sourceVersion"] = Value::String(v.to_string());
        }
    }
    let mut pkg = Map::new();
    insert_evidence_pkg_fields(&mut pkg, &manifest, app_version, source_version, snapshot, &trend_slice, &redacted_events, &attempts, report, generated_at, &log_text);
    let mut pkg_value = Value::Object(pkg);
    let mut size = pkg_value.to_string().as_bytes().len();
    if size > EVIDENCE_MAX_BYTES {
        truncated_total = true;
        if let Some(obj) = pkg_value.as_object_mut() {
            obj.insert("events".to_string(), Value::Array(Vec::new()));
            obj.insert("attempts".to_string(), Value::Array(Vec::new()));
            obj.insert("trend".to_string(), Value::Array(Vec::new()));
            obj.insert("logTail".to_string(), Value::String(String::new()));
            if let Some(m) = obj.get_mut("manifest").and_then(Value::as_object_mut) {
                m.insert("counts".to_string(), json!({
                    "events": 0,
                    "attempts": 0,
                    "findings": findings_len,
                    "trend": 0,
                    "logTailBytes": 0,
                }));
            }
        }
        size = pkg_value.to_string().as_bytes().len();
    }
    manifest["truncated"]["total"] = Value::Bool(truncated_total);
    manifest["estimatedBytes"] = Value::from(size);
    if let Some(obj) = pkg_value.as_object_mut() {
        obj.insert("manifest".to_string(), manifest);
    }
    pkg_value
}

#[allow(clippy::too_many_arguments)]
fn insert_evidence_pkg_fields(
    pkg: &mut Map<String, Value>,
    manifest: &Value,
    app_version: Option<&str>,
    source_version: Option<&str>,
    snapshot: Option<&Value>,
    trend_slice: &[Value],
    redacted_events: &[Value],
    attempts: &[Value],
    report: &Value,
    generated_at: i64,
    log_text: &str,
) {
    pkg.insert("schema".to_string(), Value::from(2));
    pkg.insert("generatedAt".to_string(), Value::from(generated_at));
    pkg.insert("manifest".to_string(), manifest.clone());
    pkg.insert("report".to_string(), report.clone());
    pkg.insert("events".to_string(), Value::Array(redacted_events.to_vec()));
    pkg.insert("attempts".to_string(), Value::Array(attempts.to_vec()));
    if let Some(v) = app_version.filter(|s| !s.is_empty()) {
        pkg.insert("appVersion".to_string(), Value::String(v.to_string()));
    }
    if let Some(v) = source_version.filter(|s| !s.is_empty()) {
        pkg.insert("sourceVersion".to_string(), Value::String(v.to_string()));
    }
    pkg.insert(
        "snapshot".to_string(),
        redact_value(snapshot.unwrap_or(&json!({})), 0),
    );
    let redacted_trend: Vec<Value> = trend_slice.iter().map(|v| redact_value(v, 0)).collect();
    pkg.insert("trend".to_string(), Value::Array(redacted_trend));
    pkg.insert("logTail".to_string(), Value::String(log_text.to_string()));
}

// ============================================================
// healthDiagnosticsView.ts
// ============================================================

pub const CODE_FINDING_IDS: [&str; 2] = ["new_code", "recent_failure"];

pub fn percent_text(rate: Option<f64>) -> String {
    match rate {
        None => "-".to_string(),
        Some(v) => format!("{}%", math_round(v * 100.0) as i64),
    }
}

pub fn is_code_finding(finding: &Value) -> bool {
    finding
        .get("id")
        .and_then(Value::as_str)
        .map(|id| CODE_FINDING_IDS.contains(&id))
        .unwrap_or(false)
}

/// 诊断 finding 三语化：t 返回原 key 视为未翻译，回退中文原文。
pub fn localize_health_finding(
    finding: &Value,
    translate: &mut dyn FnMut(&str, Option<&Map<String, Value>>) -> String,
) -> Value {
    let Some(i18n) = finding.get("i18n").and_then(Value::as_object) else {
        return finding.clone();
    };
    let text = |key: &str, params: Option<&Map<String, Value>>, fallback: &str, t: &mut dyn FnMut(&str, Option<&Map<String, Value>>) -> String| {
        let value = t(key, params);
        if value == key { fallback.to_string() } else { value }
    };
    let mut out = finding.clone();
    if let Some(obj) = out.as_object_mut() {
        let title_key = i18n.get("titleKey").and_then(Value::as_str).unwrap_or("");
        let title = text(
            title_key,
            i18n.get("titleParams").and_then(Value::as_object),
            finding.get("title").and_then(Value::as_str).unwrap_or(""),
            translate,
        );
        let detail_key = i18n.get("detailKey").and_then(Value::as_str).unwrap_or("");
        let detail = text(
            detail_key,
            i18n.get("detailParams").and_then(Value::as_object),
            finding.get("detail").and_then(Value::as_str).unwrap_or(""),
            translate,
        );
        let evidence_key = i18n.get("evidenceKey").and_then(Value::as_str).unwrap_or("");
        let evidence = text(
            evidence_key,
            i18n.get("evidenceParams").and_then(Value::as_object),
            finding.get("evidence").and_then(Value::as_str).unwrap_or(""),
            translate,
        );
        let suggestion_key = i18n.get("suggestionKey").and_then(Value::as_str).unwrap_or("");
        let suggestion = text(
            suggestion_key,
            None,
            finding.get("suggestion").and_then(Value::as_str).unwrap_or(""),
            translate,
        );
        obj.insert("title".to_string(), Value::String(title));
        obj.insert("detail".to_string(), Value::String(detail));
        obj.insert("evidence".to_string(), Value::String(evidence));
        obj.insert("suggestion".to_string(), Value::String(suggestion));
    }
    out
}

fn empty_window() -> Value {
    json!({"total": 0, "ok": 0, "failed": 0, "successRate": null, "p95": null, "covered": false})
}

fn block_of(ws: Option<&Value>) -> Value {
    let empty = empty_window();
    let b1 = ws.and_then(|w| w.get("h1")).unwrap_or(&empty);
    let b24 = ws.and_then(|w| w.get("h24")).unwrap_or(&empty);
    let total1 = b1["total"].as_i64().unwrap_or(0);
    let total24 = b24["total"].as_i64().unwrap_or(0);
    let rate24 = b24["successRate"].as_f64();
    json!({
        "h1": {
            "total": total1,
            "ok": b1["ok"].as_i64().unwrap_or(0),
            "empty": total1 == 0,
        },
        "h24": {
            "total": total24,
            "ok": b24["ok"].as_i64().unwrap_or(0),
            "failed": b24["failed"].as_i64().unwrap_or(0),
            "rateText": percent_text(rate24),
            "rateWarn": rate24.map(|r| r < 0.6).unwrap_or(false),
        },
    })
}

/// 对应原 `buildHealthDiagnosticsView`。
pub fn build_health_diagnostics_view(report: &Value) -> Value {
    let windows = report.get("windows").cloned().unwrap_or_else(|| json!({}));
    let empty = empty_window();
    let h24 = windows.get("h24").unwrap_or(&empty);
    let h1 = windows.get("h1").unwrap_or(&empty);
    let findings: Vec<Value> = report
        .get("findings")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let codes: Vec<Value> = findings.iter().filter(|f| is_code_finding(f)).cloned().collect();
    let others: Vec<Value> = findings.iter().filter(|f| !is_code_finding(f)).cloned().collect();
    let h24_total = h24["total"].as_i64().unwrap_or(0);
    let h24_ok = h24["ok"].as_i64().unwrap_or(0);
    let rate = h24["successRate"].as_f64();
    let rate_text = percent_text(rate);
    let coverage = report.get("coverage").cloned().unwrap_or_else(|| json!({}));
    let covered_ms = coverage["coveredMs"].as_f64().unwrap_or(0.0);
    let cache_h1 = report.pointer("/cacheHits/h1").and_then(Value::as_i64).unwrap_or(0);
    let cache_h24 = report.pointer("/cacheHits/h24").and_then(Value::as_i64).unwrap_or(0);
    let unweighted = coverage["unweightedSuccesses"].as_i64().unwrap_or(0);
    let chain_ws = Some(&windows);
    json!({
        "blocks": {
            "chain": block_of(chain_ws),
            "play": block_of(report.get("playWindows")),
            "playback": block_of(report.get("playbackWindows")),
            "probe": block_of(report.get("probeWindows")),
            "preload": block_of(report.get("preloadWindows")),
        },
        "stats": {
            "total": h24_total,
            "ok": h24_ok,
            "failed": h24["failed"].as_i64().unwrap_or(0),
            "rateText": rate_text,
            "rateWarn": rate.map(|r| r < 0.6).unwrap_or(false),
        },
        "coverage": {
            "full": windows.pointer("/d7/covered").and_then(Value::as_bool).unwrap_or(false),
            "span": span_text(covered_ms),
            "truncated": coverage["truncated"].as_bool().unwrap_or(false),
        },
        "h1": {
            "total": h1["total"].as_i64().unwrap_or(0),
            "ok": h1["ok"].as_i64().unwrap_or(0),
            "empty": h1["total"].as_i64().unwrap_or(0) == 0,
        },
        "cacheHits": {
            "h1": cache_h1,
            "h24": cache_h24,
            "hasAny": cache_h24 > 0,
        },
        "weighting": {
            "unweightedSuccesses": unweighted,
            "hasUnweighted": unweighted > 0,
        },
        "codes": codes,
        "others": others,
        "findingCount": findings.len(),
        "empty": findings.is_empty(),
        "collapsed": {
            "ok": h24_ok,
            "total": h24_total,
            "rateText": rate_text,
            "findingCount": findings.len(),
        },
    })
}

#[allow(dead_code)]
fn _keep_utf16_import(s: &str) -> usize {
    utf16_truncate(s, 1).len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(ts: i64, event: &str, ok: Option<bool>, source: &str, code: Option<&str>) -> Value {
        let mut map = Map::new();
        map.insert("ts".into(), json!(ts));
        map.insert("event".into(), json!(event));
        if let Some(ok) = ok {
            map.insert("ok".into(), json!(ok));
        }
        map.insert("sourceId".into(), json!(source));
        map.insert("context".into(), json!("user"));
        if let Some(code) = code {
            map.insert("code".into(), json!(code));
        }
        map.insert("traceId".into(), json!(format!("t{ts}")));
        Value::Object(map)
    }

    #[test]
    fn aggregates_kinds_and_legacy_migration() {
        let now = 1_000_000_000i64;
        let day = 86_400_000i64;
        let events = vec![
            json!({"ts": now - 1000, "event": "chain_result", "ok": true, "sourceId": "s1", "context": "user", "traceId": "t1", "latencyMs": 100}),
            json!({"ts": now - 2000, "event": "chain_result", "ok": false, "sourceId": "s1", "context": "user", "traceId": "t2", "code": "E1", "latencyMs": 300}),
            json!({"ts": now - day + 1000, "event": "chain_result", "ok": false, "sourceId": "s1", "traceId": "t3"}), // legacy + play 配对
            json!({"ts": now - day + 2000, "event": "play_result", "ok": true, "sourceId": "s1", "traceId": "t3", "context": "user"}),
            json!({"ts": now - 1000, "event": "play_result", "ok": true, "sourceId": "s1", "traceId": "t4", "fragment": true}),
            json!({"ts": now - 1000, "event": "probe_result", "ok": false, "sourceId": "s1", "code": "UNKNOWN"}),
            json!({"ts": now - 1000, "event": "cache_hit", "platform": "kw"}),
            json!({"ts": now - 10, "event": "chain_result", "ok": true, "sourceId": "s1", "context": "preload"}),
        ];
        let agg = aggregate_health_events(&events, now as f64);
        assert_eq!(agg["windows"]["h1"]["total"], json!(2));
        assert_eq!(agg["windows"]["h1"]["ok"], json!(1));
        assert_eq!(agg["windows"]["h1"]["successRate"], json!(0.5));
        assert_eq!(agg["windows"]["h24"]["total"], json!(3)); // legacy t3 migrated to user
        assert_eq!(agg["kinds"]["play"]["windows"]["h1"]["total"], json!(0));
        assert_eq!(agg["fragments"]["h1"], json!(1));
        assert_eq!(agg["kinds"]["probe"]["windows"]["h1"]["total"], json!(1));
        assert_eq!(agg["kinds"]["preload"]["windows"]["h1"]["total"], json!(1));
        assert_eq!(agg["topCodes"][0]["code"], json!("E1"));
        assert_eq!(agg["breakdown"][0]["sourceKey"], json!("s1"));
    }

    #[test]
    fn detects_anomalies_and_builds_report_and_view() {
        let now = 1_000_000_000i64;
        let day = 86_400_000i64;
        let mut events = Vec::new();
        for i in 0..5 {
            events.push(ev(now - day - 1000 - i, "chain_result", Some(true), "s1", None));
            events.push(ev(now - 1000 - i, "chain_result", Some(false), "s1", Some("E_NEW")));
        }
        let findings = detect_health_anomalies(&events, Some(&json!({"s1": {"successRate": 0.9}})), None, now as f64);
        let ids: Vec<&str> = findings.iter().filter_map(|f| f["id"].as_str()).collect();
        assert!(ids.contains(&"local_zero_snapshot_healthy"));
        assert!(ids.contains(&"rate_drop"));
        assert!(ids.contains(&"new_code"));
        assert_eq!(ids.iter().filter(|id| **id == "recent_failure").count(), 0);
        let report = build_health_report(&events, Some(&json!({"s1": {"successRate": 0.9}})), None, now as f64, false);
        assert_eq!(report["schema"], json!(1));
        assert!(report["summary"].as_str().unwrap().contains("取链近 1 小时约 5 次"));
        let view = build_health_diagnostics_view(&report);
        assert_eq!(view["findingCount"], json!(findings.len()));
        assert_eq!(view["stats"]["total"], json!(5));
        assert_eq!(view["blocks"]["play"]["h24"]["total"], json!(0));
        assert!(view["cacheHits"]["hasAny"] == false);
        let redacted = redact_diagnostic_text("see https://a.b/x?q=1 歌=晴天 singer=周杰伦 搜索词=abc");
        assert_eq!(redacted, "see [url] 歌=[已脱敏] singer=[已脱敏] 搜索词=[已脱敏]");
        let pkg = build_evidence_package(&report, &[json!({"event": "x", "url": "https://a.b/x"})], None, None, Some("log https://x.y"), Some("1.9.4"), None);
        assert_eq!(pkg["schema"], json!(2));
        assert_eq!(pkg["manifest"]["redacted"], json!(true));
        assert_eq!(pkg["events"][0]["url"], json!("[url]"));
        assert_eq!(pkg["logTail"], json!("log [url]"));
    }

    #[test]
    fn percent_span_and_localize() {
        assert_eq!(percent_text(None), "-");
        assert_eq!(percent_text(Some(0.666)), "67%");
        assert_eq!(span_text(0.0), "0 小时");
        assert_eq!(span_text(30_000.0), "1 分钟");
        assert_eq!(span_text(2.0 * 3_600_000.0), "2 小时");
        assert_eq!(span_text(3.0 * 86_400_000.0), "3 天");
        let finding = json!({"id": "x", "title": "中文", "detail": "d", "evidence": "e", "suggestion": "s",
            "i18n": {"titleKey": "k1", "titleParams": {"a": 1}, "detailKey": "k2", "evidenceKey": "k3", "suggestionKey": "k4"}});
        let localized = localize_health_finding(&finding, &mut |key, _| format!("T:{key}"));
        assert_eq!(localized["title"], json!("T:k1"));
        assert_eq!(localized["suggestion"], json!("T:k4"));
    }
}