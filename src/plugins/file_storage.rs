//! 本地文件版 `StorageProvider`（Android/桌面共用）。
//!
//! 每个 key 落一个 `sha256(key).json` 文件，内容为 `{"key": key, "data": raw}`，
//! 写入采用临时文件 + rename 原子替换；用于替代原版 AsyncStorage/SQLite 持久层。
//! 与 `Storage` 组合后自动获得分片、旧格式兼容与损坏数据清理能力。

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::plugins::storage::{StorageError, StorageProvider};
use crate::utils::sha256::sha256_hex;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub struct FileStorage {
    dir: PathBuf,
    write_lock: Mutex<()>,
}

impl FileStorage {
    pub fn new(dir: impl AsRef<Path>) -> Result<Self, StorageError> {
        let dir = dir.as_ref().to_path_buf();
        fs::create_dir_all(&dir)
            .map_err(|e| StorageError::backend(format!("create storage dir {}: {e}", dir.display())))?;
        Ok(Self {
            dir,
            write_lock: Mutex::new(()),
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn file_for_key(&self, key: &str) -> PathBuf {
        self.dir.join(format!("{}.json", sha256_hex(key)))
    }

    fn read_envelope(path: &Path, expected_key: &str) -> Result<Option<String>, StorageError> {
        let content = match fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(StorageError::backend(format!("read {}: {e}", path.display()))),
        };
        if content.is_empty() {
            return Ok(None);
        }
        let parsed: Value = serde_json::from_str(&content)
            .map_err(|e| StorageError::backend(format!("corrupted storage file {}: {e}", path.display())))?;
        let stored_key = parsed.get("key").and_then(Value::as_str).ok_or_else(|| {
            StorageError::backend(format!("storage file missing key: {}", path.display()))
        })?;
        if stored_key != expected_key {
            return Err(StorageError::backend(format!(
                "storage key mismatch in {}: expected {expected_key}, got {stored_key}",
                path.display()
            )));
        }
        let data = parsed
            .get("data")
            .and_then(Value::as_str)
            .ok_or_else(|| StorageError::backend(format!("storage file missing data: {}", path.display())))?;
        Ok(Some(data.to_string()))
    }

    fn write_atomic(&self, key: &str, value: &str) -> Result<(), StorageError> {
        let _guard = self.write_lock.lock().map_err(|_| StorageError::backend("storage lock poisoned"))?;
        let path = self.file_for_key(key);
        let envelope = json!({"key": key, "data": value});
        let serialized = serde_json::to_string(&envelope)
            .map_err(|e| StorageError::backend(format!("serialize storage: {e}")))?;
        let nonce = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp = self.dir.join(format!(".tmp-{}-{now}-{nonce}.json", std::process::id()));
        {
            let mut file = fs::File::create(&tmp)
                .map_err(|e| StorageError::backend(format!("create {}: {e}", tmp.display())))?;
            file.write_all(serialized.as_bytes())
                .map_err(|e| StorageError::backend(format!("write {}: {e}", tmp.display())))?;
            file.flush()
                .map_err(|e| StorageError::backend(format!("flush {}: {e}", tmp.display())))?;
        }
        if let Err(err) = fs::rename(&tmp, &path) {
            let _ = fs::remove_file(&tmp);
            return Err(StorageError::backend(format!("rename to {}: {err}", path.display())));
        }
        Ok(())
    }
}

impl StorageProvider for FileStorage {
    fn get_raw(&self, key: &str) -> Result<Option<String>, StorageError> {
        Self::read_envelope(&self.file_for_key(key), key)
    }

    fn set_raw(&self, key: &str, value: &str) -> Result<(), StorageError> {
        self.write_atomic(key, value)
    }

    fn remove_raw(&self, key: &str) -> Result<(), StorageError> {
        let _guard = self.write_lock.lock().map_err(|_| StorageError::backend("storage lock poisoned"))?;
        let path = self.file_for_key(key);
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(StorageError::backend(format!("remove {}: {e}", path.display()))),
        }
    }

    fn all_keys(&self) -> Result<Vec<String>, StorageError> {
        let mut keys = Vec::new();
        let entries = fs::read_dir(&self.dir)
            .map_err(|e| StorageError::backend(format!("read dir {}: {e}", self.dir.display())))?;
        for entry in entries {
            let entry = entry.map_err(|e| StorageError::backend(format!("read dir entry: {e}")))?;
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
            if name.starts_with('.') || !name.ends_with(".json") {
                continue;
            }
            let content = match fs::read_to_string(&path) {
                Ok(c) => c,
                Err(_) => continue,
            };
            if let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(&content) {
                if let Some(key) = obj.get("key").and_then(Value::as_str) {
                    keys.push(key.to_string());
                }
            }
        }
        keys.sort();
        Ok(keys)
    }

    fn multi_set(&self, items: &[(String, String)]) -> Result<(), StorageError> {
        for (key, value) in items {
            self.set_raw(key, value)?;
        }
        Ok(())
    }

    fn multi_remove(&self, keys: &[String]) -> Result<(), StorageError> {
        for key in keys {
            self.remove_raw(key)?;
        }
        Ok(())
    }

    fn clear(&self) -> Result<(), StorageError> {
        let _guard = self.write_lock.lock().map_err(|_| StorageError::backend("storage lock poisoned"))?;
        let entries = fs::read_dir(&self.dir)
            .map_err(|e| StorageError::backend(format!("read dir {}: {e}", self.dir.display())))?;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("json") {
                let _ = fs::remove_file(path);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::storage::Storage;
    use serde_json::json;

    fn temp_dir(tag: &str) -> PathBuf {
        let nonce = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "lx-music-rs-test-{}-{}-{}",
            std::process::id(),
            tag,
            nonce
        ))
    }

    #[test]
    fn persists_across_instances_and_supports_sharding() {
        let dir = temp_dir("persist");
        let _ = fs::remove_dir_all(&dir);
        {
            let storage = Storage::new(FileStorage::new(&dir).unwrap());
            storage
                .save_data("@setting_v1", &json!({"a": 1, "b": "中文"}))
                .unwrap();
            let big = "x".repeat(500_123);
            storage.save_data("big", &json!(big)).unwrap();
            assert_eq!(storage.get_data::<String>("big").unwrap().len(), 500_123);
        }
        {
            let storage = Storage::new(FileStorage::new(&dir).unwrap());
            assert_eq!(
                storage.get_data_raw("@setting_v1"),
                Some(json!({"a": 1, "b": "中文"}))
            );
            assert_eq!(storage.get_data::<String>("big").unwrap().len(), 500_123);
            let keys = storage.get_all_keys().unwrap();
            assert!(keys.contains(&"@setting_v1".to_string()));
            assert!(keys.contains(&"big".to_string()));
            storage.remove_data("big").unwrap();
            assert_eq!(storage.get_data_raw("big"), None);
            // 分片文件也应被清理
            assert!(!dir.read_dir().unwrap().flatten().any(|e| {
                e.file_name().to_string_lossy().contains("PART")
            }));
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reports_corrupted_file_and_handles_special_keys() {
        let dir = temp_dir("corrupt");
        let _ = fs::remove_dir_all(&dir);
        let backend = FileStorage::new(&dir).unwrap();
        backend.set_raw("weird/key:@", "hello").unwrap();
        assert_eq!(backend.get_raw("weird/key:@").unwrap(), Some("hello".to_string()));
        let path = backend.file_for_key("weird/key:@");
        fs::write(&path, "{broken").unwrap();
        assert!(backend.get_raw("weird/key:@").is_err());
        // 通过 Storage 读取损坏文件应按空值处理并清理
        let storage = Storage::new(FileStorage::new(&dir).unwrap());
        assert_eq!(storage.get_data_raw("weird/key:@"), None);
        assert!(storage.get_all_keys().unwrap().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}