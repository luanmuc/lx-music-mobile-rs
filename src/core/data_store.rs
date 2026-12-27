//! 对应原 `src/utils/data.ts`：设置/列表/URL 缓存/歌词/音源脚本等持久数据键与语义。
//! 原版通过异步 AsyncStorage + 1s/200ms throttle 写入；这里直接同步写入同一个 `Storage`，
//! 键名、默认值、过期判定、损坏/旧数据清理口径保持一致。

use std::sync::OnceLock;

use regex::Regex;
use serde_json::{json, Map, Value};

use crate::config::constant::{
    default_setting_constants, LEGACY_DEFAULT_LIST_ID, LIST_IDS_LOVE, STORAGE_DATA_PREFIX,
};
use crate::core::builtin_source::build_overwritten_api_info;
use crate::core::source_health_persistence::read_source_health_controls;
use crate::plugins::storage::{Storage, StorageError};
use crate::utils::js::{js_string, js_truthy, utf16_truncate};

pub const QUALITYS: [&str; 4] = ["128k", "320k", "flac", "flac24bit"];
pub const MUSIC_URL_TTL_128K_MS: i64 = 6 * 60 * 60 * 1000;
pub const MUSIC_URL_DEFAULT_TTL_MS: i64 = 30 * 60 * 1000;
pub const MUSIC_URL_FUTURE_TOLERANCE_MS: i64 = 5 * 60 * 1000;
const INFO_NAMES: [(&str, usize); 5] = [
    ("name", 24),
    ("description", 36),
    ("author", 56),
    ("homepage", 1024),
    ("version", 36),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserApiError {
    HeaderMissing,
    TargetMissing,
}

impl UserApiError {
    /// 对应原版抛出时使用的 i18n key（调用方按当前语言翻译）。
    pub fn i18n_key(&self) -> &'static str {
        match self {
            Self::HeaderMissing => "user_api_add_failed_tip",
            Self::TargetMissing => "source_update_target_missing",
        }
    }
}

impl std::fmt::Display for UserApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.i18n_key())
    }
}

impl std::error::Error for UserApiError {}

fn json_number(n: f64) -> Value {
    if n.is_finite() && n.fract() == 0.0 && n >= i64::MIN as f64 && n <= i64::MAX as f64 {
        Value::from(n as i64)
    } else if n.is_finite() {
        Value::from(n)
    } else {
        Value::Null
    }
}

fn default_setting_value(key: &str) -> Value {
    default_setting_constants()
        .get(key)
        .cloned()
        .unwrap_or(Value::Object(Map::new()))
}

fn object_clone_raw(storage: &Storage, key: &str) -> Map<String, Value> {
    match storage.get_data_raw(key) {
        Some(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

/// 读取 URL 缓存条目：缺省/格式不对/未来超容差（时钟回拨）/过期均返回空串。
pub fn parse_stored_music_url(raw: Option<&Value>, quality_type: &str, now_ms: i64) -> String {
    let Some(obj) = raw.and_then(Value::as_object) else {
        return String::new();
    };
    let Some(url) = obj.get("url").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
        return String::new();
    };
    let Some(ts) = obj.get("ts").and_then(Value::as_f64).filter(|n| n.is_finite()) else {
        return String::new();
    };
    let ts_ms = ts.trunc() as i64;
    let age = now_ms - ts_ms;
    if age < -MUSIC_URL_FUTURE_TOLERANCE_MS {
        return String::new();
    }
    let ttl = if quality_type == "128k" {
        MUSIC_URL_TTL_128K_MS
    } else {
        MUSIC_URL_DEFAULT_TTL_MS
    };
    if age > ttl {
        return String::new();
    }
    url.to_string()
}

fn music_id_string(music_info: &Value) -> String {
    js_string(music_info.as_object().and_then(|o| o.get("id")))
}

fn music_storage_key(prefix: &str, music_id: &str, quality: &str) -> String {
    format!("{prefix}{music_id}_{quality}")
}

/// `matchInfo`：解析用户音源脚本文件头注释的 `@name/@description/@author/@homepage/@version`。
pub fn match_info(script_info: &str) -> Map<String, Value> {
    static RXP: OnceLock<Regex> = OnceLock::new();
    let rxp = RXP.get_or_init(|| Regex::new(r"^\s?\*\s?@(\w+)\s(.+)$").unwrap());
    let mut infos: Map<String, Value> = Map::new();
    for info_line in script_info.split('\n') {
        let line = info_line.strip_suffix('\r').unwrap_or(info_line);
        let Some(caps) = rxp.captures(line) else { continue };
        let key = &caps[1];
        if !INFO_NAMES.iter().any(|(k, _)| *k == key) {
            continue;
        }
        let value = caps[2].trim().to_string();
        infos.insert(key.to_string(), Value::String(value));
    }
    for (key, len) in INFO_NAMES {
        let current = infos
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let next = if current.chars().count() == 0 {
            String::new()
        } else if current.encode_utf16().count() > len {
            format!("{}...", utf16_truncate(&current, len))
        } else {
            current
        };
        infos.insert(key.to_string(), Value::String(next));
    }
    infos
}

fn extract_header(script: &str) -> Option<&str> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?s)^/\*[\s\S]+?\*/").unwrap());
    re.find(script).map(|m| m.as_str())
}

#[derive(Clone)]
pub struct DataStore {
    pub storage: Storage,
}

impl DataStore {
    pub fn new(storage: Storage) -> Self {
        Self { storage }
    }

    // ---------- 字体 / 主题 ----------
    pub fn get_font_size(&self) -> f64 {
        self.storage
            .get_data_raw(STORAGE_DATA_PREFIX.font_size)
            .and_then(|v| v.as_f64())
            .unwrap_or(1.0)
    }

    pub fn save_font_size(&self, size: f64) -> Result<(), StorageError> {
        self.storage
            .save_data(STORAGE_DATA_PREFIX.font_size, &json_number(size))
    }

    pub fn get_user_theme(&self) -> Vec<Value> {
        match self.storage.get_data_raw(STORAGE_DATA_PREFIX.theme) {
            Some(Value::Array(arr)) => arr,
            _ => Vec::new(),
        }
    }

    pub fn save_user_theme(&self, themes: &[Value]) -> Result<(), StorageError> {
        self.storage
            .save_data(STORAGE_DATA_PREFIX.theme, &Value::Array(themes.to_vec()))
    }

    // ---------- 列表滚动位置 / 上次选择 ----------
    pub fn get_list_position(&self, id: &str) -> f64 {
        object_clone_raw(&self.storage, STORAGE_DATA_PREFIX.list_scroll_position)
            .get(id)
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
    }

    pub fn save_list_position(&self, id: &str, position: Option<f64>) -> Result<(), StorageError> {
        let mut obj = object_clone_raw(&self.storage, STORAGE_DATA_PREFIX.list_scroll_position);
        obj.insert(
            id.to_string(),
            json_number(position.unwrap_or(0.0)),
        );
        self.storage
            .save_data(STORAGE_DATA_PREFIX.list_scroll_position, &Value::Object(obj))
    }

    pub fn remove_list_position(&self, id: &str) -> Result<(), StorageError> {
        let mut obj = object_clone_raw(&self.storage, STORAGE_DATA_PREFIX.list_scroll_position);
        obj.remove(id);
        self.storage
            .save_data(STORAGE_DATA_PREFIX.list_scroll_position, &Value::Object(obj))
    }

    pub fn overwrite_list_position(&self, ids: &[String]) -> Result<(), StorageError> {
        let mut obj = object_clone_raw(&self.storage, STORAGE_DATA_PREFIX.list_scroll_position);
        obj.retain(|id, _| ids.iter().any(|x| x == id));
        self.storage
            .save_data(STORAGE_DATA_PREFIX.list_scroll_position, &Value::Object(obj))
    }

    pub fn get_list_prev_select_id(&self) -> String {
        let stored = self
            .storage
            .get_data_raw(STORAGE_DATA_PREFIX.list_prev_select_id)
            .and_then(|v| v.as_str().map(str::to_string));
        let value = stored.unwrap_or_else(|| LIST_IDS_LOVE.to_string());
        if value == LEGACY_DEFAULT_LIST_ID || value.is_empty() {
            LIST_IDS_LOVE.to_string()
        } else {
            value
        }
    }

    pub fn save_list_prev_select_id(&self, id: &str) -> Result<(), StorageError> {
        self.storage
            .save_data(STORAGE_DATA_PREFIX.list_prev_select_id, &json!(id))
    }

    // ---------- 列表更新信息 ----------
    pub fn get_list_update_info(&self) -> Value {
        self.storage
            .get_data_raw(STORAGE_DATA_PREFIX.list_update_info)
            .filter(|v| v.is_object())
            .unwrap_or_else(|| Value::Object(Map::new()))
    }

    pub fn save_list_update_info(&self, info: &Value) -> Result<(), StorageError> {
        self.storage
            .save_data(STORAGE_DATA_PREFIX.list_update_info, info)
    }

    fn mutate_update_entry(
        &self,
        id: &str,
        mutate: impl FnOnce(&mut Map<String, Value>),
    ) -> Result<(), StorageError> {
        let mut obj = object_clone_raw(&self.storage, STORAGE_DATA_PREFIX.list_update_info);
        let mut target = match obj.get(id) {
            Some(Value::Object(m)) => m.clone(),
            _ => {
                let mut default_entry = Map::new();
                default_entry.insert("updateTime".to_string(), Value::from(0));
                default_entry.insert("isAutoUpdate".to_string(), Value::Bool(false));
                default_entry
            }
        };
        mutate(&mut target);
        obj.insert(id.to_string(), Value::Object(target));
        self.save_list_update_info(&Value::Object(obj))
    }

    pub fn set_list_auto_update(&self, id: &str, enable: bool) -> Result<(), StorageError> {
        self.mutate_update_entry(id, |entry| {
            entry.insert("isAutoUpdate".to_string(), Value::Bool(enable));
        })
    }

    pub fn set_list_update_time(&self, id: &str, time: i64) -> Result<(), StorageError> {
        self.mutate_update_entry(id, |entry| {
            entry.insert("updateTime".to_string(), Value::from(time));
        })
    }

    pub fn remove_list_update_info(&self, id: &str) -> Result<(), StorageError> {
        let mut obj = object_clone_raw(&self.storage, STORAGE_DATA_PREFIX.list_update_info);
        obj.remove(id);
        self.save_list_update_info(&Value::Object(obj))
    }

    pub fn overwrite_list_update_info(&self, ids: &[String]) -> Result<(), StorageError> {
        let mut obj = object_clone_raw(&self.storage, STORAGE_DATA_PREFIX.list_update_info);
        obj.retain(|id, _| ids.iter().any(|x| x == id));
        self.save_list_update_info(&Value::Object(obj))
    }

    // ---------- 忽略版本 / 官方版本提醒 ----------
    pub fn save_ignore_version(&self, version: Option<&str>) -> Result<(), StorageError> {
        match version {
            None => self.storage.remove_data(STORAGE_DATA_PREFIX.ignore_version),
            Some(v) => self
                .storage
                .save_data(STORAGE_DATA_PREFIX.ignore_version, &json!(v)),
        }
    }

    pub fn get_ignore_version(&self) -> Option<String> {
        self.storage
            .get_data_raw(STORAGE_DATA_PREFIX.ignore_version)
            .and_then(|v| v.as_str().map(str::to_string))
    }

    pub fn save_ignore_version_fail_tip_time(&self, time: Option<i64>) -> Result<(), StorageError> {
        match time {
            None => self
                .storage
                .remove_data(STORAGE_DATA_PREFIX.ignore_version_fail_tip_time),
            Some(t) => self.storage.save_data(
                STORAGE_DATA_PREFIX.ignore_version_fail_tip_time,
                &Value::from(t),
            ),
        }
    }

    pub fn get_ignore_version_fail_tip_time(&self) -> i64 {
        match self
            .storage
            .get_data_raw(STORAGE_DATA_PREFIX.ignore_version_fail_tip_time)
        {
            Some(Value::Number(n)) => n.as_f64().filter(|f| f.is_finite()).map(|f| f.trunc() as i64).unwrap_or(0),
            _ => 0,
        }
    }

    pub fn save_official_version_shown(&self, version: Option<&str>) -> Result<(), StorageError> {
        match version {
            None => self
                .storage
                .remove_data(STORAGE_DATA_PREFIX.official_version_shown),
            Some(v) => self
                .storage
                .save_data(STORAGE_DATA_PREFIX.official_version_shown, &json!(v)),
        }
    }

    pub fn get_official_version_shown(&self) -> Option<String> {
        self.storage
            .get_data_raw(STORAGE_DATA_PREFIX.official_version_shown)
            .and_then(|v| v.as_str().map(str::to_string))
    }

    // ---------- 存储路径 ----------
    pub fn save_open_storage_path(&self, path: &str) -> Result<(), StorageError> {
        if !path.is_empty() {
            self.storage
                .save_data(STORAGE_DATA_PREFIX.open_storage_path, &json!(path))
        } else {
            match self.storage.get_data_raw(STORAGE_DATA_PREFIX.open_storage_path) {
                Some(v) if !v.is_null() => self.storage.remove_data(STORAGE_DATA_PREFIX.open_storage_path),
                _ => Ok(()),
            }
        }
    }

    pub fn get_open_storage_path(&self) -> Option<String> {
        match self.storage.get_data_raw(STORAGE_DATA_PREFIX.open_storage_path) {
            Some(Value::String(s)) => Some(s),
            _ => None,
        }
    }

    // ---------- 搜索 / 歌单 / 排行榜设置 ----------
    pub fn get_search_setting(&self) -> Value {
        self.storage
            .get_data_raw(STORAGE_DATA_PREFIX.search_setting)
            .filter(|v| v.is_object())
            .unwrap_or_else(|| default_setting_value("search"))
    }

    pub fn save_search_setting(&self, setting: &Value) -> Result<bool, StorageError> {
        let Some(incoming) = setting.as_object() else {
            return Ok(false);
        };
        let mut current_map = self
            .get_search_setting()
            .as_object()
            .cloned()
            .unwrap_or_default();
        let mut required = false;
        for key in ["source", "type", "temp_source"] {
            if let Some(v) = incoming.get(key).filter(|v| js_truthy(v)) {
                if current_map.get(key) != Some(v) {
                    required = true;
                }
            }
        }
        if !required {
            return Ok(false);
        }
        for (k, v) in incoming {
            current_map.insert(k.clone(), v.clone());
        }
        self.storage
            .save_data(STORAGE_DATA_PREFIX.search_setting, &Value::Object(current_map))?;
        Ok(true)
    }

    pub fn get_search_history(&self) -> Vec<String> {
        match self.storage.get_data_raw(STORAGE_DATA_PREFIX.search_history_list) {
            Some(Value::Array(arr)) => arr
                .into_iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect(),
            _ => Vec::new(),
        }
    }

    pub fn save_search_history(&self, history: &[String]) -> Result<(), StorageError> {
        let arr: Vec<Value> = history.iter().map(|s| Value::String(s.clone())).collect();
        self.storage
            .save_data(STORAGE_DATA_PREFIX.search_history_list, &Value::Array(arr))
    }

    pub fn get_song_list_setting(&self) -> Value {
        self.storage
            .get_data_raw(STORAGE_DATA_PREFIX.songlist_setting)
            .filter(|v| v.is_object())
            .unwrap_or_else(|| default_setting_value("songList"))
    }

    pub fn save_song_list_setting(&self, setting: &Value) -> Result<(), StorageError> {
        let mut merged = self
            .get_song_list_setting()
            .as_object()
            .cloned()
            .unwrap_or_default();
        if let Some(obj) = setting.as_object() {
            for (k, v) in obj {
                merged.insert(k.clone(), v.clone());
            }
        }
        self.storage
            .save_data(STORAGE_DATA_PREFIX.songlist_setting, &Value::Object(merged))
    }

    pub fn get_leaderboard_setting(&self) -> Value {
        self.storage
            .get_data_raw(STORAGE_DATA_PREFIX.leaderboard_setting)
            .filter(|v| v.is_object())
            .unwrap_or_else(|| default_setting_value("leaderboard"))
    }

    pub fn save_leaderboard_setting(&self, setting: &Value) -> Result<(), StorageError> {
        let mut merged = self
            .get_leaderboard_setting()
            .as_object()
            .cloned()
            .unwrap_or_default();
        if let Some(obj) = setting.as_object() {
            for (k, v) in obj {
                merged.insert(k.clone(), v.clone());
            }
        }
        self.storage
            .save_data(STORAGE_DATA_PREFIX.leaderboard_setting, &Value::Object(merged))
    }

    pub fn get_view_prev_state(&self) -> Value {
        self.storage
            .get_data_raw(STORAGE_DATA_PREFIX.view_prev_state)
            .filter(|v| v.is_object())
            .unwrap_or_else(|| default_setting_value("viewPrevState"))
    }

    pub fn save_view_prev_state(&self, state: &Value) -> Result<(), StorageError> {
        self.storage
            .save_data(STORAGE_DATA_PREFIX.view_prev_state, state)
    }

    // ---------- 用户列表 / 歌曲列表 ----------
    pub fn get_user_lists(&self) -> Vec<Value> {
        static ID_FIX: OnceLock<Regex> = OnceLock::new();
        let re = ID_FIX.get_or_init(|| Regex::new(r"\.0$").unwrap());
        let mut list = match self.storage.get_data_raw(STORAGE_DATA_PREFIX.user_list) {
            Some(Value::Array(arr)) => arr,
            _ => Vec::new(),
        };
        for info in &mut list {
            if let Some(obj) = info.as_object_mut() {
                if let Some(source_list_id) = obj.get("sourceListId").and_then(Value::as_str) {
                    if source_list_id.ends_with(".0") {
                        let fixed = re.replace(source_list_id, "").into_owned();
                        obj.insert("sourceListId".to_string(), Value::String(fixed));
                    }
                }
            }
        }
        list
    }

    pub fn save_user_list(&self, list_info: &[Value]) -> Result<(), StorageError> {
        self.storage
            .save_data(STORAGE_DATA_PREFIX.user_list, &Value::Array(list_info.to_vec()))
    }

    pub fn get_list_musics(&self, list_id: &str) -> Vec<Value> {
        let key = format!("{}{}", STORAGE_DATA_PREFIX.list, list_id);
        match self.storage.get_data_raw(&key) {
            Some(Value::Array(arr)) => arr,
            _ => Vec::new(),
        }
    }

    pub fn save_list_musics(&self, list_data: &[(String, Vec<Value>)]) -> Result<(), StorageError> {
        if list_data.len() > 1 {
            let datas: Vec<(String, Value)> = list_data
                .iter()
                .map(|(id, _)| format!("{}{}", STORAGE_DATA_PREFIX.list, id))
                .zip(list_data.iter().map(|(_, musics)| Value::Array(musics.clone())))
                .collect();
            self.storage.save_data_multiple(&datas)
        } else if let Some((id, musics)) = list_data.first() {
            self.storage.save_data(
                &format!("{}{}", STORAGE_DATA_PREFIX.list, id),
                &Value::Array(musics.clone()),
            )
        } else {
            Ok(())
        }
    }

    pub fn remove_list_musics(&self, ids: &[String]) -> Result<(), StorageError> {
        if ids.is_empty() {
            return Ok(());
        }
        if ids.len() > 1 {
            let keys: Vec<String> = ids
                .iter()
                .map(|id| format!("{}{}", STORAGE_DATA_PREFIX.list, id))
                .collect();
            self.storage.remove_data_multiple(&keys)
        } else {
            self.storage
                .remove_data(&format!("{}{}", STORAGE_DATA_PREFIX.list, ids[0]))
        }
    }

    // ---------- URL / 子源缓存 ----------
    pub fn is_music_source_disabled(&self, source_id: Option<&str>, now_ms: i64) -> bool {
        let Some(source_id) = source_id.filter(|s| !s.is_empty()) else {
            return false;
        };
        let Some(state) = read_source_health_controls(&self.storage, now_ms) else {
            return false;
        };
        state
            .get("controls")
            .and_then(Value::as_object)
            .and_then(|c| c.get(source_id))
            .and_then(Value::as_object)
            .and_then(|entry| entry.get("enabled"))
            .and_then(Value::as_bool)
            == Some(false)
    }

    pub fn has_music_url_by_music(&self, music_info: &Value) -> bool {
        self.has_music_url_by_music_at(music_info, chrono::Utc::now().timestamp_millis())
    }

    pub fn has_music_url_by_music_at(&self, music_info: &Value, now_ms: i64) -> bool {
        let id = music_id_string(music_info);
        let keys: Vec<String> = QUALITYS
            .iter()
            .map(|q| music_storage_key(STORAGE_DATA_PREFIX.music_url, &id, q))
            .collect();
        keys.iter().enumerate().any(|(i, key)| {
            let raw = self.storage.get_data_raw(key);
            !parse_stored_music_url(raw.as_ref(), QUALITYS[i], now_ms).is_empty()
        })
    }

    pub fn clear_music_url_by_music(&self, music_info: &Value) -> Result<(), StorageError> {
        let id = music_id_string(music_info);
        let mut keys: Vec<String> = QUALITYS
            .iter()
            .map(|q| music_storage_key(STORAGE_DATA_PREFIX.music_url, &id, q))
            .collect();
        keys.extend(
            QUALITYS
                .iter()
                .map(|q| music_storage_key(STORAGE_DATA_PREFIX.music_source, &id, q)),
        );
        self.storage.remove_data_multiple(&keys)
    }

    pub fn get_music_url(&self, music_info: &Value, quality_type: &str, now_ms: i64) -> String {
        let key = music_storage_key(STORAGE_DATA_PREFIX.music_url, &music_id_string(music_info), quality_type);
        let raw = self.storage.get_data_raw(&key);
        let url = parse_stored_music_url(raw.as_ref(), quality_type, now_ms);
        if url.is_empty() && raw.is_some() {
            let _ = self.storage.remove_data(&key);
        }
        url
    }

    pub fn save_music_url(
        &self,
        music_info: &Value,
        quality_type: &str,
        url: &str,
        now_ms: i64,
    ) -> Result<(), StorageError> {
        let key = music_storage_key(STORAGE_DATA_PREFIX.music_url, &music_id_string(music_info), quality_type);
        self.storage
            .save_data(&key, &json!({"url": url, "ts": now_ms}))
    }

    pub fn save_music_source(
        &self,
        music_info: &Value,
        quality_type: &str,
        source: &Value,
    ) -> Result<(), StorageError> {
        let key = music_storage_key(STORAGE_DATA_PREFIX.music_source, &music_id_string(music_info), quality_type);
        self.storage.save_data(&key, source)
    }

    pub fn get_store_music_source(&self, music_info: &Value, quality_type: &str) -> Option<Value> {
        let key = music_storage_key(STORAGE_DATA_PREFIX.music_source, &music_id_string(music_info), quality_type);
        self.storage.get_data_raw(&key)
    }

    pub fn clear_music_url(&self, keys: Option<&[String]>) -> Result<(), StorageError> {
        let keys_vec: Vec<String> = match keys {
            Some(keys) => keys.to_vec(),
            None => self
                .storage
                .get_all_keys()?
                .into_iter()
                .filter(|k| k.starts_with(STORAGE_DATA_PREFIX.music_url))
                .collect(),
        };
        self.storage.remove_data_multiple(&keys_vec)?;
        let source_keys: Vec<String> = keys_vec
            .iter()
            .map(|k| k.replace(STORAGE_DATA_PREFIX.music_url, STORAGE_DATA_PREFIX.music_source))
            .filter(|k| k.starts_with(STORAGE_DATA_PREFIX.music_source))
            .collect();
        if !source_keys.is_empty() {
            self.storage.remove_data_multiple(&source_keys)?;
        }
        Ok(())
    }

    pub fn clear_music_url_by_source(&self, source_id: &str) -> Result<(), StorageError> {
        if source_id.is_empty() {
            return Ok(());
        }
        let source_prefix = STORAGE_DATA_PREFIX.music_source;
        let url_prefix = STORAGE_DATA_PREFIX.music_url;
        let keys: Vec<String> = self
            .storage
            .get_all_keys()?
            .into_iter()
            .filter(|k| k.starts_with(source_prefix))
            .collect();
        let mut remove_keys: Vec<String> = Vec::new();
        for key in keys {
            let source = self.storage.get_data_raw(&key);
            let id = source
                .as_ref()
                .and_then(Value::as_object)
                .and_then(|o| o.get("id"))
                .and_then(Value::as_str);
            if id != Some(source_id) {
                continue;
            }
            remove_keys.push(key.clone());
            remove_keys.push(format!("{url_prefix}{}", &key[source_prefix.len()..]));
        }
        if !remove_keys.is_empty() {
            self.storage.remove_data_multiple(&remove_keys)?;
        }
        Ok(())
    }

    pub fn delete_music_url(
        &self,
        music_info: &Value,
        quality_type: &str,
    ) -> Result<(), StorageError> {
        let key = music_storage_key(STORAGE_DATA_PREFIX.music_url, &music_id_string(music_info), quality_type);
        self.clear_music_url(Some(&[key]))
    }

    // ---------- 歌词 / 其他源缓存 / 不喜欢规则 ----------
    pub fn get_lyric(&self, music_info: &Value) -> Value {
        let id = music_id_string(music_info);
        self.storage
            .get_data_raw(&format!("{}{}", STORAGE_DATA_PREFIX.lyric, id))
            .filter(|v| v.is_object())
            .unwrap_or_else(|| json!({"lyric": ""}))
    }

    pub fn save_lyric(&self, music_info: &Value, lyric_info: &Value) -> Result<(), StorageError> {
        let id = music_id_string(music_info);
        self.storage
            .save_data(&format!("{}{}", STORAGE_DATA_PREFIX.lyric, id), lyric_info)
    }

    pub fn clear_lyric(&self, keys: Option<&[String]>) -> Result<(), StorageError> {
        let keys_vec: Vec<String> = match keys {
            Some(keys) => keys.to_vec(),
            None => self
                .storage
                .get_all_keys()?
                .into_iter()
                .filter(|k| k.starts_with(STORAGE_DATA_PREFIX.lyric))
                .collect(),
        };
        self.storage.remove_data_multiple(&keys_vec)
    }

    pub fn save_edited_lyric(&self, music_info: &Value, lyric_info: &Value) -> Result<(), StorageError> {
        let id = music_id_string(music_info);
        self.storage.save_data(
            &format!("{}{}_edited", STORAGE_DATA_PREFIX.lyric, id),
            lyric_info,
        )
    }

    pub fn clear_edited_lyric(&self) -> Result<(), StorageError> {
        let keys: Vec<String> = self
            .storage
            .get_all_keys()?
            .into_iter()
            .filter(|k| k.starts_with(STORAGE_DATA_PREFIX.lyric) && k.ends_with("_edited"))
            .collect();
        self.storage.remove_data_multiple(&keys)
    }

    pub fn get_player_lyric(&self, music_info: &Value) -> Value {
        let id = music_id_string(music_info);
        let keys = vec![
            format!("{}{}", STORAGE_DATA_PREFIX.lyric, id),
            format!("{}{}_edited", STORAGE_DATA_PREFIX.lyric, id),
        ];
        let got = self.storage.get_data_multiple(&keys).unwrap_or_default();
        let lrc_edited = got.get(1).and_then(|(_, v)| v.clone());
        let raw = got.get(0).and_then(|(_, v)| v.clone());
        let default = json!({"lyric": ""});
        let lyric_info = lrc_edited.clone().unwrap_or_else(|| default.clone());
        let raw_lyric_info = raw.clone().unwrap_or(default);
        let lyric_truthy = lyric_info
            .as_object()
            .and_then(|o| o.get("lyric"))
            .map(js_truthy)
            .unwrap_or(false);
        let mut result = if lyric_truthy {
            lyric_info.as_object().cloned().unwrap_or_default()
        } else {
            raw_lyric_info.as_object().cloned().unwrap_or_default()
        };
        result.insert("rawlrcInfo".to_string(), raw_lyric_info);
        Value::Object(result)
    }

    pub fn get_other_source(&self, id: &str) -> Vec<Value> {
        match self
            .storage
            .get_data_raw(&format!("{}{}", STORAGE_DATA_PREFIX.music_other_source, id))
        {
            Some(Value::Array(arr)) => arr,
            _ => Vec::new(),
        }
    }

    pub fn save_other_source(&self, id: &str, source_info: &[Value]) -> Result<(), StorageError> {
        self.storage.save_data(
            &format!("{}{}", STORAGE_DATA_PREFIX.music_other_source, id),
            &Value::Array(source_info.to_vec()),
        )
    }

    pub fn clear_other_source(&self, keys: Option<&[String]>) -> Result<(), StorageError> {
        let keys_vec: Vec<String> = match keys {
            Some(keys) => keys.to_vec(),
            None => self
                .storage
                .get_all_keys()?
                .into_iter()
                .filter(|k| k.starts_with(STORAGE_DATA_PREFIX.music_other_source))
                .collect(),
        };
        self.storage.remove_data_multiple(&keys_vec)
    }

    // ---------- 下载列表 ----------
    pub fn get_download_list(&self) -> Vec<Value> {
        match self.storage.get_data_raw(STORAGE_DATA_PREFIX.download_list) {
            Some(Value::Array(arr)) => arr,
            _ => Vec::new(),
        }
    }

    pub fn save_download_list(&self, list: &[Value]) -> Result<(), StorageError> {
        self.storage
            .save_data(STORAGE_DATA_PREFIX.download_list, &Value::Array(list.to_vec()))
    }

    pub fn get_dislike_list_rules(&self) -> String {
        self.storage
            .get_data_raw(STORAGE_DATA_PREFIX.dislike_list)
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default()
    }

    pub fn save_dislike_list_rules(&self, rules: &str) -> Result<(), StorageError> {
        self.storage
            .save_data(STORAGE_DATA_PREFIX.dislike_list, &json!(rules))
    }

    pub fn get_meta_cache(&self) -> Value {
        let mut other_source_keys = Vec::new();
        let mut lyric_keys = Vec::new();
        if let Ok(keys) = self.storage.get_all_keys() {
            for key in keys {
                if key.starts_with(STORAGE_DATA_PREFIX.music_other_source) {
                    other_source_keys.push(key);
                } else if key.starts_with(STORAGE_DATA_PREFIX.lyric) {
                    lyric_keys.push(key);
                }
            }
        }
        json!({"otherSourceKeys": other_source_keys, "lyricKeys": lyric_keys})
    }

    // ---------- 播放信息 / 文件夹 / 同步 ----------
    pub fn save_play_info(&self, play_info: &Value) -> Result<(), StorageError> {
        self.storage
            .save_data(STORAGE_DATA_PREFIX.play_info, play_info)
    }

    pub fn get_play_info(&self) -> Option<Value> {
        self.storage.get_data_raw(STORAGE_DATA_PREFIX.play_info)
    }

    pub fn set_selected_managed_folder(&self, uri: &str) -> Result<(), StorageError> {
        self.storage
            .save_data(STORAGE_DATA_PREFIX.selected_managed_folder, &json!(uri))
    }

    pub fn get_selected_managed_folder(&self) -> Option<String> {
        self.storage
            .get_data_raw(STORAGE_DATA_PREFIX.selected_managed_folder)
            .and_then(|v| v.as_str().map(str::to_string))
    }

    // ---------- 自定义音源（userApi） ----------
    pub fn get_user_api_list(&self) -> Vec<Value> {
        let mut apis = match self
            .storage
            .get_data_raw(STORAGE_DATA_PREFIX.user_api)
        {
            Some(Value::Array(arr)) => arr,
            _ => Vec::new(),
        };
        let mut updated = false;
        for info in &mut apis {
            if let Some(obj) = info.as_object_mut() {
                if obj.contains_key("script") {
                    obj.remove("script");
                    updated = true;
                }
            }
        }
        if updated {
            let _ = self.storage.save_data(
                STORAGE_DATA_PREFIX.user_api,
                &Value::Array(apis.clone()),
            );
        }
        apis
    }

    pub fn get_user_api_script(&self, id: &str) -> String {
        self.storage
            .get_data_raw(&format!("{}{}", STORAGE_DATA_PREFIX.user_api, id))
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default()
    }

    pub fn update_user_api(&self, id: &str, script: &str) -> Result<Value, UserApiError> {
        let Some(header) = extract_header(script) else {
            return Err(UserApiError::HeaderMissing);
        };
        let mut apis = self.get_user_api_list();
        let Some(target_index) = apis.iter().position(|api| {
            api.as_object().and_then(|o| o.get("id")).and_then(Value::as_str) == Some(id)
        }) else {
            return Err(UserApiError::TargetMissing);
        };
        let parsed = Value::Object(match_info(header));
        let next = build_overwritten_api_info(&apis[target_index], &parsed);
        apis[target_index] = next.clone();
        let _ = self.storage.save_data_multiple(&[
            (STORAGE_DATA_PREFIX.user_api.to_string(), Value::Array(apis)),
            (
                format!("{}{}", STORAGE_DATA_PREFIX.user_api, id),
                Value::String(script.to_string()),
            ),
        ]);
        Ok(next)
    }

    pub fn add_user_api(
        &self,
        script: &str,
        now_ms: i64,
        locale_string: &str,
        random_3: &str,
    ) -> Result<Value, UserApiError> {
        let Some(header) = extract_header(script) else {
            return Err(UserApiError::HeaderMissing);
        };
        let mut parsed = match_info(header);
        let has_name = parsed
            .get("name")
            .and_then(Value::as_str)
            .map(|s| !s.is_empty())
            .unwrap_or(false);
        if !has_name {
            parsed.insert(
                "name".to_string(),
                Value::String(format!("user_api_{locale_string}")),
            );
        }
        let id = format!("user_api_{random_3}_{now_ms}");
        let mut info = Map::new();
        info.insert("id".to_string(), Value::String(id.clone()));
        for (k, v) in parsed {
            info.insert(k, v);
        }
        info.insert("allowShowUpdateAlert".to_string(), Value::Bool(true));
        let api_info = Value::Object(info);
        let mut apis = self.get_user_api_list();
        apis.push(api_info.clone());
        let _ = self.storage.save_data_multiple(&[
            (STORAGE_DATA_PREFIX.user_api.to_string(), Value::Array(apis)),
            (
                format!("{}{}", STORAGE_DATA_PREFIX.user_api, id),
                Value::String(script.to_string()),
            ),
        ]);
        Ok(api_info)
    }

    pub fn remove_user_api(&self, ids: &[String]) -> Vec<Value> {
        let mut apis = self.get_user_api_list();
        let mut keys_to_remove: Vec<String> = Vec::new();
        let mut index = apis.len() as isize - 1;
        while index >= 0 {
            let idx = index as usize;
            let api_id = apis[idx]
                .as_object()
                .and_then(|o| o.get("id"))
                .and_then(Value::as_str)
                .map(str::to_string);
            if let Some(api_id) = api_id {
                if ids.iter().any(|x| x == &api_id) {
                    keys_to_remove.push(format!("{}{}", STORAGE_DATA_PREFIX.user_api, api_id));
                    apis.remove(idx);
                }
            }
            index -= 1;
        }
        let _ = self
            .storage
            .save_data(STORAGE_DATA_PREFIX.user_api, &Value::Array(apis.clone()));
        if !keys_to_remove.is_empty() {
            let _ = self.storage.remove_data_multiple(&keys_to_remove);
        }
        apis
    }

    pub fn set_user_api_allow_show_update_alert(&self, id: &str, enable: bool) {
        let mut apis = self.get_user_api_list();
        if let Some(target) = apis.iter_mut().find(|api| {
            api.as_object().and_then(|o| o.get("id")).and_then(Value::as_str) == Some(id)
        }) {
            if let Some(obj) = target.as_object_mut() {
                obj.insert("allowShowUpdateAlert".to_string(), Value::Bool(enable));
                let _ = self
                    .storage
                    .save_data(STORAGE_DATA_PREFIX.user_api, &Value::Array(apis));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::storage::MemoryStorage;

    fn store() -> DataStore {
        DataStore::new(Storage::new(MemoryStorage::new()))
    }

    #[test]
    fn settings_and_positions() {
        let ds = store();
        assert_eq!(ds.get_font_size(), 1.0);
        ds.save_font_size(1.2).unwrap();
        assert_eq!(ds.get_font_size(), 1.2);
        assert_eq!(ds.get_list_prev_select_id(), "love");
        ds.save_list_prev_select_id("default").unwrap();
        assert_eq!(ds.get_list_prev_select_id(), "love");
        ds.save_list_prev_select_id("u1").unwrap();
        assert_eq!(ds.get_list_prev_select_id(), "u1");
        ds.save_list_position("a", Some(12.0)).unwrap();
        ds.save_list_position("b", None).unwrap();
        assert_eq!(ds.get_list_position("a"), 12.0);
        assert_eq!(ds.get_list_position("b"), 0.0);
        ds.overwrite_list_position(&["b".into()]).unwrap();
        assert_eq!(ds.get_list_position("a"), 0.0);
        assert_eq!(ds.get_list_position("b"), 0.0);

        ds.set_list_update_time("u1", 100).unwrap();
        ds.set_list_auto_update("u1", true).unwrap();
        let info = ds.get_list_update_info();
        assert_eq!(info["u1"]["updateTime"], json!(100));
        assert_eq!(info["u1"]["isAutoUpdate"], json!(true));
        ds.remove_list_update_info("u1").unwrap();
        assert!(ds.get_list_update_info().as_object().unwrap().is_empty());

        assert_eq!(ds.get_search_setting()["source"], json!("all"));
        assert!(!ds.save_search_setting(&json!({"source": "all"})).unwrap());
        assert!(ds.save_search_setting(&json!({"source": "kw"})).unwrap());
        assert_eq!(ds.get_search_setting()["source"], json!("kw"));
        assert_eq!(ds.get_search_setting()["type"], json!("music"));
        ds.save_search_history(&["a".into(), "b".into()]).unwrap();
        assert_eq!(ds.get_search_history(), vec!["a".to_string(), "b".to_string()]);
        ds.save_song_list_setting(&json!({"sortId": "hot"})).unwrap();
        assert_eq!(ds.get_song_list_setting()["sortId"], json!("hot"));
        assert_eq!(ds.get_leaderboard_setting()["boardId"], json!("kw__16"));
    }

    #[test]
    fn url_cache_ttl_and_source_cleanup() {
        let ds = store();
        let music = json!({"id": "kw_123"});
        let now = 1_000_000_000i64;
        assert_eq!(ds.get_music_url(&music, "128k", now), "");
        ds.save_music_url(&music, "128k", "https://x/a", now).unwrap();
        assert_eq!(ds.get_music_url(&music, "128k", now + 1000), "https://x/a");
        assert!(ds.has_music_url_by_music_at(&music, now + 1000));
        // future timestamp within tolerance accepted
        assert_eq!(ds.get_music_url(&music, "128k", now - 60 * 1000), "https://x/a");
        // 320k ttl 30m, 128k 6h
        ds.save_music_url(&music, "320k", "https://x/b", now).unwrap();
        assert_eq!(ds.get_music_url(&music, "320k", now + 31 * 60 * 1000), "");
        // clock skew beyond 5min tolerance -> expired and cleaned
        assert_eq!(ds.get_music_url(&music, "128k", now - 6 * 60 * 1000), "");
        assert_eq!(ds.get_music_url(&music, "128k", now + 1000), "");

        ds.save_music_source(&music, "128k", &json!({"id": "s1", "name": "源1"})).unwrap();
        ds.save_music_url(&music, "128k", "https://x/a", now).unwrap();
        ds.clear_music_url_by_source("s1").unwrap();
        assert_eq!(ds.get_store_music_source(&music, "128k"), None);
        assert_eq!(ds.get_music_url(&music, "128k", now + 1000), "");

        assert_eq!(parse_stored_music_url(Some(&json!("old-string")), "128k", now), "");
        assert_eq!(parse_stored_music_url(Some(&json!({"url": "u", "ts": now})), "flac", now + 30 * 60 * 1000 + 1), "");
    }

    #[test]
    fn lyrics_user_api_lists_and_sync_data() {
        let ds = store();
        let music = json!({"id": "wy_1"});
        assert_eq!(ds.get_lyric(&music), json!({"lyric": ""}));
        ds.save_lyric(&music, &json!({"lyric": "raw"})).unwrap();
        let player = ds.get_player_lyric(&music);
        assert_eq!(player["lyric"], json!("raw"));
        assert_eq!(player["rawlrcInfo"]["lyric"], json!("raw"));
        ds.save_edited_lyric(&music, &json!({"lyric": "edited"})).unwrap();
        assert_eq!(ds.get_player_lyric(&music)["lyric"], json!("edited"));
        ds.clear_edited_lyric().unwrap();
        assert_eq!(ds.get_player_lyric(&music)["lyric"], json!("raw"));

        ds.save_user_list(&[json!({"id": "u1", "name": "L", "sourceListId": "123.0"})]).unwrap();
        assert_eq!(ds.get_user_lists()[0]["sourceListId"], json!("123"));
        ds.save_list_musics(&[
            ("default".into(), vec![json!({"id": "a"})]),
            ("love".into(), vec![json!({"id": "b"})]),
        ])
        .unwrap();
        assert_eq!(ds.get_list_musics("default").len(), 1);
        ds.remove_list_musics(&["default".into(), "love".into()]).unwrap();
        assert!(ds.get_list_musics("love").is_empty());


        let script = "/**\n * @name Test Source\n * @version v1.2.0\n * @description hello world\n */\ncode";
        let added = ds.add_user_api(script, 12345, "2026/1/1", "001").unwrap();
        assert_eq!(added["name"], json!("Test Source"));
        assert_eq!(added["version"], json!("v1.2.0"));
        let id = added["id"].as_str().unwrap().to_string();
        assert_eq!(ds.get_user_api_script(&id), script);
        assert_eq!(ds.get_user_api_list().len(), 1);
        let updated = ds
            .update_user_api(&id, "/**\n * @name New Name\n * @version 2.0\n */\nnew")
            .unwrap();
        assert_eq!(updated["name"], json!("New Name"));
        assert_eq!(updated["id"], json!(id));
        assert_eq!(updated["allowShowUpdateAlert"], json!(true));
        assert!(matches!(ds.add_user_api("no header", 1, "", "1"), Err(UserApiError::HeaderMissing)));
        assert!(matches!(ds.update_user_api("missing", script), Err(UserApiError::TargetMissing)));
        let remaining = ds.remove_user_api(&[id.clone()]);
        assert!(remaining.is_empty());
        assert_eq!(ds.get_user_api_script(&id), "");
    }
}