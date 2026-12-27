//! 对应原 `src/store/player/{state,action}.ts`：
//! 播放器展示/控制状态（播放索引、当前歌曲、歌词展示信息、播放状态、音量/倍速、音质/来源、
//! 已播放列表、稍后播放列表、播放进度、加载失败封面等）与状态动作。

use serde_json::{json, Map, Value};

use crate::utils::common::{arr_push, arr_unshift, format_play_time2};
use crate::utils::js::js_truthy;

const MUSIC_INFO_KEYS: [&str; 10] = [
    "id", "pic", "lrc", "tlrc", "rlrc", "lxlrc", "rawlrc", "name", "singer", "album",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayInfo {
    pub play_index: i64,
    pub player_list_id: Option<String>,
    pub player_play_index: i64,
}

impl Default for PlayInfo {
    fn default() -> Self {
        Self {
            play_index: -1,
            player_list_id: None,
            player_play_index: -1,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlayMusicInfo {
    pub list_id: Option<String>,
    pub music_info: Option<Value>,
    pub is_temp_play: bool,
}

impl Default for PlayMusicInfo {
    fn default() -> Self {
        Self {
            list_id: None,
            music_info: None,
            is_temp_play: false,
        }
    }
}

impl PlayMusicInfo {
    pub fn to_json(&self) -> Value {
        json!({
            "listId": self.list_id,
            "musicInfo": self.music_info.clone().unwrap_or(Value::Null),
            "isTempPlay": self.is_temp_play,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlayProgress {
    pub now_play_time: f64,
    pub max_play_time: f64,
    pub progress: f64,
    pub now_play_time_str: String,
    pub max_play_time_str: String,
}

impl Default for PlayProgress {
    fn default() -> Self {
        Self {
            now_play_time: 0.0,
            max_play_time: 0.0,
            progress: 0.0,
            now_play_time_str: "00:00".to_string(),
            max_play_time_str: "00:00".to_string(),
        }
    }
}

impl PlayProgress {
    pub fn to_json(&self) -> Value {
        json!({
            "nowPlayTime": self.now_play_time,
            "maxPlayTime": self.max_play_time,
            "progress": self.progress,
            "nowPlayTimeStr": self.now_play_time_str,
            "maxPlayTimeStr": self.max_play_time_str,
        })
    }
}

fn default_music_info() -> Map<String, Value> {
    let mut map = Map::new();
    for key in ["id", "pic", "lrc", "tlrc", "rlrc", "lxlrc", "rawlrc"] {
        map.insert(key.to_string(), Value::Null);
    }
    for key in ["name", "singer", "album"] {
        map.insert(key.to_string(), Value::String(String::new()));
    }
    map
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlayerState {
    pub play_info: PlayInfo,
    pub play_music_info: PlayMusicInfo,
    /// 当前歌曲的展示信息（`id/pic/lrc/tlrc/rlrc/lxlrc/rawlrc/name/singer/album`）。
    pub music_info: Map<String, Value>,
    pub is_play: bool,
    pub volume: f64,
    pub play_rate: f64,
    pub status_text: String,
    /// 当前播放歌曲实际音质（'' 表示未知/本地/下载）。
    pub play_quality: String,
    /// 低码率交付标记。
    pub play_low_bitrate: bool,
    /// 实际交付子源信息（null 或 `{id,name,platform?,fragment?,lowBitrate?,qualityConfidence?}`）。
    pub play_source: Option<Value>,
    pub played_list: Vec<Value>,
    pub temp_play_list: Vec<Value>,
    pub load_error_pic_url: String,
    pub progress: PlayProgress,
    pub last_lyric: Option<String>,
}

impl Default for PlayerState {
    fn default() -> Self {
        Self::new()
    }
}

impl PlayerState {
    pub fn new() -> Self {
        Self {
            play_info: PlayInfo::default(),
            play_music_info: PlayMusicInfo::default(),
            music_info: default_music_info(),
            is_play: false,
            volume: 1.0,
            play_rate: 1.0,
            status_text: String::new(),
            play_quality: String::new(),
            play_low_bitrate: false,
            play_source: None,
            played_list: Vec::new(),
            temp_play_list: Vec::new(),
            load_error_pic_url: String::new(),
            progress: PlayProgress::default(),
            last_lyric: None,
        }
    }

    pub fn play_info_json(&self) -> Value {
        json!({
            "playIndex": self.play_info.play_index,
            "playerListId": self.play_info.player_list_id,
            "playerPlayIndex": self.play_info.player_play_index,
        })
    }

    pub fn music_info_json(&self) -> Value {
        Value::Object(self.music_info.clone())
    }

    /// 与 `playerState` 对象结构一致的 JSON 快照（事件 payload 也复用这些子结构）。
    pub fn snapshot(&self) -> Value {
        json!({
            "playInfo": self.play_info_json(),
            "playMusicInfo": self.play_music_info.to_json(),
            "musicInfo": self.music_info_json(),
            "isPlay": self.is_play,
            "volume": self.volume,
            "playRate": self.play_rate,
            "statusText": self.status_text,
            "playQuality": self.play_quality,
            "playLowBitrate": self.play_low_bitrate,
            "playSource": self.play_source.clone().unwrap_or(Value::Null),
            "playedList": self.played_list,
            "tempPlayList": self.temp_play_list,
            "loadErrorPicUrl": self.load_error_pic_url,
            "progress": self.progress.to_json(),
            "lastLyric": self.last_lyric,
        })
    }
}

fn loose_eq(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a, b) {
        (None, None) => true,
        (None, Some(Value::Null)) | (Some(Value::Null), None) => true,
        (Some(x), Some(y)) if x == y => true,
        (Some(Value::Number(n)), Some(Value::String(s)))
        | (Some(Value::String(s)), Some(Value::Number(n))) => {
            let num = n.to_string();
            *s == num || s.parse::<f64>().ok() == n.as_f64()
        }
        _ => false,
    }
}

fn splice_remove(list: &mut Vec<Value>, index: isize) {
    if list.is_empty() {
        return;
    }
    let mut idx = index;
    if idx < 0 {
        idx = list.len() as isize + idx;
        if idx < 0 {
            idx = 0;
        }
    }
    if (idx as usize) < list.len() {
        list.remove(idx as usize);
    }
}

fn progress_fraction(current: f64, total: f64) -> f64 {
    if total != 0.0 && !total.is_nan() {
        current / total
    } else {
        0.0
    }
}

/// 对应 `store/player/action.ts` 默认导出（全局 `state_event` 由 Rust 调用层/状态读取承接）。
pub struct PlayerActions;

impl PlayerActions {
    pub fn update_play_index(state: &mut PlayerState, play_index: i64, player_play_index: i64) {
        state.play_info.play_index = play_index;
        state.play_info.player_play_index = player_play_index;
    }

    pub fn set_play_list_id(state: &mut PlayerState, player_list_id: Option<String>) {
        state.play_info.player_list_id = player_list_id;
    }

    pub fn set_play_music_info(
        state: &mut PlayerState,
        list_id: Option<String>,
        music_info: Option<Value>,
        is_temp_play: bool,
    ) {
        state.play_music_info = PlayMusicInfo {
            list_id,
            music_info,
            is_temp_play,
        };
    }

    pub fn set_play_quality(state: &mut PlayerState, play_quality: String) {
        state.play_quality = play_quality;
    }

    pub fn set_play_low_bitrate(state: &mut PlayerState, play_low_bitrate: bool) -> bool {
        if state.play_low_bitrate == play_low_bitrate {
            return false;
        }
        state.play_low_bitrate = play_low_bitrate;
        true
    }

    pub fn set_play_source(state: &mut PlayerState, source: Option<Value>) {
        state.play_source = source.filter(|v| !v.is_null());
    }

    /// 只覆盖 patch 中出现的已知键（undefined/缺失键保持原值；显式 null 会写入）。
    pub fn set_music_info(state: &mut PlayerState, patch: &Map<String, Value>) {
        for key in MUSIC_INFO_KEYS {
            if let Some(val) = patch.get(key) {
                state.music_info.insert(key.to_string(), val.clone());
            }
        }
    }

    pub fn set_is_play(state: &mut PlayerState, is_play: bool) {
        state.is_play = is_play;
    }

    pub fn set_status_text(state: &mut PlayerState, status_text: String) {
        state.status_text = status_text;
    }

    pub fn set_now_play_time(state: &mut PlayerState, time: f64) {
        state.progress.now_play_time = time;
        state.progress.now_play_time_str = format_play_time2(time);
        state.progress.progress = progress_fraction(time, state.progress.max_play_time);
    }

    pub fn set_max_play_time(state: &mut PlayerState, time: f64) {
        state.progress.max_play_time = time;
        state.progress.max_play_time_str = format_play_time2(time);
        state.progress.progress = progress_fraction(state.progress.now_play_time, time);
    }

    pub fn set_progress(state: &mut PlayerState, current_time: f64, total_time: f64) {
        state.progress.now_play_time = current_time;
        state.progress.now_play_time_str = format_play_time2(current_time);
        state.progress.max_play_time = total_time;
        state.progress.max_play_time_str = format_play_time2(total_time);
        state.progress.progress = progress_fraction(current_time, total_time);
    }

    pub fn add_played_list(state: &mut PlayerState, info: &Value) -> bool {
        let new_id = info.get("musicInfo").and_then(|m| m.get("id"));
        if state.played_list.iter().any(|m| {
            loose_eq(
                m.get("musicInfo").and_then(|mi| mi.get("id")),
                new_id,
            )
        }) {
            return false;
        }
        state.played_list.push(info.clone());
        true
    }

    pub fn remove_played_list(state: &mut PlayerState, index: isize) {
        splice_remove(&mut state.played_list, index);
    }

    pub fn clear_played_list(state: &mut PlayerState) {
        state.played_list = Vec::new();
    }

    /// `isTop` 真值项按原顺序插到最前（`arrUnshift`），其余按原顺序追加到末尾。
    pub fn add_temp_play_list(state: &mut PlayerState, list: &[Value]) {
        let mut top: Vec<Value> = Vec::new();
        let mut bottom: Vec<Value> = Vec::new();
        for item in list {
            let is_top = item.get("isTop").map(js_truthy).unwrap_or(false);
            let mapped = json!({
                "musicInfo": item.get("musicInfo").cloned().unwrap_or(Value::Null),
                "listId": item.get("listId").cloned().unwrap_or(Value::Null),
                "isTempPlay": true,
            });
            if is_top {
                top.push(mapped);
            } else {
                bottom.push(mapped);
            }
        }
        if !top.is_empty() {
            arr_unshift(&mut state.temp_play_list, &top);
        }
        if !bottom.is_empty() {
            arr_push(&mut state.temp_play_list, &bottom);
        }
    }

    pub fn remove_temp_play_list(state: &mut PlayerState, index: isize) {
        splice_remove(&mut state.temp_play_list, index);
    }

    pub fn clear_temp_play_list(state: &mut PlayerState) {
        state.temp_play_list = Vec::new();
    }

    pub fn set_load_error_pic_url(state: &mut PlayerState, url: String) {
        state.load_error_pic_url = url;
    }

    pub fn set_last_lyric(state: &mut PlayerState, lrc: Option<String>) {
        state.last_lyric = lrc;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_state_matches_baseline_shape() {
        let state = PlayerState::new();
        assert_eq!(state.play_info, PlayInfo::default());
        assert_eq!(state.play_music_info.list_id, None);
        assert_eq!(state.play_music_info.music_info, None);
        assert!(!state.play_music_info.is_temp_play);
        assert_eq!(state.music_info["id"], Value::Null);
        assert_eq!(state.music_info["name"], json!(""));
        assert_eq!(state.music_info.len(), 10);
        assert!(!state.is_play);
        assert_eq!(state.volume, 1.0);
        assert_eq!(state.play_rate, 1.0);
        assert_eq!(state.play_low_bitrate, false);
        assert_eq!(state.play_source, None);
        assert_eq!(state.progress, PlayProgress::default());
        let snap = state.snapshot();
        assert_eq!(snap["playInfo"]["playIndex"], json!(-1));
        assert_eq!(snap["playMusicInfo"]["listId"], Value::Null);
        assert_eq!(snap["playSource"], Value::Null);
        assert_eq!(snap["lastLyric"], Value::Null);
    }

    #[test]
    fn action_updates_play_info_music_info_and_flags() {
        let mut s = PlayerState::new();
        PlayerActions::update_play_index(&mut s, 3, 2);
        PlayerActions::set_play_list_id(&mut s, Some("default".into()));
        assert_eq!(s.play_info.play_index, 3);
        assert_eq!(s.play_info.player_play_index, 2);
        assert_eq!(s.play_info.player_list_id.as_deref(), Some("default"));
        PlayerActions::set_play_music_info(&mut s, Some("love".into()), Some(json!({"id": 1})), true);
        assert_eq!(s.play_music_info.list_id.as_deref(), Some("love"));
        assert_eq!(s.play_music_info.music_info, Some(json!({"id": 1})));
        assert!(s.play_music_info.is_temp_play);

        let mut patch = Map::new();
        patch.insert("name".into(), json!("晴天"));
        patch.insert("lrc".into(), Value::Null);
        patch.insert("unknown".into(), json!("x"));
        PlayerActions::set_music_info(&mut s, &patch);
        assert_eq!(s.music_info["name"], json!("晴天"));
        assert_eq!(s.music_info["lrc"], Value::Null);
        assert_eq!(s.music_info["singer"], json!(""));
        assert!(s.music_info.get("unknown").is_none());

        PlayerActions::set_play_quality(&mut s, "flac".into());
        assert_eq!(s.play_quality, "flac");
        PlayerActions::set_play_low_bitrate(&mut s, true);
        assert!(PlayerActions::set_play_low_bitrate(&mut s, true) == false);
        assert!(s.play_low_bitrate);
        PlayerActions::set_play_source(&mut s, Some(json!({"id": "a", "name": "甲"})));
        assert_eq!(s.play_source, Some(json!({"id": "a", "name": "甲"})));
        PlayerActions::set_play_source(&mut s, Some(Value::Null));
        assert_eq!(s.play_source, None);
        PlayerActions::set_is_play(&mut s, true);
        PlayerActions::set_status_text(&mut s, "播放中".into());
        assert!(s.is_play);
        assert_eq!(s.status_text, "播放中");
        PlayerActions::set_load_error_pic_url(&mut s, "file://err".into());
        PlayerActions::set_last_lyric(&mut s, Some("词".into()));
        assert_eq!(s.load_error_pic_url, "file://err");
        assert_eq!(s.last_lyric.as_deref(), Some("词"));
        PlayerActions::set_last_lyric(&mut s, None);
        assert_eq!(s.last_lyric, None);
    }

    #[test]
    fn progress_actions_format_time_and_guard_zero_total() {
        let mut s = PlayerState::new();
        PlayerActions::set_progress(&mut s, 61.2, 0.0);
        assert_eq!(s.progress.now_play_time, 61.2);
        assert_eq!(s.progress.now_play_time_str, "01:01");
        assert_eq!(s.progress.max_play_time_str, "00:00");
        assert_eq!(s.progress.progress, 0.0);
        PlayerActions::set_max_play_time(&mut s, 120.0);
        assert_eq!(s.progress.max_play_time_str, "02:00");
        assert!((s.progress.progress - 61.2 / 120.0).abs() < 1e-12);
        PlayerActions::set_now_play_time(&mut s, 30.0);
        assert_eq!(s.progress.now_play_time_str, "00:30");
        assert!((s.progress.progress - 0.25).abs() < 1e-12);
        PlayerActions::set_max_play_time(&mut s, 0.0);
        assert_eq!(s.progress.progress, 0.0);
    }

    #[test]
    fn played_and_temp_play_list_actions_follow_push_unshift_splice_semantics() {
        let mut s = PlayerState::new();
        let item = |id: &str, list_id: &str| {
            json!({"musicInfo": {"id": id}, "listId": list_id, "isTempPlay": false})
        };
        assert!(PlayerActions::add_played_list(&mut s, &item("1", "default")));
        assert!(!PlayerActions::add_played_list(&mut s, &item("1", "other")));
        assert!(PlayerActions::add_played_list(&mut s, &item("2", "default")));
        assert_eq!(s.played_list.len(), 2);
        PlayerActions::remove_played_list(&mut s, -1);
        assert_eq!(s.played_list.len(), 1);
        assert_eq!(s.played_list[0]["musicInfo"]["id"], json!("1"));
        PlayerActions::clear_played_list(&mut s);
        assert!(s.played_list.is_empty());

        PlayerActions::add_temp_play_list(
            &mut s,
            &[
                json!({"musicInfo": {"id": "a"}, "listId": "default", "isTop": false}),
                json!({"musicInfo": {"id": "t1"}, "listId": "love", "isTop": true}),
                json!({"musicInfo": {"id": "b"}, "listId": "default"}),
                json!({"musicInfo": {"id": "t2"}, "listId": "love", "isTop": 1}),
            ],
        );
        let ids: Vec<&str> = s
            .temp_play_list
            .iter()
            .map(|i| i["musicInfo"]["id"].as_str().unwrap())
            .collect();
        // arrUnshift 保留 top 内部顺序且整体位于原列表前
        assert_eq!(ids, vec!["t1", "t2", "a", "b"]);
        assert!(s.temp_play_list.iter().all(|i| i["isTempPlay"] == true));
        PlayerActions::add_temp_play_list(
            &mut s,
            &[json!({"musicInfo": {"id": "c"}, "listId": "default", "isTop": true})],
        );
        assert_eq!(s.temp_play_list[0]["musicInfo"]["id"], json!("c"));
        PlayerActions::remove_temp_play_list(&mut s, 0);
        assert_eq!(s.temp_play_list.len(), 4);
        PlayerActions::clear_temp_play_list(&mut s);
        assert!(s.temp_play_list.is_empty());
    }
}
