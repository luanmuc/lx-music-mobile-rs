//! 对应原 `src/core/list.ts` + `src/event/listEvent.ts` + `src/utils/listManage.ts` 的持久化编排：
//! 列表修改先更新内存 `ListManager`，再落盘 `DataStore` 并同步 UI `ListState`；
//! `list_data_overwrite` 保留 K30 的整体快照回滚；音乐列表操作前按需从存储加载缓存。

use serde_json::{json, Map, Value};

use crate::config::constant::{LIST_IDS_LOVE, LIST_IDS_TEMP};
use crate::core::data_store::DataStore;
use crate::core::list_manager::{ListDataOverwriteInput, ListManager};
use crate::plugins::storage::StorageError;
use crate::store::list::ListState;
use crate::utils::js::{js_string, js_truthy};
use crate::utils::music_info::fix_new_music_info_quality;
use crate::utils::music_sdk::template_string;

fn storage_err(err: StorageError) -> String {
    err.to_string()
}

fn id_string_of(info: &Value) -> Option<String> {
    info.as_object().and_then(|o| o.get("id")).map(|id| match id {
        Value::String(s) => s.clone(),
        Value::Null => "null".to_string(),
        other => js_string(Some(other)),
    })
}

fn json_array(value: Option<&Value>) -> Vec<Value> {
    value
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// 兼容 v2.3.0 之前插入数字类型的 `sourceListId` 导致 id 末尾 `.0` 的问题。
fn fix_list_id_type(list: &mut Value) {
    let Some(obj) = list.as_object_mut() else {
        return;
    };
    let source_is_number = matches!(obj.get("sourceListId"), Some(Value::Number(_)));
    if source_is_number {
        if let Some(src) = obj.get("sourceListId").cloned() {
            obj.insert("sourceListId".to_string(), Value::String(js_string(Some(&src))));
        }
        if matches!(obj.get("id"), Some(Value::Number(_))) {
            if let Some(id) = obj.get("id").cloned() {
                obj.insert("id".to_string(), Value::String(js_string(Some(&id))));
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct ListCore {
    pub state: ListState,
    pub manager: ListManager,
    /// 对应 `settingState.setting['list.addMusicLocationType']`，默认 `top`。
    pub add_music_location_type: String,
}

impl Default for ListCore {
    fn default() -> Self {
        Self::new()
    }
}

impl ListCore {
    pub fn new() -> Self {
        Self {
            state: ListState::new(),
            manager: ListManager::new(),
            add_music_location_type: "top".to_string(),
        }
    }

    pub fn set_add_music_location_type(&mut self, location: &str) {
        self.add_music_location_type = location.to_string();
    }

    fn update_user_list(&mut self, store: &DataStore) -> Result<(), String> {
        store
            .save_user_list(&self.manager.user_lists)
            .map_err(storage_err)?;
        self.state.set_user_lists(self.manager.user_lists.clone());
        Ok(())
    }

    fn check_list_exist(
        &mut self,
        store: &DataStore,
        changed_ids: &[String],
    ) -> Result<(), String> {
        let active = self.state.active_list_id.clone();
        if !changed_ids.iter().any(|id| id == &active) {
            return Ok(());
        }
        let exists = self.state.all_list.iter().any(|list| {
            list.as_object()
                .and_then(|o| o.get("id"))
                .map(|id| match id {
                    Value::String(s) => *s == active,
                    other => js_string(Some(other)) == active,
                })
                .unwrap_or(false)
        });
        if exists {
            return Ok(());
        }
        self.set_active_list(store, LIST_IDS_LOVE)
    }

    /// 对应当前 `list_state` 的激活列表设置与上次选择持久化。
    pub fn set_active_list(&mut self, store: &DataStore, id: &str) -> Result<(), String> {
        if self.state.active_list_id == id {
            return Ok(());
        }
        self.state.set_active_list(id);
        store
            .save_list_prev_select_id(id)
            .map_err(storage_err)?;
        Ok(())
    }

    /// 仅更新 UI 列表缓存（对应 `listAction.setUserLists`）。
    pub fn set_user_list(&mut self, lists: Vec<Value>) {
        self.state.set_user_lists(lists);
    }

    pub fn set_fetching_list_status(&mut self, id: &str, status: bool) {
        self.state.set_fetching_list_status(id, status);
    }

    /// 对应 `utils/listManage.getUserLists()`：从存储加载用户列表并刷新内存用户列表。
    /// 注意原版这个函数不更新 UI `store/list/state.userList`（由调用方 setUserList）。
    pub fn get_user_lists(&mut self, store: &DataStore) -> Vec<Value> {
        let lists = store.get_user_lists();
        self.manager.set_user_lists(lists.clone());
        lists
    }

    /// 对应 `utils/listManage.getListMusics(listId)`：命中内存缓存直接返回，否则读存储并缓存。
    pub fn get_list_musics(&mut self, store: &DataStore, list_id: &str) -> Vec<Value> {
        if list_id.is_empty() {
            return Vec::new();
        }
        if self.manager.has_music_list(list_id) {
            return self.manager.get_list_music_sync(Some(list_id));
        }
        let list = store.get_list_musics(list_id);
        self.manager.set_music_list(list_id, list.clone());
        list
    }

    fn ensure_list_loaded(&mut self, store: &DataStore, list_id: &str) {
        if !list_id.is_empty() && !self.manager.has_music_list(list_id) {
            let list = store.get_list_musics(list_id);
            self.manager.set_music_list(list_id, list);
        }
    }

    fn check_update_list(&mut self, store: &DataStore, changed_ids: &[String]) -> Result<(), String> {
        if changed_ids.is_empty() {
            return Ok(());
        }
        let payload: Vec<(String, Vec<Value>)> = changed_ids
            .iter()
            .map(|id| (id.clone(), self.manager.get_list_music_sync(Some(id))))
            .collect();
        store.save_list_musics(&payload).map_err(storage_err)
    }

    /// 对应 `list_event.list_data_overwrite`（含 K30 快照回滚与 `listDataOverwrite` 内部位置/更新信息清理）。
    pub fn list_data_overwrite(
        &mut self,
        store: &DataStore,
        data: &Value,
    ) -> Result<Vec<String>, String> {
        let mut user_list = json_array(data.get("userList"));
        for item in &mut user_list {
            fix_list_id_type(item);
        }
        let love_list = json_array(data.get("loveList"));
        let temp_present = data.get("tempList").map(js_truthy).unwrap_or(false);
        let temp_list = if temp_present {
            Some(json_array(data.get("tempList")))
        } else {
            None
        };

        let snapshot_user_lists = self.manager.user_lists.clone();
        let snapshot_musics = self.manager.all_music_list.clone();
        let old_ids: Vec<String> = snapshot_user_lists
            .iter()
            .filter_map(id_string_of)
            .collect();
        let mut attempted_ids: Vec<String> = vec![LIST_IDS_LOVE.to_string()];
        for info in &user_list {
            if let Some(id) = id_string_of(info) {
                attempted_ids.push(id);
            }
        }
        if temp_present {
            attempted_ids.push(LIST_IDS_TEMP.to_string());
        }

        let outcome = self.manager.list_data_overwrite(ListDataOverwriteInput {
            love_list,
            user_list,
            temp_list,
        });
        let changed_ids = outcome.updated_list_ids.clone();
        let _ = store.overwrite_list_position(&outcome.new_ids);
        let _ = store.overwrite_list_update_info(&outcome.new_ids);

        let persist_result = (|| -> Result<(), String> {
            self.update_user_list(store)?;
            let removed_list: Vec<String> = old_ids
                .iter()
                .filter(|id| !self.manager.all_music_list.contains_key(*id))
                .cloned()
                .collect();
            if !removed_list.is_empty() {
                store.remove_list_musics(&removed_list).map_err(storage_err)?;
            }
            let mut all_list_ids: Vec<String> = vec![LIST_IDS_LOVE.to_string()];
            all_list_ids.extend(self.manager.user_lists.iter().filter_map(id_string_of));
            if changed_ids
                .iter()
                .any(|id| id == LIST_IDS_TEMP)
            {
                all_list_ids.push(LIST_IDS_TEMP.to_string());
            }
            let payload: Vec<(String, Vec<Value>)> = all_list_ids
                .iter()
                .map(|id| (id.clone(), self.manager.get_list_music_sync(Some(id))))
                .collect();
            store.save_list_musics(&payload).map_err(storage_err)?;
            Ok(())
        })();

        if let Err(err) = persist_result {
            // 回滚：先恢复内存，再清理新增 key，最后写回快照。
            self.manager.user_lists = snapshot_user_lists;
            self.manager.all_music_list = snapshot_musics.clone();
            let extra_ids: Vec<String> = attempted_ids
                .into_iter()
                .filter(|id| !snapshot_musics.contains_key(id))
                .collect();
            if !extra_ids.is_empty() {
                let _ = store.remove_list_musics(&extra_ids);
            }
            let _ = self.update_user_list(store);
            let payload: Vec<(String, Vec<Value>)> = snapshot_musics
                .iter()
                .map(|(id, musics)| (id.clone(), musics.clone()))
                .collect();
            let _ = store.save_list_musics(&payload);
            return Err(err);
        }

        self.check_list_exist(store, &changed_ids)?;
        Ok(changed_ids)
    }

    /// 原 `core/list.ts` 的 `overwriteListFull` 别名。
    pub fn overwrite_list_full(
        &mut self,
        store: &DataStore,
        data: &Value,
    ) -> Result<Vec<String>, String> {
        self.list_data_overwrite(store, data)
    }

    /// 对应 `list_event.list_create`。
    pub fn list_create(
        &mut self,
        store: &DataStore,
        position: isize,
        lists: &[Value],
    ) -> Result<(), String> {
        for raw in lists {
            let mut list = raw.clone();
            fix_list_id_type(&mut list);
            let obj = list.as_object();
            let name = template_string(obj.and_then(|o| o.get("name")));
            let id = template_string(obj.and_then(|o| o.get("id")));
            let source = obj
                .and_then(|o| o.get("source"))
                .and_then(Value::as_str)
                .map(str::to_string);
            let source_list_id = obj
                .and_then(|o| o.get("sourceListId"))
                .and_then(Value::as_str)
                .map(str::to_string);
            let location_update_time = match obj.and_then(|o| o.get("locationUpdateTime")) {
                Some(Value::Null) | None => Value::Null,
                Some(v) => v.clone(),
            };
            self.manager.user_list_create(
                &name,
                &id,
                source.as_deref(),
                source_list_id.as_deref(),
                position,
                Some(location_update_time),
            );
        }
        self.update_user_list(store)
    }

    /// 对应 `list_event.list_remove`。
    pub fn list_remove(&mut self, store: &DataStore, ids: &[String]) -> Result<(), String> {
        let changed_ids = self.manager.user_lists_remove(ids);
        for id in &changed_ids {
            let _ = store.remove_list_position(id);
            let _ = store.remove_list_update_info(id);
        }
        self.update_user_list(store)?;
        store.remove_list_musics(ids).map_err(storage_err)?;
        self.check_list_exist(store, &changed_ids)?;
        Ok(())
    }

    /// 对应 `list_event.list_update`。
    pub fn list_update(&mut self, store: &DataStore, lists: &[Value]) -> Result<(), String> {
        self.manager.user_lists_update(lists);
        self.update_user_list(store)
    }

    /// 对应 `list_event.list_update_position`（`now_ms` 替代 `Date.now()`）。
    pub fn list_update_position(
        &mut self,
        store: &DataStore,
        position: usize,
        ids: &[String],
        now_ms: i64,
    ) -> Result<(), String> {
        self.manager.user_lists_update_position(position, ids, now_ms);
        self.update_user_list(store)
    }

    pub fn list_music_overwrite(
        &mut self,
        store: &DataStore,
        list_id: &str,
        music_infos: Vec<Value>,
    ) -> Result<Vec<String>, String> {
        let changed = self.manager.list_music_overwrite(list_id, music_infos);
        self.check_update_list(store, &changed)?;
        Ok(changed)
    }

    pub fn list_music_add(
        &mut self,
        store: &DataStore,
        list_id: &str,
        music_infos: Vec<Value>,
        add_music_location_type: &str,
    ) -> Result<Vec<String>, String> {
        self.ensure_list_loaded(store, list_id);
        let changed =
            self.manager
                .list_music_add(list_id, music_infos, add_music_location_type);
        self.check_update_list(store, &changed)?;
        Ok(changed)
    }

    pub fn list_music_move(
        &mut self,
        store: &DataStore,
        from_id: &str,
        to_id: &str,
        music_infos: &[Value],
        add_music_location_type: &str,
    ) -> Result<Vec<String>, String> {
        self.ensure_list_loaded(store, from_id);
        self.ensure_list_loaded(store, to_id);
        let changed = self.manager.list_music_move(
            from_id,
            to_id,
            music_infos,
            add_music_location_type,
        );
        self.check_update_list(store, &changed)?;
        Ok(changed)
    }

    pub fn list_music_remove(
        &mut self,
        store: &DataStore,
        list_id: &str,
        ids: &[String],
    ) -> Result<Vec<String>, String> {
        self.ensure_list_loaded(store, list_id);
        let changed = self.manager.list_music_remove(list_id, ids);
        self.check_update_list(store, &changed)?;
        Ok(changed)
    }

    pub fn list_music_update(
        &mut self,
        store: &DataStore,
        updates: &[Value],
    ) -> Result<Vec<String>, String> {
        for entry in updates {
            if let Some(id) = entry.as_object().and_then(|o| o.get("id")).and_then(Value::as_str) {
                self.ensure_list_loaded(store, id);
            }
        }
        let changed = self.manager.list_music_update_info(updates);
        self.check_update_list(store, &changed)?;
        Ok(changed)
    }

    pub fn list_music_update_position(
        &mut self,
        store: &DataStore,
        list_id: &str,
        position: usize,
        ids: &[String],
    ) -> Result<Vec<String>, String> {
        self.ensure_list_loaded(store, list_id);
        let changed = self
            .manager
            .list_music_update_position(list_id, position, ids);
        self.check_update_list(store, &changed)?;
        Ok(changed)
    }

    pub fn list_music_clear(
        &mut self,
        store: &DataStore,
        ids: &[String],
    ) -> Result<Vec<String>, String> {
        for id in ids {
            self.ensure_list_loaded(store, id);
        }
        let changed = self.manager.list_music_clear(ids);
        self.check_update_list(store, &changed)?;
        Ok(changed)
    }

    /// 对应 `core/list.ts overwriteList(listInfoFull)`：
    /// 非收藏列表先更新用户列表元信息，再以 `fixNewMusicInfoQuality` 修正后的歌曲覆盖。
    pub fn overwrite_list(
        &mut self,
        store: &DataStore,
        list_info_full: &Value,
    ) -> Result<Vec<String>, String> {
        let id = template_string(list_info_full.get("id"));
        if id != LIST_IDS_LOVE {
            let mut info = Map::new();
            for key in ["name", "id", "source", "sourceListId", "locationUpdateTime"] {
                if let Some(value) = list_info_full.get(key) {
                    info.insert(key.to_string(), value.clone());
                }
            }
            self.list_update(store, &[Value::Object(info)])?;
        }
        let songs: Vec<Value> = json_array(list_info_full.get("list"))
            .iter()
            .map(fix_new_music_info_quality)
            .collect();
        self.list_music_overwrite(store, &id, songs)
    }

    /// 对应 `core/list.ts createList({ name, id = userlist_${Date.now()}, list = [], source, sourceListId, position = -1 })`。
    pub fn create_list(
        &mut self,
        store: &DataStore,
        params: &Value,
        now_ms: i64,
    ) -> Result<String, String> {
        let id = match params.get("id") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Null) | None => format!("userlist_{now_ms}"),
            Some(other) => js_string(Some(other)),
        };
        let name = match params.get("name") {
            Some(Value::Null) | None => "list".to_string(),
            Some(other) => template_string(Some(other)),
        };
        let list = json_array(params.get("list"));
        let position = params
            .get("position")
            .and_then(Value::as_i64)
            .unwrap_or(-1);
        let (actual_position, location_update_time) = if position < 0 {
            (self.state.user_list.len() as isize, Value::Null)
        } else {
            (position as isize, json!(now_ms))
        };
        let mut info = Map::new();
        info.insert("id".to_string(), Value::String(id.clone()));
        info.insert("name".to_string(), Value::String(name));
        if let Some(source) = params.get("source") {
            info.insert("source".to_string(), source.clone());
        }
        if let Some(source_list_id) = params.get("sourceListId") {
            info.insert("sourceListId".to_string(), source_list_id.clone());
        }
        info.insert("locationUpdateTime".to_string(), location_update_time);
        self.list_create(store, actual_position, &[Value::Object(info)])?;
        let location = self.add_music_location_type.clone();
        self.list_music_add(store, &id, list, &location)?;
        Ok(id)
    }

    /// 对应 `core/list.ts setTempList(id, list)`。
    pub fn set_temp_list(
        &mut self,
        store: &DataStore,
        id: &str,
        list: &[Value],
    ) -> Result<(), String> {
        self.list_music_overwrite(store, LIST_IDS_TEMP, list.to_vec())?;
        self.state.set_temp_list_meta(&json!({"id": id}));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::storage::{MemoryStorage, Storage};
    use serde_json::json;

    fn store() -> DataStore {
        DataStore::new(Storage::new(MemoryStorage::new()))
    }

    fn song(id: &str, name: &str) -> Value {
        json!({"id": id, "name": name, "singer": "S", "source": "kw", "interval": "03:00", "meta": {"picUrl": ""}})
    }

    #[test]
    fn create_list_persists_user_list_and_songs() {
        let store = store();
        let mut core = ListCore::new();
        let id = core
            .create_list(
                &store,
                &json!({
                    "name": "我的歌单",
                    "source": "kw",
                    "sourceListId": "123",
                    "list": [song("1", "A"), song("2", "B")]
                }),
                1_700_000_000_000,
            )
            .unwrap();
        assert_eq!(id, "userlist_1700000000000");
        assert_eq!(core.state.user_list.len(), 1);
        assert_eq!(core.state.user_list[0]["name"], "我的歌单");
        assert_eq!(core.state.user_list[0]["locationUpdateTime"], Value::Null);
        assert_eq!(core.state.all_list.len(), 2);
        assert_eq!(store.get_user_lists()[0]["id"], id);
        let musics = store.get_list_musics(&id);
        assert_eq!(musics.len(), 2);
        assert_eq!(musics[0]["id"], "1");

        // 从存储读取用户列表与歌曲。
        let mut fresh = ListCore::new();
        let lists = fresh.get_user_lists(&store);
        assert_eq!(lists.len(), 1);
        let loaded = fresh.get_list_musics(&store, &id);
        assert_eq!(loaded.len(), 2);
        assert!(fresh.manager.has_music_list(&id));

        // 指定 position 时写入 locationUpdateTime；默认名称为 list。
        let id2 = core
            .create_list(&store, &json!({"id": "u2", "position": 0}), 1234)
            .unwrap();
        assert_eq!(id2, "u2");
        assert_eq!(core.state.user_list[0]["id"], "u2");
        assert_eq!(core.state.user_list[0]["name"], "list");
        assert_eq!(core.state.user_list[0]["locationUpdateTime"], 1234);
        assert_eq!(store.get_list_musics("u2"), Vec::<Value>::new());
    }

    #[test]
    fn music_operations_load_from_store_and_persist() {
        let store = store();
        let mut core = ListCore::new();
        core.create_list(
            &store,
            &json!({"id": "u1", "name": "L", "list": [song("1", "A")]}),
            100,
        )
        .unwrap();
        core.set_add_music_location_type("bottom");

        // 新实例内存为空，操作前应从存储加载已有歌曲再加入。
        let mut fresh = ListCore::new();
        fresh
            .list_music_add(&store, "u1", vec![song("2", "B")], "bottom")
            .unwrap();
        let persisted = store.get_list_musics("u1");
        assert_eq!(persisted.len(), 2);
        assert_eq!(persisted[1]["id"], "2");

        // 去重、更新、移动、排序、清空。
        let changed = fresh
            .list_music_add(&store, "u1", vec![song("2", "B"), song("3", "C")], "top")
            .unwrap();
        assert_eq!(changed, vec!["u1".to_string()]);
        let persisted_after_add = store.get_list_musics("u1");
        let ids: Vec<&str> = persisted_after_add
            .iter()
            .map(|m| m["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, vec!["3", "1", "2"]);

        fresh
            .list_music_update(
                &store,
                &[json!({"id": "u1", "musicInfo": {
                    "id": "2", "name": "B2", "singer": "S2", "source": "kw",
                    "interval": "04:00", "meta": {"picUrl": "p"}
                }})],
            )
            .unwrap();
        assert_eq!(store.get_list_musics("u1")[2]["name"], "B2");

        fresh
            .list_music_move(&store, "u1", "love", &[song("3", "C")], "bottom")
            .unwrap();
        assert_eq!(store.get_list_musics("love").len(), 1);
        assert_eq!(store.get_list_musics("u1").len(), 2);

        fresh
            .list_music_update_position(&store, "u1", 0, &["2".to_string()])
            .unwrap();
        assert_eq!(store.get_list_musics("u1")[0]["id"], "2");

        fresh.list_music_remove(&store, "u1", &["1".to_string()]).unwrap();
        assert_eq!(store.get_list_musics("u1").len(), 1);
        let cleared = fresh
            .list_music_clear(&store, &["u1".to_string(), "missing".to_string()])
            .unwrap();
        assert_eq!(cleared, vec!["u1".to_string()]);
        assert_eq!(store.get_list_musics("u1"), Vec::<Value>::new());
    }

    #[test]
    fn overwrite_full_persists_user_lists_and_clears_deleted_active_list() {
        let store = store();
        let mut core = ListCore::new();
        core.create_list(
            &store,
            &json!({"id": "u1", "name": "旧", "list": [song("1", "A")]}),
            100,
        )
        .unwrap();
        core.set_active_list(&store, "u1").unwrap();
        assert_eq!(store.get_list_prev_select_id(), "u1");
        // 相同 id 不重复写。
        core.set_active_list(&store, "u1").unwrap();

        let changed = core
            .overwrite_list_full(
                &store,
                &json!({
                    "defaultList": [song("d1", "D")],
                    "loveList": [song("l1", "L")],
                    "userList": [{
                        "id": "u2", "name": "新", "sourceListId": 123,
                        "list": [song("u2s", "U")]
                    }],
                    "tempList": [song("t1", "T")]
                }),
            )
            .unwrap();
        // B27 起 defaultList 字段整体忽略：attemptedIds 仅 [love, ...userList] + temp。
        assert!(changed.contains(&"u1".to_string()));
        assert!(!changed.contains(&"default".to_string()));
        assert!(changed.contains(&"love".to_string()));
        assert_eq!(core.state.user_list.len(), 1);
        assert_eq!(core.state.user_list[0]["id"], "u2");
        assert_eq!(core.state.user_list[0]["sourceListId"], "123");
        // 激活列表 u1 被删除 -> 回退 love 并持久化。
        assert_eq!(core.state.active_list_id, "love");
        assert_eq!(store.get_list_prev_select_id(), "love");
        assert_eq!(store.get_list_musics("u2").len(), 1);
        // 原版 listDataOverwrite 仅当 allMusicList 已缓存 temp 时才更新 temp 并保存；
        // 未加载过 temp 时提供 tempList 也不会写入（保持原行为）。
        assert!(store.get_list_musics("temp").is_empty());
        assert!(!changed.contains(&"temp".to_string()));
        // defaultList 已下线：即使旧备份/旧同步协议里带 defaultList 也不落盘。
        assert!(store.get_list_musics("default").is_empty());
        assert!(store.get_list_musics("u1").is_empty());
    }

    #[test]
    fn overwrite_single_list_and_remove_update_position() {
        let store = store();
        let mut core = ListCore::new();
        let id = core
            .create_list(
                &store,
                &json!({"id": "u1", "name": "旧名", "source": "kw", "sourceListId": "s1", "list": [song("1", "A")]}),
                100,
            )
            .unwrap();
        // overwriteList：更新用户列表元信息并覆盖歌曲（应用 fixNewMusicInfoQuality）。
        let music = json!({
            "id": "kw_2", "name": "B", "singer": "S", "source": "kw",
            "interval": "03:00",
            "meta": {
                "qualitys": [{"type": "128k", "size": "1M"}],
                "picUrl": ""
            }
        });
        core.overwrite_list(
            &store,
            &json!({
                "id": "u1", "name": "新名", "source": "kw", "sourceListId": "s1",
                "locationUpdateTime": 99,
                "list": [music]
            }),
        )
        .unwrap();
        assert_eq!(store.get_user_lists()[0]["name"], "新名");
        assert_eq!(store.get_list_musics("u1")[0]["id"], "kw_2");
        assert_eq!(core.state.user_list[0]["name"], "新名");

        // 更新元信息 + 位置排序。
        core.list_update(
            &store,
            &[json!({"id": "u1", "name": "改名", "source": "wy", "sourceListId": "x", "locationUpdateTime": 20})],
        )
        .unwrap();
        assert_eq!(store.get_user_lists()[0]["name"], "改名");
        assert_eq!(store.get_user_lists()[0]["source"], "wy");
        core.create_list(&store, &json!({"id": "u2", "list": [song("9", "Z")]}), 200)
            .unwrap();
        core.list_update_position(&store, 0, &["u2".to_string()], 456)
            .unwrap();
        assert_eq!(store.get_user_lists()[0]["id"], "u2");
        assert_eq!(store.get_user_lists()[0]["locationUpdateTime"], 456);
        assert_eq!(core.state.user_list[0]["id"], "u2");

        // 设置临时列表与获取状态。
        core.set_temp_list(&store, "kw__1", &[song("t", "Temp")]).unwrap();
        assert_eq!(core.state.temp_list_meta["id"], "kw__1");
        assert_eq!(store.get_list_musics("temp").len(), 1);
        core.set_fetching_list_status("u1", true);
        assert!(core.state.fetching_list_status["u1"]);

        // 删除列表及其中歌曲。
        core.list_remove(&store, &["u1".to_string()]).unwrap();
        let remaining: Vec<String> = store
            .get_user_lists()
            .iter()
            .map(|l| l["id"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(remaining, vec!["u2"]);
        assert!(store.get_list_musics("u1").is_empty());
        assert_eq!(id, "u1");
    }
}