//! 对应原 `src/core/music/online.ts` 与 `utils.ts` 的在线取链链路：
//! 授权门禁、URL 缓存命中/失效、单源取链预算竞速、主源失败换源、健康日志记账、
//! 封面获取与跨源回退。平台 SDK 通过 `MusicSdk` 注入，后续由 7 平台适配器/用户音源桥实现。

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use regex::Regex;
use serde_json::{json, Map, Value};

use crate::config::source_availability::is_playback_source_enabled;
use crate::core::api_source::ApiInitGate;
use crate::core::data_store::DataStore;
use crate::core::health_log::{create_health_trace_id, CacheHitInput, PlayResultInput, PlaybackContext};
use crate::core::health_log_runtime::HealthLogRuntime;
use crate::core::music::other_source_cache::{
    OtherSourceCache, OTHER_SOURCE_CACHE_TTL_MS, OTHER_SOURCE_NEGATIVE_TTL_MS,
};
use crate::core::music::play_quality::{get_play_quality, select_download_quality};
use crate::core::music::playback_budget::{
    budget_exhausted_message, classify_playback_error_code, create_budget_exhausted_error,
    create_playback_budget, is_budget_exhausted, remaining_budget_ms, resolve_playback_owner,
    PlaybackAttempt, PlaybackBudget, PlaybackOwner, PlaybackStage,
};
use crate::core::music::playback_guard::{
    classify_unusable_url, create_source_disabled_error, is_playable_candidate,
    is_rate_limit_playback_error, PlaybackError,
};
use crate::utils::js::{js_string, js_truthy};
use crate::utils::music_info::{to_new_music_info, to_old_music_info};
use crate::utils::simplify_chinese::lang_s2t;

pub const URL_FETCH_TIMEOUT_MS: u64 = 25_000;
pub const SOURCE_INIT_TIMEOUT_MS: u64 = 15_000;
pub const FIND_MUSIC_TIMEOUT_MS: u64 = 12_000;
pub const TRY_QUALITYS_LIST: [&str; 3] = ["flac24bit", "flac", "320k"];

const TOGGLE_SOURCE_FAILED_ZH_CN: &str =
    "换源失败，请尝试手动在搜索页指定其他来源搜索该歌曲播放";

#[derive(Debug, Clone, PartialEq)]
pub struct OnlineError {
    pub code: Option<String>,
    pub message: String,
    pub source_id: Option<String>,
    pub attempts: Option<Vec<PlaybackAttempt>>,
}

impl OnlineError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            code: None,
            message: message.into(),
            source_id: None,
            attempts: None,
        }
    }

    pub fn with_code(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: Some(code.into()),
            message: message.into(),
            source_id: None,
            attempts: None,
        }
    }

    pub fn as_value(&self) -> Value {
        let mut obj = Map::new();
        obj.insert("name".to_string(), Value::String("Error".to_string()));
        obj.insert("message".to_string(), Value::String(self.message.clone()));
        if let Some(code) = &self.code {
            obj.insert("code".to_string(), Value::String(code.clone()));
        }
        if let Some(source_id) = &self.source_id {
            obj.insert("sourceId".to_string(), Value::String(source_id.clone()));
        }
        Value::Object(obj)
    }

    pub fn code_or_message_prefix(&self) -> String {
        if let Some(code) = self.code.as_deref().filter(|s| !s.is_empty()) {
            return code.to_string();
        }
        classify_playback_error_code(&self.as_value())
    }
}

impl std::fmt::Display for OnlineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for OnlineError {}

impl From<PlaybackError> for OnlineError {
    fn from(err: PlaybackError) -> Self {
        Self::with_code(err.code, err.message)
    }
}

fn with_attempts(mut err: OnlineError, attempts: &[PlaybackAttempt]) -> OnlineError {
    err.attempts = Some(attempts.to_vec());
    err
}

fn attempts_to_value(attempts: &[PlaybackAttempt]) -> Value {
    Value::Array(attempts.iter().map(PlaybackAttempt::to_json).collect())
}

fn budget_error(attempts: &[PlaybackAttempt]) -> OnlineError {
    let err = create_budget_exhausted_error(attempts.to_vec());
    OnlineError {
        code: Some(err.code),
        message: err.message,
        source_id: None,
        attempts: Some(attempts.to_vec()),
    }
}

fn budget_error_generic() -> OnlineError {
    OnlineError::with_code("BUDGET_EXHAUSTED", budget_exhausted_message())
}

pub trait OnlineCallbacks {
    fn on_toggle_source(&self, _music_info: Option<&Value>) {}
    fn on_quality(&self, _quality: &str, _low_bitrate: bool, _quality_confidence: &str) {}
    fn on_source(&self, _source: Option<&Value>) {}
    fn on_fragment(&self, _fragment: bool) {}
    fn on_license_modal(&self) {}
    fn on_diagnose(&self, _message: &str) {}
    fn on_warn(&self, _scope: &str, _message: &str) {}
    fn on_list_music_update(&self, _list_id: &str, _music_info: &Value) {}
}

pub struct NoopOnlineCallbacks;

impl OnlineCallbacks for NoopOnlineCallbacks {}

pub trait MusicSdk: Send + Sync {
    fn get_music_url(
        &self,
        source: &str,
        old_music_info: &Value,
        quality: Option<&str>,
        trace_id: Option<&str>,
    ) -> Result<Value, OnlineError>;

    fn get_pic(&self, source: &str, old_music_info: &Value) -> Result<String, OnlineError>;

    fn get_lyric(&self, source: &str, old_music_info: &Value) -> Result<Value, OnlineError>;

    fn find_other_source(&self, _search_info: &Value) -> Result<Vec<Value>, OnlineError> {
        Ok(Vec::new())
    }

    fn supports_source(&self, _source: &str) -> bool {
        true
    }

    fn has_get_music_url(&self, _source: &str) -> bool {
        true
    }
}

#[derive(Debug, Clone)]
pub struct LocalMusicUrl {
    pub url: String,
    pub quality: String,
    pub is_from_cache: bool,
}

#[derive(Debug, Clone)]
pub struct LocalLyric {
    pub lyric_info: Value,
    pub is_from_cache: bool,
}

pub struct ResolvedMusicUrl {
    pub url: String,
    pub music_info: Value,
    pub quality: String,
    pub is_from_cache: bool,
    pub sub_source: String,
    pub sub_source_name: String,
    pub source_platform: String,
    pub fragment: bool,
    pub low_bitrate: bool,
    pub quality_confidence: String,
    pub quality_ceiling_applied: bool,
    pub requested_quality: String,
    pub attempts: Vec<PlaybackAttempt>,
}

#[derive(Debug, Clone)]
pub struct MusicUrlOutcome {
    pub url: String,
    pub music_info: Value,
    pub quality: String,
    pub is_from_cache: bool,
    pub sub_source: String,
    pub sub_source_name: String,
    pub source_platform: String,
    pub fragment: bool,
    pub low_bitrate: bool,
    pub quality_confidence: String,
    pub quality_ceiling_applied: bool,
    pub requested_quality: String,
    pub attempts: Vec<PlaybackAttempt>,
}

impl From<ResolvedMusicUrl> for MusicUrlOutcome {
    fn from(r: ResolvedMusicUrl) -> Self {
        Self {
            url: r.url,
            music_info: r.music_info,
            quality: r.quality,
            is_from_cache: r.is_from_cache,
            sub_source: r.sub_source,
            sub_source_name: r.sub_source_name,
            source_platform: r.source_platform,
            fragment: r.fragment,
            low_bitrate: r.low_bitrate,
            quality_confidence: r.quality_confidence,
            quality_ceiling_applied: r.quality_ceiling_applied,
            requested_quality: r.requested_quality,
            attempts: r.attempts,
        }
    }
}

struct OnlineState {
    setting: Value,
    quality_list: Value,
    fallback_owners: Value,
}

pub struct OnlineMusicService {
    data: DataStore,
    sdk: Arc<dyn MusicSdk>,
    health: HealthLogRuntime,
    state: Mutex<OnlineState>,
    other_source_cache: Arc<Mutex<OtherSourceCache<Vec<Value>>>>,
    other_source_inflight: Mutex<HashMap<String, OtherSourceWaiter>>,
    is_unlocked: Arc<dyn Fn() -> bool + Send + Sync>,
    now_fn: Arc<dyn Fn() -> i64 + Send + Sync>,
    last_license_modal_at: Mutex<i64>,
    url_fetch_timeout_ms: u64,
    find_music_timeout_ms: u64,
    source_init_timeout_ms: u64,
    api_init_gate: Option<Arc<ApiInitGate>>,
    budget_ms: i64,
}

impl OnlineMusicService {
    pub fn new(
        data: DataStore,
        sdk: Arc<dyn MusicSdk>,
        health: HealthLogRuntime,
        setting: Value,
        quality_list: Value,
        fallback_owners: Value,
        is_unlocked: Arc<dyn Fn() -> bool + Send + Sync>,
    ) -> Self {
        Self {
            data,
            sdk,
            health,
            state: Mutex::new(OnlineState {
                setting,
                quality_list,
                fallback_owners,
            }),
            other_source_cache: Arc::new(Mutex::new(OtherSourceCache::new())),
            other_source_inflight: Mutex::new(HashMap::new()),
            is_unlocked,
            now_fn: Arc::new(|| chrono::Utc::now().timestamp_millis()),
            last_license_modal_at: Mutex::new(0),
            url_fetch_timeout_ms: URL_FETCH_TIMEOUT_MS,
            find_music_timeout_ms: FIND_MUSIC_TIMEOUT_MS,
            source_init_timeout_ms: SOURCE_INIT_TIMEOUT_MS,
            api_init_gate: None,
            budget_ms: crate::core::music::playback_budget::PLAYBACK_BUDGET_MS,
        }
    }

    pub fn with_now_fn(mut self, now_fn: Arc<dyn Fn() -> i64 + Send + Sync>) -> Self {
        self.now_fn = now_fn;
        self
    }

    pub fn with_budget_ms(mut self, budget_ms: i64) -> Self {
        self.budget_ms = budget_ms;
        self
    }

    pub fn with_url_fetch_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.url_fetch_timeout_ms = timeout_ms;
        self
    }

    pub fn with_find_music_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.find_music_timeout_ms = timeout_ms;
        self
    }

    pub fn with_api_init_gate(mut self, gate: Arc<ApiInitGate>) -> Self {
        self.api_init_gate = Some(gate);
        self
    }

    pub fn with_source_init_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.source_init_timeout_ms = timeout_ms;
        self
    }

    /// 对应原 `utils.ts` 的 `apiInitPromise[0]` 检查：
    /// Promise pending 时最多等 15s（超时报「音源初始化超时(15s)」，false 报「source init failed」）。
    fn check_source_init_ready(&self) -> Result<(), OnlineError> {
        let Some(gate) = &self.api_init_gate else {
            return Ok(());
        };
        let waiter = gate.current_waiter();
        match waiter.wait_timeout(Duration::from_millis(self.source_init_timeout_ms)) {
            Some(true) => Ok(()),
            Some(false) => Err(OnlineError::new("source init failed")),
            None => Err(OnlineError::new("音源初始化超时(15s)")),
        }
    }

    pub fn update_runtime_state(
        &self,
        setting: Value,
        quality_list: Value,
        fallback_owners: Value,
    ) {
        let mut state = self.state.lock().unwrap();
        state.setting = setting;
        state.quality_list = quality_list;
        state.fallback_owners = fallback_owners;
    }

    pub fn health(&self) -> &HealthLogRuntime {
        &self.health
    }

    fn now(&self) -> i64 {
        (self.now_fn)()
    }

    fn show_license_modal_throttled(&self, callbacks: &dyn OnlineCallbacks) {
        let now = self.now();
        let mut last = self.last_license_modal_at.lock().unwrap();
        if now - *last < 2000 {
            return;
        }
        *last = now;
        drop(last);
        callbacks.on_license_modal();
    }

    fn play_quality_for(&self, music_info: &Value, state: &OnlineState) -> String {
        let high = state
            .setting
            .get("player.playQuality")
            .and_then(Value::as_str)
            .unwrap_or("128k");
        let source = music_info
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or("");
        let list = state
            .quality_list
            .get(source)
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            });
        let fallback_owner = state
            .fallback_owners
            .get(source)
            .and_then(Value::as_str);
        let custom = self.sdk.has_get_music_url(source);
        get_play_quality(high, music_info, list.as_deref(), fallback_owner, custom)
    }

    fn assert_api_support(&self, source: &str, state: &OnlineState) -> bool {
        source == "local"
            || (is_playback_source_enabled(source)
                && state
                    .quality_list
                    .get(source)
                    .map(|v| !v.is_null())
                    .unwrap_or(false))
    }

    fn fallback_owner_for(&self, source: &str, state: &OnlineState) -> Option<String> {
        state
            .fallback_owners
            .get(source)
            .and_then(Value::as_str)
            .map(str::to_string)
    }

    fn run_with_budget<T: Send + 'static>(
        &self,
        budget: &PlaybackBudget,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, OnlineError> {
        let remaining = remaining_budget_ms(budget, self.now());
        if remaining <= 0 {
            return Err(budget_error_generic());
        }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(work());
        });
        match rx.recv_timeout(Duration::from_millis(remaining as u64)) {
            Ok(value) => Ok(value),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(budget_error_generic()),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                Err(OnlineError::with_code(
                    "NETWORK_ERROR",
                    "NETWORK_ERROR: request failed",
                ))
            }
        }
    }

    /// 对应原 `online.ts getMusicUrl`（返回完整解析结果 + 回调事件）。
    pub fn get_music_url(
        &self,
        music_info: &Value,
        quality: Option<&str>,
        is_refresh: bool,
        allow_toggle_source: bool,
        record_play: bool,
        context: Option<&str>,
        callbacks: &dyn OnlineCallbacks,
    ) -> Result<MusicUrlOutcome, OnlineError> {
        if !(self.is_unlocked)() {
            self.show_license_modal_throttled(callbacks);
            return Err(OnlineError::with_code(
                "LICENSE",
                "未授权：本机尚未激活，请到「设置 → 关于 → 本机授权」输入激活码",
            ));
        }
        let source = music_info
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or("");
        if !is_playback_source_enabled(source) {
            return Err(create_source_disabled_error(source).into());
        }

        let state = {
            let guard = self.state.lock().unwrap();
            OnlineState {
                setting: guard.setting.clone(),
                quality_list: guard.quality_list.clone(),
                fallback_owners: guard.fallback_owners.clone(),
            }
        };
        let target_quality = quality
            .map(str::to_string)
            .unwrap_or_else(|| self.play_quality_for(music_info, &state));
        let now = self.now();
        let trace_id = create_health_trace_id(now);

        // URL 缓存命中（从请求档位起按高→低遍历，坏形态/停用子源清掉）
        let mut cached_url = String::new();
        let mut cached_quality = target_quality.clone();
        let mut cached_source: Option<Value> = None;
        if !is_refresh {
            let quality_order = ["flac24bit", "flac", "320k", "128k"];
            let cache_qualities: Vec<String> = match quality_order
                .iter()
                .position(|q| *q == target_quality)
            {
                Some(idx) => quality_order[idx..].iter().map(|q| q.to_string()).collect(),
                None => std::iter::once(target_quality.clone())
                    .chain(quality_order.iter().map(|q| q.to_string()))
                    .collect(),
            };
            for cache_quality in cache_qualities {
                let url = self.data.get_music_url(music_info, &cache_quality, now);
                if url.is_empty() {
                    continue;
                }
                if !is_playable_candidate(&Value::String(url.clone())) {
                    let _ = self.data.delete_music_url(music_info, &cache_quality);
                    continue;
                }
                let store_source = self.data.get_store_music_source(music_info, &cache_quality);
                let sub_id = store_source
                    .as_ref()
                    .and_then(|s| s.get("id"))
                    .and_then(Value::as_str);
                if !sub_id.unwrap_or("").is_empty()
                    && self.data.is_music_source_disabled(sub_id, now)
                {
                    let _ = self.data.delete_music_url(music_info, &cache_quality);
                    continue;
                }
                cached_url = url;
                cached_quality = cache_quality;
                cached_source = store_source;
                break;
            }
        }

        if !cached_url.is_empty() && !is_refresh {
            let cached_fragment = cached_source
                .as_ref()
                .and_then(|s| s.get("fragment"))
                .and_then(Value::as_bool)
                == Some(true);
            let cached_low_bitrate = cached_source
                .as_ref()
                .and_then(|s| s.get("lowBitrate"))
                .and_then(Value::as_bool)
                == Some(true);
            let cached_confidence = cached_source
                .as_ref()
                .and_then(|s| s.get("qualityConfidence"))
                .and_then(Value::as_str)
                .unwrap_or("exact")
                .to_string();
            callbacks.on_quality(&cached_quality, cached_low_bitrate, &cached_confidence);
            let source_meta = cached_source.as_ref().map(|s| {
                let mut obj = s.as_object().cloned().unwrap_or_default();
                obj.insert("fragment".to_string(), Value::Bool(cached_fragment));
                obj.insert("lowBitrate".to_string(), Value::Bool(cached_low_bitrate));
                Value::Object(obj)
            });
            callbacks.on_source(source_meta.as_ref());
            callbacks.on_fragment(cached_fragment);
            if record_play {
                let cached_platform = cached_source
                    .as_ref()
                    .and_then(|s| s.get("platform"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(source)
                    .to_string();
                let cached_source_id = cached_source
                    .as_ref()
                    .and_then(|s| s.get("id"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                self.health.set_pending_playback(PlaybackContext {
                    trace_id: Some(trace_id.clone()),
                    music_id: Some(js_string(music_info.get("id"))),
                    platform: Some(cached_platform.clone()),
                    quality: Some(cached_quality.clone()),
                    source_id: cached_source_id.clone(),
                });
                self.health.record_cache_hit(
                    &CacheHitInput {
                        platform: Some(cached_platform.clone()),
                        quality: Some(cached_quality.clone()),
                        source_id: cached_source_id.clone(),
                        context: Some("user".to_string()),
                    },
                    now,
                );
                self.health.record_play_result(
                    &PlayResultInput {
                        trace_id: Some(trace_id),
                        platform: Some(cached_platform),
                        quality: Some(cached_quality.clone()),
                        ok: true,
                        latency_ms: Some(0.0),
                        source_id: cached_source_id,
                        fragment: Some(cached_fragment),
                        record_play: Some(true),
                        record_chain: Some(false),
                        context: Some("user".to_string()),
                        ..Default::default()
                    },
                    now,
                );
            }
            let (sub_source, sub_source_name, source_platform) = match &cached_source {
                Some(s) => (
                    s.get("id").and_then(Value::as_str).unwrap_or("").to_string(),
                    s.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
                    s.get("platform").and_then(Value::as_str).unwrap_or("").to_string(),
                ),
                None => (String::new(), String::new(), String::new()),
            };
            return Ok(MusicUrlOutcome {
                url: cached_url,
                music_info: music_info.clone(),
                quality: cached_quality.clone(),
                is_from_cache: true,
                sub_source,
                sub_source_name,
                source_platform,
                fragment: cached_fragment,
                low_bitrate: cached_low_bitrate,
                quality_confidence: cached_confidence,
                quality_ceiling_applied: false,
                requested_quality: target_quality,
                attempts: Vec::new(),
            });
        }

        let start_ts = now;
        let outer_deadline = Some(Instant::now() + Duration::from_millis(self.url_fetch_timeout_ms));
        callbacks.on_diagnose(&format!(
            "[播放诊断] 获取链接开始: 歌={} 源={} 音质={} 刷新={} trace={}",
            music_info.get("name").and_then(Value::as_str).unwrap_or(""),
            source,
            target_quality,
            is_refresh,
            trace_id
        ));
        let mut attempts: Vec<PlaybackAttempt> = Vec::new();
        let resolved = self.handle_get_online_music_url(
            music_info,
            quality,
            is_refresh,
            allow_toggle_source,
            Some(&trace_id),
            &state,
            &mut attempts,
            callbacks,
            outer_deadline,
        );
        let outer_expired = outer_deadline
            .map(|d| Instant::now() >= d)
            .unwrap_or(false);
        let resolved = if outer_expired {
            if resolved.is_ok() {
                callbacks.on_diagnose(&format!(
                    "[播放诊断] 链接获取晚到成功已丢弃: 歌={} 耗时={}ms trace={}",
                    music_info.get("name").and_then(Value::as_str).unwrap_or(""),
                    (self.now() - start_ts),
                    trace_id
                ));
            }
            Err(outer_timeout_error(music_info))
        } else {
            resolved
        };
        match resolved {
            Ok(resolved) => {
                let source_meta = if !resolved.sub_source.is_empty()
                    || !resolved.source_platform.is_empty()
                    || resolved.fragment
                {
                    Some(json!({
                        "id": resolved.sub_source.clone(),
                        "name": if resolved.sub_source_name.is_empty() {
                            resolved.sub_source.clone()
                        } else {
                            resolved.sub_source_name.clone()
                        },
                        "platform": resolved.source_platform.clone(),
                        "fragment": resolved.fragment,
                        "lowBitrate": resolved.low_bitrate,
                        "qualityConfidence": resolved.quality_confidence.clone(),
                    }))
                } else {
                    None
                };
                let save_now = self.now();
                if resolved.music_info.get("id") != music_info.get("id") && !resolved.is_from_cache {
                    let _ = self.data.save_music_url(
                        &resolved.music_info,
                        &resolved.quality,
                        &resolved.url,
                        save_now,
                    );
                    if let Some(meta) = &source_meta {
                        let _ = self.data.save_music_source(
                            &resolved.music_info,
                            &resolved.quality,
                            meta,
                        );
                    }
                }
                let _ = self.data.save_music_url(
                    music_info,
                    &resolved.quality,
                    &resolved.url,
                    save_now,
                );
                if let Some(meta) = &source_meta {
                    let _ = self
                        .data
                        .save_music_source(music_info, &resolved.quality, meta);
                }
                callbacks.on_quality(
                    &resolved.quality,
                    resolved.low_bitrate,
                    &resolved.quality_confidence,
                );
                callbacks.on_source(source_meta.as_ref());
                callbacks.on_fragment(resolved.fragment);
                let health_context = context
                    .map(str::to_string)
                    .unwrap_or_else(|| {
                        if record_play {
                            if is_refresh {
                                "refresh".to_string()
                            } else {
                                "user".to_string()
                            }
                        } else {
                            "preload".to_string()
                        }
                    });
                let plat = if !resolved.source_platform.is_empty() {
                    resolved.source_platform.clone()
                } else if let Some(s) = resolved.music_info.get("source").and_then(Value::as_str) {
                    s.to_string()
                } else {
                    source.to_string()
                };
                if record_play {
                    self.health.set_pending_playback(PlaybackContext {
                        trace_id: Some(trace_id.clone()),
                        music_id: Some(js_string(music_info.get("id"))),
                        platform: Some(plat.clone()),
                        quality: Some(resolved.quality.clone()),
                        source_id: if resolved.sub_source.is_empty() {
                            None
                        } else {
                            Some(resolved.sub_source.clone())
                        },
                    });
                }
                self.health.record_play_result(
                    &PlayResultInput {
                        trace_id: Some(trace_id.clone()),
                        platform: Some(plat.clone()),
                        quality: Some(resolved.quality.clone()),
                        ok: true,
                        latency_ms: Some((self.now() - start_ts) as f64),
                        source_id: if resolved.sub_source.is_empty() {
                            None
                        } else {
                            Some(resolved.sub_source.clone())
                        },
                        fragment: Some(resolved.fragment),
                        attempts: Some(attempts_to_value(&attempts)),
                        record_play: Some(record_play),
                        context: Some(health_context),
                        ..Default::default()
                    },
                    self.now(),
                );
                callbacks.on_diagnose(&format!(
                    "[播放诊断] 链接获取成功: 歌={} 耗时={}ms 缓存={} 请求档={} 实际档={} 子源={} 片段={} 低码率={} 置信={} 起跑档压制={} trace={}",
                    music_info.get("name").and_then(Value::as_str).unwrap_or(""),
                    self.now() - start_ts,
                    resolved.is_from_cache,
                    resolved.requested_quality,
                    resolved.quality,
                    if resolved.sub_source_name.is_empty() {
                        resolved.sub_source.clone()
                    } else {
                        resolved.sub_source_name.clone()
                    },
                    resolved.fragment,
                    resolved.low_bitrate,
                    resolved.quality_confidence,
                    resolved.quality_ceiling_applied,
                    trace_id
                ));
                let mut outcome: MusicUrlOutcome = resolved.into();
                outcome.attempts = attempts;
                Ok(outcome)
            }
            Err(mut err) => {
                let outer_reject = outer_expired;
                if !outer_reject && err.attempts.is_none() {
                    err.attempts = Some(attempts.clone());
                }
                let err_attempts = err.attempts.clone();
                let err_code = err.code_or_message_prefix();
                let health_context = context
                    .map(str::to_string)
                    .unwrap_or_else(|| {
                        if record_play {
                            if is_refresh {
                                "refresh".to_string()
                            } else {
                                "user".to_string()
                            }
                        } else {
                            "preload".to_string()
                        }
                    });
                self.health.record_play_result(
                    &PlayResultInput {
                        trace_id: Some(trace_id.clone()),
                        platform: Some(source.to_string()),
                        quality: Some(target_quality.clone()),
                        ok: false,
                        code: Some(err_code),
                        latency_ms: Some((self.now() - start_ts) as f64),
                        source_id: err.source_id.clone(),
                        attempts: if outer_reject {
                            None
                        } else {
                            Some(attempts_to_value(
                                err_attempts.as_deref().unwrap_or(&attempts),
                            ))
                        },
                        record_play: Some(record_play),
                        context: Some(health_context),
                        ..Default::default()
                    },
                    self.now(),
                );
                callbacks.on_diagnose(&format!(
                    "[播放诊断] 链接获取失败: 歌={} 错误={} trace={} attempts={}",
                    music_info.get("name").and_then(Value::as_str).unwrap_or(""),
                    err.message,
                    trace_id,
                    if outer_reject {
                        "无".to_string()
                    } else {
                        attempts_to_value(err_attempts.as_deref().unwrap_or(&attempts)).to_string()
                    }
                ));
                Err(err)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_get_online_music_url(
        &self,
        music_info: &Value,
        quality: Option<&str>,
        is_refresh: bool,
        allow_toggle_source: bool,
        trace_id: Option<&str>,
        state: &OnlineState,
        attempts: &mut Vec<PlaybackAttempt>,
        callbacks: &dyn OnlineCallbacks,
        outer_deadline: Option<Instant>,
    ) -> Result<ResolvedMusicUrl, OnlineError> {
        let source = music_info
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or("");
        if !is_playback_source_enabled(source) {
            return Err(create_source_disabled_error(source).into());
        }
        let budget = create_playback_budget(self.now(), self.budget_ms);
        self.check_source_init_ready()?;
        let target_quality = quality
            .map(str::to_string)
            .unwrap_or_else(|| self.play_quality_for(music_info, state));
        let fallback_owner = self.fallback_owner_for(source, state);
        let primary_owner = resolve_playback_owner(fallback_owner.as_deref());
        let primary_started = self.now();
        let old_info = to_old_music_info(music_info);
        let sdk = self.sdk.clone();
        let src = source.to_string();
        let q = target_quality.clone();
        let trace = trace_id.map(str::to_string);
        let wait_budget = capped_budget_for_outer(&budget, outer_deadline, self.now());
        let request_result = self.run_with_budget(&wait_budget, move || {
            sdk.get_music_url(&src, &old_info, Some(&q), trace.as_deref())
        });

        let primary_result: Result<Value, OnlineError> = match request_result {
            Ok(Ok(value)) => {
                let url_value = value.get("url").cloned().unwrap_or(Value::Null);
                let unusable = classify_unusable_url(&url_value);
                if !unusable.is_empty() {
                    Err(OnlineError::with_code(
                        unusable,
                        format!("{unusable}: 源返回的结果不可用"),
                    ))
                } else {
                    Ok(value)
                }
            }
            Ok(Err(err)) => Err(err),
            Err(err) => Err(err),
        };

        match primary_result {
            Ok(value) => {
                let parsed = parse_sdk_music_url(&value, source, &target_quality);
                attempts.push(PlaybackAttempt {
                    source: if parsed.sub_source.is_empty() {
                        source.to_string()
                    } else {
                        parsed.sub_source.clone()
                    },
                    platform: Some(source.to_string()),
                    owner: primary_owner,
                    stage: PlaybackStage::Primary,
                    ok: true,
                    code: "OK".to_string(),
                    latency_ms: (self.now() - primary_started) as f64,
                    requested_quality: Some(target_quality),
                    delivered_quality: Some(parsed.quality.clone()),
                });
                return Ok(parsed);
            }
            Err(primary_err) => {
                attempts.push(PlaybackAttempt {
                    source: source.to_string(),
                    platform: Some(source.to_string()),
                    owner: primary_owner,
                    stage: PlaybackStage::Primary,
                    ok: false,
                    code: primary_err.code_or_message_prefix(),
                    latency_ms: (self.now() - primary_started) as f64,
                    requested_quality: Some(target_quality.clone()),
                    delivered_quality: None,
                });
                if is_budget_exhausted(&budget, self.now()) {
                    return Err(budget_error(attempts));
                }
                callbacks.on_warn(
                    "PlaySource",
                    &format!(
                        "toggle source failed: {}",
                        primary_err.message
                    ),
                );
                if !allow_toggle_source
                    || is_rate_limit_playback_error(&primary_err.as_value())
                    || fallback_owner.as_deref() == Some("source")
                {
                    return Err(with_attempts(primary_err, attempts));
                }
                callbacks.on_toggle_source(None);
                match self.get_online_other_source_music_url(
                    music_info,
                    quality,
                    is_refresh,
                    false,
                    trace_id,
                    &budget,
                    state,
                    attempts,
                    callbacks,
                    outer_deadline,
                ) {
                    Ok(resolved) => return Ok(resolved),
                    Err(err) => {
                        callbacks.on_warn(
                            "PlaySource",
                            &format!("toggle source candidates failed: {}", err.message),
                        );
                    }
                }
                if is_refresh {
                    match self.get_online_other_source_music_url(
                        music_info,
                        quality,
                        true,
                        true,
                        trace_id,
                        &budget,
                        state,
                        attempts,
                        callbacks,
                        outer_deadline,
                    ) {
                        Ok(resolved) => return Ok(resolved),
                        Err(err) => {
                            callbacks.on_warn(
                                "PlaySource",
                                &format!("force re-search other source failed: {}", err.message),
                            );
                        }
                    }
                }
                Err(with_attempts(primary_err, attempts))
            }
        }
    }

    fn get_other_source(
        &self,
        music_info: &Value,
        is_refresh: bool,
        outer_deadline: Option<Instant>,
    ) -> Result<Vec<Value>, OnlineError> {
        let (key, search_info) = if music_info.get("progress").is_some() {
            let meta_music = music_info
                .get("metadata")
                .and_then(|m| m.get("musicInfo"))
                .cloned()
                .unwrap_or_else(|| json!({}));
            let id = js_string(music_info.get("id"));
            (
                format!("local_{id}"),
                json!({
                    "name": meta_music.get("name").cloned().unwrap_or(Value::Null),
                    "singer": meta_music.get("singer").cloned().unwrap_or(Value::Null),
                    "source": meta_music.get("source").cloned().unwrap_or(Value::Null),
                    "albumName": meta_music.pointer("/meta/albumName").cloned().unwrap_or(Value::Null),
                    "interval": meta_music.get("interval").cloned().unwrap_or(json!("")),
                }),
            )
        } else {
            let id = js_string(music_info.get("id"));
            let source = music_info
                .get("source")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            (
                format!("{source}_{id}"),
                json!({
                    "name": music_info.get("name").cloned().unwrap_or(Value::Null),
                    "singer": music_info.get("singer").cloned().unwrap_or(Value::Null),
                    "source": music_info.get("source").cloned().unwrap_or(Value::Null),
                    "albumName": music_info.pointer("/meta/albumName").cloned().unwrap_or(Value::Null),
                    "interval": music_info.get("interval").cloned().unwrap_or(json!("")),
                }),
            )
        };
        let now = self.now();
        if !is_refresh {
            if let Some(cached) = self.other_source_cache.lock().unwrap().read(&key, now) {
                return Ok(cached);
            }
        }
        // 同 key 的在途 findMusic 请求共享同一个结果（原版 getOtherSourcePromises）。
        if deadline_expired(outer_deadline) {
            return Err(outer_timeout_error(music_info));
        }
        let existing = self.other_source_inflight.lock().unwrap().get(&key).cloned();
        if let Some(waiter) = existing {
            let (lock, cv) = &*waiter;
            let mut guard = lock.lock().unwrap();
            while guard.is_none() {
                let wait_ms = capped_wait_ms(self.find_music_timeout_ms, outer_deadline);
                if wait_ms == 0 {
                    return Err(outer_timeout_error(music_info));
                }
                let (next, timeout) = cv
                    .wait_timeout(guard, Duration::from_millis(wait_ms))
                    .unwrap();
                guard = next;
                if timeout.timed_out() && guard.is_none() {
                    return if deadline_expired(outer_deadline) {
                        Err(outer_timeout_error(music_info))
                    } else {
                        Err(OnlineError::new("find music timeout"))
                    };
                }
            }
            return guard
                .clone()
                .unwrap_or_else(|| Err(OnlineError::new("find music timeout")));
        }
        let waiter: OtherSourceWaiter = Arc::new((Mutex::new(None), Condvar::new()));
        self.other_source_inflight
            .lock()
            .unwrap()
            .insert(key.clone(), waiter.clone());

        let sdk = self.sdk.clone();
        let cache = self.other_source_cache.clone();
        let now_fn = self.now_fn.clone();
        let cache_key = key.clone();
        let search_for_worker = search_info;
        let (tx, rx) = std::sync::mpsc::channel::<Result<Vec<Value>, OnlineError>>();
        std::thread::spawn(move || {
            let outcome = match sdk.find_other_source(&search_for_worker) {
                Ok(found) => {
                    let enabled: Vec<Value> = found
                        .into_iter()
                        .filter(|item| {
                            let source =
                                item.get("source").and_then(Value::as_str).unwrap_or("");
                            is_playback_source_enabled(source)
                        })
                        .map(|item| {
                            // findMusic 原版返回旧结构，随后 toNewMusicInfo；mock/adapter 若已提供新结构则保持幂等。
                            if item.get("meta").is_some() && item.get("id").is_some() {
                                item
                            } else {
                                to_new_music_info(&item)
                            }
                        })
                        .collect::<Vec<_>>();
                    let ttl = if enabled.is_empty() {
                        OTHER_SOURCE_NEGATIVE_TTL_MS
                    } else {
                        OTHER_SOURCE_CACHE_TTL_MS
                    };
                    cache
                        .lock()
                        .unwrap()
                        .write(&cache_key, enabled.clone(), (now_fn)(), ttl);
                    Ok(enabled)
                }
                Err(err) => Err(err),
            };
            let _ = tx.send(outcome);
        });

        let wait_ms = capped_wait_ms(self.find_music_timeout_ms, outer_deadline);
        let result = if wait_ms == 0 {
            Err(outer_timeout_error(music_info))
        } else {
            match rx.recv_timeout(Duration::from_millis(wait_ms)) {
                Ok(value) => value,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if deadline_expired(outer_deadline) {
                        Err(outer_timeout_error(music_info))
                    } else {
                        Err(OnlineError::new("find music timeout"))
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    Err(OnlineError::new("find music failed"))
                }
            }
        };
        {
            let (lock, cv) = &*waiter;
            *lock.lock().unwrap() = Some(result.clone());
            cv.notify_all();
        }
        self.other_source_inflight.lock().unwrap().remove(&key);
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn get_online_other_source_music_url(
        &self,
        music_info: &Value,
        quality: Option<&str>,
        is_refresh: bool,
        force_search: bool,
        trace_id: Option<&str>,
        budget: &PlaybackBudget,
        state: &OnlineState,
        attempts: &mut Vec<PlaybackAttempt>,
        callbacks: &dyn OnlineCallbacks,
        outer_deadline: Option<Instant>,
    ) -> Result<ResolvedMusicUrl, OnlineError> {
        let search_refresh = is_refresh || force_search;
        let other = self.get_other_source(music_info, search_refresh, outer_deadline)?;
        let origin_source = music_info
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        self.get_online_other_source_music_url_from_list(
            &origin_source,
            other,
            quality,
            is_refresh,
            trace_id,
            budget,
            state,
            attempts,
            callbacks,
        )
    }

    /// 对应原 `utils.ts getOnlineOtherSourceMusicUrl({ musicInfos, ... })`：对已找到的候选列表并行竞速。
    #[allow(clippy::too_many_arguments)]
    fn get_online_other_source_music_url_from_list(
        &self,
        origin_source: &str,
        music_infos: Vec<Value>,
        quality: Option<&str>,
        is_refresh: bool,
        trace_id: Option<&str>,
        budget: &PlaybackBudget,
        state: &OnlineState,
        attempts: &mut Vec<PlaybackAttempt>,
        callbacks: &dyn OnlineCallbacks,
    ) -> Result<ResolvedMusicUrl, OnlineError> {
        self.check_source_init_ready()?;
        let mut retryed: Vec<String> = Vec::new();
        if !origin_source.is_empty() {
            retryed.push(origin_source.to_string());
        }
        let mut candidates: Vec<(Value, String)> = Vec::new();
        for candidate in music_infos {
            if is_budget_exhausted(budget, self.now()) {
                return Err(budget_error(attempts));
            }
            let csource = candidate
                .get("source")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if !is_playback_source_enabled(&csource) {
                continue;
            }
            if retryed.iter().any(|s| s == &csource) {
                continue;
            }
            retryed.push(csource.clone());
            if !self.assert_api_support(&csource, state) {
                continue;
            }
            let item_quality = quality
                .map(str::to_string)
                .unwrap_or_else(|| self.play_quality_for(&candidate, state));
            let has_quality = candidate
                .pointer(&format!("/meta/_qualitys/{item_quality}"))
                .map(js_truthy)
                .unwrap_or(false);
            if !has_quality {
                continue;
            }
            candidates.push((candidate, item_quality));
        }
        if candidates.is_empty() {
            return Err(with_attempts(
                OnlineError::new(TOGGLE_SOURCE_FAILED_ZH_CN),
                attempts,
            ));
        }

        let shared_attempts = Arc::new(Mutex::new(attempts.clone()));
        let (tx, rx) = std::sync::mpsc::channel::<(
            usize,
            String,
            Result<ResolvedMusicUrl, OnlineError>,
        )>();
        let cancels: Vec<Arc<AtomicBool>> = candidates
            .iter()
            .map(|_| Arc::new(AtomicBool::new(false)))
            .collect();
        let task_count = candidates.len();
        for (index, (candidate, candidate_quality)) in candidates.into_iter().enumerate() {
            let key = candidate
                .get("source")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let context = CandidateTaskContext {
                sdk: self.sdk.clone(),
                data: self.data.clone(),
                now_fn: self.now_fn.clone(),
                budget: *budget,
                trace_id: trace_id.map(str::to_string),
                candidate,
                quality: candidate_quality,
                is_refresh,
            };
            let cancelled = cancels[index].clone();
            let shared = shared_attempts.clone();
            let sender = tx.clone();
            std::thread::spawn(move || {
                let result = context.run(cancelled, shared);
                let _ = sender.send((index, key, result));
            });
        }
        drop(tx);

        let mut failed = 0usize;
        let mut last_err: Option<OnlineError> = None;
        while failed < task_count {
            let Ok((index, _key, result)) = rx.recv() else {
                break;
            };
            match result {
                Ok(mut value) => {
                    // 首个成功立即胜出，逻辑取消其余候选；晚到结果不得再写 attempts/缓存/状态。
                    for (i, cancel) in cancels.iter().enumerate() {
                        if i != index {
                            cancel.store(true, Ordering::SeqCst);
                        }
                    }
                    let snapshot = shared_attempts.lock().unwrap().clone();
                    *attempts = snapshot.clone();
                    value.attempts = snapshot;
                    callbacks.on_toggle_source(Some(&value.music_info));
                    return Ok(value);
                }
                Err(err) => {
                    failed += 1;
                    last_err = Some(err);
                    if failed == task_count {
                        break;
                    }
                }
            }
        }
        *attempts = shared_attempts.lock().unwrap().clone();
        Err(last_err.unwrap_or_else(|| OnlineError::new(TOGGLE_SOURCE_FAILED_ZH_CN)))
    }

    /// 供本地歌曲换源使用：对 getOtherSourceByLocal 找到的候选直接竞速取链。
    pub fn get_online_other_source_music_url_candidates(
        &self,
        origin_source: &str,
        music_infos: Vec<Value>,
        quality: Option<&str>,
        is_refresh: bool,
        callbacks: &dyn OnlineCallbacks,
    ) -> Result<ResolvedMusicUrl, OnlineError> {
        let state = self.state_snapshot();
        let now = self.now();
        let budget = create_playback_budget(now, self.budget_ms);
        let mut attempts = Vec::new();
        self.get_online_other_source_music_url_from_list(
            origin_source,
            music_infos,
            quality,
            is_refresh,
            None,
            &budget,
            &state,
            &mut attempts,
            callbacks,
        )
    }

    fn state_snapshot(&self) -> OnlineState {
        let guard = self.state.lock().unwrap();
        OnlineState {
            setting: guard.setting.clone(),
            quality_list: guard.quality_list.clone(),
            fallback_owners: guard.fallback_owners.clone(),
        }
    }

    /// 对应原 `utils.ts getOnlineOtherSourceMusicUrlByLocal`。
    pub fn get_online_other_source_music_url_by_local(
        &self,
        music_info: &Value,
        is_refresh: bool,
    ) -> Result<LocalMusicUrl, OnlineError> {
        self.check_source_init_ready()?;
        let quality = "128k";
        let now = self.now();
        let cached_url = self.data.get_music_url(music_info, quality, now);
        let cached_playable = !cached_url.is_empty() && is_playable_candidate(&Value::String(cached_url.clone()));
        if !cached_url.is_empty() && !is_refresh && !cached_playable {
            let _ = self.data.delete_music_url(music_info, quality);
        }
        if cached_playable && !is_refresh {
            return Ok(LocalMusicUrl {
                url: cached_url,
                quality: quality.to_string(),
                is_from_cache: true,
            });
        }
        let old_info = to_old_music_info(music_info);
        let result = self.sdk.get_music_url("local", &old_info, None, None)?;
        let url = result
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        Ok(LocalMusicUrl {
            url,
            quality: quality.to_string(),
            is_from_cache: false,
        })
    }

    /// 对应原 `utils.ts getOnlineOtherSourceLyricByLocal`。
    pub fn get_online_other_source_lyric_by_local(
        &self,
        music_info: &Value,
        is_refresh: bool,
    ) -> Result<LocalLyric, OnlineError> {
        self.check_source_init_ready()?;
        let cached = get_cached_lyric_info(&self.data, music_info);
        if let Some(lyric_info) = cached {
            if !is_refresh {
                return Ok(LocalLyric {
                    lyric_info,
                    is_from_cache: true,
                });
            }
        }
        let old_info = to_old_music_info(music_info);
        let lyric_info = self.sdk.get_lyric("local", &old_info)?;
        Ok(LocalLyric {
            lyric_info,
            is_from_cache: false,
        })
    }

    /// 对应原 `utils.ts getOnlineOtherSourcePicByLocal`。
    pub fn get_online_other_source_pic_by_local(&self, music_info: &Value) -> Result<String, OnlineError> {
        self.check_source_init_ready()?;
        let old_info = to_old_music_info(music_info);
        self.sdk.get_pic("local", &old_info)
    }

    /// 对应原 `utils.ts getCachedLyricInfo`：供本地歌曲与下载模块复用。
    pub fn get_cached_lyric_info(&self, music_info: &Value) -> Option<Value> {
        get_cached_lyric_info(&self.data, music_info)
    }

    /// 供本地歌曲链路复用 `getOtherSource`（缓存、去重、过滤与 12s 超时保持一致）。
    pub fn get_other_source_for_local(
        &self,
        music_info: &Value,
        is_refresh: bool,
    ) -> Result<Vec<Value>, OnlineError> {
        self.get_other_source(music_info, is_refresh, None)
    }

    /// 对应原 `utils/data saveMusicUrl(musicInfo, quality, url)`，时间戳使用服务时钟。
    pub fn save_cached_music_url(&self, music_info: &Value, quality: &str, url: &str) {
        let _ = self
            .data
            .save_music_url(music_info, quality, url, self.now());
    }

    /// 对应原 `utils/data saveLyric(musicInfo, lyricInfo)`。
    pub fn save_cached_lyric(&self, music_info: &Value, lyric_info: &Value) {
        let _ = self.data.save_lyric(music_info, lyric_info);
    }

    /// 对应原 `utils.ts buildLyricInfo`：按 `player.isS2t` 构建播放器歌词结构。
    pub fn build_lyric_info_with_setting(&self, lyric_info: &Value) -> Value {
        let is_s2t = self
            .state
            .lock()
            .unwrap()
            .setting
            .get("player.isS2t")
            .map(js_truthy)
            .unwrap_or(false);
        build_lyric_info(lyric_info, is_s2t)
    }

    /// 对应原 `utils.ts getOnlineOtherSourceLyricInfo`：对已找到候选依次取词，不重新搜索。
    pub fn get_online_other_source_lyric_info_from_candidates(
        &self,
        music_infos: Vec<Value>,
        is_refresh: bool,
        retryed: &mut Vec<String>,
        callbacks: &dyn OnlineCallbacks,
    ) -> Result<ResolvedLyric, OnlineError> {
        self.get_online_other_source_lyric_info(music_infos, is_refresh, retryed, callbacks)
    }

    /// 对应原 `utils.ts getOnlineOtherSourcePicUrl`：对已找到候选依次取封面。
    pub fn get_online_other_source_pic_url_from_candidates(
        &self,
        music_infos: Vec<Value>,
        is_refresh: bool,
        retryed: &mut Vec<String>,
        callbacks: &dyn OnlineCallbacks,
    ) -> Result<String, OnlineError> {
        for candidate in music_infos {
            let csource = candidate
                .get("source")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if retryed.iter().any(|s| s == &csource) {
                continue;
            }
            retryed.push(csource.clone());
            callbacks.on_toggle_source(Some(&candidate));
            if !is_refresh {
                if let Some(pic_url) = candidate.pointer("/meta/picUrl").and_then(Value::as_str) {
                    if !pic_url.is_empty() {
                        return Ok(pic_url.to_string());
                    }
                }
            }
            let old_candidate = to_old_music_info(&candidate);
            match self.sdk.get_pic(&csource, &old_candidate) {
                Ok(url) => return Ok(url),
                Err(err) => {
                    callbacks.on_warn("PlaySource", &format!("toggle failed: {}", err.message));
                }
            }
        }
        Err(OnlineError::new(TOGGLE_SOURCE_FAILED_ZH_CN))
    }

    /// 对应原 `online.ts getPicUrl`：封面缓存直返、单源失败换源递归回退。
    pub fn get_pic_url(
        &self,
        music_info: &Value,
        list_id: Option<&str>,
        is_refresh: bool,
        allow_toggle_source: bool,
        callbacks: &dyn OnlineCallbacks,
    ) -> Result<String, OnlineError> {
        if let Some(pic_url) = music_info.pointer("/meta/picUrl").and_then(Value::as_str) {
            if !pic_url.is_empty() && !is_refresh {
                return Ok(pic_url.to_string());
            }
        }
        let source = music_info
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let old_info = to_old_music_info(music_info);
        match self.sdk.get_pic(&source, &old_info) {
            Ok(url) => {
                self.push_pic_list_update(music_info, list_id, &url, callbacks);
                Ok(url)
            }
            Err(err) => {
                callbacks.on_warn(
                    "PlaySource",
                    &format!("toggle failed: {}", err.message),
                );
                if !allow_toggle_source {
                    return Err(err);
                }
                callbacks.on_toggle_source(None);
                let other = self.get_other_source(music_info, false, None)?;
                if other.is_empty() {
                    return Err(err);
                }
                let mut retryed = vec![source];
                let result = self.get_online_other_source_pic_url_from_candidates(
                    other,
                    is_refresh,
                    &mut retryed,
                    callbacks,
                );
                if let Ok(url) = &result {
                    self.push_pic_list_update(music_info, list_id, url, callbacks);
                }
                result
            }
        }
    }

    /// 对应原 `online.ts getLyricInfo`：缓存优先、在线取词、跨源回退与繁简转换。
    pub fn get_lyric_info(
        &self,
        music_info: &Value,
        is_refresh: bool,
        allow_toggle_source: bool,
        callbacks: &dyn OnlineCallbacks,
    ) -> Result<Value, OnlineError> {
        let is_s2t = self
            .state
            .lock()
            .unwrap()
            .setting
            .get("player.isS2t")
            .map(js_truthy)
            .unwrap_or(false);
        if !is_refresh {
            if let Some(lyric_info) = get_cached_lyric_info(&self.data, music_info) {
                return Ok(build_lyric_info(&lyric_info, is_s2t));
            }
        }

        let resolved = self.handle_get_online_lyric_info(
            music_info,
            is_refresh,
            allow_toggle_source,
            callbacks,
        )?;
        if !resolved.is_from_cache {
            let target = if resolved.music_info.get("id") == music_info.get("id") {
                music_info
            } else {
                &resolved.music_info
            };
            let _ = self.data.save_lyric(target, &resolved.lyric_info);
        }
        Ok(build_lyric_info(&resolved.lyric_info, is_s2t))
    }

    fn handle_get_online_lyric_info(
        &self,
        music_info: &Value,
        is_refresh: bool,
        allow_toggle_source: bool,
        callbacks: &dyn OnlineCallbacks,
    ) -> Result<ResolvedLyric, OnlineError> {
        let source = music_info
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let old_info = to_old_music_info(music_info);
        let primary: Result<Value, OnlineError> = match self.sdk.get_lyric(&source, &old_info) {
            Ok(lyric) => {
                if has_exist_time(&lyric) {
                    Ok(lyric)
                } else {
                    Err(OnlineError::new("failed"))
                }
            }
            Err(err) => Err(err),
        };
        match primary {
            Ok(lyric_info) => Ok(ResolvedLyric {
                music_info: music_info.clone(),
                lyric_info,
                is_from_cache: false,
            }),
            Err(err) => {
                callbacks.on_warn("PlaySource", &format!("toggle failed: {}", err.message));
                if !allow_toggle_source {
                    return Err(err);
                }
                callbacks.on_toggle_source(None);
                let other = self.get_other_source(music_info, false, None)?;
                if other.is_empty() {
                    return Err(err);
                }
                let mut retryed = vec![source];
                self.get_online_other_source_lyric_info(
                    other,
                    is_refresh,
                    &mut retryed,
                    callbacks,
                )
            }
        }
    }

    fn get_online_other_source_lyric_info(
        &self,
        music_infos: Vec<Value>,
        is_refresh: bool,
        retryed: &mut Vec<String>,
        callbacks: &dyn OnlineCallbacks,
    ) -> Result<ResolvedLyric, OnlineError> {
        for candidate in music_infos {
            let csource = candidate
                .get("source")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if retryed.iter().any(|s| s == &csource) {
                continue;
            }
            retryed.push(csource.clone());
            callbacks.on_toggle_source(Some(&candidate));
            if !is_refresh {
                if let Some(lyric_info) = get_cached_lyric_info(&self.data, &candidate) {
                    return Ok(ResolvedLyric {
                        music_info: candidate,
                        lyric_info,
                        is_from_cache: true,
                    });
                }
            }
            let old_candidate = to_old_music_info(&candidate);
            match self.sdk.get_lyric(&csource, &old_candidate) {
                Ok(lyric_info) if has_exist_time(&lyric_info) => {
                    return Ok(ResolvedLyric {
                        music_info: candidate,
                        lyric_info,
                        is_from_cache: false,
                    });
                }
                Ok(_) => {
                    callbacks.on_warn("PlaySource", "toggle failed: failed");
                }
                Err(err) => {
                    callbacks.on_warn("PlaySource", &format!("toggle failed: {}", err.message));
                }
            }
        }
        Err(OnlineError::new(TOGGLE_SOURCE_FAILED_ZH_CN))
    }

    fn push_pic_list_update(
        &self,
        music_info: &Value,
        list_id: Option<&str>,
        url: &str,
        callbacks: &dyn OnlineCallbacks,
    ) {
        let Some(list_id) = list_id.filter(|s| !s.is_empty()) else {
            return;
        };
        let mut updated = music_info.clone();
        if !updated.get("meta").map(Value::is_object).unwrap_or(false) {
            if let Some(obj) = updated.as_object_mut() {
                obj.insert("meta".to_string(), json!({}));
            }
        }
        if let Some(meta) = updated.get_mut("meta").and_then(Value::as_object_mut) {
            meta.insert("picUrl".to_string(), Value::String(url.to_string()));
        }
        callbacks.on_list_music_update(list_id, &updated);
    }
}

/// 候选换源任务上下文：并行竞速时每个候选独立线程执行，共享 attempts 账本与取消旗标。
struct CandidateTaskContext {
    sdk: Arc<dyn MusicSdk>,
    data: DataStore,
    now_fn: Arc<dyn Fn() -> i64 + Send + Sync>,
    budget: PlaybackBudget,
    trace_id: Option<String>,
    candidate: Value,
    quality: String,
    is_refresh: bool,
}

impl CandidateTaskContext {
    fn run(
        self,
        cancelled: Arc<AtomicBool>,
        attempts: Arc<Mutex<Vec<PlaybackAttempt>>>,
    ) -> Result<ResolvedMusicUrl, OnlineError> {
        let now = || (self.now_fn)();
        let started = now();
        let candidate = self.candidate;
        let candidate_quality = self.quality;
        let csource = candidate
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();

        let outcome: Result<ResolvedMusicUrl, OnlineError> = (|| {
            // 候选 URL 缓存（与原版同序：高→低遍历、坏形态/停用子源清理）
            let mut cached_url = String::new();
            let mut cached_quality = candidate_quality.clone();
            let mut cached_source: Option<Value> = None;
            if !self.is_refresh {
                let quality_order = ["flac24bit", "flac", "320k", "128k"];
                let cache_qualities: Vec<String> = match quality_order
                    .iter()
                    .position(|q| *q == candidate_quality)
                {
                    Some(idx) => quality_order[idx..].iter().map(|q| q.to_string()).collect(),
                    None => std::iter::once(candidate_quality.clone())
                        .chain(quality_order.iter().map(|q| q.to_string()))
                        .collect(),
                };
                for cache_quality in cache_qualities {
                    let url = self.data.get_music_url(&candidate, &cache_quality, now());
                    if url.is_empty() {
                        continue;
                    }
                    if !is_playable_candidate(&Value::String(url.clone())) {
                        let _ = self.data.delete_music_url(&candidate, &cache_quality);
                        continue;
                    }
                    let store_source =
                        self.data.get_store_music_source(&candidate, &cache_quality);
                    let sub_id = store_source
                        .as_ref()
                        .and_then(|s| s.get("id"))
                        .and_then(Value::as_str);
                    if !sub_id.unwrap_or("").is_empty()
                        && self.data.is_music_source_disabled(sub_id, now())
                    {
                        let _ = self.data.delete_music_url(&candidate, &cache_quality);
                        continue;
                    }
                    cached_url = url;
                    cached_quality = cache_quality;
                    cached_source = store_source;
                    break;
                }
            }
            if cancelled.load(Ordering::SeqCst) {
                return Err(candidate_cancelled_error());
            }
            if !cached_url.is_empty() && !self.is_refresh {
                let cached_fragment = cached_source
                    .as_ref()
                    .and_then(|s| s.get("fragment"))
                    .and_then(Value::as_bool)
                    == Some(true);
                let cached_low_bitrate = cached_source
                    .as_ref()
                    .and_then(|s| s.get("lowBitrate"))
                    .and_then(Value::as_bool)
                    == Some(true);
                let cached_confidence = cached_source
                    .as_ref()
                    .and_then(|s| s.get("qualityConfidence"))
                    .and_then(Value::as_str)
                    .unwrap_or("exact")
                    .to_string();
                let cached_source_id = cached_source
                    .as_ref()
                    .and_then(|s| s.get("id"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let cached_platform = cached_source
                    .as_ref()
                    .and_then(|s| s.get("platform"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                attempts.lock().unwrap().push(PlaybackAttempt {
                    source: if cached_source_id.is_empty() {
                        csource.clone()
                    } else {
                        cached_source_id.clone()
                    },
                    platform: Some(if cached_platform.is_empty() {
                        csource.clone()
                    } else {
                        cached_platform.clone()
                    }),
                    owner: PlaybackOwner::Host,
                    stage: PlaybackStage::Fallback,
                    ok: true,
                    code: "OK".to_string(),
                    latency_ms: (now() - started) as f64,
                    requested_quality: Some(candidate_quality.clone()),
                    delivered_quality: Some(cached_quality.clone()),
                });
                return Ok(ResolvedMusicUrl {
                    url: cached_url,
                    music_info: candidate,
                    quality: cached_quality,
                    is_from_cache: true,
                    sub_source: cached_source_id,
                    sub_source_name: cached_source
                        .as_ref()
                        .and_then(|s| s.get("name"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    source_platform: cached_platform,
                    fragment: cached_fragment,
                    low_bitrate: cached_low_bitrate,
                    quality_confidence: cached_confidence,
                    quality_ceiling_applied: false,
                    requested_quality: candidate_quality.clone(),
                    attempts: Vec::new(),
                });
            }

            let old_candidate = to_old_music_info(&candidate);
            let sdk = self.sdk.clone();
            let src = csource.clone();
            let q = candidate_quality.clone();
            let trace = self.trace_id.clone();
            let req = run_with_budget_standalone(&self.now_fn, &self.budget, move || {
                sdk.get_music_url(&src, &old_candidate, Some(&q), trace.as_deref())
            });
            let parsed_result: Result<Value, OnlineError> = match req {
                Ok(Ok(value)) => {
                    let url_value = value.get("url").cloned().unwrap_or(Value::Null);
                    let unusable = classify_unusable_url(&url_value);
                    if !unusable.is_empty() {
                        Err(OnlineError::with_code(
                            unusable,
                            format!("{unusable}: 源返回的结果不可用"),
                        ))
                    } else {
                        Ok(value)
                    }
                }
                Ok(Err(err)) => Err(err),
                Err(err) => Err(err),
            };
            if cancelled.load(Ordering::SeqCst) {
                return Err(candidate_cancelled_error());
            }
            let value = parsed_result?;
            let mut parsed = parse_sdk_music_url(&value, &csource, &candidate_quality);
            parsed.music_info = candidate.clone();
            attempts.lock().unwrap().push(PlaybackAttempt {
                source: if parsed.sub_source.is_empty() {
                    csource.clone()
                } else {
                    parsed.sub_source.clone()
                },
                platform: Some(if parsed.source_platform.is_empty() {
                    csource.clone()
                } else {
                    parsed.source_platform.clone()
                }),
                owner: PlaybackOwner::Host,
                stage: PlaybackStage::Fallback,
                ok: true,
                code: "OK".to_string(),
                latency_ms: (now() - started) as f64,
                requested_quality: Some(candidate_quality.clone()),
                delivered_quality: Some(parsed.quality.clone()),
            });
            Ok(parsed)
        })();

        if let Err(err) = &outcome {
            // 已胜出的候选会取消其余任务；晚到失败不再写 attempts，避免同一 trace 两条归因。
            if !cancelled.load(Ordering::SeqCst) {
                attempts.lock().unwrap().push(PlaybackAttempt {
                    source: csource.clone(),
                    platform: Some(csource.clone()),
                    owner: PlaybackOwner::Host,
                    stage: PlaybackStage::Fallback,
                    ok: false,
                    code: err.code_or_message_prefix(),
                    latency_ms: (now() - started) as f64,
                    requested_quality: Some(candidate_quality),
                    delivered_quality: None,
                });
            }
        }
        outcome
    }
}

fn candidate_cancelled_error() -> OnlineError {
    OnlineError::with_code("CANDIDATE_CANCELLED", "CANDIDATE_CANCELLED: 已有候选先成功")
}

fn run_with_budget_standalone<T: Send + 'static>(
    now_fn: &Arc<dyn Fn() -> i64 + Send + Sync>,
    budget: &PlaybackBudget,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, OnlineError> {
    let remaining = remaining_budget_ms(budget, (now_fn)());
    if remaining <= 0 {
        return Err(budget_error_generic());
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    match rx.recv_timeout(Duration::from_millis(remaining as u64)) {
        Ok(value) => Ok(value),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(budget_error_generic()),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
            Err(OnlineError::with_code("NETWORK_ERROR", "NETWORK_ERROR: request failed"))
        }
    }
}

fn deadline_expired(deadline: Option<Instant>) -> bool {
    deadline.map(|d| Instant::now() >= d).unwrap_or(false)
}

fn ceil_duration_ms(duration: Duration) -> u64 {
    let millis = duration.as_millis() as u64;
    if duration.subsec_nanos() % 1_000_000 != 0 {
        millis.saturating_add(1)
    } else {
        millis
    }
}

fn capped_wait_ms(base_ms: u64, outer_deadline: Option<Instant>) -> u64 {
    match outer_deadline {
        Some(deadline) => {
            let remaining = deadline.saturating_duration_since(Instant::now());
            ceil_duration_ms(remaining).min(base_ms)
        }
        None => base_ms,
    }
}

fn capped_budget_for_outer(
    budget: &PlaybackBudget,
    outer_deadline: Option<Instant>,
    now: i64,
) -> PlaybackBudget {
    let Some(deadline) = outer_deadline else {
        return *budget;
    };
    let remaining_outer = ceil_duration_ms(deadline.saturating_duration_since(Instant::now())) as i64;
    PlaybackBudget {
        deadline: budget.deadline.min(now.saturating_add(remaining_outer)),
        ..*budget
    }
}

fn outer_timeout_error(music_info: &Value) -> OnlineError {
    OnlineError::with_code(
        "NETWORK_TIMEOUT",
        format!(
            "NETWORK_TIMEOUT: URL获取超时({}s): 歌={} 源={}",
            URL_FETCH_TIMEOUT_MS / 1000,
            music_info.get("name").and_then(Value::as_str).unwrap_or(""),
            music_info.get("source").and_then(Value::as_str).unwrap_or(""),
        ),
    )
}

type OtherSourceWaiter = Arc<(Mutex<Option<Result<Vec<Value>, OnlineError>>>, Condvar)>;

pub struct ResolvedLyric {
    pub music_info: Value,
    pub lyric_info: Value,
    pub is_from_cache: bool,
}

fn exist_time_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\[\d{1,2}:.*\d{1,4}\]").expect("valid lyric time regex"))
}

/// 对应原 `existTimeExp.test(lyricInfo.lyric)`。
fn has_exist_time(lyric_info: &Value) -> bool {
    lyric_info
        .get("lyric")
        .and_then(Value::as_str)
        .map(|lyric| exist_time_regex().is_match(lyric))
        .unwrap_or(false)
}

/// 对应原 `getCachedLyricInfo`：校验时间轴、翻译歌词字段与 wy/kg 的逐字歌词补全要求。
fn get_cached_lyric_info(data: &DataStore, music_info: &Value) -> Option<Value> {
    let lrc_info = data.get_player_lyric(music_info);
    if !has_exist_time(&lrc_info) {
        return None;
    }
    // JS `lrcInfo.tlyric != null`：缺失与 null 视为 nullish，空字符串属于非空值。
    let tlyric_nullish = matches!(lrc_info.get("tlyric"), None | Some(Value::Null));
    if tlyric_nullish {
        return None;
    }
    // JS `if (lrcInfo.rlyric == null) { if (!['wy','kg'].includes(source)) return lrcInfo } else return lrcInfo`
    let rlyric_nullish = matches!(lrc_info.get("rlyric"), None | Some(Value::Null));
    if !rlyric_nullish {
        return Some(lrc_info);
    }
    let source = music_info.get("source").and_then(Value::as_str).unwrap_or("");
    if source != "wy" && source != "kg" {
        return Some(lrc_info);
    }
    None
}

fn lyric_field_converted(lyric_info: &Value, key: &str) -> String {
    match lyric_info.get(key) {
        Some(Value::String(s)) if !s.is_empty() => lang_s2t(s),
        _ => String::new(),
    }
}

/// 对应原 `buildLyricInfo`：非繁简模式补齐 `rawlrcInfo`；繁简模式按原版字段逐个转换。
fn build_lyric_info(lyric_info: &Value, is_s2t: bool) -> Value {
    let raw_truthy = lyric_info
        .get("rawlrcInfo")
        .map(js_truthy)
        .unwrap_or(false);
    if !is_s2t {
        if raw_truthy {
            return lyric_info.clone();
        }
        let mut result = lyric_info.as_object().cloned().unwrap_or_default();
        result.insert("rawlrcInfo".to_string(), lyric_info.clone());
        return Value::Object(result);
    }

    let converted = json!({
        "lyric": lyric_field_converted(lyric_info, "lyric"),
        "tlyric": lyric_field_converted(lyric_info, "tlyric"),
        "rlyric": lyric_field_converted(lyric_info, "rlyric"),
        "lxlyric": lyric_field_converted(lyric_info, "lxlyric"),
    });
    // 原版在 raw 分支对 lyricInfo 四字段再转换一次，结果与 converted 相同；
    // 非 raw 分支即便 lyric 为空也返回同一组转换字段，因此两条路径产物一致。
    let mut out = converted.as_object().cloned().unwrap_or_default();
    out.insert("rawlrcInfo".to_string(), converted);
    Value::Object(out)
}

fn parse_sdk_music_url(value: &Value, source: &str, requested_quality: &str) -> ResolvedMusicUrl {
    let url = js_string(value.get("url"));
    let quality = value
        .get("type")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or(requested_quality)
        .to_string();
    let sub_source = value
        .get("subSource")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let sub_source_name = value
        .get("subSourceName")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let source_platform = value
        .get("sourcePlatform")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let fragment = value.get("fragment") == Some(&Value::Bool(true));
    let low_bitrate = value.get("lowBitrate") == Some(&Value::Bool(true));
    let quality_ceiling_applied = value.get("qualityCeilingApplied") == Some(&Value::Bool(true));
    let quality_confidence = value
        .get("qualityConfidence")
        .and_then(Value::as_str)
        .unwrap_or("exact")
        .to_string();
    ResolvedMusicUrl {
        url,
        music_info: json!({"source": source}),
        quality,
        is_from_cache: false,
        sub_source,
        sub_source_name,
        source_platform,
        fragment,
        low_bitrate,
        quality_confidence,
        quality_ceiling_applied,
        requested_quality: requested_quality.to_string(),
        attempts: Vec::new(),
    }
}

/// 供下载音质等后续路径复用（对应 utils.ts getDownloadQuality）。
pub fn pick_download_quality(high_quality: &str, available: &[String]) -> String {
    select_download_quality(high_quality, available)
}

/// 供外部检查 URL 不可用原因（暴露给诊断层）。
pub fn unusable_url_code(url: &Value) -> &'static str {
    classify_unusable_url(url)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::api_source::ApiInitGate;
    use crate::plugins::storage::{MemoryStorage, Storage};
    use serde_json::Value as Json;
    use std::collections::{HashMap, HashSet, VecDeque};
    use std::sync::atomic::AtomicUsize;

    struct MockSdk {
        url_responses: Mutex<VecDeque<Result<Json, OnlineError>>>,
        source_url_responses: Mutex<HashMap<String, VecDeque<Result<Json, OnlineError>>>>,
        source_delay_ms: Mutex<HashMap<String, u64>>,
        pic_responses: Mutex<VecDeque<Result<String, OnlineError>>>,
        lyric_responses: Mutex<VecDeque<Result<Json, OnlineError>>>,
        other_sources: Vec<Json>,
        music_sources: HashSet<String>,
        url_calls: AtomicUsize,
        url_call_meta: Mutex<Vec<(String, Option<String>)>>,
        requested_sources: Mutex<Vec<String>>,
        lyric_calls: AtomicUsize,
        other_calls: AtomicUsize,
        other_delay_ms: u64,
        delay_ms: u64,
    }

    impl MockSdk {
        fn new() -> Self {
            Self {
                url_responses: Mutex::new(VecDeque::new()),
                source_url_responses: Mutex::new(HashMap::new()),
                source_delay_ms: Mutex::new(HashMap::new()),
                pic_responses: Mutex::new(VecDeque::new()),
                lyric_responses: Mutex::new(VecDeque::new()),
                other_sources: Vec::new(),
                music_sources: ["kw", "wy", "tx", "kg", "mg"]
                    .iter()
                    .map(|s| s.to_string())
                    .collect(),
                url_calls: AtomicUsize::new(0),
                url_call_meta: Mutex::new(Vec::new()),
                requested_sources: Mutex::new(Vec::new()),
                lyric_calls: AtomicUsize::new(0),
                other_calls: AtomicUsize::new(0),
                other_delay_ms: 0,
                delay_ms: 0,
            }
        }
    }

    impl MusicSdk for MockSdk {
        fn get_music_url(
            &self,
            source: &str,
            _old_music_info: &Value,
            quality: Option<&str>,
            _trace_id: Option<&str>,
        ) -> Result<Value, OnlineError> {
            self.url_calls.fetch_add(1, Ordering::SeqCst);
            self.url_call_meta
                .lock()
                .unwrap()
                .push((source.to_string(), quality.map(str::to_string)));
            self.requested_sources
                .lock()
                .unwrap()
                .push(format!("musicUrl:{source}"));
            let delay = self
                .source_delay_ms
                .lock()
                .unwrap()
                .get(source)
                .copied()
                .unwrap_or(self.delay_ms);
            if delay > 0 {
                std::thread::sleep(Duration::from_millis(delay));
            }
            if let Some(queue) = self.source_url_responses.lock().unwrap().get_mut(source) {
                if let Some(resp) = queue.pop_front() {
                    return resp;
                }
            }
            self.url_responses
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| Err(OnlineError::with_code("NETWORK_ERROR", "no response")))
        }

        fn get_pic(&self, source: &str, _old_music_info: &Value) -> Result<String, OnlineError> {
            self.requested_sources
                .lock()
                .unwrap()
                .push(format!("pic:{source}"));
            self.pic_responses
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| Err(OnlineError::with_code("NOT_FOUND", "no pic")))
        }

        fn get_lyric(&self, source: &str, _old_music_info: &Value) -> Result<Value, OnlineError> {
            self.lyric_calls.fetch_add(1, Ordering::SeqCst);
            self.requested_sources
                .lock()
                .unwrap()
                .push(format!("lyric:{source}"));
            self.lyric_responses
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| Err(OnlineError::with_code("NOT_FOUND", "no lyric")))
        }

        fn find_other_source(&self, _search_info: &Value) -> Result<Vec<Value>, OnlineError> {
            self.other_calls.fetch_add(1, Ordering::SeqCst);
            if self.other_delay_ms > 0 {
                std::thread::sleep(Duration::from_millis(self.other_delay_ms));
            }
            Ok(self.other_sources.clone())
        }

        fn supports_source(&self, source: &str) -> bool {
            self.music_sources.contains(source)
        }

        fn has_get_music_url(&self, source: &str) -> bool {
            self.music_sources.contains(source)
        }
    }

    #[derive(Default)]
    struct RecordCallbacks {
        toggles: Mutex<Vec<Option<Value>>>,
        qualities: Mutex<Vec<(String, bool, String)>>,
        sources: Mutex<Vec<Option<Value>>>,
        fragments: Mutex<Vec<bool>>,
        license_modal: AtomicUsize,
        updates: Mutex<Vec<(String, Value)>>,
    }

    impl OnlineCallbacks for RecordCallbacks {
        fn on_toggle_source(&self, music_info: Option<&Value>) {
            self.toggles
                .lock()
                .unwrap()
                .push(music_info.cloned());
        }
        fn on_quality(&self, quality: &str, low_bitrate: bool, quality_confidence: &str) {
            self.qualities.lock().unwrap().push((
                quality.to_string(),
                low_bitrate,
                quality_confidence.to_string(),
            ));
        }
        fn on_source(&self, source: Option<&Value>) {
            self.sources.lock().unwrap().push(source.cloned());
        }
        fn on_fragment(&self, fragment: bool) {
            self.fragments.lock().unwrap().push(fragment);
        }
        fn on_license_modal(&self) {
            self.license_modal.fetch_add(1, Ordering::SeqCst);
        }
        fn on_diagnose(&self, _message: &str) {}
        fn on_warn(&self, _scope: &str, _message: &str) {}
        fn on_list_music_update(&self, list_id: &str, music_info: &Value) {
            self.updates
                .lock()
                .unwrap()
                .push((list_id.to_string(), music_info.clone()));
        }
    }

    fn temp_logs(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "lx-online-{name}-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn music(source: &str, id: &str) -> Value {
        json!({
            "id": id,
            "source": source,
            "name": "晴天",
            "singer": "周杰伦",
            "interval": "04:29",
            "meta": {
                "_qualitys": {"128k": true, "320k": true, "flac": true},
                "albumName": "叶惠美",
                "picUrl": ""
            }
        })
    }

    fn make_service(
        sdk: Arc<MockSdk>,
        logs_name: &str,
        unlocked: bool,
    ) -> (
        OnlineMusicService,
        DataStore,
        HealthLogRuntime,
        Arc<AtomicBool>,
    ) {
        let storage = Storage::new(MemoryStorage::new());
        let data = DataStore::new(storage);
        let runtime = HealthLogRuntime::new(temp_logs(logs_name));
        let unlocked_flag = Arc::new(AtomicBool::new(unlocked));
        let flag_clone = unlocked_flag.clone();
        let service = OnlineMusicService::new(
            data.clone(),
            sdk,
            runtime.clone(),
            json!({"player.playQuality": "flac"}),
            json!({"kw": ["flac", "320k", "128k"], "wy": ["128k", "320k"], "tx": ["128k"]}),
            json!({}),
            Arc::new(move || flag_clone.load(Ordering::SeqCst)),
        );
        (service, data, runtime, unlocked_flag)
    }

    #[test]
    fn license_gate_and_throttled_modal() {
        let sdk = Arc::new(MockSdk::new());
        let (service, _data, _rt, _flag) = make_service(sdk.clone(), "license", false);
        let cb = RecordCallbacks::default();
        let m = music("kw", "m1");
        let err = service
            .get_music_url(&m, None, false, true, true, None, &cb)
            .unwrap_err();
        assert_eq!(err.code.as_deref(), Some("LICENSE"));
        assert!(err.message.contains("未授权"));
        let err = service
            .get_music_url(&m, None, false, true, true, None, &cb)
            .unwrap_err();
        assert_eq!(err.code.as_deref(), Some("LICENSE"));
        assert_eq!(cb.license_modal.load(Ordering::SeqCst), 1);
        assert_eq!(sdk.url_calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn disabled_source_rejected_before_cache() {
        let sdk = Arc::new(MockSdk::new());
        let (service, data, _rt, _flag) = make_service(sdk, "disabled", true);
        let m = music("au", "m1");
        data.save_music_url(&m, "128k", "https://cdn.example.com/a.mp3", 1000)
            .unwrap();
        let cb = RecordCallbacks::default();
        let err = service
            .get_music_url(&m, None, false, true, true, None, &cb)
            .unwrap_err();
        assert_eq!(err.code.as_deref(), Some("SOURCE_DISABLED"));
        assert!(err.message.contains("au"));
    }

    #[test]
    fn cache_hit_callbacks_and_health() {
        let sdk = Arc::new(MockSdk::new());
        let now = 1_700_000_000_000i64;
        let (service, data, health, _flag) = make_service(sdk.clone(), "cachehit", true);
        let service = service.with_now_fn(Arc::new(move || now));
        let m = music("kw", "m1");
        data.save_music_url(&m, "320k", "https://cdn.example.com/a.mp3", now)
            .unwrap();
        data.save_music_source(
            &m,
            "320k",
            &json!({"id": "suyinKuwo", "name": "苏音酷我", "platform": "kw", "fragment": true}),
        )
        .unwrap();
        let cb = RecordCallbacks::default();
        let out = service
            .get_music_url(&m, None, false, true, true, None, &cb)
            .unwrap();
        assert_eq!(out.url, "https://cdn.example.com/a.mp3");
        assert_eq!(out.quality, "320k");
        assert!(out.is_from_cache);
        assert!(out.fragment);
        assert_eq!(sdk.url_calls.load(Ordering::SeqCst), 0);
        assert_eq!(
            cb.qualities.lock().unwrap()[0],
            ("320k".to_string(), false, "exact".to_string())
        );
        let source_meta = cb.sources.lock().unwrap()[0].clone().unwrap();
        assert_eq!(source_meta["id"], "suyinKuwo");
        assert_eq!(source_meta["fragment"], true);
        assert_eq!(cb.fragments.lock().unwrap()[0], true);
        let rows = health.read_recent_health_events(20, now);
        assert_eq!(rows.iter().filter(|e| e["event"] == "cache_hit").count(), 1);
        assert_eq!(rows.iter().filter(|e| e["event"] == "play_result").count(), 1);
        assert_eq!(rows.iter().filter(|e| e["event"] == "chain_result").count(), 0);
        let pending = health.peek_pending_playback().unwrap();
        assert_eq!(pending.platform.as_deref(), Some("kw"));
        assert_eq!(pending.source_id.as_deref(), Some("suyinKuwo"));
    }

    #[test]
    fn invalid_cache_deleted_and_primary_success_saves_cache() {
        let sdk = Arc::new(MockSdk::new());
        let now = 1_700_000_000_000i64;
        sdk.url_responses.lock().unwrap().push_back(Ok(json!({
            "url": "https://cdn.example.com/new.flac",
            "type": "flac",
            "subSource": "n1",
            "subSourceName": "念心",
            "sourcePlatform": "wy",
            "fragment": false,
            "lowBitrate": true,
            "qualityConfidence": "estimated"
        })));
        let (service, data, health, _flag) = make_service(sdk.clone(), "primary", true);
        let service = service.with_now_fn(Arc::new(move || now));
        let m = music("kw", "m1");
        data.save_music_url(&m, "flac", "https://cdn.example.com/page.html", now)
            .unwrap();
        let cb = RecordCallbacks::default();
        let out = service
            .get_music_url(&m, None, false, true, true, None, &cb)
            .unwrap();
        assert_eq!(out.quality, "flac");
        assert_eq!(out.url, "https://cdn.example.com/new.flac");
        assert_eq!(sdk.url_calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            data.get_music_url(&m, "flac", now),
            "https://cdn.example.com/new.flac"
        );
        let saved_source = data.get_store_music_source(&m, "flac").unwrap();
        assert_eq!(saved_source["id"], "n1");
        assert_eq!(saved_source["lowBitrate"], true);
        assert_eq!(out.sub_source, "n1");
        assert_eq!(out.source_platform, "wy");
        assert!(out.low_bitrate);
        assert_eq!(out.quality_confidence, "estimated");
        assert_eq!(out.attempts.len(), 1);
        assert_eq!(out.attempts[0].stage, PlaybackStage::Primary);
        assert!(out.attempts[0].ok);
        let rows = health.read_recent_health_events(20, now);
        assert_eq!(rows.iter().filter(|e| e["event"] == "play_result").count(), 1);
        assert_eq!(rows.iter().filter(|e| e["event"] == "chain_result").count(), 1);
        let source_meta = cb.sources.lock().unwrap()[0].clone().unwrap();
        assert_eq!(source_meta["name"], "念心");
        assert_eq!(source_meta["platform"], "wy");
    }

    #[test]
    fn primary_failure_falls_back_to_other_source_and_caches_both() {
        let now = 1_700_000_000_000i64;
        let candidate = music("wy", "w1");
        let mut mock = MockSdk::new();
        mock.url_responses
            .lock()
            .unwrap()
            .push_back(Err(OnlineError::with_code("NETWORK_ERROR", "boom")));
        mock.url_responses.lock().unwrap().push_back(Ok(json!({
            "url": "https://cdn.example.com/wy.mp3",
            "type": "128k",
            "subSource": "suyinWy",
            "subSourceName": "苏音网易",
            "sourcePlatform": "wy"
        })));
        mock.other_sources = vec![candidate.clone()];
        let sdk = Arc::new(mock);
        let (service, data, health, _flag) = make_service(sdk.clone(), "fallback", true);
        let service = service.with_now_fn(Arc::new(move || now));
        let m = music("kw", "m1");
        let cb = RecordCallbacks::default();
        let out = service
            .get_music_url(&m, None, false, true, true, None, &cb)
            .unwrap();
        assert_eq!(out.url, "https://cdn.example.com/wy.mp3");
        assert_eq!(out.music_info["source"], "wy");
        assert_eq!(out.music_info["id"], "w1");
        assert_eq!(out.attempts.len(), 2);
        assert_eq!(out.attempts[0].stage, PlaybackStage::Primary);
        assert!(!out.attempts[0].ok);
        assert_eq!(out.attempts[1].stage, PlaybackStage::Fallback);
        assert!(out.attempts[1].ok);
        assert_eq!(out.attempts[1].source, "suyinWy");
        let toggles = cb.toggles.lock().unwrap();
        assert!(toggles.iter().any(|t| t.as_ref().map(|v| v["id"] == "w1").unwrap_or(false)));
        assert_eq!(
            data.get_music_url(&candidate, "128k", now),
            "https://cdn.example.com/wy.mp3"
        );
        assert_eq!(
            data.get_music_url(&m, "128k", now),
            "https://cdn.example.com/wy.mp3"
        );
        let rows = health.read_recent_health_events(30, now);
        assert_eq!(rows.iter().filter(|e| e["event"] == "play_result").count(), 1);
        assert_eq!(rows.iter().filter(|e| e["event"] == "chain_result").count(), 2);
        let chunks: Vec<&Value> = rows.iter().filter(|e| e["event"] == "chain_result").collect();
        assert!(chunks.iter().any(|e| e["ok"] == false && e["sourceId"] == "kw"));
        assert!(chunks.iter().any(|e| e["ok"] == true && e["sourceId"] == "suyinWy"));
    }

    #[test]
    fn fallback_owner_source_blocks_host_toggle() {
        let sdk = Arc::new(MockSdk::new());
        let now = 1_700_000_000_000i64;
        sdk.url_responses
            .lock()
            .unwrap()
            .push_back(Err(OnlineError::with_code("NETWORK_ERROR", "boom")));
        let (service, _data, _health, _flag) = make_service(sdk.clone(), "owner", true);
        let service = service.with_now_fn(Arc::new(move || now));
        service.update_runtime_state(
            json!({"player.playQuality": "128k"}),
            json!({"kw": ["128k"], "wy": ["128k"]}),
            json!({"kw": "source"}),
        );
        let m = music("kw", "m1");
        let cb = RecordCallbacks::default();
        let err = service
            .get_music_url(&m, None, false, true, true, None, &cb)
            .unwrap_err();
        assert_eq!(err.code.as_deref(), Some("NETWORK_ERROR"));
        assert_eq!(sdk.other_calls.load(Ordering::SeqCst), 0);
        assert!(cb.toggles.lock().unwrap().is_empty());
        assert_eq!(err.attempts.unwrap()[0].owner, PlaybackOwner::Source);
    }

    #[test]
    fn budget_timeout_returns_exhausted_with_primary_attempt() {
        let now = 1_700_000_000_000i64;
        let mut mock = MockSdk::new();
        mock.delay_ms = 200;
        let sdk = Arc::new(mock);
        let (service, _data, _health, _flag) = make_service(sdk.clone(), "budget", true);
        let service = service
            .with_now_fn(Arc::new(move || now))
            .with_budget_ms(40);
        let m = music("kw", "m1");
        let cb = RecordCallbacks::default();
        let start = std::time::Instant::now();
        let err = service
            .get_music_url(&m, None, false, true, true, None, &cb)
            .unwrap_err();
        assert!(start.elapsed() < Duration::from_millis(180));
        assert_eq!(err.code.as_deref(), Some("BUDGET_EXHAUSTED"));
        let attempts = err.attempts.unwrap();
        assert_eq!(attempts.len(), 1);
        assert_eq!(attempts[0].code, "BUDGET_EXHAUSTED");
        assert_eq!(attempts[0].stage, PlaybackStage::Primary);
    }

    #[test]
    fn pic_falls_back_to_other_source_and_updates_list() {
        let mut mock = MockSdk::new();
        mock.pic_responses
            .lock()
            .unwrap()
            .push_back(Err(OnlineError::with_code("NOT_FOUND", "no pic")));
        mock.pic_responses
            .lock()
            .unwrap()
            .push_back(Ok("https://cdn.example.com/pic.jpg".to_string()));
        mock.other_sources = vec![music("wy", "w1")];
        let sdk = Arc::new(mock);
        let (service, _data, _health, _flag) = make_service(sdk, "pic", true);
        let m = music("kw", "m1");
        let cb = RecordCallbacks::default();
        let url = service
            .get_pic_url(&m, Some("list1"), false, true, &cb)
            .unwrap();
        assert_eq!(url, "https://cdn.example.com/pic.jpg");
        let updates = cb.updates.lock().unwrap();
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].0, "list1");
        assert_eq!(updates[0].1["meta"]["picUrl"], "https://cdn.example.com/pic.jpg");
        assert_eq!(updates[0].1["id"], "m1");
        assert!(cb
            .toggles
            .lock()
            .unwrap()
            .iter()
            .any(|t| t.as_ref().map(|v| v["source"] == "wy").unwrap_or(false)));
    }

    #[test]
    fn cached_lyric_builds_raw_and_wy_requires_rlyric() {
        let sdk = Arc::new(MockSdk::new());
        let (service, data, _rt, _flag) = make_service(sdk.clone(), "lyric-cache", true);
        let m = music("tx", "tx1");
        data.save_lyric(
            &m,
            &json!({"lyric": "[00:01.00]后来", "tlyric": "[00:01.00]translation"}),
        )
        .unwrap();
        let cb = RecordCallbacks::default();
        let built = service.get_lyric_info(&m, false, true, &cb).unwrap();
        assert_eq!(built["lyric"], "[00:01.00]后来");
        assert_eq!(built["rawlrcInfo"]["lyric"], "[00:01.00]后来");
        assert_eq!(built["rawlrcInfo"]["tlyric"], "[00:01.00]translation");
        assert_eq!(sdk.lyric_calls.load(Ordering::SeqCst), 0);

        // wy 缓存缺少 rlyric（null/缺失）视为不完整，必须重新走在线取词。
        let wy = music("wy", "wy1");
        data.save_lyric(
            &wy,
            &json!({"lyric": "[00:01.00]旧", "tlyric": ""}),
        )
        .unwrap();
        sdk.lyric_responses
            .lock()
            .unwrap()
            .push_back(Ok(json!({"lyric": "[00:02.00]新词", "tlyric": "", "rlyric": "", "lxlyric": ""})));
        let built = service.get_lyric_info(&wy, false, true, &cb).unwrap();
        assert_eq!(sdk.lyric_calls.load(Ordering::SeqCst), 1);
        assert_eq!(built["lyric"], "[00:02.00]新词");
        assert_eq!(built["rawlrcInfo"]["lyric"], "[00:02.00]新词");
        assert_eq!(data.get_lyric(&wy)["lyric"], "[00:02.00]新词");
    }

    #[test]
    fn lyric_falls_back_to_other_source_and_saves_candidate() {
        let mut mock = MockSdk::new();
        mock.lyric_responses.lock().unwrap().extend([
            Ok(json!({"lyric": "no time tag"})),
            Ok(json!({"lyric": "[00:03.00]跨源歌词", "tlyric": "", "rlyric": ""})),
        ]);
        mock.other_sources = vec![json!({
            "id": "wy_w1",
            "source": "wy",
            "name": "晴天",
            "singer": "周杰伦",
            "interval": "04:29",
            "meta": {"_qualitys": {"128k": true}, "albumName": "叶惠美", "songId": "w1"}
        })];
        let sdk = Arc::new(mock);
        let (service, data, _rt, _flag) = make_service(sdk.clone(), "lyric-fallback", true);
        let m = music("kw", "m1");
        let cb = RecordCallbacks::default();
        let built = service.get_lyric_info(&m, false, true, &cb).unwrap();
        assert_eq!(built["lyric"], "[00:03.00]跨源歌词");
        assert_eq!(built["rawlrcInfo"]["lyric"], "[00:03.00]跨源歌词");
        assert_eq!(sdk.lyric_calls.load(Ordering::SeqCst), 2);
        let saved = data.get_lyric(&json!({"id": "wy_w1"}));
        assert_eq!(saved["lyric"], "[00:03.00]跨源歌词");
        assert!(data.get_lyric(&m)["lyric"].as_str().unwrap_or("").is_empty());
        let toggles = cb.toggles.lock().unwrap();
        assert!(toggles[0].is_none());
        assert_eq!(toggles[1].as_ref().unwrap()["source"], "wy");
    }

    #[test]
    fn lyric_respects_no_toggle_and_s2t_setting() {
        let mock = MockSdk::new();
        mock.lyric_responses
            .lock()
            .unwrap()
            .push_back(Err(OnlineError::with_code("NOT_FOUND", "missing")));
        let sdk = Arc::new(mock);
        let (service, data, _rt, _flag) = make_service(sdk.clone(), "lyric-option", true);
        let m = music("kw", "m1");
        let cb = RecordCallbacks::default();
        let err = service.get_lyric_info(&m, false, false, &cb).unwrap_err();
        assert_eq!(err.code.as_deref(), Some("NOT_FOUND"));
        assert!(cb.toggles.lock().unwrap().is_empty());
        assert_eq!(sdk.other_calls.load(Ordering::SeqCst), 0);

        service.update_runtime_state(
            json!({"player.playQuality": "flac", "player.isS2t": true}),
            json!({"kw": ["flac", "320k", "128k"]}),
            json!({}),
        );
        let m2 = music("tx", "tx2");
        data.save_lyric(
            &m2,
            &json!({"lyric": "[00:01.00]后来", "tlyric": "[00:01.00]音乐", "rawlrcInfo": {"lyric": "x"}}),
        )
        .unwrap();
        let built = service.get_lyric_info(&m2, false, true, &cb).unwrap();
        assert_eq!(built["lyric"], "[00:01.00]後來");
        assert_eq!(built["tlyric"], "[00:01.00]音樂");
        assert_eq!(built["rawlrcInfo"]["lyric"], "[00:01.00]後來");
        assert_eq!(built["rawlrcInfo"]["tlyric"], "[00:01.00]音樂");
    }

    #[test]
    fn fallback_candidates_race_and_cancel_late_winner() {
        let mut mock = MockSdk::new();
        mock.url_responses
            .lock()
            .unwrap()
            .push_back(Err(OnlineError::with_code("NETWORK_ERROR", "primary down")));
        mock.other_sources = vec![
            json!({
                "id": "wy_w1", "source": "wy", "name": "晴天", "singer": "周杰伦",
                "interval": "04:29",
                "meta": {"_qualitys": {"flac": true}, "albumName": "叶惠美", "songId": "w1"}
            }),
            json!({
                "id": "tx_t1", "source": "tx", "name": "晴天", "singer": "周杰伦",
                "interval": "04:29",
                "meta": {"_qualitys": {"flac": true}, "albumName": "叶惠美", "songId": "t1"}
            }),
        ];
        mock.source_url_responses.lock().unwrap().insert(
            "wy".to_string(),
            VecDeque::from([Ok(json!({
                "url": "https://cdn.example.com/wy.mp3",
                "type": "flac", "subSource": "slow-sub"
            }))]),
        );
        mock.source_url_responses.lock().unwrap().insert(
            "tx".to_string(),
            VecDeque::from([Ok(json!({
                "url": "https://cdn.example.com/tx.mp3",
                "type": "flac", "subSource": "fast-sub"
            }))]),
        );
        mock.source_delay_ms.lock().unwrap().insert("wy".to_string(), 180);
        let sdk = Arc::new(mock);
        let (service, data, _rt, _flag) = make_service(sdk.clone(), "candidate-race", true);
        let m = music("kw", "m1");
        let cb = RecordCallbacks::default();
        let start = std::time::Instant::now();
        let out = service
            .get_music_url(&m, Some("flac"), false, true, true, None, &cb)
            .unwrap();
        assert!(start.elapsed() < Duration::from_millis(140));
        assert_eq!(out.url, "https://cdn.example.com/tx.mp3");
        assert_eq!(out.music_info["source"], "tx");
        assert_eq!(out.attempts.len(), 2);
        assert_eq!(out.attempts[0].stage, PlaybackStage::Primary);
        assert!(!out.attempts[0].ok);
        assert_eq!(out.attempts[1].source, "fast-sub");
        assert!(out.attempts[1].ok);
        {
            let toggles = cb.toggles.lock().unwrap();
            let last = toggles.last().unwrap().as_ref().unwrap();
            assert_eq!(last["source"], "tx");
        }
        // 等慢候选晚到结束，确认取消后不会覆盖胜者缓存或追加 attempts（结果快照仍为 2 条）。
        std::thread::sleep(Duration::from_millis(240));
        let saved = data
            .get_music_url(&m, "flac", chrono::Utc::now().timestamp_millis());
        assert_eq!(saved, "https://cdn.example.com/tx.mp3");
        assert!(data
            .get_music_url(&json!({"id": "wy_w1"}), "flac", 0)
            .is_empty());
    }

    #[test]
    fn find_music_timeout_and_inflight_dedupe() {
        // 搜索超时契约（测试缩短阈值），超时返回原版错误文案。
        let mut slow = MockSdk::new();
        slow.other_delay_ms = 120;
        slow.url_responses
            .lock()
            .unwrap()
            .push_back(Err(OnlineError::with_code("NETWORK_ERROR", "primary down")));
        let slow_sdk = Arc::new(slow);
        let (service, _data, _rt, _flag) =
            make_service(slow_sdk.clone(), "find-music-timeout", true);
        let service = service.with_find_music_timeout_ms(30);
        let cb = RecordCallbacks::default();
        let start = std::time::Instant::now();
        let err = service
            .get_music_url(&music("kw", "m1"), None, false, true, true, None, &cb)
            .unwrap_err();
        assert!(start.elapsed() < Duration::from_millis(110));
        assert_eq!(err.code.as_deref(), Some("NETWORK_ERROR"));
        assert_eq!(slow_sdk.other_calls.load(Ordering::SeqCst), 1);

        // 同一首歌并发搜索只发一次 findMusic；等待方共享结果。
        let mut dedupe = MockSdk::new();
        dedupe.other_delay_ms = 90;
        for _ in 0..2 {
            dedupe
                .url_responses
                .lock()
                .unwrap()
                .push_back(Err(OnlineError::with_code("NETWORK_ERROR", "primary down")));
        }
        let dedupe_sdk = Arc::new(dedupe);
        let (service, _data, _rt, _flag) =
            make_service(dedupe_sdk.clone(), "find-music-dedupe", true);
        let service = Arc::new(service);
        let mut handles = Vec::new();
        for _ in 0..2 {
            let svc = service.clone();
            handles.push(std::thread::spawn(move || {
                let cb = RecordCallbacks::default();
                svc.get_music_url(&music("kw", "m1"), None, false, true, true, None, &cb)
                    .unwrap_err()
                    .code
            }));
        }
        for handle in handles {
            assert_eq!(handle.join().unwrap().as_deref(), Some("NETWORK_ERROR"));
        }
        assert_eq!(dedupe_sdk.other_calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn api_init_gate_blocks_until_resolved_or_reports_timeout() {
        // 初始 gate 等价 Promise.resolve(false)：必须报 source init failed，不触发 SDK。
        let sdk = Arc::new(MockSdk::new());
        let gate = Arc::new(ApiInitGate::new());
        let (service, _data, _rt, _flag) =
            make_service(sdk.clone(), "init-gate-default", true);
        let service = service.with_api_init_gate(gate.clone());
        let cb = RecordCallbacks::default();
        let err = service
            .get_music_url(&music("kw", "m1"), None, false, true, true, None, &cb)
            .unwrap_err();
        assert_eq!(err.code, None);
        assert_eq!(err.code_or_message_prefix(), "PLAY_FAIL");
        assert_eq!(err.message, "source init failed");
        assert_eq!(sdk.url_calls.load(Ordering::SeqCst), 0);

        // 切源后 pending：等待真实 resolve 为 true 后可正常取链。
        gate.acquire();
        let gate_resolver = gate.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            gate_resolver.resolve_if_pending(true);
        });
        let ok_sdk = MockSdk::new();
        ok_sdk.url_responses.lock().unwrap().push_back(Ok(json!({
            "url": "https://cdn.example.com/after-init.mp3",
            "type": "flac"
        })));
        let ok_sdk = Arc::new(ok_sdk);
        let (ok_service, _data, _rt, _flag) =
            make_service(ok_sdk.clone(), "init-gate-ok", true);
        let ok_service = ok_service.with_api_init_gate(gate.clone());
        let out = ok_service
            .get_music_url(&music("kw", "m1"), Some("flac"), true, true, true, None, &cb)
            .unwrap();
        assert_eq!(out.url, "https://cdn.example.com/after-init.mp3");

        // pending 超时：报原版超时文案（测试缩短阈值）。
        gate.acquire();
        let (timeout_service, _data, _rt, _flag) =
            make_service(ok_sdk, "init-gate-timeout", true);
        let timeout_service = timeout_service
            .with_api_init_gate(gate)
            .with_source_init_timeout_ms(30);
        let start = std::time::Instant::now();
        let err = timeout_service
            .get_music_url(&music("kw", "m1"), None, false, true, true, None, &cb)
            .unwrap_err();
        assert!(start.elapsed() < Duration::from_millis(150));
        assert_eq!(err.code, None);
        assert_eq!(err.code_or_message_prefix(), "PLAY_FAIL");
        assert_eq!(err.message, "音源初始化超时(15s)");
    }

    #[test]
    fn outer_url_fetch_timeout_rejects_and_skips_late_bookkeeping() {
        let mut mock = MockSdk::new();
        mock.delay_ms = 90;
        mock.source_url_responses = Mutex::new(HashMap::new());
        // 主源晚到成功：外层超时后必须丢弃，不写缓存、不带 attempts。
        mock.url_responses.lock().unwrap().push_back(Ok(json!({
            "url": "https://cdn.example.com/late.mp3", "type": "flac"
        })));
        let sdk = Arc::new(mock);
        let (service, data, health, _flag) =
            make_service(sdk.clone(), "outer-timeout", true);
        let service = service.with_url_fetch_timeout_ms(30);
        let cb = RecordCallbacks::default();
        let m = music("kw", "m1");
        let start = std::time::Instant::now();
        let err = service
            .get_music_url(&m, Some("flac"), true, true, true, None, &cb)
            .unwrap_err();
        assert!(start.elapsed() < Duration::from_millis(80));
        assert_eq!(err.code.as_deref(), Some("NETWORK_TIMEOUT"));
        assert_eq!(
            err.message,
            "NETWORK_TIMEOUT: URL获取超时(25s): 歌=晴天 源=kw"
        );
        assert!(err.attempts.is_none());
        assert!(data
            .get_music_url(&m, "flac", chrono::Utc::now().timestamp_millis())
            .is_empty());
        assert!(cb.qualities.lock().unwrap().is_empty());
        assert!(cb.sources.lock().unwrap().is_empty());
        let recent = health.read_recent_health_events(10, chrono::Utc::now().timestamp_millis());
        let play_failed = recent
            .iter()
            .find(|e| e["event"] == "play_result" && e["ok"] == false)
            .expect("timeout play_result recorded");
        assert_eq!(play_failed["code"], "NETWORK_TIMEOUT");
        assert!(play_failed.get("attempts").is_none());
        // 等晚到成功线程结束，确认没有留下 pending/缓存。
        std::thread::sleep(Duration::from_millis(120));
        assert!(data
            .get_music_url(&m, "flac", chrono::Utc::now().timestamp_millis())
            .is_empty());
        assert_eq!(sdk.other_calls.load(Ordering::SeqCst), 0);
    }

    fn local_music(id: &str) -> Value {
        json!({
            "id": id,
            "source": "local",
            "name": "晴天",
            "singer": "周杰伦",
            "meta": {"filePath": "/music/qingtian.mp3", "picUrl": ""}
        })
    }

    #[test]
    fn local_online_music_url_cache_validation_refresh_and_null_quality() {
        let sdk = Arc::new(MockSdk::new());
        let now = 1_700_000_000_000i64;
        let (service, data, _rt, _flag) = make_service(sdk.clone(), "local-url", true);
        let service = service.with_now_fn(Arc::new(move || now));
        let m = local_music("l1");

        // 坏形态缓存先清理再向 local 音源取链；质量参数透传 null（None）。
        data.save_music_url(&m, "128k", "javascript:alert(1)", now).unwrap();
        sdk.source_url_responses
            .lock()
            .unwrap()
            .insert("local".to_string(), VecDeque::from([Ok(json!({"url": "https://cdn.example.com/l1.mp3"}))]));
        let out = service.get_online_other_source_music_url_by_local(&m, false).unwrap();
        assert_eq!(out.url, "https://cdn.example.com/l1.mp3");
        assert_eq!(out.quality, "128k");
        assert!(!out.is_from_cache);
        assert_eq!(
            sdk.url_call_meta.lock().unwrap().last().unwrap().clone(),
            ("local".to_string(), None)
        );
        assert_eq!(data.get_music_url(&m, "128k", now), "");

        // 有效缓存命中不请求音源，命中结果标记 isFromCache。
        data.save_music_url(&m, "128k", "https://cdn.example.com/cached.mp3", now).unwrap();
        let calls = sdk.url_calls.load(Ordering::SeqCst);
        let cached = service.get_online_other_source_music_url_by_local(&m, false).unwrap();
        assert_eq!(cached.url, "https://cdn.example.com/cached.mp3");
        assert!(cached.is_from_cache);
        assert_eq!(sdk.url_calls.load(Ordering::SeqCst), calls);

        // isRefresh=true 跳过缓存重新请求。
        sdk.source_url_responses
            .lock()
            .unwrap()
            .insert("local".to_string(), VecDeque::from([Ok(json!({"url": "https://cdn.example.com/refresh.mp3"}))]));
        let refreshed = service.get_online_other_source_music_url_by_local(&m, true).unwrap();
        assert_eq!(refreshed.url, "https://cdn.example.com/refresh.mp3");
        assert!(!refreshed.is_from_cache);
        assert_eq!(sdk.url_calls.load(Ordering::SeqCst), calls + 1);
    }

    #[test]
    fn local_online_lyric_and_pic_helpers_follow_gate_cache_and_source() {
        let sdk = Arc::new(MockSdk::new());
        let (service, data, _rt, _flag) = make_service(sdk.clone(), "local-aux", true);
        let m = local_music("l2");
        let cached_lyric = json!({"lyric": "[00:01.00]词", "tlyric": ""});
        data.save_lyric(&m, &cached_lyric).unwrap();
        let cached = service.get_online_other_source_lyric_by_local(&m, false).unwrap();
        assert!(cached.is_from_cache);
        assert_eq!(cached.lyric_info["lyric"], "[00:01.00]词");
        assert_eq!(sdk.lyric_calls.load(Ordering::SeqCst), 0);

        sdk.lyric_responses
            .lock()
            .unwrap()
            .push_back(Ok(json!({"lyric": "[00:02.00]新词", "tlyric": ""})));
        let refreshed = service.get_online_other_source_lyric_by_local(&m, true).unwrap();
        assert!(!refreshed.is_from_cache);
        assert_eq!(refreshed.lyric_info["lyric"], "[00:02.00]新词");
        sdk.pic_responses.lock().unwrap().push_back(Ok("https://img.example.com/l2.jpg".to_string()));
        let pic = service.get_online_other_source_pic_by_local(&m).unwrap();
        assert_eq!(pic, "https://img.example.com/l2.jpg");
        let requested = sdk.requested_sources.lock().unwrap().clone();
        assert_eq!(requested, vec!["lyric:local".to_string(), "pic:local".to_string()]);
    }

}
