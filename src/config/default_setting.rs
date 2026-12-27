//! 对应原 `src/config/defaultSetting.ts`。
//! 字段顺序、默认值、类型与原版严格一致；1/2 月的新年皮肤逻辑也保持一致。

use chrono::{Datelike, Local};
use serde_json::{Map, Value};

use super::constant::MUSIC_TOGGLE_MODE_LIST;

fn put(map: &mut Map<String, Value>, key: &str, value: Value) {
    map.insert(key.to_string(), value);
}

/// 按当前本地月份生成默认设置（与原版 import 时计算 `new Date().getMonth() < 2` 一致）。
pub fn default_setting() -> Map<String, Value> {
    let month_zero_based = (Local::now().month() - 1) as u32;
    default_setting_with_month(month_zero_based)
}

pub fn default_setting_with_month(month_zero_based: u32) -> Map<String, Value> {
    let mut s = Map::new();
    put(&mut s, "version", Value::String("2.4".to_string()));
    put(&mut s, "common.isAutoTheme", Value::Bool(false));
    put(&mut s, "common.langId", Value::Null);
    put(&mut s, "common.apiSource", Value::String(String::new()));
    put(&mut s, "common.sourceUpdateLastCheckAt", Value::from(0));
    put(&mut s, "common.sourceNameType", Value::String("real".to_string()));
    put(&mut s, "common.shareType", Value::String("system".to_string()));
    put(&mut s, "common.isAgreePact", Value::Bool(false));
    put(&mut s, "common.autoHidePlayBar", Value::Bool(true));
    put(&mut s, "common.drawerLayoutPosition", Value::String("left".to_string()));
    put(&mut s, "common.homePageScroll", Value::Bool(true));
    put(&mut s, "common.allowProgressBarSeek", Value::Bool(false));
    put(&mut s, "common.showBackBtn", Value::Bool(false));
    put(&mut s, "common.showExitBtn", Value::Bool(true));
    put(&mut s, "common.useSystemFileSelector", Value::Bool(true));
    put(&mut s, "common.alwaysKeepStatusbarHeight", Value::Bool(false));
    put(&mut s, "common.enableDebugLog", Value::Bool(true));

    put(&mut s, "player.startupAutoPlay", Value::Bool(false));
    put(&mut s, "player.startupPushPlayDetailScreen", Value::Bool(false));
    put(&mut s, "player.togglePlayMethod", Value::String("listLoop".to_string()));
    debug_assert!(MUSIC_TOGGLE_MODE_LIST.contains(&"listLoop"));
    put(&mut s, "player.playQuality", Value::String("flac".to_string()));
    put(&mut s, "player.isSavePlayTime", Value::Bool(true));
    put(&mut s, "player.volume", Value::from(1));
    put(&mut s, "player.fadeOnTrackChange", Value::Bool(false));
    put(&mut s, "player.fadeDurationMs", Value::from(300));
    put(&mut s, "player.fadeOnSleepTimeout", Value::Bool(false));
    put(&mut s, "player.playbackRate", Value::from(1));
    put(&mut s, "player.playbackPitch", Value::from(1));
    put(&mut s, "player.equalizer.enable", Value::Bool(false));
    put(&mut s, "player.equalizer.bands", Value::String("0,0,0,0,0".to_string()));
    put(&mut s, "player.cacheSize", Value::String("1024".to_string()));
    put(&mut s, "player.timeoutExit", Value::String(String::new()));
    put(&mut s, "player.timeoutExitPlayed", Value::Bool(true));
    put(&mut s, "player.isAutoCleanPlayedList", Value::Bool(false));
    put(&mut s, "player.isHandleAudioFocus", Value::Bool(true));
    put(&mut s, "player.autoResumeAfterInterrupt", Value::Bool(true));
    put(&mut s, "player.duckOnTransientDuck", Value::Bool(true));
    put(&mut s, "player.isEnableAudioOffload", Value::Bool(false));
    put(&mut s, "player.isShowLyricTranslation", Value::Bool(false));
    put(&mut s, "player.isShowLyricRoma", Value::Bool(false));
    put(&mut s, "player.isShowNotificationImage", Value::Bool(true));
    put(&mut s, "player.isS2t", Value::Bool(false));
    put(&mut s, "player.isShowBluetoothLyric", Value::Bool(false));
    put(&mut s, "player.isShowBluetoothFullLyric", Value::Bool(false));
    put(&mut s, "player.isShowNotificationLyric", Value::Bool(true));

    put(&mut s, "playDetail.style.align", Value::String("center".to_string()));
    put(&mut s, "playDetail.vertical.style.lrcFontSize", Value::from(210));
    put(&mut s, "playDetail.horizontal.style.lrcFontSize", Value::from(220));
    put(&mut s, "playDetail.isShowLyricProgressSetting", Value::Bool(true));

    put(&mut s, "desktopLyric.enable", Value::Bool(false));
    put(&mut s, "desktopLyric.isLock", Value::Bool(true));
    put(&mut s, "desktopLyric.width", Value::from(100));
    put(&mut s, "desktopLyric.maxLineNum", Value::from(5));
    put(&mut s, "desktopLyric.isSingleLine", Value::Bool(false));
    put(&mut s, "desktopLyric.showToggleAnima", Value::Bool(true));
    put(&mut s, "desktopLyric.position.x", Value::from(0));
    put(&mut s, "desktopLyric.position.y", Value::from(0));
    put(&mut s, "desktopLyric.textPosition.x", Value::String("center".to_string()));
    put(&mut s, "desktopLyric.textPosition.y", Value::String("center".to_string()));
    put(&mut s, "desktopLyric.style.fontSize", Value::from(180));
    put(&mut s, "desktopLyric.style.opacity", Value::from(100));
    put(&mut s, "desktopLyric.style.lyricUnplayColor", Value::String("rgba(255, 255, 255, 1)".to_string()));
    put(&mut s, "desktopLyric.style.lyricPlayedColor", Value::String("rgba(7, 197, 86, 1)".to_string()));
    put(&mut s, "desktopLyric.style.lyricShadowColor", Value::String("rgba(0, 0, 0, 0.6)".to_string()));

    put(&mut s, "search.isShowHotSearch", Value::Bool(false));
    put(&mut s, "search.isShowHistorySearch", Value::Bool(false));

    put(&mut s, "list.isClickPlayList", Value::Bool(true));
    put(&mut s, "list.isShowAlbumName", Value::Bool(false));
    put(&mut s, "list.isShowInterval", Value::Bool(true));
    put(&mut s, "list.addMusicLocationType", Value::String("top".to_string()));

    put(&mut s, "download.fileName", Value::String("{title} - {artist}".to_string()));
    put(&mut s, "download.onlyWifi", Value::Bool(false));
    put(&mut s, "download.maxTask", Value::from(2));
    put(&mut s, "download.autoRetry", Value::Bool(true));
    put(&mut s, "download.notifyComplete", Value::Bool(true));
    put(&mut s, "download.dir", Value::String(String::new()));
    put(&mut s, "download.autoStartOnLaunch", Value::Bool(true));


    put(&mut s, "theme.id", Value::String("green".to_string()));
    put(&mut s, "theme.lightId", Value::String("green".to_string()));
    put(&mut s, "theme.darkId", Value::String("black".to_string()));
    put(&mut s, "theme.hideBgDark", Value::Bool(false));
    put(&mut s, "theme.dynamicBg", Value::Bool(false));
    put(&mut s, "theme.fontShadow", Value::Bool(false));

    // 使用新年皮肤（原版：new Date().getMonth() < 2，即 1 月/2 月）
    if month_zero_based < 2 {
        put(&mut s, "theme.id", Value::String("happy_new_year".to_string()));
        put(
            &mut s,
            "desktopLyric.style.lyricPlayedColor",
            Value::String("rgba(255, 18, 34, 1)".to_string()),
        );
    }

    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_b24() {
        let s = default_setting_with_month(11);
        assert_eq!(s.get("version").and_then(Value::as_str), Some("2.4"));
        assert_eq!(s.len(), 83);
        assert!(s.get("sync.enable").is_none());
        assert_eq!(s.get("player.playQuality").and_then(Value::as_str), Some("flac"));
        assert_eq!(s.get("theme.id").and_then(Value::as_str), Some("green"));
        assert_eq!(s.get("desktopLyric.isLock").and_then(Value::as_bool), Some(true));
        assert_eq!(s.get("desktopLyric.style.lyricPlayedColor").and_then(Value::as_str), Some("rgba(7, 197, 86, 1)"));
        assert_eq!(s.get("list.isClickPlayList").and_then(Value::as_bool), Some(true));
        assert_eq!(s.get("player.isShowNotificationLyric").and_then(Value::as_bool), Some(true));
        assert_eq!(s.get("common.enableDebugLog").and_then(Value::as_bool), Some(true));
    }

    #[test]
    fn new_year_skin_in_jan_feb_only() {
        let jan = default_setting_with_month(0);
        assert_eq!(jan.get("theme.id").and_then(Value::as_str), Some("happy_new_year"));
        assert_eq!(jan.get("desktopLyric.style.lyricPlayedColor").and_then(Value::as_str), Some("rgba(255, 18, 34, 1)"));
        let feb = default_setting_with_month(1);
        assert_eq!(feb.get("theme.id").and_then(Value::as_str), Some("happy_new_year"));
        let mar = default_setting_with_month(2);
        assert_eq!(mar.get("theme.id").and_then(Value::as_str), Some("green"));
    }
}