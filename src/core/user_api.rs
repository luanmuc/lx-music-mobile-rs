//! 对应原 `src/store/userApi/{state,action}.ts` + `src/core/userApi.ts`：
//! 音源列表/状态仓库、脚本导入/覆盖/删除/更新提示开关、内置源悬空标记清理。

use std::collections::HashMap;

use serde_json::{json, Map, Value};

use crate::core::builtin_source::BUILTIN_SOURCE_STORAGE_KEYS;
use crate::core::data_store::{DataStore, UserApiError};

#[derive(Debug, Clone, PartialEq)]
pub struct UserApiStatus {
    pub status: bool,
    pub message: Option<String>,
}

impl Default for UserApiStatus {
    fn default() -> Self {
        Self {
            status: false,
            message: Some("initing".to_string()),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum UserApiStoreEvent {
    StatusChanged {
        status: bool,
        message: Option<String>,
    },
    ListChanged(Vec<Value>),
}

/// 对应原版 `store/userApi/state.ts`（list/status/apis）与 `global.lx` 中由音源初始化写入的
/// `qualityList`/`fallbackOwners`/`mediaEnvelopes`。
pub struct UserApiStore {
    pub list: Vec<Value>,
    pub status: UserApiStatus,
    pub apis: Value,
    pub quality_list: Value,
    pub fallback_owners: Value,
    pub media_envelopes: HashMap<String, bool>,
    events: Vec<UserApiStoreEvent>,
}

impl Default for UserApiStore {
    fn default() -> Self {
        Self::new()
    }
}

impl UserApiStore {
    pub fn new() -> Self {
        Self {
            list: Vec::new(),
            status: UserApiStatus::default(),
            apis: Value::Object(Map::new()),
            quality_list: Value::Object(Map::new()),
            fallback_owners: Value::Object(Map::new()),
            media_envelopes: HashMap::new(),
            events: Vec::new(),
        }
    }

    pub fn set_status(&mut self, status: bool, message: Option<&str>) {
        self.status = UserApiStatus {
            status,
            message: message.map(str::to_string),
        };
        self.events.push(UserApiStoreEvent::StatusChanged {
            status,
            message: self.status.message.clone(),
        });
    }

    pub fn set_list(&mut self, list: Vec<Value>) {
        self.list = list;
        self.events
            .push(UserApiStoreEvent::ListChanged(self.list.clone()));
    }

    /// 对应 action.addUserApi：追加并触发 list_changed。
    pub fn add_api(&mut self, info: Value) {
        self.list.push(info);
        self.events
            .push(UserApiStoreEvent::ListChanged(self.list.clone()));
    }

    /// 对应 action.setUserApiAllowShowUpdateAlert：仅找到目标时更新并触发 list_changed。
    pub fn set_allow_show_update_alert(&mut self, id: &str, enable: bool) {
        let Some(index) = self.list.iter().position(|api| api_id(api) == Some(id)) else {
            return;
        };
        if let Some(obj) = self.list[index].as_object_mut() {
            obj.insert("allowShowUpdateAlert".to_string(), Value::Bool(enable));
        }
        let updated = self.list[index].clone();
        self.list[index] = updated;
        self.events
            .push(UserApiStoreEvent::ListChanged(self.list.clone()));
    }

    pub fn drain_events(&mut self) -> Vec<UserApiStoreEvent> {
        std::mem::take(&mut self.events)
    }

    pub fn find_api(&self, id: &str) -> Option<&Value> {
        self.list.iter().find(|api| api_id(api) == Some(id))
    }
}

fn api_id(api: &Value) -> Option<&str> {
    api.as_object()
        .and_then(|o| o.get("id"))
        .and_then(Value::as_str)
}

/// 对应 `core/userApi.ts#setUserApi`：清空 qualityList、状态置 initing、校验目标存在并取脚本。
/// 返回值：`Ok((meta, script))`；找不到目标返回 `Err("api not found")`（与原版 Error message 一致）。
pub fn prepare_set_user_api(
    data: &DataStore,
    store: &mut UserApiStore,
    api_id: &str,
) -> Result<(Value, String), String> {
    store.quality_list = json!({});
    store.apis = json!({});
    store.fallback_owners = json!({});
    store.set_status(false, Some("initing"));

    let Some(target) = store.find_api(api_id).cloned() else {
        return Err("api not found".to_string());
    };
    let script = data.get_user_api_script(api_id);
    Ok((target, script))
}

/// 对应 `core/userApi.ts#importUserApi`：落库并追加到 store。
pub fn import_user_api(
    data: &DataStore,
    store: &mut UserApiStore,
    script: &str,
    now_ms: i64,
    locale_string: &str,
    random_3: &str,
) -> Result<Value, UserApiError> {
    let info = data.add_user_api(script, now_ms, locale_string, random_3)?;
    store.add_api(info.clone());
    Ok(info)
}

/// 对应 `core/userApi.ts#overwriteUserApi`：就地覆盖；仅当 store 列表已包含该 id 时替换列表项。
pub fn overwrite_user_api(
    data: &DataStore,
    store: &mut UserApiStore,
    id: &str,
    script: &str,
) -> Result<Value, UserApiError> {
    let info = data.update_user_api(id, script)?;
    if store.find_api(id).is_some() {
        let next_list: Vec<Value> = store
            .list
            .iter()
            .map(|api| {
                if api_id(api) == Some(id) {
                    info.clone()
                } else {
                    api.clone()
                }
            })
            .collect();
        store.set_list(next_list);
    }
    Ok(info)
}

/// 对应 `core/userApi.ts#removeUserApi`：删除并清理指向已删除源的内置源/待切换标记。
pub fn remove_user_api(data: &DataStore, store: &mut UserApiStore, ids: &[String]) -> Vec<Value> {
    let list = data.remove_user_api(ids);
    store.set_list(list.clone());

    for key in [
        BUILTIN_SOURCE_STORAGE_KEYS.source_id,
        BUILTIN_SOURCE_STORAGE_KEYS.pending_source_id,
    ] {
        let stored_id = data
            .storage
            .get_data_raw(key)
            .and_then(|v| v.as_str().map(str::to_string));
        if let Some(stored_id) = stored_id {
            if ids.iter().any(|id| id == &stored_id) {
                let _ = data.storage.remove_data(key);
            }
        }
    }
    list
}

/// 对应 `core/userApi.ts#setUserApiAllowShowUpdateAlert`：落库并更新 store。
pub fn set_user_api_allow_show_update_alert(
    data: &DataStore,
    store: &mut UserApiStore,
    id: &str,
    enable: bool,
) {
    data.set_user_api_allow_show_update_alert(id, enable);
    store.set_allow_show_update_alert(id, enable);
}

/// Chrome/JS `Math.random().toString().substring(2, 5)` 的 3 位十进制形态。
pub fn random_three_digits(random_bytes: &[u8]) -> String {
    if random_bytes.is_empty() {
        return "000".to_string();
    }
    let mut buf = [0u8; 4];
    let len = random_bytes.len().min(4);
    buf[..len].copy_from_slice(&random_bytes[..len]);
    let value = u32::from_le_bytes(buf) % 1000;
    format!("{value:03}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::builtin_source::BUILTIN_SOURCE_STORAGE_KEYS;
    use crate::plugins::storage::{MemoryStorage, Storage};
    use serde_json::json;

    fn fixture() -> (DataStore, UserApiStore) {
        let data = DataStore::new(Storage::new(MemoryStorage::new()));
        let mut store = UserApiStore::new();
        store.set_list(data.get_user_api_list());
        store.drain_events();
        (data, store)
    }

    const SCRIPT_V1: &str = "/**\n * @name 测试源\n * @description old\n * @author tester\n * @homepage https://example.com\n * @version 1.0.0\n */\nconsole.log(1)";
    const SCRIPT_V2: &str = "/**\n * @name 测试源2\n * @description new\n * @author tester2\n * @homepage https://example.com/2\n * @version 2.0.0\n */\nconsole.log(2)";

    #[test]
    fn import_overwrite_remove_and_events() {
        let (data, mut store) = fixture();
        assert_eq!(store.status.status, false);
        assert_eq!(store.status.message.as_deref(), Some("initing"));

        let info = import_user_api(&data, &mut store, SCRIPT_V1, 1000, "2026/1/1", "042").unwrap();
        let id = info["id"].as_str().unwrap().to_string();
        assert_eq!(id, "user_api_042_1000");
        assert_eq!(info["name"], json!("测试源"));
        assert_eq!(info["allowShowUpdateAlert"], json!(true));
        assert_eq!(data.get_user_api_script(&id), SCRIPT_V1);
        assert_eq!(store.list.len(), 1);
        assert!(matches!(
            store.drain_events().as_slice(),
            [UserApiStoreEvent::ListChanged(list)] if list.len() == 1
        ));

        let updated = overwrite_user_api(&data, &mut store, &id, SCRIPT_V2).unwrap();
        assert_eq!(updated["name"], json!("测试源2"));
        assert_eq!(updated["version"], json!("2.0.0"));
        assert_eq!(updated["id"], json!(id));
        assert_eq!(updated["allowShowUpdateAlert"], json!(true));
        assert_eq!(store.list[0], updated);
        assert_eq!(data.get_user_api_list()[0], updated);

        set_user_api_allow_show_update_alert(&data, &mut store, &id, false);
        assert_eq!(store.list[0]["allowShowUpdateAlert"], json!(false));
        assert_eq!(data.get_user_api_list()[0]["allowShowUpdateAlert"], json!(false));

        // 未找到目标时 action 不触发列表事件、也不写入新 key
        let before_events = store.drain_events();
        assert!(before_events.len() >= 2);
        set_user_api_allow_show_update_alert(&data, &mut store, "missing", true);
        assert!(store.drain_events().is_empty());

        let remaining = remove_user_api(&data, &mut store, &[id.clone()]);
        assert!(remaining.is_empty());
        assert!(store.list.is_empty());
        assert_eq!(data.get_user_api_script(&id), "");
    }

    #[test]
    fn remove_clears_builtin_markers_only_for_removed_ids() {
        let (data, mut store) = fixture();
        let info = import_user_api(&data, &mut store, SCRIPT_V1, 2000, "loc", "111").unwrap();
        let id = info["id"].as_str().unwrap().to_string();
        data.storage
            .save_data(BUILTIN_SOURCE_STORAGE_KEYS.source_id, &json!(id))
            .unwrap();
        data.storage
            .save_data(BUILTIN_SOURCE_STORAGE_KEYS.pending_source_id, &json!("other"))
            .unwrap();
        remove_user_api(&data, &mut store, &[id.clone()]);
        assert!(data
            .storage
            .get_data_raw(BUILTIN_SOURCE_STORAGE_KEYS.source_id)
            .is_none());
        // 未被删除的 pending 标记保留
        assert_eq!(
            data.storage
                .get_data_raw(BUILTIN_SOURCE_STORAGE_KEYS.pending_source_id),
            Some(json!("other"))
        );
    }

    #[test]
    fn prepare_set_user_api_clears_quality_and_errors_when_missing() {
        let (data, mut store) = fixture();
        let info = import_user_api(&data, &mut store, SCRIPT_V1, 3000, "loc", "222").unwrap();
        let id = info["id"].as_str().unwrap().to_string();
        store.quality_list = json!({"kw": ["128k"]});
        store.drain_events();
        let (meta, script) = prepare_set_user_api(&data, &mut store, &id).unwrap();
        assert_eq!(meta["id"], json!(id));
        assert_eq!(script, SCRIPT_V1);
        assert_eq!(store.quality_list, json!({}));
        assert_eq!(store.status.status, false);
        assert_eq!(store.status.message.as_deref(), Some("initing"));

        let err = prepare_set_user_api(&data, &mut store, "nope").err().unwrap();
        assert_eq!(err, "api not found");
    }

    #[test]
    fn random_three_digits_formats_width_three() {
        assert_eq!(random_three_digits(&[1, 0, 0, 0]), "001");
        assert_eq!(random_three_digits(&[]), "000");
        assert_eq!(random_three_digits(&[0xff, 0xff, 0xff, 0xff]).len(), 3);
    }
}