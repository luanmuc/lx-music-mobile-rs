//! 对应原 `src/plugins/storage.ts`。
//!
//! 保持原版的分片键规则与容错语义：
//! - 单 key JSON 长度（UTF-16 码元）超过 500000 时分片；
//! - 新分片索引前缀 `@___PART_A___`（JSON 数组），兼容旧前缀 `@___PART___`（逗号分隔）；
//! - 读取损坏数据按空值处理并清除；写入先整体写入新数据，再清理旧分片。

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use serde::de::DeserializeOwned;
use serde_json::Value;
use thiserror::Error;

pub const PART_KEY_PREFIX: &str = "@___PART___";
pub const PART_KEY_ARR_PREFIX: &str = "@___PART_A___";
const KEY_SPLIT: char = ',';
const LIMIT: usize = 500_000;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("storage backend error: {0}")]
    Backend(String),
}

impl StorageError {
    pub fn backend(msg: impl Into<String>) -> Self {
        Self::Backend(msg.into())
    }
}

pub trait StorageProvider: Send + Sync {
    fn get_raw(&self, key: &str) -> Result<Option<String>, StorageError>;
    fn set_raw(&self, key: &str, value: &str) -> Result<(), StorageError>;
    fn remove_raw(&self, key: &str) -> Result<(), StorageError>;
    fn all_keys(&self) -> Result<Vec<String>, StorageError>;
    fn multi_set(&self, items: &[(String, String)]) -> Result<(), StorageError>;
    fn multi_remove(&self, keys: &[String]) -> Result<(), StorageError>;
    fn clear(&self) -> Result<(), StorageError>;

    fn multi_get(&self, keys: &[String]) -> Result<Vec<(String, Option<String>)>, StorageError> {
        let mut out = Vec::with_capacity(keys.len());
        for key in keys {
            out.push((key.clone(), self.get_raw(key)?));
        }
        Ok(out)
    }
}

#[derive(Clone)]
pub struct Storage {
    backend: Arc<dyn StorageProvider>,
}

fn build_data(key: &str, value: &Value, datas: &mut Vec<(String, String)>) {
    let value_str = serde_json::to_string(value).unwrap_or_else(|_| "null".to_string());
    let units: Vec<u16> = value_str.encode_utf16().collect();
    if units.len() <= LIMIT {
        datas.push((key.to_string(), value_str));
        return;
    }
    let part_keys_len = units.len() / LIMIT;
    for i in 0..=part_keys_len {
        let start = i * LIMIT;
        let end = ((i + 1) * LIMIT).min(units.len());
        let part = if start < units.len() {
            String::from_utf16_lossy(&units[start..end])
        } else {
            String::new()
        };
        let part_key = format!("{PART_KEY_ARR_PREFIX}{key}{i}");
        datas.push((part_key.clone(), part));
    }
    let part_keys: Vec<String> = (0..=part_keys_len)
        .map(|i| format!("{PART_KEY_ARR_PREFIX}{key}{i}"))
        .collect();
    let index_value = format!(
        "{PART_KEY_ARR_PREFIX}{}",
        serde_json::to_string(&part_keys).unwrap_or_else(|_| "[]".to_string())
    );
    datas.push((key.to_string(), index_value));
}

impl Storage {
    pub fn new(backend: impl StorageProvider + 'static) -> Self {
        Self { backend: Arc::new(backend) }
    }

    pub fn from_arc(backend: Arc<dyn StorageProvider>) -> Self {
        Self { backend }
    }

    /// 后端实例身份（用于镜像原版 WeakMap<storage, cache> 的写缓存）。
    pub(crate) fn backend_identity(&self) -> usize {
        Arc::as_ptr(&self.backend) as *const () as usize
    }

    fn handle_get_data(&self, part_keys: &str) -> Result<Value, String> {
        let keys: Vec<String> = if let Some(rest) = part_keys.strip_prefix(PART_KEY_PREFIX) {
            // 旧格式：@___PART___key1,key2
            rest.split(KEY_SPLIT).map(|s| s.to_string()).collect()
        } else {
            // 新格式：@___PART_A___["key1","key2"]
            let rest = part_keys.strip_prefix(PART_KEY_ARR_PREFIX).ok_or_else(|| "invalid part index".to_string())?;
            serde_json::from_str::<Vec<String>>(rest).map_err(|e| e.to_string())?
        };
        let datas = self.backend.multi_get(&keys).map_err(|e| e.to_string())?;
        let joined: String = datas.into_iter().map(|(_, v)| v.unwrap_or_default()).collect();
        serde_json::from_str::<Value>(&joined).map_err(|e| e.to_string())
    }

    pub fn save_data(&self, key: &str, value: &Value) -> Result<(), StorageError> {
        let mut datas: Vec<(String, String)> = Vec::new();
        build_data(key, value, &mut datas);
        let new_keys: Vec<&str> = datas.iter().map(|(k, _)| k.as_str()).collect();

        // 读取旧索引（只在旧前缀格式下清理 stale 分片；行为与原版一致）
        let mut stale_keys: Vec<String> = Vec::new();
        match self.backend.get_raw(key) {
            Ok(Some(old_index)) if old_index.starts_with(PART_KEY_PREFIX) => {
                let old_parts = old_index
                    .strip_prefix(PART_KEY_PREFIX)
                    .unwrap_or_default()
                    .split(KEY_SPLIT);
                stale_keys = old_parts
                    .filter(|k| !new_keys.contains(k))
                    .map(|k| k.to_string())
                    .collect();
            }
            Ok(_) => {}
            Err(err) => {
                log::error!("storage error[saveData]: 读旧索引失败 {} {}", key, err);
            }
        }

        self.backend.multi_set(&datas).map_err(|err| {
            log::error!("storage error[saveData]: {} {}", key, err);
            err
        })?;

        if !stale_keys.is_empty() {
            if let Err(err) = self.backend.multi_remove(&stale_keys) {
                log::error!("storage error[saveData]: 清理旧分片失败 {} {}", key, err);
            }
        }
        Ok(())
    }

    /// 对应原 `getData<T>`：读失败/缺失/JSON null/数据损坏均返回 None；损坏时清除该 key。
    pub fn get_data_raw(&self, key: &str) -> Option<Value> {
        let value = match self.backend.get_raw(key) {
            Ok(v) => v,
            Err(err) => {
                log::error!("storage error[getData]: {} {}", key, err);
                return None;
            }
        };
        let Some(value) = value else { return None };
        if value.is_empty() {
            return None;
        }
        let parsed = if value.starts_with(PART_KEY_PREFIX) || value.starts_with(PART_KEY_ARR_PREFIX) {
            self.handle_get_data(&value)
        } else {
            serde_json::from_str::<Value>(&value).map_err(|e| e.to_string())
        };
        match parsed {
            Ok(v) => {
                if v.is_null() {
                    None
                } else {
                    Some(v)
                }
            }
            Err(err) => {
                log::error!("storage error[getData]: 数据损坏，已按空值处理并清除 {} {}", key, err);
                let _ = self.remove_data(key);
                None
            }
        }
    }

    pub fn get_data<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        let value = self.get_data_raw(key)?;
        match serde_json::from_value::<T>(value) {
            Ok(v) => Some(v),
            Err(err) => {
                log::error!("storage error[getData]: 类型不匹配，已按空值处理并清除 {} {}", key, err);
                let _ = self.remove_data(key);
                None
            }
        }
    }

    pub fn remove_data(&self, key: &str) -> Result<(), StorageError> {
        let value = self.backend.get_raw(key).map_err(|err| {
            log::error!("storage error[removeData]: {} {}", key, err);
            err
        })?;
        if let Some(value) = value {
            if !value.is_empty() {
                if value.starts_with(PART_KEY_PREFIX) {
                    let mut part_keys: Vec<String> = value
                        .strip_prefix(PART_KEY_PREFIX)
                        .unwrap_or_default()
                        .split(KEY_SPLIT)
                        .map(|s| s.to_string())
                        .collect();
                    part_keys.push(key.to_string());
                    return self.backend.multi_remove(&part_keys).map_err(|err| {
                        log::error!("storage error[removeData]: {} {}", key, err);
                        err
                    });
                } else if value.starts_with(PART_KEY_ARR_PREFIX) {
                    let mut part_keys: Vec<String> = match value.strip_prefix(PART_KEY_ARR_PREFIX) {
                        Some(rest) => match serde_json::from_str::<Vec<String>>(rest) {
                            Ok(v) => v,
                            Err(err) => {
                                log::error!("storage error[removeData]: 索引数据损坏，跳过子项清理 {} {}", key, err);
                                Vec::new()
                            }
                        },
                        None => Vec::new(),
                    };
                    part_keys.push(key.to_string());
                    return self.backend.multi_remove(&part_keys).map_err(|err| {
                        log::error!("storage error[removeData]: {} {}", key, err);
                        err
                    });
                }
            }
        }
        self.backend.remove_raw(key).map_err(|err| {
            log::error!("storage error[removeData]: {} {}", key, err);
            err
        })
    }

    pub fn get_all_keys(&self) -> Result<Vec<String>, StorageError> {
        self.backend.all_keys().map_err(|err| {
            log::error!("storage error[getAllKeys]: {}", err);
            err
        })
    }

    /// 对应原 `getDataMultiple`：返回顺序与入参一致；单项损坏按 None 处理并清除。
    pub fn get_data_multiple(&self, keys: &[String]) -> Result<Vec<(String, Option<Value>)>, StorageError> {
        let datas = self.backend.multi_get(keys).map_err(|err| {
            log::error!("storage error[getDataMultiple]: {}", err);
            err
        })?;
        let mut out = Vec::with_capacity(datas.len());
        for (key, value) in datas {
            let Some(value) = value else {
                out.push((key, None));
                continue;
            };
            if value.is_empty() {
                out.push((key, None));
                continue;
            }
            let parsed = if value.starts_with(PART_KEY_PREFIX) || value.starts_with(PART_KEY_ARR_PREFIX) {
                self.handle_get_data(&value)
            } else {
                serde_json::from_str::<Value>(&value).map_err(|e| e.to_string())
            };
            match parsed {
                Ok(v) => {
                    if v.is_null() {
                        out.push((key, None));
                    } else {
                        out.push((key, Some(v)));
                    }
                }
                Err(err) => {
                    log::error!("storage error[getDataMultiple]: 数据损坏，已按空值处理 {} {}", key, err);
                    let _ = self.remove_data(&key);
                    out.push((key, None));
                }
            }
        }
        Ok(out)
    }

    pub fn save_data_multiple(&self, datas: &[(String, Value)]) -> Result<(), StorageError> {
        let mut all_data: Vec<(String, String)> = Vec::new();
        for (key, value) in datas {
            build_data(key, value, &mut all_data);
        }
        let keys: Vec<String> = datas.iter().map(|(k, _)| k.clone()).collect();
        if let Err(err) = self.remove_data_multiple(&keys) {
            log::error!("storage error[saveDataMultiple]: {}", err);
            return Err(err);
        }
        self.backend.multi_set(&all_data).map_err(|err| {
            log::error!("storage error[saveDataMultiple]: {}", err);
            err
        })
    }

    pub fn remove_data_multiple(&self, keys: &[String]) -> Result<(), StorageError> {
        if keys.is_empty() {
            return Ok(());
        }
        let datas = self.backend.multi_get(keys)?;
        let mut all_keys: Vec<String> = Vec::new();
        for (key, value) in datas {
            all_keys.push(key.clone());
            if let Some(value) = value {
                if !value.is_empty() {
                    if let Some(rest) = value.strip_prefix(PART_KEY_PREFIX) {
                        all_keys.extend(rest.split(KEY_SPLIT).map(|s| s.to_string()));
                    } else if let Some(rest) = value.strip_prefix(PART_KEY_ARR_PREFIX) {
                        match serde_json::from_str::<Vec<String>>(rest) {
                            Ok(parts) => all_keys.extend(parts),
                            Err(err) => {
                                log::error!("storage error[removeDataMultiple]: 索引数据损坏，跳过子项清理 {} {}", key, err);
                            }
                        }
                    }
                }
            }
        }
        self.backend.multi_remove(&all_keys).map_err(|err| {
            log::error!("storage error[removeDataMultiple]: {}", err);
            err
        })
    }

    pub fn clear_all(&self) -> Result<(), StorageError> {
        self.backend.clear().map_err(|err| {
            log::error!("storage error[clearAll]: {}", err);
            err
        })
    }
}

/// 内存后端：用于单元测试与桌面开发。
#[derive(Default, Clone)]
pub struct MemoryStorage {
    inner: Arc<Mutex<BTreeMap<String, String>>>,
}

impl MemoryStorage {
    pub fn new() -> Self {
        Self::default()
    }
}

impl StorageProvider for MemoryStorage {
    fn get_raw(&self, key: &str) -> Result<Option<String>, StorageError> {
        Ok(self.inner.lock().unwrap().get(key).cloned())
    }

    fn set_raw(&self, key: &str, value: &str) -> Result<(), StorageError> {
        self.inner.lock().unwrap().insert(key.to_string(), value.to_string());
        Ok(())
    }

    fn remove_raw(&self, key: &str) -> Result<(), StorageError> {
        self.inner.lock().unwrap().remove(key);
        Ok(())
    }

    fn all_keys(&self) -> Result<Vec<String>, StorageError> {
        Ok(self.inner.lock().unwrap().keys().cloned().collect())
    }

    fn multi_set(&self, items: &[(String, String)]) -> Result<(), StorageError> {
        let mut guard = self.inner.lock().unwrap();
        for (k, v) in items {
            guard.insert(k.clone(), v.clone());
        }
        Ok(())
    }

    fn multi_remove(&self, keys: &[String]) -> Result<(), StorageError> {
        let mut guard = self.inner.lock().unwrap();
        for k in keys {
            guard.remove(k);
        }
        Ok(())
    }

    fn clear(&self) -> Result<(), StorageError> {
        self.inner.lock().unwrap().clear();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn round_trip_small_and_large_values() {
        let storage = Storage::new(MemoryStorage::new());
        storage.save_data("@setting_v1", &json!({"a": 1, "b": "中文"})).unwrap();
        assert_eq!(storage.get_data_raw("@setting_v1"), Some(json!({"a": 1, "b": "中文"})));
        assert_eq!(storage.get_data::<String>("missing"), None);

        let big = "x".repeat(LIMIT + 123);
        storage.save_data("big", &json!(big)).unwrap();
        let back = storage.get_data::<String>("big").unwrap();
        assert_eq!(back.len(), LIMIT + 123);
        assert_eq!(back, big);
    }

    #[test]
    fn handles_legacy_part_prefix() {
        let backend = MemoryStorage::new();
        let storage = Storage::new(backend.clone());
        // old format key list is comma-separated: @___PART___key1,key2
        backend.set_raw("k1", "[\"he".into()).unwrap();
        backend.set_raw("k2", "llo\"]".into()).unwrap();
        backend.set_raw("legacy_index", "@___PART___k1,k2".into()).unwrap();
        assert_eq!(storage.get_data_raw("legacy_index"), Some(json!(["hello"])));

        // 覆盖旧分片索引数据时，应清理旧索引指向的孤儿分片
        backend.set_raw("legacy", "@___PART___k1,k2".into()).unwrap();
        storage.save_data("legacy", &json!({"ok": true})).unwrap();
        assert_eq!(storage.get_data_raw("legacy"), Some(json!({"ok": true})));
        assert!(backend.get_raw("k1").unwrap().is_none());
        assert!(backend.get_raw("k2").unwrap().is_none());
    }

    #[test]
    fn corrupted_data_is_removed() {
        let backend = MemoryStorage::new();
        backend.set_raw("bad", "{not json".into()).unwrap();
        let storage = Storage::new(backend.clone());
        assert_eq!(storage.get_data_raw("bad"), None);
        assert_eq!(backend.get_raw("bad").unwrap(), None);
    }

    #[test]
    fn multiple_get_and_remove() {
        let storage = Storage::new(MemoryStorage::new());
        storage
            .save_data_multiple(&[("a".into(), json!(1)), ("b".into(), json!("x"))])
            .unwrap();
        let got = storage.get_data_multiple(&["a".into(), "b".into(), "c".into()]).unwrap();
        assert_eq!(got[0].1, Some(json!(1)));
        assert_eq!(got[1].1, Some(json!("x")));
        assert_eq!(got[2].1, None);
        storage.remove_data_multiple(&["a".into(), "b".into()]).unwrap();
        assert_eq!(storage.get_data_raw("a"), None);
        assert_eq!(storage.get_data_raw("b"), None);
    }
}