//! 对应原 `src/core/player/player.ts` 的播放/暂停/停止/切换、收藏/取消收藏/不喜欢，
//! 以及 `plugins/player/utils.ts` 中 `isEmpty`/`isTempId` 的纯逻辑。
//! 原生播放器调用（setPlay/setPause/setStop/恢复淡入、列表写入、不喜欢写入、playNext）由宿主执行本模块返回的计划。

use regex::Regex;
use serde_json::{Map, Value};
use std::sync::OnceLock;

use crate::config::constant::LIST_IDS_LOVE;
use crate::core::player::url_request::{create_getting_url_id, UrlRequest, UrlRequestTracker};
use crate::lang::I18n;
use crate::store::player::{PlayerState, PlayMusicInfo};

/// 原版 `plugins/player/utils.ts::isEmpty(trackId = global.lx.playerTrackId)`：
/// 空值或匹配 `/\/\/default$/` 视为空队列占位。
pub fn is_empty_track_id(track_id: Option<&str>) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"//default$").unwrap());
    match track_id {
        None | Some("") => true,
        Some(id) => re.is_match(id),
    }
}

/// 原版 `isTempId`：空值或匹配 `/\/\/default$|\/\/default\/\/restorePlay$/`。
pub fn is_temp_track_id(track_id: Option<&str>) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"//default$|//default//restorePlay$").unwrap());
    match track_id {
        None | Some("") => true,
        Some(id) => re.is_match(id),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum PlayAction {
    /// 当前无歌曲：不动作。
    IgnoredNoMusic,
    /// 正在为当前歌曲取链：不重复发起。
    AwaitExistingFetch,
    /// 队列为空且尚未取链：宿主应交由 `UrlRequestTracker` 取链（已清理 5s 自动跳歌定时器）。
    StartUrl(UrlRequest),
    /// 队列非空：宿主执行恢复播放（含恢复淡入）。
    Resume,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PausePlan {
    /// 是否取消了在途取链/延迟重试（`cancelPendingUrlRequest` 返回 true）。
    pub cancelled_pending_request: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TogglePlayPlan {
    /// 原 `if (playerState.isPlay) { void pause(); }`：清定时器、取消在途取链、setPause。
    Pause(PausePlan),
    /// 原 `if (cancelPendingUrlRequest()) { void setPause(); }`：已失效在途请求并清空状态文本，宿主 setPause。
    CancelPendingPause,
    /// 原 `play()` 分支。
    Play(PlayAction),
}

/// 原版 `play()`（不含 `withResumeFade` 定时器，宿主在 Resume 时按设置执行淡入）：
/// - 无歌曲不动作；
/// - 队列为空：若正在为当前曲取链则等待；否则清 5s 自动跳歌定时器并发起取链；
/// - 队列非空：恢复播放。
pub fn play_action(
    state: &mut PlayerState,
    tracker: &mut UrlRequestTracker,
    is_empty: bool,
    i18n: &I18n,
) -> PlayAction {
    let Some(music_info) = state
        .play_music_info
        .music_info
        .as_ref()
        .filter(|v| !v.is_null())
        .cloned()
    else {
        return PlayAction::IgnoredNoMusic;
    };
    if is_empty {
        let id = create_getting_url_id(&music_info);
        if tracker.getting_url_id() == Some(id.as_str()) {
            return PlayAction::AwaitExistingFetch;
        }
        // 原版先 clearDelayNextTimeout() 再 setMusicUrl；宿主看到 StartUrl 时清 5s 定时器。
        return match tracker.begin_set_music_url(state, &music_info, false, i18n) {
            Some(req) => PlayAction::StartUrl(req),
            None => PlayAction::AwaitExistingFetch,
        };
    }
    PlayAction::Resume
}

/// 原版 `pause()`：清 5s/100s 定时器，取消在途取链（清状态文本），然后 setPause。
pub fn pause_action(state: &mut PlayerState, tracker: &mut UrlRequestTracker) -> PausePlan {
    let cancelled = tracker.cancel_pending_url_request(state);
    PausePlan {
        cancelled_pending_request: cancelled,
    }
}

/// 原版 `stop()`：清定时器、失效在途取链（不写状态文本），setStop，随后延迟触发 app_event.stop。
/// 返回是否取消了待执行延迟重试（宿主清对应定时器）。
pub fn stop_action(tracker: &mut UrlRequestTracker) -> bool {
    tracker.invalidate_pending_url_request()
}

/// 原版 `togglePlay()`：
/// - `isPlayedStop` 无论真假都会落到 false（JS `x &&= false`）；
/// - 正在播放 → pause 分支；
/// - 取链中（队列尚未入原生队列）→ 取消在途取链并走 setPause；
/// - 否则走 play 分支。
pub fn toggle_play_action(
    state: &mut PlayerState,
    tracker: &mut UrlRequestTracker,
    is_empty: bool,
    is_played_stop: &mut bool,
    i18n: &I18n,
) -> TogglePlayPlan {
    *is_played_stop = false;
    if state.is_play {
        return TogglePlayPlan::Pause(pause_action(state, tracker));
    }
    // cancelPendingUrlRequest 自身负责 invalidate + setStatusText('')；宿主收到该分支清 5s/100s 定时器。
    if tracker.cancel_pending_url_request(state) {
        return TogglePlayPlan::CancelPendingPause;
    }
    TogglePlayPlan::Play(play_action(state, tracker, is_empty, i18n))
}

/// 从当前播放信息提取用于收藏/不喜欢的目标歌曲：
/// 下载项（含 `progress` 键）取 `metadata.musicInfo`，普通在线/本地歌曲取自身。
pub fn current_music_info_for_list(state: &PlayerState) -> Option<Value> {
    let info = state.play_music_info.music_info.as_ref()?.clone();
    if info.is_null() {
        return None;
    }
    let is_download_item = info
        .as_object()
        .map(|o| o.contains_key("progress"))
        .unwrap_or(false);
    if is_download_item {
        Some(
            info.get("metadata")
                .and_then(|m| m.get("musicInfo"))
                .cloned()
                .unwrap_or(Value::Null),
        )
    } else {
        Some(info)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CollectPayload {
    pub list_id: String,
    pub music_info: Value,
    pub add_music_location_type: Value,
}

/// 原版 `collectMusic()`：收藏当前曲到“我喜欢”列表，位置类型读设置 `list.addMusicLocationType`。
pub fn collect_music_action(
    state: &PlayerState,
    setting: &Map<String, Value>,
) -> Option<CollectPayload> {
    let music_info = current_music_info_for_list(state)?;
    Some(CollectPayload {
        list_id: LIST_IDS_LOVE.to_string(),
        music_info,
        add_music_location_type: setting
            .get("list.addMusicLocationType")
            .cloned()
            .unwrap_or(Value::Null),
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct UncollectPayload {
    pub list_id: String,
    pub music_id: Value,
}

/// 原版 `uncollectMusic()`：从“我喜欢”列表移除当前曲 id（下载项取 metadata.musicInfo.id）。
pub fn uncollect_music_action(state: &PlayerState) -> Option<UncollectPayload> {
    let music_info = current_music_info_for_list(state)?;
    let music_id = music_info.get("id").cloned().unwrap_or(Value::Null);
    Some(UncollectPayload {
        list_id: LIST_IDS_LOVE.to_string(),
        music_id,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct DislikePayload {
    pub entries: Vec<Value>,
    /// 原版先 await addDislikeInfo 再 `await playNext(true)`。
    pub play_next_auto_toggle: bool,
}

/// 原版 `dislikeMusic()`：构造 `[{ name, singer }]`，添加不喜欢后自动切下一曲。
pub fn dislike_music_action(state: &PlayerState) -> Option<DislikePayload> {
    let music_info = current_music_info_for_list(state)?;
    let mut obj = Map::new();
    obj.insert(
        "name".to_string(),
        music_info.get("name").cloned().unwrap_or(Value::Null),
    );
    obj.insert(
        "singer".to_string(),
        music_info
            .get("singer")
            .cloned()
            .unwrap_or(Value::Null),
    );
    Some(DislikePayload {
        entries: vec![Value::Object(obj)],
        play_next_auto_toggle: true,
    })
}

/// 原版 `play()` 里 `createGettingUrlId(musicInfo) != global.lx.gettingUrlId` 的补充门禁：
/// 当前正在取链或已有可播 URL 时不重复发起。
pub fn can_retry_url_when_empty(tracker: &UrlRequestTracker, music_info: &PlayMusicInfo) -> bool {
    let Some(info) = music_info.music_info.as_ref() else {
        return false;
    };
    tracker.getting_url_id() != Some(create_getting_url_id(info).as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::create_i18n;
    use serde_json::json;

    fn song(id: &str) -> Value {
        json!({"id": id, "name": format!("歌{id}"), "singer": "歌手", "source": "kw"})
    }

    fn state_with(song_info: Option<Value>, is_play: bool) -> PlayerState {
        let mut state = PlayerState::new();
        state.play_music_info.music_info = song_info;
        state.is_play = is_play;
        state
    }

    #[test]
    fn track_id_empty_and_temp_patterns() {
        assert!(is_empty_track_id(None));
        assert!(is_empty_track_id(Some("")));
        assert!(is_empty_track_id(Some("a//default")));
        assert!(!is_empty_track_id(Some("a//defaultx")));
        assert!(!is_empty_track_id(Some("a//default//restorePlay")));
        assert!(is_temp_track_id(None));
        assert!(is_temp_track_id(Some("a//default")));
        assert!(is_temp_track_id(Some("a//default//restorePlay")));
        assert!(!is_temp_track_id(Some("a/b")));
    }

    #[test]
    fn play_action_handles_no_music_wait_start_and_resume() {
        let i18n = create_i18n("zh_cn");
        let mut tracker = UrlRequestTracker::new();
        let mut state = state_with(None, false);
        assert_eq!(
            play_action(&mut state, &mut tracker, true, &i18n),
            PlayAction::IgnoredNoMusic
        );

        let mut state = state_with(Some(song("1")), false);
        let action = play_action(&mut state, &mut tracker, true, &i18n);
        let PlayAction::StartUrl(req) = &action else { panic!("expected StartUrl") };
        assert_eq!(req.request_id, 1);
        assert_eq!(tracker.getting_url_id(), Some("1"));
        assert_eq!(state.status_text, i18n.t("player__getting_url"));
        // 取链中再次 play：不重复发起
        assert_eq!(
            play_action(&mut state, &mut tracker, true, &i18n),
            PlayAction::AwaitExistingFetch
        );
        // 队列非空：恢复播放，不发起取链
        assert_eq!(
            play_action(&mut state, &mut tracker, false, &i18n),
            PlayAction::Resume
        );
        // finish 后空队列 play 可重新取链
        assert!(tracker.finish_request(req));
        let again = play_action(&mut state, &mut tracker, true, &i18n);
        assert!(matches!(again, PlayAction::StartUrl(r) if r.request_id == 2));

        let mut empty = state_with(Some(Value::Null), false);
        assert_eq!(
            play_action(&mut empty, &mut tracker, true, &i18n),
            PlayAction::IgnoredNoMusic
        );
    }

    #[test]
    fn pause_cancels_pending_request_once_and_clears_status() {
        let i18n = create_i18n("zh_cn");
        let mut tracker = UrlRequestTracker::new();
        let mut state = state_with(Some(song("1")), true);
        let _req = tracker.begin_set_music_url(&mut state, &song("1"), false, &i18n).unwrap();
        let plan = pause_action(&mut state, &mut tracker);
        assert!(plan.cancelled_pending_request);
        assert_eq!(state.status_text, "");
        assert!(!tracker.is_fetch_in_flight());
        // 无在途请求再 pause：false，仍由宿主 setPause
        let plan2 = pause_action(&mut state, &mut tracker);
        assert!(!plan2.cancelled_pending_request);
    }

    #[test]
    fn toggle_play_resets_played_stop_and_routes_cases() {
        let i18n = create_i18n("zh_cn");
        let mut tracker = UrlRequestTracker::new();
        // isPlay=true -> pause 分支
        let mut state = state_with(Some(song("1")), true);
        let mut is_played_stop = true;
        let plan = toggle_play_action(&mut state, &mut tracker, false, &mut is_played_stop, &i18n);
        assert!(!is_played_stop);
        assert_eq!(
            plan,
            TogglePlayPlan::Pause(PausePlan { cancelled_pending_request: false })
        );

        // 取链中 isPlay=false -> cancelPendingPause（失效请求、清状态文本）
        let mut state = state_with(Some(song("1")), false);
        let req = tracker.begin_set_music_url(&mut state, &song("1"), false, &i18n).unwrap();
        let mut is_played_stop = false;
        let plan = toggle_play_action(&mut state, &mut tracker, true, &mut is_played_stop, &i18n);
        assert_eq!(plan, TogglePlayPlan::CancelPendingPause);
        assert_eq!(state.status_text, "");
        assert!(!tracker.is_fetch_in_flight());
        assert!(!tracker.finish_request(&req));

        // 非播放且无在途 -> play 分支（空队列发起取链；非空恢复）
        let mut state = state_with(Some(song("1")), false);
        let plan = toggle_play_action(&mut state, &mut tracker, true, &mut is_played_stop, &i18n);
        assert!(matches!(plan, TogglePlayPlan::Play(PlayAction::StartUrl(_))));
        let mut state2 = state_with(Some(song("2")), false);
        let mut fresh_tracker = UrlRequestTracker::new();
        let plan = toggle_play_action(&mut state2, &mut fresh_tracker, false, &mut is_played_stop, &i18n);
        assert_eq!(plan, TogglePlayPlan::Play(PlayAction::Resume));
    }

    #[test]
    fn stop_invalidates_and_reports_pending_delay_cancellation() {
        let i18n = create_i18n("zh_cn");
        let mut tracker = UrlRequestTracker::new();
        let mut state = state_with(Some(song("1")), true);
        let req = tracker.begin_set_music_url(&mut state, &song("1"), false, &i18n).unwrap();
        assert!(!stop_action(&mut tracker));
        assert!(!tracker.is_fetch_in_flight());
        assert_eq!(tracker.getting_url_id(), None);
        assert!(!tracker.finish_request(&req));

        // 有延迟重试时 stop 返回 true 供宿主清延迟定时器
        let req2 = tracker.begin_set_music_url(&mut state, &song("1"), false, &i18n).unwrap();
        let _ = tracker
            .complete_failure(&req2, &crate::core::player::playback_error::PlaybackFailure::new("RATE_LIMIT: x"), &i18n, false, || 2)
            .unwrap();
        assert!(stop_action(&mut tracker));
        assert_eq!(tracker.delay_retry_pending_request(), None);
    }

    #[test]
    fn collect_and_uncollect_payloads_handle_online_and_download_items() {
        let mut setting = Map::new();
        setting.insert("list.addMusicLocationType".into(), json!("top"));
        let state = state_with(Some(song("1")), true);
        let c = collect_music_action(&state, &setting).unwrap();
        assert_eq!(c.list_id, "love");
        assert_eq!(c.music_info["id"], json!("1"));
        assert_eq!(c.add_music_location_type, json!("top"));
        let u = uncollect_music_action(&state).unwrap();
        assert_eq!(u.list_id, "love");
        assert_eq!(u.music_id, json!("1"));

        // 下载项 -> metadata.musicInfo
        let download = json!({
            "id": "dl1",
            "progress": 1,
            "metadata": {"musicInfo": {"id": "m1", "name": "下载曲", "singer": "A"}}
        });
        let dstate = state_with(Some(download), false);
        assert_eq!(collect_music_action(&dstate, &setting).unwrap().music_info["id"], json!("m1"));
        assert_eq!(uncollect_music_action(&dstate).unwrap().music_id, json!("m1"));
        // 缺设置时位置类型 null（JS undefined 透传）
        assert_eq!(collect_music_action(&dstate, &Map::new()).unwrap().add_music_location_type, Value::Null);
        // 无当前歌曲 -> None
        let none = state_with(None, false);
        assert!(collect_music_action(&none, &setting).is_none());
        assert!(uncollect_music_action(&none).is_none());
    }

    #[test]
    fn dislike_payload_uses_metadata_music_info_and_auto_next() {
        let state = state_with(Some(song("1")), true);
        let d = dislike_music_action(&state).unwrap();
        assert!(d.play_next_auto_toggle);
        assert_eq!(d.entries, vec![json!({"name": "歌1", "singer": "歌手"})]);

        let download = json!({
            "id": "dl1", "progress": 0.5,
            "metadata": {"musicInfo": {"id": "m1", "name": "下载曲", "singer": ["A", "B"]}}
        });
        let d2 = dislike_music_action(&state_with(Some(download), false)).unwrap();
        assert_eq!(d2.entries[0]["name"], json!("下载曲"));
        assert_eq!(d2.entries[0]["singer"], json!(["A", "B"]));
        assert!(dislike_music_action(&state_with(None, false)).is_none());
    }

    #[test]
    fn can_retry_url_helper_matches_getting_id() {
        let i18n = create_i18n("zh_cn");
        let mut tracker = UrlRequestTracker::new();
        let mut state = state_with(Some(song("1")), false);
        assert!(can_retry_url_when_empty(&tracker, &state.play_music_info));
        let _ = tracker.begin_set_music_url(&mut state, &song("1"), false, &i18n).unwrap();
        assert!(!can_retry_url_when_empty(&tracker, &state.play_music_info));
        assert!(!can_retry_url_when_empty(&tracker, &PlayMusicInfo::default()));
    }
}
