//! 对应原 `src/core/healthLog.ts` 的文件运行时部分：
//! 按天 JSONL 落盘、2MB 封顶裁剪、保留 7 天清理、串行写入、
//! 待确认播放上下文、失败抓取源事件、探针事件去重落盘与诊断导出。

use std::collections::{HashSet, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use regex::Regex;
use serde_json::{Map, Value};
use std::sync::OnceLock;

use crate::core::health_log::{
    build_cache_hit_entry, build_chain_result_entries, build_export_file_name_for_ms,
    build_play_result_entry, build_playback_start_entry, health_file_name_for_ms,
    is_expired_health_file_name, parse_health_lines, sanitize_source_events,
    should_sample_success, trim_jsonl_tail, trim_tail_by_bytes, CacheHitInput, PendingPlayback,
    PlayResultInput, PlaybackContext, HEALTH_FILE_MAX_BYTES, SUCCESS_SAMPLE_RATE,
};
use crate::utils::js::{js_string, js_truthy, value_to_number};

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn date_key_for_file_name(now_ms: i64) -> String {
    let name = health_file_name_for_ms(now_ms);
    name.strip_prefix("source_health_")
        .and_then(|s| s.strip_suffix(".jsonl"))
        .unwrap_or("00000000")
        .to_string()
}

fn health_file_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^source_health_(\d{8})\.jsonl$").unwrap())
}

pub type SourceEventsProvider = Arc<dyn Fn(&str) -> Vec<Value> + Send + Sync>;

struct SeenProbeKeys {
    set: HashSet<String>,
    order: VecDeque<String>,
}

#[derive(Clone)]
pub struct HealthLogRuntime {
    logs_dir: PathBuf,
    write_lock: Arc<Mutex<()>>,
    pending: Arc<Mutex<PendingPlayback>>,
    seen_probe_keys: Arc<Mutex<SeenProbeKeys>>,
    source_events_provider: Option<SourceEventsProvider>,
}

impl HealthLogRuntime {
    pub fn new(logs_dir: impl Into<PathBuf>) -> Self {
        Self {
            logs_dir: logs_dir.into(),
            write_lock: Arc::new(Mutex::new(())),
            pending: Arc::new(Mutex::new(PendingPlayback::default())),
            seen_probe_keys: Arc::new(Mutex::new(SeenProbeKeys {
                set: HashSet::new(),
                order: VecDeque::new(),
            })),
            source_events_provider: None,
        }
    }

    pub fn with_source_events_provider(mut self, provider: SourceEventsProvider) -> Self {
        self.source_events_provider = Some(provider);
        self
    }

    pub fn logs_dir(&self) -> &Path {
        &self.logs_dir
    }

    pub fn ensure_health_logs_dir(&self) -> Option<String> {
        match fs::create_dir_all(&self.logs_dir) {
            Ok(_) => Some(self.logs_dir.to_string_lossy().into_owned()),
            Err(_) => None,
        }
    }

    pub fn cleanup_old_health_files(&self, now_ms_value: i64) -> usize {
        let Ok(entries) = fs::read_dir(&self.logs_dir) else {
            return 0;
        };
        let today = date_key_for_file_name(now_ms_value);
        let mut removed = 0usize;
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !health_file_re().is_match(&name) {
                continue;
            }
            if !is_expired_health_file_name(&name, &today, 7) {
                continue;
            }
            if fs::remove_file(entry.path()).is_ok() {
                removed += 1;
            }
        }
        removed
    }

    pub fn append_health_event(&self, entry: &Value, now_ms_value: i64) -> Option<String> {
        let _guard = self.write_lock.lock().unwrap();
        let _ = fs::create_dir_all(&self.logs_dir);
        let _ = self.cleanup_old_health_files(now_ms_value);
        let entry_ts = entry
            .get("ts")
            .map(|v| value_to_number(Some(v)))
            .filter(|n| n.is_finite() && *n != 0.0)
            .map(|n| n.trunc() as i64)
            .unwrap_or(now_ms_value);
        let path = self.logs_dir.join(health_file_name_for_ms(entry_ts));
        if let Ok(meta) = fs::metadata(&path) {
            if meta.len() as usize > HEALTH_FILE_MAX_BYTES {
                if let Ok(text) = fs::read_to_string(&path) {
                    let trimmed = trim_jsonl_tail(&text, HEALTH_FILE_MAX_BYTES - 4096);
                    let _ = fs::write(&path, trimmed);
                }
            }
        }
        let line = match serde_json::to_string(entry) {
            Ok(line) => line,
            Err(_) => return None,
        };
        match OpenOptions::new().create(true).append(true).open(&path) {
            Ok(mut file) => {
                if file.write_all(line.as_bytes()).is_err() || file.write_all(b"\n").is_err() {
                    return None;
                }
                Some(path.to_string_lossy().into_owned())
            }
            Err(_) => None,
        }
    }

    pub fn read_recent_health_events(&self, limit: usize, now_ms_value: i64) -> Vec<Value> {
        if !self.logs_dir.exists() {
            return Vec::new();
        }
        let Ok(read_dir) = fs::read_dir(&self.logs_dir) else {
            return Vec::new();
        };
        let today = date_key_for_file_name(now_ms_value);
        let mut names: Vec<String> = read_dir
            .flatten()
            .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
            .filter(|name| {
                health_file_re().is_match(name)
                    && !is_expired_health_file_name(name, &today, 7)
            })
            .collect();
        names.sort();
        let mut out: Vec<Value> = Vec::new();
        for name in names.iter().rev() {
            let path = self.logs_dir.join(name);
            if let Ok(text) = fs::read_to_string(path) {
                let entries = parse_health_lines(&text);
                if !entries.is_empty() {
                    let mut merged = entries;
                    merged.extend(out);
                    out = merged;
                }
            }
            if out.len() >= limit {
                break;
            }
        }
        if limit == 0 {
            return Vec::new();
        }
        if out.len() > limit {
            out.split_off(out.len() - limit)
        } else {
            out
        }
    }

    pub fn read_diagnose_log_tail(&self, max_bytes: usize) -> String {
        let path = self.logs_dir.join("diagnose.log");
        let Ok(text) = fs::read_to_string(path) else {
            return String::new();
        };
        if text.len() > max_bytes {
            trim_tail_by_bytes(&text, max_bytes)
        } else {
            text
        }
    }

    pub fn record_cache_hit(&self, input: &CacheHitInput, now_ms_value: i64) {
        let entry = build_cache_hit_entry(input, now_ms_value);
        self.append_health_event(&entry, now_ms_value);
    }

    pub fn set_pending_playback(&self, context: PlaybackContext) {
        self.pending.lock().unwrap().set(PlaybackContext {
            trace_id: context.trace_id,
            music_id: context.music_id,
            platform: context.platform,
            quality: context.quality,
            source_id: context.source_id,
        });
    }

    pub fn clear_pending_playback(&self, trace_id: Option<&str>) {
        self.pending.lock().unwrap().clear(trace_id);
    }

    pub fn consume_pending_playback(&self, music_id: Option<&str>) -> Option<PlaybackContext> {
        self.pending.lock().unwrap().consume(music_id)
    }

    pub fn peek_pending_playback(&self) -> Option<PlaybackContext> {
        self.pending.lock().unwrap().peek().cloned()
    }

    pub fn record_playback_start(&self, input: Option<&PlaybackContext>, now_ms_value: i64) {
        let Some(input) = input else { return };
        let entry = build_playback_start_entry(input, now_ms_value);
        self.append_health_event(&entry, now_ms_value);
    }

    pub fn record_play_result(&self, input: &PlayResultInput, now_ms_value: i64) {
        if input.record_play != Some(false) && (!input.ok || should_sample_success(rand_f64)) {
            let mut entry_input = input.clone();
            entry_input.sample_weight = Some(if input.ok {
                SUCCESS_SAMPLE_RATE as f64
            } else {
                1.0
            });
            let entry = build_play_result_entry(&entry_input, now_ms_value);
            self.append_health_event(&entry, now_ms_value);
        }
        if input.record_chain != Some(false) {
            for entry in build_chain_result_entries(input, now_ms_value) {
                self.append_health_event(&entry, now_ms_value);
            }
        }
        if !input.ok {
            self.clear_pending_playback(input.trace_id.as_deref());
            if let Some(trace_id) = input.trace_id.as_deref().filter(|s| !s.is_empty()) {
                let events = self
                    .source_events_provider
                    .as_ref()
                    .map(|provider| provider(trace_id))
                    .unwrap_or_default();
                let sanitized = sanitize_source_events(&Value::Array(events));
                if !sanitized.is_empty() {
                    let mut entry = Map::new();
                    entry.insert("ts".to_string(), Value::from(now_ms_value));
                    entry.insert("traceId".to_string(), Value::String(trace_id.to_string()));
                    entry.insert("event".to_string(), Value::String("source_events".to_string()));
                    entry.insert("sourceEvents".to_string(), Value::Array(sanitized));
                    self.append_health_event(&Value::Object(entry), now_ms_value);
                }
            }
        }
    }

    pub fn record_probe_events(&self, events: &[Value], now_ms_value: i64) -> usize {
        let mut written = 0usize;
        for raw in events {
            let Some(obj) = raw.as_object() else { continue };
            let event = match obj.get("event") {
                Some(v) if js_truthy(v) => js_string(Some(v)),
                _ => String::new(),
            };
            if event != "probe_result" && event != "health_transition" {
                continue;
            }
            let event_id = obj
                .get("eventId")
                .filter(|v| js_truthy(v))
                .map(|v| js_string(Some(v)))
                .unwrap_or_else(|| {
                    format!(
                        "{}|{}|{}|{}|{}|{}",
                        or_empty_string(obj.get("ts")),
                        or_empty_string(obj.get("traceId")),
                        or_empty_string(obj.get("sourceId")),
                        or_empty_string(obj.get("quality")),
                        event,
                        or_empty_string(obj.get("code")),
                    )
                });
            {
                let mut seen = self.seen_probe_keys.lock().unwrap();
                if seen.set.contains(&event_id) {
                    continue;
                }
                seen.set.insert(event_id.clone());
                seen.order.push_back(event_id);
                while seen.set.len() > 1000 {
                    if let Some(oldest) = seen.order.pop_front() {
                        seen.set.remove(&oldest);
                    } else {
                        break;
                    }
                }
            }
            let mut entry = Map::new();
            let ts_num = value_to_number(obj.get("ts"));
            let ts_value = if ts_num.is_finite() && ts_num != 0.0 {
                if ts_num.fract() == 0.0 {
                    Value::from(ts_num as i64)
                } else {
                    serde_json::Number::from_f64(ts_num)
                        .map(Value::Number)
                        .unwrap_or_else(|| Value::from(now_ms_value))
                }
            } else {
                Value::from(now_ms_value)
            };
            entry.insert("ts".to_string(), ts_value);
            if let Some(v) = obj.get("traceId").and_then(Value::as_str) {
                entry.insert("traceId".to_string(), Value::String(v.to_string()));
            }
            entry.insert("event".to_string(), Value::String(event));
            if let Some(v) = obj.get("sourceId").and_then(Value::as_str) {
                entry.insert("sourceId".to_string(), Value::String(v.to_string()));
            }
            if let Some(v) = obj.get("quality").and_then(Value::as_str) {
                entry.insert("quality".to_string(), Value::String(v.to_string()));
            }
            if let Some(v) = obj.get("ok").and_then(Value::as_bool) {
                entry.insert("ok".to_string(), Value::Bool(v));
            }
            if let Some(v) = obj.get("code").and_then(Value::as_str) {
                entry.insert("code".to_string(), Value::String(v.to_string()));
            }
            if let Some(v) = obj.get("latencyMs").filter(|v| v.is_number()) {
                entry.insert("latencyMs".to_string(), v.clone());
            }
            if self
                .append_health_event(&Value::Object(entry), now_ms_value)
                .is_some()
            {
                written += 1;
            }
        }
        written
    }

    pub fn export_diagnostics(&self, payload: &Value, now_ms_value: i64) -> Option<String> {
        let _ = fs::create_dir_all(&self.logs_dir);
        let path = self
            .logs_dir
            .join(build_export_file_name_for_ms(now_ms_value));
        let content = serde_json::to_string_pretty(payload).ok()?;
        fs::write(&path, content).ok()?;
        Some(path.to_string_lossy().into_owned())
    }

    /// 当前时间戳（用于未显式传时钟的便捷调用）。
    pub fn now(&self) -> i64 {
        now_ms()
    }
}

fn or_empty_string(value: Option<&Value>) -> String {
    match value {
        Some(v) if js_truthy(v) => js_string(Some(v)),
        _ => String::new(),
    }
}

fn rand_f64() -> f64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    nanos as f64 / 1_000_000_000.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "lx-health-runtime-{name}-{}-{}",
            std::process::id(),
            now_ms()
        ));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn timestamp_ms() -> i64 {
        1_700_000_000_000
    }

    #[test]
    fn append_read_trim_and_cleanup() {
        let dir = temp_dir("append");
        let rt = HealthLogRuntime::new(&dir);
        let now = timestamp_ms();
        let today_name = health_file_name_for_ms(now);
        // 超过 7 天的旧文件会被清理
        let old_name = "source_health_20200101.jsonl";
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(old_name), "{}\n").unwrap();
        let path = rt
            .append_health_event(&json!({"ts": now, "event": "play_result", "ok": true}), now)
            .unwrap();
        assert!(path.ends_with(&today_name));
        assert!(!dir.join(old_name).exists());
        let events = rt.read_recent_health_events(10, now);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["event"], "play_result");
        // 2MB 级裁剪：构造超过上限的文件后追加应保留尾部完整行
        let big_line = "x".repeat(1024 * 1024);
        let mut big = String::new();
        for _ in 0..3 {
            big.push_str(&format!("{{\"ts\":{now},\"event\":\"big\",\"v\":\"{big_line}\"}}\n"));
        }
        fs::write(dir.join(&today_name), big).unwrap();
        rt.append_health_event(&json!({"ts": now, "event": "tail"}), now)
            .unwrap();
        let text = fs::read_to_string(dir.join(&today_name)).unwrap();
        assert!(text.len() <= HEALTH_FILE_MAX_BYTES);
        assert!(text.contains("\"tail\""));
        // 非法/空行解析稳定
        assert!(parse_health_lines("bad\n\n{\"event\":\"a\"}\n").len() == 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_recent_respects_limit_newest_files_and_expired_filter() {
        let dir = temp_dir("recent");
        fs::create_dir_all(&dir).unwrap();
        let now = timestamp_ms();
        fs::write(
            dir.join(health_file_name_for_ms(now - 86_400_000)),
            "{\"event\":\"old\",\"ts\":1}\n",
        )
        .unwrap();
        fs::write(
            dir.join(health_file_name_for_ms(now)),
            "{\"event\":\"new1\",\"ts\":2}\n{\"event\":\"new2\",\"ts\":3}\n",
        )
        .unwrap();
        let rt = HealthLogRuntime::new(&dir);
        let events = rt.read_recent_health_events(2, now);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0]["event"], "new1");
        assert_eq!(events[1]["event"], "new2");
        let events = rt.read_recent_health_events(5, now);
        assert_eq!(events.len(), 3);
        assert_eq!(events[0]["event"], "old");
        assert_eq!(rt.read_recent_health_events(0, now).len(), 0);
        // 过期文件（>7天）不参与读取
        fs::write(
            dir.join("source_health_20200101.jsonl"),
            "{\"event\":\"expired\"}\n",
        )
        .unwrap();
        let events = rt.read_recent_health_events(10, now);
        assert!(!events.iter().any(|e| e["event"] == "expired"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pending_playback_and_record_playback_start() {
        let dir = temp_dir("pending");
        let rt = HealthLogRuntime::new(&dir);
        let now = timestamp_ms();
        rt.set_pending_playback(PlaybackContext {
            trace_id: Some("t1".into()),
            music_id: Some("m1".into()),
            platform: Some("kw".into()),
            quality: Some("128k".into()),
            source_id: Some("s1".into()),
        });
        // 跨歌消费丢弃
        assert!(rt.consume_pending_playback(Some("m2")).is_none());
        rt.set_pending_playback(PlaybackContext {
            trace_id: Some("t1".into()),
            music_id: Some("m1".into()),
            platform: Some("kw".into()),
            quality: Some("128k".into()),
            source_id: Some("s1".into()),
        });
        let ctx = rt.consume_pending_playback(Some("m1")).unwrap();
        assert_eq!(ctx.trace_id.as_deref(), Some("t1"));
        assert!(rt.consume_pending_playback(Some("m1")).is_none());
        rt.record_playback_start(Some(&ctx), now);
        rt.record_playback_start(None, now);
        let events = rt.read_recent_health_events(10, now);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["event"], "playback_start");
        assert_eq!(events[0]["traceId"], "t1");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn record_play_result_failure_fetches_source_events_and_clears_pending() {
        let dir = temp_dir("playresult");
        let provider: SourceEventsProvider = Arc::new(|trace_id: &str| {
            if trace_id == "traceX" {
                vec![json!({"ts": 1, "event": "source_result", "traceId": "traceX", "ok": false, "code": "RATE_LIMIT", "url": "secret"})]
            } else {
                Vec::new()
            }
        });
        let rt = HealthLogRuntime::new(&dir).with_source_events_provider(provider);
        let now = timestamp_ms();
        rt.set_pending_playback(PlaybackContext {
            trace_id: Some("traceX".into()),
            music_id: Some("m1".into()),
            platform: None,
            quality: None,
            source_id: None,
        });
        rt.record_play_result(
            &PlayResultInput {
                trace_id: Some("traceX".into()),
                platform: Some("kw".into()),
                quality: Some("128k".into()),
                ok: false,
                code: Some("NETWORK_ERROR".into()),
                latency_ms: Some(100.4),
                source_id: Some("s1".into()),
                attempts: Some(json!([{"source": "s1", "platform": "kw", "ok": false, "code": "NETWORK_ERROR"}])),
                ..Default::default()
            },
            now,
        );
        assert!(rt.peek_pending_playback().is_none());
        let events = rt.read_recent_health_events(20, now);
        assert_eq!(events.iter().filter(|e| e["event"] == "play_result").count(), 1);
        assert_eq!(events.iter().filter(|e| e["event"] == "chain_result").count(), 1);
        let source_events = events.iter().find(|e| e["event"] == "source_events").unwrap();
        assert_eq!(source_events["sourceEvents"][0]["code"], "RATE_LIMIT");
        assert!(source_events["sourceEvents"][0].get("url").is_none());
        // recordPlay:false 不写 play_result，但链账本仍写
        let before = rt.read_recent_health_events(100, now).len();
        rt.record_play_result(
            &PlayResultInput {
                trace_id: Some("t2".into()),
                platform: Some("kw".into()),
                quality: Some("128k".into()),
                ok: true,
                record_play: Some(false),
                ..Default::default()
            },
            now,
        );
        let after = rt.read_recent_health_events(100, now);
        assert_eq!(after.len(), before + 1);
        assert_eq!(after.last().unwrap()["event"], "chain_result");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn probe_events_are_deduped_and_filtered() {
        let dir = temp_dir("probe");
        let rt = HealthLogRuntime::new(&dir);
        let now = timestamp_ms();
        let events = vec![
            json!({"event": "probe_result", "eventId": "a", "ts": now, "traceId": "t", "sourceId": "s", "quality": "128k", "ok": true}),
            json!({"event": "probe_result", "eventId": "a", "ts": now, "traceId": "t", "sourceId": "s", "quality": "128k", "ok": true}),
            json!({"event": "health_transition", "ts": now - 1000, "traceId": "t", "sourceId": "s", "from": "ok", "to": "down"}),
            json!({"event": "other"}),
        ];
        let written = rt.record_probe_events(&events, now);
        assert_eq!(written, 2);
        assert_eq!(rt.record_probe_events(&events, now), 0);
        let rows = rt.read_recent_health_events(10, now);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["event"], "probe_result");
        assert_eq!(rows[0]["ts"], now);
        assert!(rows[1]["ts"] != 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cache_hit_export_and_diagnose_tail() {
        let dir = temp_dir("misc");
        let rt = HealthLogRuntime::new(&dir);
        let now = timestamp_ms();
        rt.record_cache_hit(
            &CacheHitInput {
                platform: Some("kw".into()),
                quality: Some("128k".into()),
                source_id: Some("s".into()),
                context: None,
            },
            now,
        );
        let events = rt.read_recent_health_events(10, now);
        assert_eq!(events[0]["event"], "cache_hit");
        assert_eq!(events[0]["context"], "user");
        let path = rt.export_diagnostics(&json!({"a": 1}), now).unwrap();
        assert!(Path::new(&path).exists());
        let diag = "中文abc";
        fs::write(dir.join("diagnose.log"), diag).unwrap();
        assert_eq!(rt.read_diagnose_log_tail(1), "c");
        assert_eq!(rt.read_diagnose_log_tail(100), diag);
        let _ = fs::remove_dir_all(&dir);
    }
}