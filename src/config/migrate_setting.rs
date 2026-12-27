//! 对应原 `src/config/migrateSetting.ts`：v1 之前的旧配置结构迁移 + 定制版升级默认值修正。

use serde_json::{Map, Value};

use crate::utils::version::compare_ver;

fn js_stringish(value: Option<&Value>) -> String {
    match value {
        None => "undefined".to_string(),
        Some(Value::Null) => "null".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(other) => other.to_string(),
    }
}

fn get_path<'a>(root: &'a Value, path: &[&str]) -> Option<&'a Value> {
    let mut cur = root;
    for key in path {
        cur = cur.as_object()?.get(*key)?;
    }
    Some(cur)
}

fn copy_path(src: &Value, src_path: &[&str], dst: &mut Map<String, Value>, dst_key: &str) {
    if let Some(value) = get_path(src, src_path) {
        dst.insert(dst_key.to_string(), value.clone());
    }
}

pub fn migrate_setting(setting: &Map<String, Value>) -> Map<String, Value> {
    let root = Value::Object(setting.clone());
    let mut out = setting.clone();

    if compare_ver(&js_stringish(setting.get("version")), "2.0") < 0 {
        copy_path(&root, &["startupAutoPlay"], &mut out, "player.startupAutoPlay");
        copy_path(&root, &["player", "togglePlayMethod"], &mut out, "player.togglePlayMethod");
        copy_path(&root, &["player", "isSavePlayTime"], &mut out, "player.isSavePlayTime");
        copy_path(&root, &["player", "cacheSize"], &mut out, "player.cacheSize");
        copy_path(&root, &["player", "timeoutExit"], &mut out, "player.timeoutExit");
        copy_path(&root, &["player", "timeoutExitPlayed"], &mut out, "player.timeoutExitPlayed");
        copy_path(&root, &["player", "isHandleAudioFocus"], &mut out, "player.isHandleAudioFocus");
        copy_path(&root, &["player", "isShowLyricTranslation"], &mut out, "player.isShowLyricTranslation");
        copy_path(&root, &["player", "isShowLyricRoma"], &mut out, "player.isShowLyricRoma");
        copy_path(&root, &["player", "isShowNotificationImage"], &mut out, "player.isShowNotificationImage");
        copy_path(&root, &["player", "isS2t"], &mut out, "player.isS2t");
        copy_path(
            &root,
            &["player", "portrait", "style", "lrcFontSize"],
            &mut out,
            "playDetail.portrait.style.lrcFontSize",
        );
        copy_path(
            &root,
            &["player", "landscape", "style", "lrcFontSize"],
            &mut out,
            "playDetail.landscape.style.lrcFontSize",
        );
        copy_path(&root, &["desktopLyric", "enable"], &mut out, "desktopLyric.enable");
        copy_path(&root, &["desktopLyric", "isLock"], &mut out, "desktopLyric.isLock");
        copy_path(&root, &["desktopLyric", "width"], &mut out, "desktopLyric.width");
        copy_path(&root, &["desktopLyric", "maxLineNum"], &mut out, "desktopLyric.maxLineNum");
        copy_path(&root, &["desktopLyric", "isSingleLine"], &mut out, "desktopLyric.isSingleLine");
        copy_path(&root, &["desktopLyric", "showToggleAnima"], &mut out, "desktopLyric.showToggleAnima");
        copy_path(&root, &["desktopLyric", "position", "x"], &mut out, "desktopLyric.position.x");
        copy_path(&root, &["desktopLyric", "position", "y"], &mut out, "desktopLyric.position.y");
        copy_path(&root, &["desktopLyric", "textPosition", "x"], &mut out, "desktopLyric.textPosition.x");
        copy_path(&root, &["desktopLyric", "textPosition", "y"], &mut out, "desktopLyric.textPosition.y");
        copy_path(&root, &["desktopLyric", "style", "fontSize"], &mut out, "desktopLyric.style.fontSize");
        copy_path(&root, &["desktopLyric", "style", "opacity"], &mut out, "desktopLyric.style.opacity");
        copy_path(&root, &["list", "isClickPlayList"], &mut out, "list.isClickPlayList");
        copy_path(&root, &["list", "addMusicLocationType"], &mut out, "list.addMusicLocationType");
        copy_path(&root, &["themeId"], &mut out, "common.themeId");
        copy_path(&root, &["isAutoTheme"], &mut out, "common.isAutoTheme");
        copy_path(&root, &["langId"], &mut out, "common.langId");
        copy_path(&root, &["apiSource"], &mut out, "common.apiSource");
        copy_path(&root, &["sourceNameType"], &mut out, "common.sourceNameType");
        copy_path(&root, &["shareType"], &mut out, "common.shareType");
        copy_path(&root, &["isAgreePact"], &mut out, "common.isAgreePact");
        copy_path(&root, &["themeId"], &mut out, "theme.id");
    }

    // 清理澎湃主题残留
    for key in ["theme.id", "theme.lightId"] {
        if matches!(out.get(key).and_then(Value::as_str), Some("hyperos" | "hyperos_dark")) {
            out.insert(key.to_string(), Value::String("green".to_string()));
        }
    }
    if matches!(out.get("theme.darkId").and_then(Value::as_str), Some("hyperos" | "hyperos_dark")) {
        out.insert("theme.darkId".to_string(), Value::String("black".to_string()));
    }

    let version = js_stringish(setting.get("version"));
    if compare_ver(&version, "1.9.1-b31") < 0 {
        out.insert("playDetail.isShowLyricProgressSetting".to_string(), Value::Bool(true));
    }
    if compare_ver(&version, "1.9.1-b37") < 0 {
        out.insert("player.isShowBluetoothLyric".to_string(), Value::Bool(true));
        out.insert("player.isShowBluetoothFullLyric".to_string(), Value::Bool(true));
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn migrates_v1_structure_and_hyperos() {
        let old = json!({
            "version": "1.9.1-b20",
            "startupAutoPlay": true,
            "player": {
                "togglePlayMethod": "random",
                "isShowLyricTranslation": true,
                "portrait": { "style": { "lrcFontSize": 180 } }
            },
            "desktopLyric": { "enable": true, "position": { "x": 10, "y": 20 } },
            "themeId": "hyperos",
            "list": { "isClickPlayList": false }
        });
        let out = migrate_setting(old.as_object().unwrap());
        assert_eq!(out.get("player.startupAutoPlay"), Some(&json!(true)));
        assert_eq!(out.get("player.togglePlayMethod"), Some(&json!("random")));
        assert_eq!(out.get("player.isShowLyricTranslation"), Some(&json!(true)));
        assert_eq!(out.get("playDetail.portrait.style.lrcFontSize"), Some(&json!(180)));
        assert_eq!(out.get("desktopLyric.enable"), Some(&json!(true)));
        assert_eq!(out.get("desktopLyric.position.x"), Some(&json!(10)));
        assert_eq!(out.get("theme.id"), Some(&json!("green")));
        assert_eq!(out.get("theme.lightId"), None); // 原值为 undefined，不写入
        assert_eq!(out.get("list.isClickPlayList"), Some(&json!(false)));
        assert_eq!(out.get("playDetail.isShowLyricProgressSetting"), Some(&json!(true)));
        assert_eq!(out.get("player.isShowBluetoothLyric"), Some(&json!(true)));
        assert_eq!(out.get("player.isShowBluetoothFullLyric"), Some(&json!(true)));
    }
}