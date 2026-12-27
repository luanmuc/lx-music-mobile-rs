//! 对应原 `src/core/player/player.ts` 的取链请求代际/取消/回调门禁/重试决策部分：
//! `createGettingUrlId`、`invalidatePendingUrlRequest`、`cancelPendingUrlRequest`、
//! `delayRetry`、`getMusicPlayUrl`、`setMusicUrl` 的状态与判定逻辑（同步状态机）。
//! 实际网络取链、5s 自动跳歌、100s 看门狗、8s 切源提示与 2–6s 限流延迟定时器由宿主按本模块返回的决策驱动。

use serde_json::{Map, Value};

use crate::core::player::playback_error::{
    format_play_error, is_rate_limit_playback_error, should_retry_playback_error, PlaybackFailure,
    REQUEST_CANCEL_REQUEST,
};
use crate::lang::I18n;
use crate::store::player::{PlayerActions, PlayerState};
use crate::utils::js::js_string;
use crate::utils::logger::format_music_resolve_message;

pub const DELAY_NEXT_TIMEOUT_MS: u64 = 5_000;
pub const LOAD_TIMEOUT_MS: u64 = 100_000;
pub const SWITCH_SOURCE_HINT_MS: u64 = 8_000;
pub const DELAY_RETRY_MIN_SEC: u32 = 2;
pub const DELAY_RETRY_MAX_SEC: u32 = 6;

/// 原版 `createGettingUrlId(musicInfo) => String(musicInfo.id)`。
pub fn create_getting_url_id(music_info: &Value) -> String {
    js_string(music_info.get("id"))
}

#[derive(Debug, Clone, PartialEq)]
pub struct UrlRequest {
    pub request_id: u64,
    pub music_info: Value,
    pub is_refresh: bool,
    pub is_retryed: bool,
}

/// 原版 `logger.musicResolve` 的字段。
#[derive(Debug, Clone, PartialEq)]
pub struct ResolveLogEntry {
    pub source: String,
    pub music_id: String,
    pub name: String,
    pub singer: String,
    pub url: String,
    pub quality: String,
}

impl ResolveLogEntry {
    pub fn message(&self) -> String {
        format_music_resolve_message(
            &self.source,
            &self.music_id,
            &self.name,
            &self.singer,
            Some(&self.url),
            &self.quality,
            None,
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SuccessOutcome {
    pub url: String,
    /// 对应 `.then` 中读取的 `playerState.progress.nowPlayTime`，供 `setResource(musicInfo, url, time)`。
    pub now_play_time: f64,
    pub log: ResolveLogEntry,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FailureDecision {
    /// 原版 catch 中忽略错误：外层 resolve(null) 后走 finally 清理。
    Ignored,
    /// 非限流且瞬时错误、尚未重试：立即以同一 requestId 再取一次。
    RetryNow(UrlRequest),
    /// 限流且尚未重试：延迟 2–6 秒后以 isRetryed=true 重试；期间外层 Promise 仍未 settle。
    DelayRetry {
        retry: UrlRequest,
        seconds: u32,
        status_text: String,
    },
    /// 最终失败：宿主应 setStatusText(status_text)、触发 app_event.error()、安排 5s delayNext、再 finishRequest。
    Final { status_text: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct FailureReport {
    /// `解析异常: {name} - {message}`，宿主写入 logger.error('MusicResolve', ...)。
    pub error_log: String,
    pub decision: FailureDecision,
}

/// 原版 `getMusicPlayUrl` 外层 `urlRequestSeq` / `fetchInFlight` / `global.lx.gettingUrlId` / `cancelDelayRetry` 状态。
#[derive(Debug, Clone, Default)]
pub struct UrlRequestTracker {
    request_seq: u64,
    fetch_in_flight: bool,
    getting_url_id: Option<String>,
    delay_retry_pending_request: Option<u64>,
}

impl UrlRequestTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn request_seq(&self) -> u64 {
        self.request_seq
    }

    pub fn is_fetch_in_flight(&self) -> bool {
        self.fetch_in_flight
    }

    pub fn getting_url_id(&self) -> Option<&str> {
        self.getting_url_id.as_deref()
    }

    pub fn delay_retry_pending_request(&self) -> Option<u64> {
        self.delay_retry_pending_request
    }

    /// 原版 `invalidatePendingUrlRequest()`：seq++、清 fetchInFlight、取消延迟重试、清 gettingUrlId。
    /// 返回是否取消了一个待执行的限流延迟重试（宿主据此清定时器）。
    pub fn invalidate_pending_url_request(&mut self) -> bool {
        self.request_seq += 1;
        self.fetch_in_flight = false;
        let cancelled_delay = self.delay_retry_pending_request.is_some();
        self.delay_retry_pending_request = None;
        self.getting_url_id = None;
        cancelled_delay
    }

    /// 原版 `cancelPendingUrlRequest()`：无在途取链返回 false；否则失效请求、清状态文本并返回 true。
    /// 宿主在 true 时清 5s/100s 定时器。
    pub fn cancel_pending_url_request(&mut self, state: &mut PlayerState) -> bool {
        if !self.fetch_in_flight {
            return false;
        }
        self.invalidate_pending_url_request();
        PlayerActions::set_status_text(state, String::new());
        true
    }

    fn is_current_request(&self, request: &UrlRequest, is_played_stop: bool) -> bool {
        if is_played_stop {
            return false;
        }
        request.request_id == self.request_seq
            && self.getting_url_id.as_deref()
                == Some(create_getting_url_id(&request.music_info).as_str())
    }

    /// 原版 `setMusicUrl(musicInfo, isRefresh)` 的前半段：
    /// 非刷新同曲防重 → 清空音质/低码率/子源 → 取消旧延迟重试 → seq++、fetchInFlight=true、写 gettingUrlId、
    /// 状态文本设为 `player__getting_url`，返回本次请求（宿主随后执行取链、安排 100s 看门狗与 8s 提示）。
    pub fn begin_set_music_url(
        &mut self,
        state: &mut PlayerState,
        music_info: &Value,
        is_refresh: bool,
        i18n: &I18n,
    ) -> Option<UrlRequest> {
        let id = create_getting_url_id(music_info);
        if !is_refresh && self.getting_url_id.as_deref() == Some(id.as_str()) {
            return None;
        }
        PlayerActions::set_play_quality(state, String::new());
        PlayerActions::set_play_low_bitrate(state, false);
        PlayerActions::set_play_source(state, None);
        self.delay_retry_pending_request = None;
        self.request_seq += 1;
        self.fetch_in_flight = true;
        self.getting_url_id = Some(id);
        PlayerActions::set_status_text(state, i18n.t("player__getting_url"));
        Some(UrlRequest {
            request_id: self.request_seq,
            music_info: music_info.clone(),
            is_refresh,
            is_retryed: false,
        })
    }

    /// 延迟重试定时器到点后触发 `getMusicPlayUrl(musicInfo, isRefresh, true, requestId)` 前调用：
    /// 仅当 requestId 仍是当前代际且确实有待执行延迟重试时返回带原请求数据的重试请求（is_retryed=true）；
    /// 否则返回 None（原版 resolve(null)）。宿主在 Some 时应重新写入 `player__getting_url` 并重新 arm 100s 看门狗。
    pub fn fire_delay_retry(
        &mut self,
        request_id: u64,
        music_info: &Value,
        is_refresh: bool,
    ) -> Option<UrlRequest> {
        if self.delay_retry_pending_request != Some(request_id) || request_id != self.request_seq {
            return None;
        }
        self.delay_retry_pending_request = None;
        Some(UrlRequest {
            request_id,
            music_info: music_info.clone(),
            is_refresh,
            is_retryed: true,
        })
    }

    /// 原版 `onQuality(quality, meta)` 回调：停止/过代/歌曲不匹配时忽略；否则写 playQuality 与 playLowBitrate。
    pub fn on_quality(
        &self,
        state: &mut PlayerState,
        request: &UrlRequest,
        quality: &str,
        low_bitrate: bool,
        is_played_stop: bool,
    ) -> bool {
        if !self.is_current_request(request, is_played_stop) {
            return false;
        }
        PlayerActions::set_play_quality(state, quality.to_string());
        PlayerActions::set_play_low_bitrate(state, low_bitrate);
        true
    }

    /// 原版 `onSource(source)` 回调：门禁同上，写 playSource（null 归 None）。
    pub fn on_source(
        &self,
        state: &mut PlayerState,
        request: &UrlRequest,
        source: Option<&Value>,
        is_played_stop: bool,
    ) -> bool {
        if !self.is_current_request(request, is_played_stop) {
            return false;
        }
        PlayerActions::set_play_source(state, source.cloned());
        true
    }

    /// 原版 `onToggleSource` 回调：门禁同上，状态改为“尝试切换到其他来源...”。
    pub fn on_toggle_source(
        &self,
        state: &mut PlayerState,
        request: &UrlRequest,
        i18n: &I18n,
        is_played_stop: bool,
    ) -> bool {
        if !self.is_current_request(request, is_played_stop) {
            return false;
        }
        PlayerActions::set_status_text(state, i18n.t("toggle_source_try"));
        true
    }

    /// 8s 提示定时器到点：未停止且仍为当前请求时改为“正在切换其他音源…”。
    pub fn on_switch_hint_timeout(
        &self,
        state: &mut PlayerState,
        request: &UrlRequest,
        i18n: &I18n,
        is_played_stop: bool,
    ) -> bool {
        if !self.is_current_request(request, is_played_stop) {
            return false;
        }
        PlayerActions::set_status_text(state, i18n.t("player__switching_source"));
        true
    }

    /// 原版取链 `.then(url)`：停止/过代/歌曲不匹配返回 None；否则构造解析成功日志，
    /// 并带回当前 `nowPlayTime`（宿主据此 setResource 并清 delayNext 定时器）。
    pub fn complete_success(
        &self,
        state: &PlayerState,
        request: &UrlRequest,
        url: &str,
        is_played_stop: bool,
    ) -> Option<SuccessOutcome> {
        if !self.is_current_request(request, is_played_stop) {
            return None;
        }
        let info = &request.music_info;
        let source = info
            .get("source")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("local")
            .to_string();
        let music_id = create_getting_url_id(info);
        let name = info
            .get("name")
            .map(|v| js_string(Some(v)))
            .unwrap_or_default();
        let singer = match info.get("singer") {
            Some(Value::Array(items)) => items
                .iter()
                .map(|v| js_string(Some(v)))
                .collect::<Vec<_>>()
                .join("/"),
            _ => String::new(),
        };
        let log = ResolveLogEntry {
            source,
            music_id,
            name,
            singer,
            url: url.to_string(),
            quality: state.play_quality.clone(),
        };
        Some(SuccessOutcome {
            url: url.to_string(),
            now_play_time: state.progress.now_play_time,
            log,
        })
    }

    /// 原版取链 `.catch(err)` 的判定：
    /// 停止/过代/歌曲不匹配/取消请求 → Ignored；
    /// 否则生成错误日志；限流未重试 → DelayRetry（登记待执行延迟重试，宿主 2–6s 后触发 fire_delay_retry）；
    /// 非限流且瞬时错误未重试 → RetryNow；其余 → Final（状态文本经 formatPlayError）。
    pub fn complete_failure(
        &mut self,
        request: &UrlRequest,
        err: &PlaybackFailure,
        i18n: &I18n,
        is_played_stop: bool,
        random_seconds: impl FnOnce() -> u32,
    ) -> Option<FailureReport> {
        if !self.is_current_request(request, is_played_stop)
            || err.message == REQUEST_CANCEL_REQUEST
        {
            return None;
        }
        let name = request
            .music_info
            .get("name")
            .map(|v| js_string(Some(v)))
            .unwrap_or_else(|| "undefined".to_string());
        let error_log = format!("解析异常: {name} - {}", err.message);

        let final_decision = || FailureDecision::Final {
            status_text: format_play_error(err, i18n),
        };

        if is_rate_limit_playback_error(err) {
            if request.is_retryed {
                return Some(FailureReport {
                    error_log,
                    decision: final_decision(),
                });
            }
            let seconds = random_seconds();
            let mut vars = Map::new();
            vars.insert("time".to_string(), Value::from(seconds));
            let status_text = i18n.t_with("player__getting_url_delay_retry", &vars);
            self.delay_retry_pending_request = Some(request.request_id);
            return Some(FailureReport {
                error_log,
                decision: FailureDecision::DelayRetry {
                    retry: UrlRequest {
                        request_id: request.request_id,
                        music_info: request.music_info.clone(),
                        is_refresh: request.is_refresh,
                        is_retryed: true,
                    },
                    seconds,
                    status_text,
                },
            });
        }

        if !request.is_retryed && should_retry_playback_error(err) {
            return Some(FailureReport {
                error_log,
                decision: FailureDecision::RetryNow(UrlRequest {
                    request_id: request.request_id,
                    music_info: request.music_info.clone(),
                    is_refresh: request.is_refresh,
                    is_retryed: true,
                }),
            });
        }

        Some(FailureReport {
            error_log,
            decision: final_decision(),
        })
    }

    /// 原版外层 `.finally()`：仅当 requestId 仍为当前代际时清 `fetchInFlight`、
    /// 若 `gettingUrlId` 等于该曲 id 则清空，返回 true（宿主清 100s 看门狗）。
    /// 过代请求不得清掉新请求的状态。
    pub fn finish_request(&mut self, request: &UrlRequest) -> bool {
        if request.request_id != self.request_seq {
            return false;
        }
        self.fetch_in_flight = false;
        let id = create_getting_url_id(&request.music_info);
        if self.getting_url_id.as_deref() == Some(id.as_str()) {
            self.getting_url_id = None;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::create_i18n;
    use serde_json::json;

    fn song(id: &str) -> Value {
        json!({"id": id, "name": format!("歌{id}"), "singer": ["甲", "乙"], "source": "kw"})
    }

    fn setup() -> (PlayerState, UrlRequestTracker, I18n) {
        let mut state = PlayerState::new();
        state.play_quality = "old".into();
        state.play_low_bitrate = true;
        state.play_source = Some(json!({"id": "old"}));
        state.progress.now_play_time = 12.5;
        (state, UrlRequestTracker::new(), create_i18n("zh_cn"))
    }

    #[test]
    fn begin_clears_quality_and_dedupes_same_song_non_refresh() {
        let (mut state, mut tracker, i18n) = setup();
        let info = song("1");
        let req = tracker.begin_set_music_url(&mut state, &info, false, &i18n).unwrap();
        assert_eq!(req.request_id, 1);
        assert!(!req.is_retryed);
        assert_eq!(tracker.request_seq(), 1);
        assert!(tracker.is_fetch_in_flight());
        assert_eq!(tracker.getting_url_id(), Some("1"));
        assert_eq!(state.play_quality, "");
        assert!(!state.play_low_bitrate);
        assert!(state.play_source.is_none());
        assert_eq!(state.status_text, i18n.t("player__getting_url"));
        // 非刷新同曲直接 return（不递增代际）
        assert!(tracker.begin_set_music_url(&mut state, &info, false, &i18n).is_none());
        assert_eq!(tracker.request_seq(), 1);
        // 刷新强制新请求
        let req2 = tracker.begin_set_music_url(&mut state, &info, true, &i18n).unwrap();
        assert_eq!(req2.request_id, 2);
        assert!(req2.is_refresh);
        // 换歌也新请求
        let req3 = tracker.begin_set_music_url(&mut state, &song("2"), false, &i18n).unwrap();
        assert_eq!(req3.request_id, 3);
        assert_eq!(tracker.getting_url_id(), Some("2"));
    }

    #[test]
    fn finish_clears_in_flight_and_allows_retry_same_song() {
        let (mut state, mut tracker, i18n) = setup();
        let info = song("1");
        let req = tracker.begin_set_music_url(&mut state, &info, false, &i18n).unwrap();
        let out = tracker
            .complete_success(&state, &req, "https://a/b.mp3", false)
            .unwrap();
        assert_eq!(out.url, "https://a/b.mp3");
        assert_eq!(out.now_play_time, 12.5);
        assert_eq!(out.log.source, "kw");
        assert_eq!(out.log.music_id, "1");
        assert_eq!(out.log.name, "歌1");
        assert_eq!(out.log.singer, "甲/乙");
        assert_eq!(out.log.quality, "");
        assert!(out.log.message().contains("解析成功"));
        assert!(tracker.finish_request(&req));
        assert!(!tracker.is_fetch_in_flight());
        assert_eq!(tracker.getting_url_id(), None);
        // finally 之后允许同曲重新发起（如手动重试）
        let again = tracker.begin_set_music_url(&mut state, &info, false, &i18n).unwrap();
        assert_eq!(again.request_id, 2);
    }

    #[test]
    fn stale_requests_and_stop_are_ignored_without_touching_new_request() {
        let (mut state, mut tracker, i18n) = setup();
        let old = tracker.begin_set_music_url(&mut state, &song("1"), false, &i18n).unwrap();
        // 取消在途请求
        assert!(tracker.cancel_pending_url_request(&mut state));
        assert_eq!(state.status_text, "");
        assert!(!tracker.is_fetch_in_flight());
        assert!(!tracker.cancel_pending_url_request(&mut state));

        let new = tracker.begin_set_music_url(&mut state, &song("2"), false, &i18n).unwrap();
        assert_eq!(new.request_id, old.request_id + 2);
        // 旧请求晚到：成功/失败/回调/收尾全忽略，不影响新请求
        assert!(tracker.complete_success(&state, &old, "https://old", false).is_none());
        assert!(tracker
            .complete_failure(&old, &PlaybackFailure::new("NETWORK_ERROR: x"), &i18n, false, || 3)
            .is_none());
        assert!(!tracker.on_quality(&mut state, &old, "320k", false, false));
        assert!(!tracker.on_source(&mut state, &old, Some(&json!({"id": "x"})), false));
        assert!(!tracker.on_toggle_source(&mut state, &old, &i18n, false));
        assert!(!tracker.on_switch_hint_timeout(&mut state, &old, &i18n, false));
        assert!(!tracker.finish_request(&old));
        assert!(tracker.is_fetch_in_flight());
        assert_eq!(tracker.getting_url_id(), Some("2"));
        // 停止标记也有门禁
        assert!(tracker.complete_success(&state, &new, "https://n", true).is_none());
        assert!(!tracker.on_quality(&mut state, &new, "flac", false, true));
        assert!(!tracker.on_switch_hint_timeout(&mut state, &new, &i18n, true));
        // 新请求 still current
        assert!(tracker.complete_success(&state, &new, "https://n", false).is_some());
    }

    #[test]
    fn callbacks_update_quality_source_and_status_only_for_current() {
        let (mut state, mut tracker, i18n) = setup();
        let req = tracker.begin_set_music_url(&mut state, &song("1"), false, &i18n).unwrap();
        assert!(tracker.on_quality(&mut state, &req, "flac", true, false));
        assert_eq!(state.play_quality, "flac");
        assert!(state.play_low_bitrate);
        assert!(tracker.on_source(&mut state, &req, Some(&json!({"id": "s1", "name": "源"})), false));
        assert_eq!(state.play_source.as_ref().unwrap()["id"], json!("s1"));
        assert!(tracker.on_source(&mut state, &req, Some(&Value::Null), false));
        assert!(state.play_source.is_none());
        assert!(tracker.on_toggle_source(&mut state, &req, &i18n, false));
        assert_eq!(state.status_text, i18n.t("toggle_source_try"));
        assert!(tracker.on_switch_hint_timeout(&mut state, &req, &i18n, false));
        assert_eq!(state.status_text, i18n.t("player__switching_source"));
        // 同曲不同 requestId 过代
        let stale = UrlRequest { request_id: req.request_id - 1, ..req.clone() };
        assert!(!tracker.on_quality(&mut state, &stale, "128k", false, false));
        assert_eq!(state.play_quality, "flac");
    }

    #[test]
    fn success_log_fallbacks_for_local_unknown_singer_and_quality() {
        let (mut state, mut tracker, i18n) = setup();
        let info = json!({"id": 42, "name": "N", "source": "", "singer": "单人"});
        let req = tracker.begin_set_music_url(&mut state, &info, false, &i18n).unwrap();
        state.play_quality = "320k".into();
        let out = tracker.complete_success(&state, &req, "https://x/y.mp3", false).unwrap();
        assert_eq!(out.log.source, "local");
        assert_eq!(out.log.music_id, "42");
        assert_eq!(out.log.singer, "");
        assert_eq!(out.log.quality, "320k");
        assert_eq!(out.log.url, "https://x/y.mp3");
    }

    #[test]
    fn failure_ignores_cancel_message_and_stop() {
        let (mut state, mut tracker, i18n) = setup();
        let req = tracker.begin_set_music_url(&mut state, &song("1"), false, &i18n).unwrap();
        assert!(tracker
            .complete_failure(&req, &PlaybackFailure::new(REQUEST_CANCEL_REQUEST), &i18n, false, || 3)
            .is_none());
        assert!(tracker
            .complete_failure(&req, &PlaybackFailure::new("NETWORK_ERROR: x"), &i18n, true, || 3)
            .is_none());
        let report = tracker
            .complete_failure(&req, &PlaybackFailure::new("NETWORK_ERROR: 失败"), &i18n, false, || 3)
            .unwrap();
        assert_eq!(report.error_log, "解析异常: 歌1 - NETWORK_ERROR: 失败");
        assert_eq!(report.decision, FailureDecision::RetryNow(UrlRequest { is_retryed: true, ..req.clone() }));
    }

    #[test]
    fn failure_retry_rules_network_once_then_final_localized() {
        let (mut state, mut tracker, i18n) = setup();
        let req = tracker.begin_set_music_url(&mut state, &song("1"), false, &i18n).unwrap();
        let err = PlaybackFailure::new("SERVER_ERROR: 500");
        let report = tracker.complete_failure(&req, &err, &i18n, false, || 3).unwrap();
        let FailureDecision::RetryNow(retry1) = report.decision else { panic!("expected retry now") };
        assert!(retry1.is_retryed);
        assert_eq!(retry1.request_id, req.request_id);
        assert_eq!(retry1.music_info, req.music_info);
        // 重试后仍瞬时错误：不再重试，落地本地化提示并保留日志
        let report2 = tracker.complete_failure(&retry1, &err, &i18n, false, || 3).unwrap();
        assert_eq!(
            report2.decision,
            FailureDecision::Final { status_text: i18n.t("player_error_server") }
        );
        assert!(report2.error_log.contains("SERVER_ERROR: 500"));
        // 非瞬时非限流：直接 Final
        let report3 = tracker
            .complete_failure(&req, &PlaybackFailure::new("BUDGET_EXHAUSTED: x"), &i18n, false, || 3)
            .unwrap();
        assert_eq!(
            report3.decision,
            FailureDecision::Final { status_text: i18n.t("player_error_budget") }
        );
        // 无码错误走兜底
        let report4 = tracker
            .complete_failure(&req, &PlaybackFailure::new("plain"), &i18n, false, || 3)
            .unwrap();
        assert_eq!(
            report4.decision,
            FailureDecision::Final { status_text: i18n.t("player__error") }
        );
    }

    #[test]
    fn rate_limit_delays_once_with_status_and_fires_retry() {
        let (mut state, mut tracker, i18n) = setup();
        let info = song("1");
        let req = tracker.begin_set_music_url(&mut state, &info, false, &i18n).unwrap();
        let err = PlaybackFailure::new("RATE_LIMIT: busy");
        let report = tracker.complete_failure(&req, &err, &i18n, false, || 4).unwrap();
        let FailureDecision::DelayRetry { retry, seconds, status_text } = report.decision else {
            panic!("expected delay retry");
        };
        assert_eq!(seconds, 4);
        assert!(retry.is_retryed);
        assert_eq!(retry.request_id, req.request_id);
        assert_eq!(
            status_text,
            i18n.t_with("player__getting_url_delay_retry", &{
                let mut m = Map::new();
                m.insert("time".into(), json!(4));
                m
            })
        );
        assert_eq!(tracker.delay_retry_pending_request(), Some(req.request_id));
        // 旧 requestId 到点不触发
        assert!(tracker.fire_delay_retry(req.request_id - 1, &info, false).is_none());
        let fired = tracker.fire_delay_retry(req.request_id, &info, false).unwrap();
        assert!(fired.is_retryed);
        assert_eq!(fired.request_id, req.request_id);
        assert_eq!(fired.music_info, info);
        assert_eq!(tracker.delay_retry_pending_request(), None);
        // 同 requestId 重复到点也不触发
        assert!(tracker.fire_delay_retry(req.request_id, &info, false).is_none());
        // 已重试仍限流：Final 且不再登记延迟（最多重试一次）
        let report2 = tracker.complete_failure(&fired, &err, &i18n, false, || 4).unwrap();
        assert_eq!(
            report2.decision,
            FailureDecision::Final { status_text: i18n.t("player_error_rate_limit") }
        );
        assert_eq!(tracker.delay_retry_pending_request(), None);
        // 限流优先于瞬时（即使带 SERVER_ERROR 码且 message 提示限流）
        let mixed = PlaybackFailure::with_code("RATE_LIMIT", "SERVER_ERROR: 服务器繁忙");
        let r3 = tracker.complete_failure(&req, &mixed, &i18n, false, || 2).unwrap();
        assert!(matches!(r3.decision, FailureDecision::DelayRetry { .. }));
    }

    #[test]
    fn new_request_or_invalidate_cancels_pending_delay_retry() {
        let (mut state, mut tracker, i18n) = setup();
        let info = song("1");
        let req = tracker.begin_set_music_url(&mut state, &info, false, &i18n).unwrap();
        let report = tracker
            .complete_failure(&req, &PlaybackFailure::new("RATE_LIMIT: x"), &i18n, false, || 2)
            .unwrap();
        assert!(matches!(report.decision, FailureDecision::DelayRetry { .. }));
        assert!(tracker.delay_retry_pending_request().is_some());
        // 取消在途取链会连带取消延迟重试
        assert!(tracker.cancel_pending_url_request(&mut state));
        assert_eq!(tracker.delay_retry_pending_request(), None);
        assert!(tracker.fire_delay_retry(req.request_id, &info, false).is_none());

        let req2 = tracker.begin_set_music_url(&mut state, &info, false, &i18n).unwrap();
        let _ = tracker
            .complete_failure(&req2, &PlaybackFailure::new("RATE_LIMIT: x"), &i18n, false, || 2)
            .unwrap();
        assert!(tracker.delay_retry_pending_request().is_some());
        // setMusicUrl 刷新/换歌前取消旧延迟重试并递增 seq
        let _req3 = tracker.begin_set_music_url(&mut state, &info, true, &i18n).unwrap();
        assert_eq!(tracker.delay_retry_pending_request(), None);
        assert!(tracker.fire_delay_retry(req2.request_id, &info, false).is_none());
    }

    #[test]
    fn constants_and_getting_id_js_string() {
        assert_eq!(DELAY_NEXT_TIMEOUT_MS, 5000);
        assert_eq!(LOAD_TIMEOUT_MS, 100000);
        assert_eq!(SWITCH_SOURCE_HINT_MS, 8000);
        assert_eq!(create_getting_url_id(&json!({"id": 42})), "42");
        assert_eq!(create_getting_url_id(&json!({"id": "x"})), "x");
        assert_eq!(create_getting_url_id(&json!({})), "undefined");
    }
}
