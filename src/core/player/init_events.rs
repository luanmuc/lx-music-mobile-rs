//! 播放初始化事件层的三个独立单元（一次合并移植）：
//! 1. `core/init/player/playStatus.ts`：播放按钮去重与元数据更新；
//! 2. `core/init/player/watchList.ts`：列表变更节流聚合、播放索引重算与当前曲被移除时自动下一首；
//! 3. `core/init/player/preloadNextMusic.ts`：下一首 URL 预加载状态机（进度阈值、序列代次守卫、缓存/可用性检查与刷新）。

use std::collections::HashSet;

// ============ 1. playStatus.ts ============

pub trait PlayStatusPlatform {
    fn has_play_music_info(&self) -> bool;
    /// 对应 `updateMetaData(playerState.musicInfo, playerState.isPlay)`。
    fn update_meta_data(&mut self, is_play: bool);
}

pub struct PlayStatusController {
    buttons_play: bool,
}

impl Default for PlayStatusController {
    fn default() -> Self {
        Self::new()
    }
}

impl PlayStatusController {
    pub fn new() -> Self {
        Self { buttons_play: false }
    }

    pub fn is_play(&self) -> bool {
        self.buttons_play
    }

    fn set_buttons(&self, platform: &mut dyn PlayStatusPlatform) {
        if !platform.has_play_music_info() {
            return;
        }
        platform.update_meta_data(self.buttons_play);
    }

    /// `play` 事件：已处于 play 时去重；否则置 true 并刷新元数据（仅当有 playMusicInfo）。
    pub fn handle_play(&mut self, platform: &mut dyn PlayStatusPlatform) -> bool {
        if self.buttons_play {
            return false;
        }
        self.buttons_play = true;
        self.set_buttons(platform);
        true
    }

    /// `pause` / `stop` 事件：已处于非 play 时去重。
    pub fn handle_pause(&mut self, platform: &mut dyn PlayStatusPlatform) -> bool {
        if !self.buttons_play {
            return false;
        }
        self.buttons_play = false;
        self.set_buttons(platform);
        true
    }

    /// 卸载清理：不重置按钮状态，无条件调用 `setButtons()`（仍有 playMusicInfo 时刷新一次元数据）。
    pub fn unsubscribe(&self, platform: &mut dyn PlayStatusPlatform) {
        self.set_buttons(platform);
    }
}

// ============ 2. watchList.ts ============

pub trait WatchListPlatform {
    fn player_list_id(&self) -> Option<String>;
    fn current_play_list_id(&self) -> Option<String>;
    fn is_temp_play(&self) -> bool;
    /// 对应 `updatePlayIndex()`，返回更新后的 `playIndex`。
    fn update_play_index(&mut self) -> i32;
    fn play_next_auto(&mut self);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchListFlushOutcome {
    /// 变更列表均不命中当前播放列表/当前播放歌曲所属列表。
    Skipped,
    /// 已重算索引，当前曲仍在列表（index >= 0）。
    StillPresent,
    /// 当前曲被移除且不是临时播放，已触发自动下一首。
    PlayNext,
    /// 当前曲被移除但为临时播放，不自动切歌。
    RemovedTemp,
}

pub struct WatchListController {
    changed_list_ids: HashSet<Option<String>>,
}

impl Default for WatchListController {
    fn default() -> Self {
        Self::new()
    }
}

impl WatchListController {
    pub fn new() -> Self {
        Self { changed_list_ids: HashSet::new() }
    }

    /// `myListMusicUpdate`：收集变更 listId 并请求执行节流回调。
    pub fn handle_list_change<I, S>(&mut self, list_ids: I)
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        for id in list_ids {
            self.changed_list_ids.insert(Some(id.into()));
        }
    }

    /// `downloadListUpdate`：等价于 `handleListChange(['download'])`。
    pub fn handle_download_list_change(&mut self) {
        self.changed_list_ids.insert(Some("download".to_string()));
    }

    pub fn pending_changed_count(&self) -> usize {
        self.changed_list_ids.len()
    }

    /// 节流回调到点：先判断命中再清空集合；命中才 `updatePlayIndex()`，
    /// `playIndex < 0` 且非临时播放时调用 `playNext(true)`。
    pub fn flush_throttled(&mut self, platform: &mut dyn WatchListPlatform) -> WatchListFlushOutcome {
        let player_list_id = platform.player_list_id();
        let current_list_id = platform.current_play_list_id();
        let is_skip = !self.changed_list_ids.contains(&player_list_id)
            && !self.changed_list_ids.contains(&current_list_id);
        self.changed_list_ids.clear();
        if is_skip {
            return WatchListFlushOutcome::Skipped;
        }
        let play_index = platform.update_play_index();
        if play_index < 0 {
            if !platform.is_temp_play() {
                platform.play_next_auto();
                return WatchListFlushOutcome::PlayNext;
            }
            return WatchListFlushOutcome::RemovedTemp;
        }
        WatchListFlushOutcome::StillPresent
    }
}

// ============ 3. preloadNextMusic.ts ============

pub trait PreloadNextPlatform {
    fn current_music_id(&self) -> String;
    fn get_next_play_music_info(&mut self) -> Option<String>;
    /// 对应 `getMusicUrl({ musicInfo, isRefresh, recordPlay: false })`；返回值为空表示失败/无 URL。
    fn get_music_url(&mut self, music_info_id: &str, is_refresh: bool) -> Option<String>;
    fn is_cached(&mut self, url: &str) -> bool;
    fn check_url(&mut self, url: &str) -> bool;
    fn reset_random_next_music_info(&mut self);
    fn log_info(&mut self, message: &str);
    fn log_warn(&mut self, message: &str);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreloadOutcome {
    SkippedLoading,
    SkippedProgressGate,
    Started,
}

/// 异步主链路入口结果：`NeedNext { seq }` 表示门卫通过，调用方应同步取得下一首并回填。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreloadBegin {
    SkippedLoading,
    SkippedProgressGate,
    NeedNext { seq: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreloadUrlOutcome {
    StaleSeq,
    EmptyUrl,
    UrlsReady,
    RefreshedUrl,
}

pub struct PreloadNextController {
    is_loading: bool,
    pre_progress: f64,
    info: Option<String>,
    info_is_temp_play: bool,
    preload_seq: u64,
    pending_seq: Option<u64>,
    pending_url: Option<String>,
}

impl Default for PreloadNextController {
    fn default() -> Self {
        Self::new()
    }
}

impl PreloadNextController {
    pub fn new() -> Self {
        Self {
            is_loading: false,
            pre_progress: 0.0,
            info: None,
            info_is_temp_play: false,
            preload_seq: 0,
            pending_seq: None,
            pending_url: None,
        }
    }

    pub fn is_loading(&self) -> bool {
        self.is_loading
    }

    pub fn pre_progress(&self) -> f64 {
        self.pre_progress
    }

    pub fn info(&self) -> Option<&str> {
        self.info.as_deref()
    }

    pub fn preload_seq(&self) -> u64 {
        self.preload_seq
    }

    pub fn has_info(&self) -> bool {
        self.info.is_some()
    }

    pub fn info_is_temp_play(&self) -> bool {
        self.info_is_temp_play
    }

    fn reset_preload_info(&mut self) {
        self.preload_seq = self.preload_seq.wrapping_add(1);
        self.pre_progress = 0.0;
        self.info = None;
        self.info_is_temp_play = false;
        self.is_loading = false;
        self.pending_seq = None;
        self.pending_url = None;
    }

    fn finish_if_current(&mut self, seq: u64) {
        if seq == self.preload_seq {
            self.is_loading = false;
            self.pending_seq = None;
            self.pending_url = None;
        }
    }

    /// `preloadNextMusicUrl(curTime)` 的入口与主体（同步化平台调用，保留 await 后的 seq 守卫）。
    pub fn start_preload(&mut self, platform: &mut dyn PreloadNextPlatform, cur_time: f64) -> PreloadOutcome {
        if self.is_loading {
            return PreloadOutcome::SkippedLoading;
        }
        if cur_time - self.pre_progress < 3.0 {
            return PreloadOutcome::SkippedProgressGate;
        }
        let seq = self.preload_seq;
        self.is_loading = true;
        platform.log_info("preload next music url");
        let next = match platform.get_next_play_music_info() {
            Some(v) => v,
            None => {
                self.finish_if_current(seq);
                return PreloadOutcome::Started;
            }
        };
        if seq != self.preload_seq {
            return PreloadOutcome::Started;
        }
        self.info = Some(next.clone());
        self.info_is_temp_play = false; // 宿主可在 get_next 结果中传入临时标记时通过 set_info_temp 补充
        self.pending_seq = Some(seq);
        let url = platform.get_music_url(&next, false).unwrap_or_default();
        if seq != self.preload_seq {
            return PreloadOutcome::Started;
        }
        if url.is_empty() {
            self.finish_if_current(seq);
            return PreloadOutcome::Started;
        }
        platform.log_info(&format!("preload url: {url}"));
        let cached = platform.is_cached(&url);
        let available = platform.check_url(&url);
        if seq != self.preload_seq {
            return PreloadOutcome::Started;
        }
        if !cached && !available {
            let refreshed = platform.get_music_url(&next, true).unwrap_or_default();
            platform.log_info(&format!("preload url refresh: {refreshed}"));
        }
        self.finish_if_current(seq);
        PreloadOutcome::Started
    }

    /// 扩展入口：允许宿主提前标记下一首为临时播放（用于 configUpdated 的 temp 判断）。
    pub fn set_info_temp_play(&mut self, is_temp_play: bool) {
        self.info_is_temp_play = is_temp_play;
    }

    /// 异步主链路口卫（对应 `preloadNextMusicUrl` 开头的 `isLoading` 与 3s 进度门限）。
    /// 通过后置 `is_loading = true`，调用方在同步取得下一首后调用 `set_pending_info`。
    pub fn begin_preload(&mut self, cur_time: f64) -> PreloadBegin {
        if self.is_loading {
            return PreloadBegin::SkippedLoading;
        }
        if cur_time - self.pre_progress < 3.0 {
            return PreloadBegin::SkippedProgressGate;
        }
        let seq = self.preload_seq;
        self.is_loading = true;
        self.pending_seq = Some(seq);
        PreloadBegin::NeedNext { seq }
    }

    /// 异步回填 `getNextPlayMusicInfo()` 结果：None 表示无下一首，结束本次加载且 info 保持空；
    /// 过期 seq 直接丢弃并返回 false。
    pub fn set_pending_info(&mut self, seq: u64, info_id: Option<&str>, is_temp_play: bool) -> bool {
        if seq != self.preload_seq {
            return false;
        }
        match info_id {
            None => {
                self.finish_if_current(seq);
                false
            }
            Some(id) => {
                self.info = Some(id.to_string());
                self.info_is_temp_play = is_temp_play;
                self.pending_seq = Some(seq);
                true
            }
        }
    }

    /// 异步取链/校验/刷新全部完成（成功或失败）后收尾；仅当前代次生效。
    pub fn complete_preload(&mut self, seq: u64) {
        self.finish_if_current(seq);
    }

    /// 对应 `setProgress` 事件：当前曲存在时更新预加载基准进度（调用方已判空）。
    pub fn set_pre_progress(&mut self, time: f64) {
        self.pre_progress = time;
    }

    /// `configUpdated`：仅当包含 `player.togglePlayMethod`、已有预加载信息且非临时播放时，
    /// 重置预加载状态并把基准进度设为当前进度；返回 true 时宿主需同步 `resetRandomNextMusicInfo()`。
    pub fn on_toggle_method_config_updated(
        &mut self,
        has_toggle_key: bool,
        now_play_time: f64,
    ) -> bool {
        if !has_toggle_key || self.info.is_none() || self.info_is_temp_play {
            return false;
        }
        self.reset_preload_info();
        self.pre_progress = now_play_time;
        true
    }

    /// `setProgress` 回调：当前无曲 ID 时忽略且不更新基准进度。
    pub fn on_set_progress(&mut self, platform: &dyn PreloadNextPlatform, time: f64) -> bool {
        if platform.current_music_id().is_empty() {
            return false;
        }
        self.pre_progress = time;
        true
    }

    /// `musicToggled` 回调。
    pub fn on_music_toggled(&mut self) {
        self.reset_preload_info();
    }

    /// `configUpdated`：仅当变更键含 `player.togglePlayMethod`、已有预加载信息且非临时播放时，
    /// 重置 random 下一首缓存、重置预加载状态，并把基准进度设为当前进度。
    pub fn on_config_updated(
        &mut self,
        platform: &mut dyn PreloadNextPlatform,
        keys_include_toggle_method: bool,
        now_play_time: f64,
    ) -> bool {
        if !keys_include_toggle_method {
            return false;
        }
        if self.info.is_none() || self.info_is_temp_play {
            return false;
        }
        platform.reset_random_next_music_info();
        self.reset_preload_info();
        self.pre_progress = now_play_time;
        true
    }

    /// `playProgressChanged`：仅在时长 >10s、距结尾 <10s 且尚无预加载信息时尝试预加载。
    pub fn on_play_progress_changed(
        &mut self,
        platform: &mut dyn PreloadNextPlatform,
        duration: f64,
        now_play_time: f64,
    ) -> Option<PreloadOutcome> {
        if duration > 10.0 && duration - now_play_time < 10.0 && self.info.is_none() {
            Some(self.start_preload(platform, now_play_time))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct PlayStatusFake {
        has_info: bool,
        calls: Vec<bool>,
    }
    impl PlayStatusPlatform for PlayStatusFake {
        fn has_play_music_info(&self) -> bool { self.has_info }
        fn update_meta_data(&mut self, is_play: bool) { self.calls.push(is_play); }
    }

    #[test]
    fn play_status_dedupes_play_pause_and_toggles_metadata() {
        let mut c = PlayStatusController::new();
        let mut p = PlayStatusFake { has_info: true, calls: Vec::new() };
        assert!(!c.handle_pause(&mut p));
        assert!(p.calls.is_empty());
        assert!(c.handle_play(&mut p));
        assert!(c.is_play());
        assert_eq!(p.calls, vec![true]);
        assert!(!c.handle_play(&mut p));
        assert_eq!(p.calls, vec![true]);
        assert!(c.handle_pause(&mut p));
        assert_eq!(p.calls, vec![true, false]);
        assert!(!c.handle_pause(&mut p));
        assert_eq!(p.calls, vec![true, false]);
        // 卸载时无条件 setButtons：有信息就再刷新一次
        c.unsubscribe(&mut p);
        assert_eq!(p.calls, vec![true, false, false]);
    }

    #[test]
    fn play_status_skips_metadata_when_no_music_info() {
        let mut c = PlayStatusController::new();
        let mut p = PlayStatusFake { has_info: false, calls: Vec::new() };
        assert!(c.handle_play(&mut p));
        assert!(p.calls.is_empty());
        assert!(c.is_play());
        assert!(c.handle_pause(&mut p));
        assert!(p.calls.is_empty());
    }

    #[derive(Default)]
    struct WatchFake {
        player_list_id: Option<String>,
        current_list_id: Option<String>,
        is_temp_play: bool,
        update_calls: u32,
        play_next_calls: u32,
        next_index: i32,
    }
    impl WatchListPlatform for WatchFake {
        fn player_list_id(&self) -> Option<String> { self.player_list_id.clone() }
        fn current_play_list_id(&self) -> Option<String> { self.current_list_id.clone() }
        fn is_temp_play(&self) -> bool { self.is_temp_play }
        fn update_play_index(&mut self) -> i32 { self.update_calls += 1; self.next_index }
        fn play_next_auto(&mut self) { self.play_next_calls += 1; }
    }

    #[test]
    fn watch_list_skips_unrelated_and_clears_pending_ids() {
        let mut c = WatchListController::new();
        let mut p = WatchFake { player_list_id: Some("a".into()), current_list_id: Some("b".into()), next_index: 0, ..Default::default() };
        c.handle_list_change(["x", "y"]);
        assert_eq!(c.flush_throttled(&mut p), WatchListFlushOutcome::Skipped);
        assert_eq!(p.update_calls, 0);
        assert_eq!(c.pending_changed_count(), 0);
        // 后续命中只由新变更驱动
        c.handle_list_change(["a"]);
        assert_eq!(c.flush_throttled(&mut p), WatchListFlushOutcome::StillPresent);
        assert_eq!(p.update_calls, 1);
    }

    #[test]
    fn watch_list_matches_either_player_list_or_current_song_list() {
        let mut c = WatchListController::new();
        let mut p = WatchFake { player_list_id: Some("p".into()), current_list_id: Some("b".into()), next_index: 0, ..Default::default() };
        c.handle_list_change(["b"]);
        assert_eq!(c.flush_throttled(&mut p), WatchListFlushOutcome::StillPresent);
        c.handle_list_change(["p"]);
        assert_eq!(c.flush_throttled(&mut p), WatchListFlushOutcome::StillPresent);
        assert_eq!(p.update_calls, 2);
    }

    #[test]
    fn watch_list_removed_song_plays_next_unless_temp_play() {
        let mut c = WatchListController::new();
        let mut p = WatchFake { player_list_id: Some("p".into()), current_list_id: None, is_temp_play: false, next_index: -1, ..Default::default() };
        c.handle_list_change(["p", "p"]);
        assert_eq!(c.flush_throttled(&mut p), WatchListFlushOutcome::PlayNext);
        assert_eq!(p.play_next_calls, 1);

        p.is_temp_play = true;
        c.handle_list_change(["p"]);
        assert_eq!(c.flush_throttled(&mut p), WatchListFlushOutcome::RemovedTemp);
        assert_eq!(p.play_next_calls, 1);
    }

    #[test]
    fn watch_list_download_change_maps_to_download_list_id() {
        let mut c = WatchListController::new();
        let mut p = WatchFake { player_list_id: Some("p".into()), current_list_id: Some("download".into()), next_index: 2, ..Default::default() };
        c.handle_download_list_change();
        assert_eq!(c.flush_throttled(&mut p), WatchListFlushOutcome::StillPresent);
        assert_eq!(p.update_calls, 1);
    }

    #[derive(Default)]
    struct PreloadFake {
        music_id: String,
        next_info: Option<String>,
        urls: Vec<(String, bool, Option<String>)>,
        cached: bool,
        available: bool,
        reset_random_calls: u32,
        logs: Vec<String>,
        warns: Vec<String>,
    }
    impl PreloadNextPlatform for PreloadFake {
        fn current_music_id(&self) -> String { self.music_id.clone() }
        fn get_next_play_music_info(&mut self) -> Option<String> { self.next_info.clone() }
        fn get_music_url(&mut self, id: &str, is_refresh: bool) -> Option<String> {
            let idx = self.urls.iter().position(|(i, r, _)| i == id && r == &is_refresh).unwrap_or(0);
            let res = self.urls.get(idx).and_then(|(_, _, u)| u.clone());
            self.urls.push((id.to_string(), is_refresh, res.clone()));
            res
        }
        fn is_cached(&mut self, _url: &str) -> bool { self.cached }
        fn check_url(&mut self, _url: &str) -> bool { self.available }
        fn reset_random_next_music_info(&mut self) { self.reset_random_calls += 1; }
        fn log_info(&mut self, message: &str) { self.logs.push(message.to_string()); }
        fn log_warn(&mut self, message: &str) { self.warns.push(message.to_string()); }
    }

    #[derive(Default)]
    struct PreloadScriptedPlatform {
        inner: PreloadFake,
        responses: std::collections::VecDeque<Option<String>>,
    }
    impl PreloadNextPlatform for PreloadScriptedPlatform {
        fn current_music_id(&self) -> String { self.inner.music_id.clone() }
        fn get_next_play_music_info(&mut self) -> Option<String> { self.inner.next_info.clone() }
        fn get_music_url(&mut self, id: &str, is_refresh: bool) -> Option<String> {
            let res = self.responses.pop_front().flatten();
            self.inner.urls.push((id.to_string(), is_refresh, res.clone()));
            res
        }
        fn is_cached(&mut self, url: &str) -> bool { self.inner.is_cached(url) }
        fn check_url(&mut self, url: &str) -> bool { self.inner.check_url(url) }
        fn reset_random_next_music_info(&mut self) { self.inner.reset_random_next_music_info(); }
        fn log_info(&mut self, m: &str) { self.inner.log_info(m); }
        fn log_warn(&mut self, m: &str) { self.inner.log_warn(m); }
    }

    #[test]
    fn preload_progress_gates_and_loading_guard() {
        let mut c = PreloadNextController::new();
        let mut p = PreloadFake::default();
        assert_eq!(c.start_preload(&mut p, 2.9), PreloadOutcome::SkippedProgressGate);
        assert_eq!(c.start_preload(&mut p, 3.0), PreloadOutcome::Started);
        // loading 在同步流程结束时恢复；先从 progress 基准验证 setProgress 门卫
        p.music_id.clear();
        assert!(!c.on_set_progress(&p, 50.0));
        p.music_id = "m".into();
        assert!(c.on_set_progress(&p, 50.0));
        assert_eq!(c.start_preload(&mut p, 52.9), PreloadOutcome::SkippedProgressGate);
    }

    #[test]
    fn preload_empty_url_finishes_without_check_or_refresh() {
        let mut c = PreloadNextController::new();
        let mut p = PreloadScriptedPlatform { inner: PreloadFake { next_info: Some("next1".into()), ..Default::default() }, responses: [None].into() };
        assert_eq!(c.start_preload(&mut p, 10.0), PreloadOutcome::Started);
        assert_eq!(c.info(), Some("next1"));
        assert!(!c.is_loading());
        assert_eq!(p.inner.urls.len(), 1);
        assert!(!p.inner.urls[0].1);
        assert!(p.inner.logs.contains(&"preload next music url".to_string()));
    }

    #[test]
    fn preload_refreshes_when_uncached_and_unavailable() {
        let mut c = PreloadNextController::new();
        let mut p = PreloadScriptedPlatform {
            inner: PreloadFake { next_info: Some("n1".into()), cached: false, available: false, ..Default::default() },
            responses: [Some("http://a.mp3".into()), Some("http://b.mp3".into())].into(),
        };
        assert_eq!(c.start_preload(&mut p, 5.0), PreloadOutcome::Started);
        assert_eq!(p.inner.urls.len(), 2);
        assert!(!p.inner.urls[0].1);
        assert!(p.inner.urls[1].1);
        assert!(p.inner.logs.contains(&"preload url: http://a.mp3".to_string()));
        assert!(p.inner.logs.contains(&"preload url refresh: http://b.mp3".to_string()));
        assert!(!c.is_loading());
    }

    #[test]
    fn preload_skips_refresh_when_cached_or_available() {
        for (cached, avail) in [(true, false), (false, true)] {
            let mut c = PreloadNextController::new();
            let mut p = PreloadScriptedPlatform {
                inner: PreloadFake { next_info: Some("n".into()), cached, available: avail, ..Default::default() },
                responses: [Some("u".into())].into(),
            };
            let _ = c.start_preload(&mut p, 5.0);
            assert_eq!(p.inner.urls.len(), 1);
        }
    }

    #[test]
    fn preload_music_toggle_resets_and_config_update_rules() {
        let mut c = PreloadNextController::new();
        let mut p = PreloadScriptedPlatform {
            inner: PreloadFake { next_info: Some("n".into()), cached: true, ..Default::default() },
            responses: [Some("u".into())].into(),
        };
        c.on_set_progress(&p.inner, 20.0);
        let _ = c.start_preload(&mut p, 20.0);
        assert_eq!(c.info(), Some("n"));
        c.on_music_toggled();
        assert_eq!(c.info(), None);
        assert_eq!(c.preload_seq(), 1);
        assert_eq!(c.pre_progress(), 0.0);

        // 无 info 时 configUpdated 不重置 random
        assert!(!c.on_config_updated(&mut p, true, 7.0));
        assert_eq!(p.inner.reset_random_calls, 0);

        // 有 info 且非 temp：重置 random + reset preload + 基准进度设 nowPlayTime
        p.inner.next_info = Some("n2".into());
        p.responses.push_back(Some("u2".into()));
        let _ = c.start_preload(&mut p, 5.0);
        assert_eq!(c.info(), Some("n2"));
        assert!(c.on_config_updated(&mut p, true, 33.0));
        assert_eq!(p.inner.reset_random_calls, 1);
        assert_eq!(c.info(), None);
        assert_eq!(c.pre_progress(), 33.0);

        // temp 预加载 info 不触发
        p.inner.next_info = Some("n3".into());
        p.responses.push_back(Some("u3".into()));
        let _ = c.start_preload(&mut p, 40.0);
        c.set_info_temp_play(true);
        assert!(!c.on_config_updated(&mut p, true, 50.0));
        // 未包含 togglePlayMethod 不触发
        assert!(!c.on_config_updated(&mut p, false, 50.0));
    }

    #[test]
    fn preload_async_begin_fill_complete_and_config_rules() {
        let mut c = PreloadNextController::new();
        assert_eq!(c.begin_preload(2.9), PreloadBegin::SkippedProgressGate);
        assert_eq!(c.begin_preload(3.0), PreloadBegin::NeedNext { seq: 0 });
        assert_eq!(c.begin_preload(10.0), PreloadBegin::SkippedLoading);
        // 过期/不匹配代次丢弃，不污染 info
        assert!(!c.set_pending_info(9, Some("next"), false));
        assert!(!c.has_info());
        assert!(c.set_pending_info(0, Some("next"), false));
        assert_eq!(c.info(), Some("next"));
        assert!(!c.info_is_temp_play());
        // 重复 complete 只结束当前一次；切换曲目使 seq 变化后旧 complete 无效
        c.complete_preload(0);
        assert!(!c.is_loading());
        c.on_music_toggled();
        assert_eq!(c.preload_seq(), 1);
        assert!(!c.has_info());
        // 下一首为空：结束 loading 且 info 保持空
        assert_eq!(c.begin_preload(5.0), PreloadBegin::NeedNext { seq: 1 });
        assert!(!c.set_pending_info(1, None, false));
        assert!(!c.is_loading());
        assert!(!c.has_info());
        // configUpdated：临时播放 info 不重置；非临时命中后重置并写入基准进度
        assert_eq!(c.begin_preload(6.0), PreloadBegin::NeedNext { seq: 1 });
        assert!(c.set_pending_info(1, Some("n2"), true));
        assert!(!c.on_toggle_method_config_updated(true, 42.0));
        assert_eq!(c.info(), Some("n2"));
        c.complete_preload(1);
        assert_eq!(c.begin_preload(7.0), PreloadBegin::NeedNext { seq: 1 });
        assert!(c.set_pending_info(1, Some("n3"), false));
        assert!(c.on_toggle_method_config_updated(true, 55.0));
        assert_eq!(c.info(), None);
        assert_eq!(c.pre_progress(), 55.0);
        assert_eq!(c.preload_seq(), 2);
    }

    #[test]
    fn preload_progress_changed_window() {
        let mut c = PreloadNextController::new();
        let mut p = PreloadScriptedPlatform {
            inner: PreloadFake { next_info: Some("n".into()), cached: true, ..Default::default() },
            responses: [Some("u".into())].into(),
        };
        assert!(c.on_play_progress_changed(&mut p, 10.0, 9.9).is_none());
        assert!(c.on_play_progress_changed(&mut p, 100.0, 80.0).is_none());
        // 初始 preProgress=0，95s 距上次基准 >=3s 直接开始预加载
        assert_eq!(c.on_play_progress_changed(&mut p, 100.0, 95.0), Some(PreloadOutcome::Started));
        assert_eq!(c.info(), Some("n"));
        // 已有 info 后不再触发
        assert!(c.on_play_progress_changed(&mut p, 100.0, 96.0).is_none());
        assert!(c.on_play_progress_changed(&mut p, 100.0, 99.0).is_none());
    }
}
