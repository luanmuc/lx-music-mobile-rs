//! 发送给 Android Media3 薄层的队列 JSON 构造（纯 Rust、可跨平台单测）。

use serde_json::{Map, Value};

/// 原版 `src/config/index.ts defaultUrl`：`Silence02s.mp3` 2 秒静音占位轨。
/// Android 端打包到 assets/resources/medias/Silence02s.mp3，由 Media3 DefaultDataSource(AssetDataSource) 读取。
pub const DEFAULT_SILENCE_URL: &str = "asset:///resources/medias/Silence02s.mp3";

/// 对应 `String(Math.random())`：`buildTracks` 每轨用独立随机 token 生成唯一轨道 id。
pub fn math_random_token() -> String {
    let mut bytes = [0u8; 8];
    let value = if getrandom::getrandom(&mut bytes).is_ok() {
        u64::from_le_bytes(bytes) % 1_000_000_000_000_000u64
    } else {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64 % 1_000_000_000_000_000u64)
            .unwrap_or(0)
    };
    format!("0.{value:015}")
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Media3Track {
    pub id: String,
    pub url: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub artwork: String,
    pub duration: i64,
    /// 蓝牙全歌词：仅在开启 `player.isShowBluetoothFullLyric` 且当前曲匹配时填充。
    pub lyric: String,
    /// 通知栏艺术家行后缀：音质标签（如 `FLAC` / `FLAC · 低码率`）。
    pub quality: String,
    /// 通知栏艺术家行后缀：实际音源名/片段标记（如 `树音`）。
    pub sub_source: String,
    /// 原版 buildTracks `musicId`（与带随机 token 的轨道 id 分离，用于蓝牙全歌词匹配）。
    pub music_id: String,
    /// 原版 buildTracks `userAgent`（仅 URL 轨携带）。
    pub user_agent: String,
}

impl Media3Track {
    pub fn from_music_info(music: &Value) -> Option<Self> {
        let id = music.get("id").map(|v| match v {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            _ => String::new(),
        }).unwrap_or_default();
        let url = music
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if url.is_empty() {
            return None;
        }
        let artist = match music.get("singer") {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(|v| v.as_str())
                .collect::<Vec<_>>()
                .join(" / "),
            Some(Value::String(s)) => s.clone(),
            _ => String::new(),
        };
        let duration = music
            .get("interval")
            .or_else(|| music.get("duration"))
            .and_then(Value::as_f64)
            .map(|sec| {
                // 原版 interval 单位为秒，也可能已是毫秒（下载项）；大于 10000 视为毫秒。
                if sec > 10_000.0 { sec as i64 } else { (sec * 1000.0).round() as i64 }
            })
            .unwrap_or(0);
        Some(Self {
            id,
            url,
            title: music.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
            artist,
            album: music.get("albumName").and_then(Value::as_str).unwrap_or("").to_string(),
            artwork: music.get("pic").and_then(Value::as_str).unwrap_or("").to_string(),
            duration,
            lyric: String::new(),
            quality: String::new(),
            sub_source: String::new(),
            music_id: String::new(),
            user_agent: String::new(),
        })
    }

    /// 把 `core::player::plugin_track::build_tracks` 生成的 B27 Track JSON 转为 Media3 下发结构。
    pub fn from_build_track(track: &Value) -> Option<Self> {
        let id = track.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        let url = track.get("url").and_then(Value::as_str).unwrap_or("").to_string();
        if id.is_empty() || url.is_empty() {
            return None;
        }
        let duration = track
            .get("duration")
            .and_then(Value::as_f64)
            .map(|sec| (sec * 1000.0).round() as i64)
            .unwrap_or(0);
        Some(Self {
            id,
            url,
            title: track.get("title").and_then(Value::as_str).unwrap_or("").to_string(),
            artist: track.get("artist").and_then(Value::as_str).unwrap_or("").to_string(),
            album: track.get("album").and_then(Value::as_str).unwrap_or("").to_string(),
            artwork: track.get("artwork").and_then(Value::as_str).unwrap_or("").to_string(),
            duration,
            lyric: track.get("lyric").and_then(Value::as_str).unwrap_or("").to_string(),
            quality: track.get("quality").and_then(Value::as_str).unwrap_or("").to_string(),
            sub_source: track.get("subSource").and_then(Value::as_str).unwrap_or("").to_string(),
            music_id: track.get("musicId").and_then(Value::as_str).unwrap_or("").to_string(),
            user_agent: track.get("userAgent").and_then(Value::as_str).unwrap_or("").to_string(),
        })
    }
}

/// 对应原版 `buildTracks` 的封面条件：
/// `isShowNotificationImage && pic && /^(https?:\/\/.+|\/.+)/.test(pic)`，不满足时返回空串（不出 artwork）。
pub fn notification_artwork(pic: &str, show_notification_image: bool) -> String {
    if !show_notification_image || pic.is_empty() {
        return String::new();
    }
    let valid = pic
        .strip_prefix("http://")
        .map(|rest| !rest.is_empty())
        .or_else(|| pic.strip_prefix("https://").map(|rest| !rest.is_empty()))
        .or_else(|| pic.strip_prefix('/').map(|rest| !rest.is_empty()))
        .unwrap_or(false);
    if valid {
        pic.to_string()
    } else {
        String::new()
    }
}

/// 与原版 `buildTracks` 相同的过滤规则：仅生成带非空 URL 的曲目；
/// 通知栏封面按 `player.isShowNotificationImage` 与 URL 形态过滤。
pub fn build_queue_json(tracks: &[Media3Track], show_notification_image: bool) -> String {
    let items: Vec<Value> = tracks
        .iter()
        .filter(|t| !t.url.is_empty())
        .map(|t| {
            let mut obj = Map::new();
            obj.insert("id".into(), Value::String(t.id.clone()));
            obj.insert("url".into(), Value::String(t.url.clone()));
            obj.insert("title".into(), Value::String(t.title.clone()));
            obj.insert("artist".into(), Value::String(t.artist.clone()));
            obj.insert("album".into(), Value::String(t.album.clone()));
            obj.insert("artwork".into(), Value::String(notification_artwork(&t.artwork, show_notification_image)));
            obj.insert("duration".into(), Value::from(t.duration));
            obj.insert("lyric".into(), Value::String(t.lyric.clone()));
            obj.insert("quality".into(), Value::String(t.quality.clone()));
            obj.insert("subSource".into(), Value::String(t.sub_source.clone()));
            if !t.music_id.is_empty() {
                obj.insert("musicId".into(), Value::String(t.music_id.clone()));
            }
            if !t.user_agent.is_empty() {
                obj.insert("userAgent".into(), Value::String(t.user_agent.clone()));
            }
            Value::Object(obj)
        })
        .collect();
    Value::Array(items).to_string()
}

/// 去掉所有空 URL 曲目后把原队列索引收敛到实际轨道下标。
pub fn map_playable_index(tracks: &[Media3Track], original_index: usize) -> (usize, usize) {
    let total = tracks.iter().filter(|t| !t.url.is_empty()).count();
    if total == 0 {
        return (0, 0);
    }
    let mut playable_before_or_at = 0usize;
    for (i, t) in tracks.iter().enumerate() {
        if t.url.is_empty() {
            continue;
        }
        if i <= original_index {
            playable_before_or_at += 1;
        }
    }
    let index = playable_before_or_at.saturating_sub(1).min(total - 1);
    (index, total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn builds_queue_and_seconds_milliseconds() {
        let tracks = vec![
            Media3Track::from_music_info(&json!({"id": "1", "url": "https://a/1.mp3", "name": "晴天", "singer": ["周杰伦"], "interval": 269.4, "pic": "https://p"})).unwrap(),
            Media3Track::from_music_info(&json!({"id": "2", "url": "", "name": "占位"})).unwrap_or_default(),
        ];
        assert_eq!(tracks[0].duration, 269_400);
        let text = build_queue_json(&tracks, true);
        let parsed: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed.as_array().unwrap().len(), 1);
        assert_eq!(parsed[0]["artist"], json!("周杰伦"));
        assert_eq!(parsed[0]["artwork"], json!("https://p"));
        assert_eq!(parsed[0]["lyric"], json!(""));
        assert_eq!(parsed[0]["quality"], json!(""));
        assert_eq!(parsed[0]["subSource"], json!(""));
        let mut tagged = tracks.clone();
        tagged[0].lyric = "[00:00]歌词".into();
        tagged[0].quality = "FLAC".into();
        tagged[0].sub_source = "树音".into();
        let parsed: Value = serde_json::from_str(&build_queue_json(&tagged, true)).unwrap();
        assert_eq!(parsed[0]["lyric"], json!("[00:00]歌词"));
        assert_eq!(parsed[0]["quality"], json!("FLAC"));
        assert_eq!(parsed[0]["subSource"], json!("树音"));
        let hidden = build_queue_json(&tracks, false);
        let hidden: Value = serde_json::from_str(&hidden).unwrap();
        assert_eq!(hidden[0]["artwork"], json!(""));
        assert!(Media3Track::from_music_info(&json!({"id": "3", "url": ""})).is_none());
    }

    #[test]
    fn notification_artwork_follows_b27_regex_and_setting() {
        assert_eq!(notification_artwork("https://x/a.jpg", true), "https://x/a.jpg");
        assert_eq!(notification_artwork("http://x/a.jpg", true), "http://x/a.jpg");
        assert_eq!(notification_artwork("/storage/a.jpg", true), "/storage/a.jpg");
        assert_eq!(notification_artwork("https://x/a.jpg", false), "");
        assert_eq!(notification_artwork("", true), "");
        assert_eq!(notification_artwork("/", true), "");
        assert_eq!(notification_artwork("https://", true), "");
        assert_eq!(notification_artwork("http://", true), "");
        assert_eq!(notification_artwork("data:image/png;base64,AAAA", true), "");
        assert_eq!(notification_artwork("file:///a.jpg", true), "");
        assert_eq!(notification_artwork("relative/a.jpg", true), "");
    }

    #[test]
    fn dual_track_queue_from_build_tracks_keeps_default_placeholder() {
        use crate::core::player::plugin_track::{build_tracks, TrackBuildContext, DEFAULT_USER_AGENT};
        let ctx = TrackBuildContext {
            show_notification_image: true,
            show_bluetooth_full_lyric: false,
            current_music_id: "kw_1".into(),
            current_music_lrc: None,
            play_quality: Some("flac".into()),
            play_low_bitrate: false,
            low_bitrate_label: "低码率".into(),
            play_source: None,
            default_url: DEFAULT_SILENCE_URL.into(),
        };
        let music = json!({
            "id": "kw_1", "name": "晴天", "singer": "周杰伦", "source": "kw",
            "meta": {"albumName": "叶惠美", "picUrl": "https://img/a.jpg"}
        });
        let built = build_tracks(&ctx, &music, Some("https://cdn/1.mp3"), None, "t1", "t2");
        assert_eq!(built.len(), 2);
        let tracks: Vec<Media3Track> = built.iter().filter_map(Media3Track::from_build_track).collect();
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].url, "https://cdn/1.mp3");
        assert_eq!(tracks[1].url, DEFAULT_SILENCE_URL);
        assert_eq!(tracks[0].id, "kw_1__//t1__//https://cdn/1.mp3");
        assert_eq!(tracks[1].id, "kw_1__//t2__//default");
        assert_eq!(tracks[0].music_id, "kw_1");
        assert_eq!(tracks[1].music_id, "kw_1");
        assert_eq!(tracks[0].user_agent, DEFAULT_USER_AGENT);
        assert_eq!(tracks[1].user_agent, "");
        assert_eq!(tracks[0].quality, "FLAC");
        assert_eq!(tracks[0].duration, 0);
        let parsed: Value = serde_json::from_str(&build_queue_json(&tracks, true)).unwrap();
        let arr = parsed.as_array().unwrap();
        assert_eq!(arr.len(), 2);
        assert_eq!(arr[0]["userAgent"], json!(DEFAULT_USER_AGENT));
        assert!(arr[1].get("userAgent").is_none());
        assert_eq!(arr[1]["url"], json!(DEFAULT_SILENCE_URL));
        assert!(crate::core::player::plugin_track::is_temp_track(arr[1]["id"].as_str().unwrap()));
    }

    #[test]
    fn random_math_token_has_math_random_shape() {
        let a = math_random_token();
        let b = math_random_token();
        assert!(a.starts_with("0."));
        assert_eq!(a.len(), 17);
        assert!(a[2..].chars().all(|c| c.is_ascii_digit()));
        assert_ne!(a, b);
    }

    #[test]
    fn maps_playable_index_when_empty_tracks_filtered() {
        let tracks = vec![
            Media3Track { url: "a".into(), ..Default::default() },
            Media3Track { url: "".into(), ..Default::default() },
            Media3Track { url: "c".into(), ..Default::default() },
        ];
        assert_eq!(map_playable_index(&tracks, 0), (0, 2));
        assert_eq!(map_playable_index(&tracks, 1), (0, 2));
        assert_eq!(map_playable_index(&tracks, 2), (1, 2));
        assert_eq!(map_playable_index(&tracks, 99), (1, 2));
        assert_eq!(map_playable_index(&[], 0), (0, 0));
    }
}
