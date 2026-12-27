//! 对应原 `src/config/setting.ts`：设置合并、版本迁移与启动初始化。

use serde_json::{Map, Value};
use thiserror::Error;

use crate::config::constant::{STORAGE_DATA_PREFIX, STORAGE_DATA_PREFIX_OLD};
use crate::config::default_setting::default_setting;
use crate::config::migrate_setting::migrate_setting;
use crate::plugins::storage::Storage;
use crate::utils::version::compare_ver;

#[derive(Debug, Clone)]
pub struct MergeResult {
    pub setting: Map<String, Value>,
    pub updated_setting_keys: Vec<String>,
    pub updated_setting: Map<String, Value>,
}

#[derive(Debug, Error)]
pub enum SettingInitError {
    #[error("数据迁移失败 (Failed to migrate data): {0}")]
    LegacyMigrationFailed(String),
    #[error("storage error: {0}")]
    Storage(String),
}

#[derive(Debug, Clone)]
pub struct InitSettingOutcome {
    pub result: MergeResult,
    pub migrated_from_old: bool,
}

fn is_primitive(value: &Value) -> bool {
    matches!(value, Value::Null | Value::String(_) | Value::Bool(_) | Value::Number(_))
}

fn parse_js_number(text: &str) -> Option<f64> {
    let t = text.trim();
    if t.is_empty() {
        return Some(0.0);
    }
    let lower = t.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("0x") {
        return u64::from_str_radix(rest, 16).ok().map(|n| n as f64);
    }
    if let Some(rest) = lower.strip_prefix("0o") {
        return u64::from_str_radix(rest, 8).ok().map(|n| n as f64);
    }
    if let Some(rest) = lower.strip_prefix("0b") {
        return u64::from_str_radix(rest, 2).ok().map(|n| n as f64);
    }
    match lower.as_str() {
        "infinity" | "+infinity" | "-infinity" => return Some(if lower.starts_with('-') { f64::NEG_INFINITY } else { f64::INFINITY }),
        _ => {}
    }
    t.parse::<f64>().ok()
}

/// JS `==` 对原始值（null/bool/number/string）的等价比较。
pub fn js_loose_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Null, _) | (_, Value::Null) => false,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Bool(x), Value::Number(y)) | (Value::Number(y), Value::Bool(x)) => {
            (if *x { 1.0 } else { 0.0 }) == y.as_f64().unwrap_or(f64::NAN)
        }
        (Value::String(s), Value::Number(n)) | (Value::Number(n), Value::String(s)) => {
            parse_js_number(s).map(|v| v == n.as_f64().unwrap_or(f64::NAN)).unwrap_or(false)
        }
        (Value::Bool(x), Value::String(s)) | (Value::String(s), Value::Bool(x)) => {
            let bool_num = if *x { 1.0 } else { 0.0 };
            parse_js_number(s).map(|v| v == bool_num).unwrap_or(false)
        }
        _ => false,
    }
}

/// 对应原 `mergeSetting`。
pub fn merge_setting(origin_setting: &Map<String, Value>, target_setting: Option<&Map<String, Value>>) -> MergeResult {
    let mut origin_copy = origin_setting.clone();
    let mut updated_setting_keys: Vec<String> = Vec::new();
    let mut updated_setting = Map::new();

    if let Some(target) = target_setting {
        if origin_copy.len() > target.len() {
            for (key, target_value) in target {
                if !is_primitive(target_value) {
                    continue;
                }
                let Some(origin_value) = origin_copy.get(key) else { continue };
                if js_loose_eq(target_value, origin_value) || origin_copy.get(key).is_none() {
                    continue;
                }
                updated_setting_keys.push(key.clone());
                updated_setting.insert(key.clone(), target_value.clone());
                origin_copy.insert(key.clone(), target_value.clone());
            }
        } else {
            let origin_keys: Vec<String> = origin_copy.keys().cloned().collect();
            for key in origin_keys {
                let Some(target_value) = target.get(&key) else { continue };
                if !is_primitive(target_value) {
                    continue;
                }
                let origin_value = origin_copy.get(&key).cloned().unwrap_or(Value::Null);
                if js_loose_eq(target_value, &origin_value) {
                    continue;
                }
                updated_setting_keys.push(key.clone());
                updated_setting.insert(key.clone(), target_value.clone());
                origin_copy.insert(key.clone(), target_value.clone());
            }
        }
    }

    MergeResult { setting: origin_copy, updated_setting_keys, updated_setting }
}

/// 对应原 `updateSetting(setting, isInit)`：`is_init=true` 时以默认设置为底，否则以当前设置为底。
pub fn update_setting(
    setting: Option<&Map<String, Value>>,
    is_init: bool,
    current_setting: &Map<String, Value>,
    default: &Map<String, Value>,
) -> MergeResult {
    let origin = if is_init {
        default.clone()
    } else {
        current_setting.clone()
    };
    let mut result = merge_setting(&origin, setting);
    if let Some(version) = default.get("version") {
        result.setting.insert("version".to_string(), version.clone());
    } else {
        result.setting.insert("version".to_string(), Value::String("2.4".to_string()));
    }
    result
}

pub fn init_setting(storage: &Storage, legacy_migrator: impl FnOnce() -> Result<(), String>) -> Result<InitSettingOutcome, SettingInitError> {
    let default = default_setting();
    init_setting_with_default(storage, &default, legacy_migrator)
}

/// 可注入默认设置（便于测试 1/2 月皮肤与固定时间场景）。
pub fn init_setting_with_default(
    storage: &Storage,
    default: &Map<String, Value>,
    legacy_migrator: impl FnOnce() -> Result<(), String>,
) -> Result<InitSettingOutcome, SettingInitError> {
    let mut setting: Option<Map<String, Value>> = storage
        .get_data_raw(STORAGE_DATA_PREFIX.setting)
        .and_then(|v| v.as_object().cloned());
    let mut migrated_from_old = false;

    if setting.is_none() {
        if let Some(config) = storage.get_data_raw(STORAGE_DATA_PREFIX_OLD.setting) {
            let config_map = config.as_object().cloned().unwrap_or_default();
            setting = Some(migrate_setting(&config_map));
            migrated_from_old = true;
            if let Err(err) = legacy_migrator() {
                return Err(SettingInitError::LegacyMigrationFailed(err));
            }
            storage
                .remove_data(STORAGE_DATA_PREFIX_OLD.setting)
                .map_err(|e| SettingInitError::Storage(e.to_string()))?;
        }
    }

    // 定制版设置迁移：按版本号升级默认值
    if let Some(setting) = setting.as_mut() {
        let version = setting.get("version").and_then(Value::as_str).unwrap_or("").to_string();
        if !version.is_empty() {
            if compare_ver(&version, "2.1") < 0 {
                setting.insert("common.allowProgressBarSeek".to_string(), Value::Bool(false));
            }
            if compare_ver(&version, "2.2") < 0 {
                setting.insert("player.isShowLyricTranslation".to_string(), Value::Bool(false));
                setting.insert("player.isShowLyricRoma".to_string(), Value::Bool(false));
                setting.insert("playDetail.isShowLyricProgressSetting".to_string(), Value::Bool(true));
                setting.insert("playDetail.style.align".to_string(), Value::String("center".to_string()));
                setting.insert("desktopLyric.textPosition.x".to_string(), Value::String("center".to_string()));
                setting.insert("desktopLyric.textPosition.y".to_string(), Value::String("center".to_string()));
                setting.insert("common.sourceNameType".to_string(), Value::String("real".to_string()));
            }
            if compare_ver(&version, "2.3") < 0 {
                let truthy = match setting.get("player.isEnableAudioOffload") {
                    Some(Value::Bool(b)) => *b,
                    Some(Value::Null) | None => false,
                    Some(Value::String(s)) => !s.is_empty(),
                    Some(Value::Number(n)) => n.as_f64().map(|v| v != 0.0 && !v.is_nan()).unwrap_or(false),
                    Some(Value::Array(_)) | Some(Value::Object(_)) => true,
                };
                if truthy {
                    setting.insert("player.isEnableAudioOffload".to_string(), Value::Bool(false));
                }
            }
            if compare_ver(&version, "2.4") < 0 {
                if matches!(setting.get("common.sourceUpdateLastCheckAt"), None | Some(Value::Null)) {
                    setting.insert("common.sourceUpdateLastCheckAt".to_string(), Value::from(0));
                }
            }
        }
    }

    let updated = update_setting(setting.as_ref(), true, default, default);
    if let Err(err) = storage.save_data(STORAGE_DATA_PREFIX.setting, &Value::Object(updated.setting.clone())) {
        log::error!("save setting failed: {err}");
    }
    Ok(InitSettingOutcome { result: updated, migrated_from_old })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::default_setting::default_setting_with_month;
    use crate::plugins::storage::{MemoryStorage, Storage};
    use serde_json::json;

    #[test]
    fn merge_keeps_defaults_and_tracks_updates() {
        let default = default_setting_with_month(11);
        let target = json!({
            "version": "2.0",
            "player.playQuality": "320k",
            "common.isAgreePact": true,
            "unknown.key": 123,
            "player.volume": 0.5
        });
        let res = update_setting(target.as_object(), true, &default, &default);
        assert_eq!(res.setting.get("player.playQuality"), Some(&json!("320k")));
        assert_eq!(res.setting.get("common.isAgreePact"), Some(&json!(true)));
        assert_eq!(res.setting.get("player.volume"), Some(&json!(0.5)));
        assert_eq!(res.setting.get("theme.id"), Some(&json!("green")));
        assert_eq!(res.setting.get("version"), Some(&json!("2.4")));
        assert_eq!(res.setting.get("unknown.key"), None);
        assert!(res.updated_setting_keys.contains(&"player.playQuality".to_string()));
        // 原版 mergeSetting 会把旧 version 记入 updatedSettingKeys，随后再强制覆盖为默认版本
        assert!(res.updated_setting_keys.contains(&"version".to_string()));
    }

    #[test]
    fn init_migrates_from_old_storage_and_removes_old_key() {
        let backend = MemoryStorage::new();
        let storage = Storage::new(backend.clone());
        storage
            .save_data(
                "@setting",
                &json!({
                    "version": "2.0",
                    "player.isEnableAudioOffload": true,
                    "common.allowProgressBarSeek": true
                }),
            )
            .unwrap();
        let mut called = false;
        let outcome = init_setting_with_default(&storage, &default_setting_with_month(11), || {
            called = true;
            Ok(())
        })
        .unwrap();
        assert!(called);
        assert!(outcome.migrated_from_old);
        assert_eq!(outcome.result.setting.get("player.isEnableAudioOffload"), Some(&json!(false)));
        assert_eq!(outcome.result.setting.get("common.allowProgressBarSeek"), Some(&json!(false)));
        assert_eq!(storage.get_data_raw("@setting"), None);
        assert_eq!(
            storage.get_data_raw("@setting_v1").and_then(|v| v.get("version").and_then(Value::as_str).map(str::to_string)),
            Some("2.4".to_string())
        );
    }

    #[test]
    fn version_2_3_does_not_force_false_if_already_false() {
        let backend = MemoryStorage::new();
        let storage = Storage::new(backend);
        let mut old = default_setting_with_month(11);
        old.insert("version".to_string(), Value::String("2.2".to_string()));
        old.insert("player.isEnableAudioOffload".to_string(), Value::Bool(false));
        storage.save_data("@setting_v1", &Value::Object(old)).unwrap();
        let outcome = init_setting_with_default(&storage, &default_setting_with_month(11), || Ok(())).unwrap();
        assert_eq!(outcome.result.setting.get("player.isEnableAudioOffload"), Some(&json!(false)));
        assert!(!outcome.result.updated_setting_keys.contains(&"player.isEnableAudioOffload".to_string()));
    }
}