//! 对应原版 `src/core/init/player/lyric.ts` 的 `updateRemoteLyric`、
//! `src/core/lyric.ts` 的 `handleSetLyric`（蓝牙全歌词）以及
//! `src/plugins/player/playList.ts` 中通知栏元数据的标题/歌手/歌词拼接规则。

use serde_json::{Map, Value};

use crate::core::player::plugin_track::{
    format_music_info, get_notification_quality_tag, get_notification_sub_source,
};
use crate::utils::js::js_truthy;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotificationSettings {
    pub show_notification_image: bool,
    pub show_notification_lyric: bool,
    pub show_bluetooth_lyric: bool,
    pub show_bluetooth_full_lyric: bool,
}

impl Default for NotificationSettings {
    fn default() -> Self {
        // 原版 defaultSetting.ts：通知栏图片/通知栏歌词默认开，蓝牙歌词/蓝牙全歌词默认关。
        Self {
            show_notification_image: true,
            show_notification_lyric: true,
            show_bluetooth_lyric: false,
            show_bluetooth_full_lyric: false,
        }
    }
}

impl NotificationSettings {
    pub fn from_setting(setting: &Map<String, Value>) -> Self {
        let get = |key: &str, default: bool| {
            setting
                .get(key)
                .map(js_truthy)
                .unwrap_or(default)
        };
        Self {
            show_notification_image: get("player.isShowNotificationImage", true),
            show_notification_lyric: get("player.isShowNotificationLyric", true),
            show_bluetooth_lyric: get("player.isShowBluetoothLyric", false),
            show_bluetooth_full_lyric: get("player.isShowBluetoothFullLyric", false),
        }
    }

    /// `isShowLyricInNotification = isShowBluetoothLyric || isShowNotificationLyric`
    pub fn show_lyric_in_notification(&self) -> bool {
        self.show_bluetooth_lyric || self.show_notification_lyric
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NotificationTitles {
    pub title: String,
    pub artist: String,
    pub album: String,
}

fn music_name(music: &Value) -> String {
    music
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn music_singer(music: &Value) -> String {
    match music.get("singer") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" / "),
        _ => String::new(),
    }
}

fn music_album(music: &Value) -> String {
    music
        .get("meta")
        .and_then(|m| m.get("albumName"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

/// `updateRemoteLyric(lrc?)`：`lrc == null` 或通知栏/蓝牙歌词均关闭时显示歌名；
/// 否则标题为当前歌词行，歌手为 `歌名 - 歌手`（无歌手时仅歌名）。
pub fn update_remote_lyric(
    lrc: Option<&str>,
    music: &Value,
    settings: &NotificationSettings,
) -> NotificationTitles {
    let name = music_name(music);
    let singer = music_singer(music);
    let album = music_album(music);
    match lrc {
        Some(line) if settings.show_lyric_in_notification() => NotificationTitles {
            title: line.to_string(),
            artist: if singer.is_empty() {
                name
            } else {
                format!("{name} - {singer}")
            },
            album,
        },
        _ => NotificationTitles { title: name, artist: singer, album },
    }
}

/// `buildTracks` / `buildNowPlayingMetadata` 的初始歌名/歌手：空值回落 `Unknow`。
pub fn display_name_artist(music: &Value) -> (String, String) {
    let info = format_music_info(music);
    (
        info.name.filter(|s| !s.is_empty()).unwrap_or_else(|| "Unknow".to_string()),
        info.singer.filter(|s| !s.is_empty()).unwrap_or_else(|| "Unknow".to_string()),
    )
}

/// `getCurrentFullLyric(targetId)`：仅开启蓝牙全歌词、目标 id 匹配且 lrc 非空时返回完整歌词。
pub fn full_lyric(
    show_bluetooth_full_lyric: bool,
    target_id: Option<&str>,
    current_music_id: &str,
    current_lrc: &str,
) -> Option<String> {
    if !show_bluetooth_full_lyric || current_lrc.is_empty() {
        return None;
    }
    match target_id {
        Some(id) if !id.is_empty() && id == current_music_id => Some(current_lrc.to_string()),
        _ => None,
    }
}

pub fn quality_tag(play_quality: Option<&str>, play_low_bitrate: bool, low_bitrate_label: &str) -> Option<String> {
    get_notification_quality_tag(play_quality, play_low_bitrate, low_bitrate_label)
}

pub fn sub_source_tag(source_name: Option<&str>, fragment: bool) -> Option<String> {
    get_notification_sub_source(source_name.map(|name| (name, fragment)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn settings(notification: bool, bluetooth: bool, full: bool) -> NotificationSettings {
        NotificationSettings {
            show_notification_image: true,
            show_notification_lyric: notification,
            show_bluetooth_lyric: bluetooth,
            show_bluetooth_full_lyric: full,
        }
    }

    #[test]
    fn defaults_match_b27() {
        let parsed = NotificationSettings::from_setting(&Map::new());
        assert_eq!(parsed, NotificationSettings::default());
        assert!(parsed.show_notification_image);
        assert!(parsed.show_notification_lyric);
        assert!(!parsed.show_bluetooth_lyric);
        assert!(!parsed.show_bluetooth_full_lyric);
        let mut map = Map::new();
        map.insert("player.isShowNotificationLyric".into(), json!(false));
        map.insert("player.isShowBluetoothLyric".into(), json!(1));
        map.insert("player.isShowNotificationImage".into(), json!(""));
        map.insert("player.isShowBluetoothFullLyric".into(), json!(true));
        let parsed = NotificationSettings::from_setting(&map);
        assert!(!parsed.show_notification_lyric);
        assert!(parsed.show_bluetooth_lyric);
        assert!(parsed.show_bluetooth_full_lyric);
        assert!(!parsed.show_notification_image);
        assert!(parsed.show_lyric_in_notification());
    }

    #[test]
    fn update_remote_lyric_shows_line_when_enabled() {
        let music = json!({"id":"m1","name":"晴天","singer":"周杰伦","meta":{"albumName":"叶惠美"}});
        let titles = update_remote_lyric(Some("故事的小黄花"), &music, &settings(true, false, false));
        assert_eq!(titles, NotificationTitles {
            title: "故事的小黄花".into(),
            artist: "晴天 - 周杰伦".into(),
            album: "叶惠美".into(),
        });
        // 蓝牙歌词单独开启同样显示歌词（标题仍带歌名 - 歌手）
        let titles = update_remote_lyric(Some("故事的小黄花"), &music, &settings(false, true, false));
        assert_eq!(titles.title, "故事的小黄花");
        // 无歌手时歌手字段仅歌名
        let no_singer = json!({"id":"m2","name":"无歌手","singer":""});
        let titles = update_remote_lyric(Some("♪"), &no_singer, &settings(true, false, false));
        assert_eq!(titles.artist, "无歌手");
    }

    #[test]
    fn update_remote_lyric_restores_song_when_disabled_or_no_line() {
        let music = json!({"id":"m1","name":"晴天","singer":"周杰伦","meta":{"albumName":"叶惠美"}});
        let song = NotificationTitles {
            title: "晴天".into(),
            artist: "周杰伦".into(),
            album: "叶惠美".into(),
        };
        assert_eq!(update_remote_lyric(None, &music, &settings(true, true, false)), song);
        assert_eq!(update_remote_lyric(Some("歌词"), &music, &settings(false, false, false)), song);
    }

    #[test]
    fn display_name_artist_falls_back_to_unknow() {
        let music = json!({"id":"m1","name":"","singer":[]});
        assert_eq!(display_name_artist(&music), ("Unknow".into(), "Unknow".into()));
        let music = json!({"id":"m2","name":"稻香","singer":"周杰伦"});
        assert_eq!(display_name_artist(&music), ("稻香".into(), "周杰伦".into()));
        let download = json!({"id":"d1","progress":0.1,"metadata":{"musicInfo":{"name":"七里香","singer":"周杰伦","meta":{"albumName":"七里香"}}}});
        assert_eq!(display_name_artist(&download), ("七里香".into(), "周杰伦".into()));
    }

    #[test]
    fn full_lyric_requires_flag_id_match_and_non_empty() {
        assert_eq!(full_lyric(true, Some("m1"), "m1", "[00:00]歌词"), Some("[00:00]歌词".into()));
        assert_eq!(full_lyric(false, Some("m1"), "m1", "[00:00]歌词"), None);
        assert_eq!(full_lyric(true, Some("m2"), "m1", "[00:00]歌词"), None);
        assert_eq!(full_lyric(true, Some(""), "m1", "[00:00]歌词"), None);
        assert_eq!(full_lyric(true, None, "m1", "[00:00]歌词"), None);
        assert_eq!(full_lyric(true, Some("m1"), "m1", ""), None);
    }

    #[test]
    fn tags_follow_b27_quality_and_source_rules() {
        assert_eq!(quality_tag(Some("flac"), false, "低码率"), Some("FLAC".into()));
        assert_eq!(quality_tag(Some("flac"), true, "低码率"), Some("FLAC · 低码率".into()));
        assert_eq!(quality_tag(Some("flac"), true, ""), Some("FLAC · 低码率".into()));
        assert_eq!(quality_tag(Some(""), false, "低码率"), None);
        assert_eq!(sub_source_tag(Some("树音"), false), Some("树音".into()));
        assert_eq!(sub_source_tag(None, false), None);
    }
}