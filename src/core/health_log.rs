//! 对应原 `src/core/healthLog.ts` 的纯函数与内存态部分（日志文件读写在文件运行时模块接入）。
//! 约束：只记录次数/错误码/诊断字段，不含 URL/歌名/账号；失败 100% 记，成功 1/1 记。

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

use chrono::{Datelike, Local, NaiveDate, TimeZone, Timelike};
use regex::Regex;
use serde_json::{Map, Number, Value};

use crate::utils::js::{js_string, math_round, utf16_truncate, value_to_number};

pub const HEALTH_FILE_MAX_BYTES: usize = 2 * 1024 * 1024;
pub const HEALTH_KEEP_DAYS: i64 = 7;
pub const SUCCESS_SAMPLE_RATE: i64 = 1;
pub const REPORT_EVENT_LIMIT: usize = 20_000;
const MAX_PLAY_ATTEMPTS: usize = 20;
const SOURCE_EVENT_FIELDS: [&str; 15] = [
    "ts", "seq", "eventId", "traceId", "event", "sourceId", "platform", "quality", "ok", "code",
    "latencyMs", "reason", "from", "to", "context",
];

fn pad2(n: u32) -> String {
    if n < 10 {
        format!("0{n}")
    } else {
        n.to_string()
    }
}

fn date_key_from_ms(ms: i64) -> String {
    let Some(dt) = Local.timestamp_millis_opt(ms).single() else {
        return "00000000".to_string();
    };
    format!("{:04}{}{}", dt.year(), pad2(dt.month()), pad2(dt.day()))
}

pub fn health_file_name_for_ms(now_ms: i64) -> String {
    format!("source_health_{}.jsonl", date_key_from_ms(now_ms))
}

pub fn health_file_name() -> String {
    health_file_name_for_ms(chrono::Utc::now().timestamp_millis())
}

pub fn should_sample_success(mut random: impl FnMut() -> f64) -> bool {
    SUCCESS_SAMPLE_RATE <= 1 || (random() * SUCCESS_SAMPLE_RATE as f64).floor() == 0.0
}

/// 旧日志文件是否超过保留天数（按 UTC 日历日差计算，与原版 Date.UTC 口径一致）。
pub fn is_expired_health_file_name(name: &str, today: &str, keep_days: i64) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^source_health_(\d{8})\.jsonl$").unwrap());
    let Some(caps) = re.captures(name) else { return false };
    let digits = &caps[1];
    if today.len() < 8 {
        return false;
    }
    let parse_date = |text: &str| -> Option<NaiveDate> {
        let y: i32 = text.get(0..4)?.parse().ok()?;
        let mo: u32 = text.get(4..6)?.parse().ok()?;
        let d: u32 = text.get(6..8)?.parse().ok()?;
        NaiveDate::from_ymd_opt(y, mo, d)
    };
    let Some(file_date) = parse_date(digits) else { return false };
    let Some(today_date) = parse_date(&today[..8]) else { return false };
    let diff_days = today_date.signed_duration_since(file_date).num_days();
    diff_days > keep_days
}

pub fn utf8_bytes(text: &str) -> usize {
    text.len()
}

/// 按 UTF-8 字节上限保留 JSONL 尾部，且从完整行开始。
pub fn trim_jsonl_tail(text: &str, max_bytes: usize) -> String {
    if text.is_empty() {
        return String::new();
    }
    let normalized = text.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.split('\n').filter(|line| !line.is_empty()).collect();
    let mut start = lines.len();
    let mut size: usize = 0;
    for i in (0..lines.len()).rev() {
        let add = utf8_bytes(lines[i]) + if start < lines.len() { 1 } else { 0 };
        if size + add > max_bytes {
            break;
        }
        size += add;
        start = i;
    }
    lines[start..].join("\n")
}

#[derive(Debug, Clone, Default)]
pub struct CacheHitInput {
    pub platform: Option<String>,
    pub quality: Option<String>,
    pub source_id: Option<String>,
    pub context: Option<String>,
}

fn nonempty_str(v: Option<&str>) -> Option<&str> {
    v.filter(|s| !s.is_empty())
}

fn json_num(n: f64) -> Value {
    if n.is_finite() && n.fract() == 0.0 && n >= i64::MIN as f64 && n <= i64::MAX as f64 {
        Value::from(n as i64)
    } else {
        Number::from_f64(n).map(Value::Number).unwrap_or(Value::Null)
    }
}

/// 缓存命中只证明「本地有可用 URL」，单独记事件，绝不混入成功率。
pub fn build_cache_hit_entry(input: &CacheHitInput, now_ms: i64) -> Value {
    let mut entry = Map::new();
    entry.insert("ts".to_string(), Value::from(now_ms));
    entry.insert("event".to_string(), Value::String("cache_hit".to_string()));
    if let Some(v) = nonempty_str(input.platform.as_deref()) {
        entry.insert("platform".to_string(), Value::String(v.to_string()));
    }
    if let Some(v) = nonempty_str(input.quality.as_deref()) {
        entry.insert("quality".to_string(), Value::String(v.to_string()));
    }
    if let Some(v) = nonempty_str(input.source_id.as_deref()) {
        entry.insert("sourceId".to_string(), Value::String(v.to_string()));
    }
    entry.insert(
        "context".to_string(),
        Value::String(input.context.clone().unwrap_or_else(|| "user".to_string())),
    );
    Value::Object(entry)
}

/// attempts 只允许诊断必需字段，避免把 URL/歌名等敏感内容带进本地日志；最多 20 条。
pub fn normalize_play_attempts(attempts: Option<&Value>) -> Option<Vec<Value>> {
    let arr = attempts?.as_array()?;
    let mut out = Vec::new();
    for item in arr {
        let Some(obj) = item.as_object() else { continue };
        let Some(source) = obj.get("source").and_then(Value::as_str).filter(|s| !s.is_empty()) else { continue };
        let mut attempt = Map::new();
        attempt.insert("source".to_string(), Value::String(source.to_string()));
        if let Some(v) = obj.get("platform").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            attempt.insert("platform".to_string(), Value::String(v.to_string()));
        }
        if let Some(v) = obj.get("owner").and_then(Value::as_str).filter(|v| *v == "host" || *v == "source") {
            attempt.insert("owner".to_string(), Value::String(v.to_string()));
        }
        if let Some(v) = obj.get("stage").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            attempt.insert("stage".to_string(), Value::String(v.to_string()));
        }
        if let Some(v) = obj.get("ok").and_then(Value::as_bool) {
            attempt.insert("ok".to_string(), Value::Bool(v));
        }
        if let Some(v) = obj.get("code").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            attempt.insert("code".to_string(), Value::String(v.to_string()));
        }
        if let Some(v) = obj.get("latencyMs").and_then(Value::as_f64).filter(|n| n.is_finite()) {
            attempt.insert("latencyMs".to_string(), json_num(math_round(v)));
        }
        if let Some(v) = obj.get("requestedQuality").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            attempt.insert("requestedQuality".to_string(), Value::String(v.to_string()));
        }
        if let Some(v) = obj.get("deliveredQuality").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            attempt.insert("deliveredQuality".to_string(), Value::String(v.to_string()));
        }
        out.push(Value::Object(attempt));
        if out.len() >= MAX_PLAY_ATTEMPTS {
            break;
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

#[derive(Debug, Clone, Default)]
pub struct PlayResultInput {
    pub trace_id: Option<String>,
    pub platform: Option<String>,
    pub quality: Option<String>,
    pub ok: bool,
    pub code: Option<String>,
    pub latency_ms: Option<f64>,
    pub source_id: Option<String>,
    pub sample_weight: Option<f64>,
    pub attempts: Option<Value>,
    pub record_play: Option<bool>,
    pub record_chain: Option<bool>,
    pub fragment: Option<bool>,
    pub context: Option<String>,
}

fn resolve_play_context(input: &PlayResultInput) -> String {
    input
        .context
        .clone()
        .unwrap_or_else(|| if input.record_play == Some(false) { "preload".to_string() } else { "user".to_string() })
}

pub fn build_play_result_entry(input: &PlayResultInput, now_ms: i64) -> Value {
    let mut entry = Map::new();
    entry.insert("ts".to_string(), Value::from(now_ms));
    entry.insert("event".to_string(), Value::String("play_result".to_string()));
    entry.insert("ok".to_string(), Value::Bool(input.ok));
    if let Some(v) = nonempty_str(input.trace_id.as_deref()) {
        entry.insert("traceId".to_string(), Value::String(v.to_string()));
    }
    if let Some(v) = nonempty_str(input.platform.as_deref()) {
        entry.insert("platform".to_string(), Value::String(v.to_string()));
    }
    if let Some(v) = nonempty_str(input.quality.as_deref()) {
        entry.insert("quality".to_string(), Value::String(v.to_string()));
    }
    if let Some(v) = nonempty_str(input.source_id.as_deref()) {
        entry.insert("sourceId".to_string(), Value::String(v.to_string()));
    }
    if let Some(v) = nonempty_str(input.code.as_deref()) {
        entry.insert("code".to_string(), Value::String(v.to_string()));
    }
    if let Some(v) = input.latency_ms.filter(|n| n.is_finite()) {
        entry.insert("latencyMs".to_string(), json_num(math_round(v)));
    }
    if let Some(v) = input.sample_weight.filter(|n| n.is_finite() && *n > 0.0) {
        entry.insert("sampleWeight".to_string(), json_num(v));
    }
    if input.fragment == Some(true) {
        entry.insert("fragment".to_string(), Value::Bool(true));
    }
    entry.insert("context".to_string(), Value::String(resolve_play_context(input)));
    if let Some(attempts) = normalize_play_attempts(input.attempts.as_ref()) {
        entry.insert("attempts".to_string(), Value::Array(attempts));
    }
    Value::Object(entry)
}

/// App 侧取链账本：顶层 chain_result（成功播放也能被健康页统计；缓存命中不在此列）。
pub fn build_chain_result_entries(input: &PlayResultInput, now_ms: i64) -> Vec<Value> {
    let mut base = Map::new();
    base.insert("ts".to_string(), Value::from(now_ms));
    base.insert("event".to_string(), Value::String("chain_result".to_string()));
    base.insert("sampleWeight".to_string(), Value::from(1));
    base.insert("context".to_string(), Value::String(resolve_play_context(input)));
    if let Some(v) = nonempty_str(input.trace_id.as_deref()) {
        base.insert("traceId".to_string(), Value::String(v.to_string()));
    }
    if let Some(v) = nonempty_str(input.platform.as_deref()) {
        base.insert("platform".to_string(), Value::String(v.to_string()));
    }
    if let Some(v) = nonempty_str(input.quality.as_deref()) {
        base.insert("quality".to_string(), Value::String(v.to_string()));
    }
    if let Some(attempts) = normalize_play_attempts(input.attempts.as_ref()) {
        let mut rows: Vec<Value> = Vec::new();
        for attempt in attempts {
            let Some(obj) = attempt.as_object() else { continue };
            let Some(ok) = obj.get("ok").and_then(Value::as_bool) else { continue };
            let mut entry = base.clone();
            if let Some(source) = obj.get("source").and_then(Value::as_str) {
                entry.insert("sourceId".to_string(), Value::String(source.to_string()));
            }
            entry.insert("ok".to_string(), Value::Bool(ok));
            if let Some(v) = obj.get("platform").and_then(Value::as_str) {
                entry.insert("platform".to_string(), Value::String(v.to_string()));
            }
            if let Some(v) = obj.get("code").and_then(Value::as_str) {
                entry.insert("code".to_string(), Value::String(v.to_string()));
            }
            if let Some(v) = obj.get("latencyMs").and_then(Value::as_f64).filter(|n| n.is_finite()) {
                entry.insert("latencyMs".to_string(), json_num(math_round(v)));
            }
            rows.push(Value::Object(entry));
        }
        if !rows.is_empty() {
            return rows;
        }
    }
    let mut fallback = base;
    fallback.insert("ok".to_string(), Value::Bool(input.ok));
    if let Some(v) = nonempty_str(input.source_id.as_deref()) {
        fallback.insert("sourceId".to_string(), Value::String(v.to_string()));
    }
    if let Some(v) = nonempty_str(input.code.as_deref()) {
        fallback.insert("code".to_string(), Value::String(v.to_string()));
    }
    if let Some(v) = input.latency_ms.filter(|n| n.is_finite()) {
        fallback.insert("latencyMs".to_string(), json_num(math_round(v)));
    }
    vec![Value::Object(fallback)]
}

/// 逐行解析 JSONL；坏行/空行跳过，绝不因一行损坏丢整份日志。
pub fn parse_health_lines(text: &str) -> Vec<Value> {
    let mut out = Vec::new();
    for line in text.split('\n') {
        if line.trim().is_empty() {
            continue;
        }
        if let Ok(parsed) = serde_json::from_str::<Value>(line) {
            if let Some(obj) = parsed.as_object() {
                if obj.get("event").map(Value::is_string).unwrap_or(false) {
                    out.push(parsed);
                }
            }
        }
    }
    out
}

pub fn build_export_file_name_for_ms(now_ms: i64) -> String {
    let Some(dt) = Local.timestamp_millis_opt(now_ms).single() else {
        return "source_health_diag_00000000_000000.json".to_string();
    };
    format!(
        "source_health_diag_{}_{}{}{}.json",
        date_key_from_ms(now_ms),
        pad2(dt.hour()),
        pad2(dt.minute()),
        pad2(dt.second())
    )
}

pub fn build_export_file_name() -> String {
    build_export_file_name_for_ms(chrono::Utc::now().timestamp_millis())
}

const TRACE_SEQ_MOD: u64 = 36 * 36 * 36 * 36 * 36 * 36;

fn base36_lower(mut n: u64) -> String {
    if n == 0 {
        return "0".to_string();
    }
    const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut out = Vec::new();
    while n > 0 {
        out.push(DIGITS[(n % 36) as usize] as char);
        n /= 36;
    }
    out.reverse();
    out.into_iter().collect()
}

static HEALTH_TRACE_SEQ: AtomicU64 = AtomicU64::new(0);

/// 一次播放（含换源重试）共用一个 traceId；只含时间与进程内单调序号。
pub fn create_health_trace_id(now_ms: i64) -> String {
    let prev = HEALTH_TRACE_SEQ.fetch_add(1, Ordering::Relaxed);
    let seq = (prev + 1) % TRACE_SEQ_MOD;
    let seq_text = base36_lower(seq);
    let padded = format!("{seq_text:0>4}");
    format!("app_{}_{}", base36_lower(now_ms.max(0) as u64), padded)
}

/// 按 UTF-8 字节保留字符串尾部，不切断多字节字符。
pub fn trim_tail_by_bytes(text: &str, max_bytes: usize) -> String {
    if text.is_empty() || max_bytes == 0 {
        return String::new();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut bytes = 0usize;
    let mut start = chars.len();
    for i in (0..chars.len()).rev() {
        let unit = chars[i].len_utf8();
        if bytes + unit > max_bytes {
            break;
        }
        bytes += unit;
        start = i;
    }
    chars[start..].iter().collect()
}

fn clip_health_text(value: Option<&Value>, max: usize) -> String {
    let text = match value {
        None | Some(Value::Null) => String::new(),
        Some(v) => js_string(Some(v)),
    };
    utf16_truncate(&text, max)
}

/// F56：源事件落盘前过白名单；只留诊断字段，最多 200 条。
pub fn sanitize_source_events(events: &Value) -> Vec<Value> {
    let Some(arr) = events.as_array() else {
        return Vec::new();
    };
    let mut out: Vec<Value> = Vec::new();
    for raw in arr {
        let Some(e) = raw.as_object() else { continue };
        let mut sanitized = Map::new();
        for k in SOURCE_EVENT_FIELDS {
            let Some(v) = e.get(k) else { continue }; // undefined 跳过；JSON null 是已定义值
            if k == "ok" {
                if let Some(b) = v.as_bool() {
                    sanitized.insert(k.to_string(), Value::Bool(b));
                }
            } else if k == "ts" || k == "seq" {
                let n = value_to_number(Some(v));
                if n.is_finite() {
                    sanitized.insert(k.to_string(), json_num(n));
                }
            } else if k == "latencyMs" {
                let n = value_to_number(Some(v));
                if n.is_finite() && n >= 0.0 {
                    sanitized.insert(k.to_string(), json_num(math_round(n)));
                }
            } else {
                let max = if k == "reason" { 48 } else { 64 };
                sanitized.insert(k.to_string(), Value::String(clip_health_text(Some(v), max)));
            }
        }
        if !sanitized.is_empty() {
            out.push(Value::Object(sanitized));
        }
    }
    if out.len() > 200 {
        out.drain(0..out.len() - 200);
    }
    out
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlaybackContext {
    pub trace_id: Option<String>,
    pub music_id: Option<String>,
    pub platform: Option<String>,
    pub quality: Option<String>,
    pub source_id: Option<String>,
}

/// 取链成功到真正起播之间的待确认上下文（一次消费，跨歌丢弃避免串记）。
#[derive(Debug, Clone, Default)]
pub struct PendingPlayback {
    context: Option<PlaybackContext>,
}

impl PendingPlayback {
    pub fn set(&mut self, context: PlaybackContext) {
        self.context = Some(context);
    }

    pub fn clear(&mut self, trace_id: Option<&str>) {
        if trace_id.is_none()
            || self
                .context
                .as_ref()
                .and_then(|c| c.trace_id.as_deref())
                == trace_id
        {
            self.context = None;
        }
    }

    pub fn consume(&mut self, music_id: Option<&str>) -> Option<PlaybackContext> {
        let context = self.context.take()?;
        if let (Some(music_id), Some(context_music_id)) = (music_id, context.music_id.as_deref()) {
            if context_music_id != music_id {
                return None;
            }
        }
        Some(context)
    }

    pub fn peek(&self) -> Option<&PlaybackContext> {
        self.context.as_ref()
    }
}

pub fn build_playback_start_entry(input: &PlaybackContext, now_ms: i64) -> Value {
    let mut entry = Map::new();
    entry.insert("ts".to_string(), Value::from(now_ms));
    entry.insert("event".to_string(), Value::String("playback_start".to_string()));
    entry.insert("ok".to_string(), Value::Bool(true));
    entry.insert("context".to_string(), Value::String("user".to_string()));
    if let Some(v) = nonempty_str(input.trace_id.as_deref()) {
        entry.insert("traceId".to_string(), Value::String(v.to_string()));
    }
    if let Some(v) = nonempty_str(input.platform.as_deref()) {
        entry.insert("platform".to_string(), Value::String(v.to_string()));
    }
    if let Some(v) = nonempty_str(input.quality.as_deref()) {
        entry.insert("quality".to_string(), Value::String(v.to_string()));
    }
    if let Some(v) = nonempty_str(input.source_id.as_deref()) {
        entry.insert("sourceId".to_string(), Value::String(v.to_string()));
    }
    Value::Object(entry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Timelike;
    use serde_json::json;

    #[test]
    fn file_name_expiry_and_trim() {
        assert!(health_file_name_for_ms(1_700_000_000_000).starts_with("source_health_"));
        assert!(is_expired_health_file_name("source_health_20231101.jsonl", "20231109", 7));
        assert!(!is_expired_health_file_name("source_health_20231102.jsonl", "20231109", 7));
        assert!(!is_expired_health_file_name("other.jsonl", "20231109", 7));
        let text = "line1\nline2\nline3\n";
        assert_eq!(trim_jsonl_tail(text, 11), "line2\nline3");
        assert_eq!(trim_jsonl_tail(text, 5), "line3");
        assert_eq!(trim_jsonl_tail("", 5), "");
        assert_eq!(trim_tail_by_bytes("中文ab", 5), "文ab");
        assert_eq!(trim_tail_by_bytes("中文ab", 1), "b");
        assert_eq!(trim_tail_by_bytes("中", 2), "");
        let dt = Local.timestamp_millis_opt(1_700_000_000_000).unwrap();
        assert_eq!(
            build_export_file_name_for_ms(1_700_000_000_000),
            format!(
                "source_health_diag_{}_{:02}{:02}{:02}.json",
                date_key_from_ms(1_700_000_000_000),
                dt.hour(),
                dt.minute(),
                dt.second()
            )
        );
    }

    #[test]
    fn entries_attempts_and_sanitize() {
        let hit = build_cache_hit_entry(
            &CacheHitInput { platform: Some("kw".into()), quality: None, source_id: Some("s1".into()), context: None },
            1000,
        );
        assert_eq!(hit, json!({"ts": 1000, "event": "cache_hit", "platform": "kw", "sourceId": "s1", "context": "user"}));

        let attempts = json!([
            {"source": "suyinKw", "platform": "kw", "owner": "host", "stage": "primary", "ok": true, "latencyMs": 12.6, "url": "https://x"},
            {"source": "", "ok": true},
            {"source": "badOwner", "owner": "x", "ok": true}
        ]);
        let normalized = normalize_play_attempts(Some(&attempts)).unwrap();
        assert_eq!(normalized.len(), 2);
        assert_eq!(normalized[0], json!({"source": "suyinKw", "platform": "kw", "owner": "host", "stage": "primary", "ok": true, "latencyMs": 13}));
        assert_eq!(normalized[1], json!({"source": "badOwner", "ok": true}));

        let input = PlayResultInput {
            trace_id: Some("t1".into()),
            platform: Some("kw".into()),
            quality: Some("320k".into()),
            ok: true,
            code: None,
            latency_ms: Some(123.4),
            source_id: Some("suyinKw".into()),
            sample_weight: Some(1.0),
            attempts: Some(attempts.clone()),
            record_play: None,
            record_chain: None,
            fragment: Some(true),
            context: None,
        };
        let entry = build_play_result_entry(&input, 2000);
        assert_eq!(entry["ts"], json!(2000));
        assert_eq!(entry["event"], json!("play_result"));
        assert_eq!(entry["ok"], json!(true));
        assert_eq!(entry["latencyMs"], json!(123));
        assert_eq!(entry["sampleWeight"], json!(1));
        assert_eq!(entry["fragment"], json!(true));
        assert_eq!(entry["context"], json!("user"));
        assert_eq!(entry["attempts"][0]["source"], json!("suyinKw"));

        let chain = build_chain_result_entries(&input, 3000);
        assert_eq!(chain.len(), 2);
        assert_eq!(chain[0]["event"], json!("chain_result"));
        assert_eq!(chain[0]["sourceId"], json!("suyinKw"));
        assert_eq!(chain[0]["ok"], json!(true));
        assert_eq!(chain[0]["sampleWeight"], json!(1));
        assert_eq!(chain[1]["sourceId"], json!("badOwner"));
        let fallback_input = PlayResultInput { ok: false, code: Some("NETWORK_ERROR".into()), ..Default::default() };
        let chain_fallback = build_chain_result_entries(&fallback_input, 3000);
        assert_eq!(chain_fallback.len(), 1);
        assert_eq!(chain_fallback[0]["ok"], json!(false));
        assert_eq!(chain_fallback[0]["code"], json!("NETWORK_ERROR"));
        assert_eq!(chain_fallback[0]["context"], json!("user"));
    }

    #[test]
    fn parse_sanitize_pending_and_trace() {
        let text = "{\"event\":\"probe_result\",\"ts\":1,\"extra\":\"keep\"}\n\nnot json\n{\"no\":1}\n{\"event\":3}\n";
        let parsed = parse_health_lines(text);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0]["extra"], json!("keep"));
        let sanitized = sanitize_source_events(&json!([
            {"ts": "100", "event": "x", "ok": true, "url": "https://secret", "reason": null, "latencyMs": 5.6, "sourceId": "s"},
            null
        ]));
        assert_eq!(sanitized.len(), 1);
        assert_eq!(sanitized[0], json!({"ts": 100, "event": "x", "ok": true, "latencyMs": 6, "reason": "", "sourceId": "s"}));
        let mut pending = PendingPlayback::default();
        pending.set(PlaybackContext { trace_id: Some("t".into()), music_id: Some("m1".into()), platform: None, quality: None, source_id: None });
        assert!(pending.consume(Some("m2")).is_none());
        assert!(pending.consume(None).is_none()); // 已消费
        pending.set(PlaybackContext { trace_id: Some("t2".into()), music_id: Some("m1".into()), platform: None, quality: None, source_id: None });
        assert!(pending.consume(Some("m1")).is_some());
        pending.set(PlaybackContext { trace_id: Some("t3".into()), ..Default::default() });
        pending.clear(Some("other"));
        assert!(pending.peek().is_some());
        pending.clear(Some("t3"));
        assert!(pending.peek().is_none());
        let trace = create_health_trace_id(1_700_000_000_000);
        assert!(trace.starts_with("app_"));
        assert_eq!(trace.split('_').count(), 3);
        assert!(should_sample_success(|| 0.99));
    }
}