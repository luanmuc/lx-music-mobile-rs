//! 对应原 `src/utils/listManage.ts` 的内存列表状态与纯操作。
//! 原版通过 `utils/data` 做异步持久化；这里把状态收进 `ListManager`，持久化/事件由调用方处理。

use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value};

use crate::config::constant::{LIST_IDS_LOVE, LIST_IDS_TEMP};
use crate::utils::common::{arr_push, arr_push_by_position, arr_unshift};
use crate::utils::js::js_string;

fn value_id_key(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => "undefined".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => js_string(Some(other)),
    }
}

fn item_id_key(v: &Value) -> String {
    value_id_key(v.as_object().and_then(|o| o.get("id")))
}

fn loose_eq_opt(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a, b) {
        (None | Some(Value::Null), None | Some(Value::Null)) => true,
        (Some(x), Some(y)) => {
            if x == y {
                true
            } else if x.is_string() || y.is_string() {
                js_string(Some(x)) == js_string(Some(y))
            } else {
                false
            }
        }
        _ => false,
    }
}

fn info_id_eq(info: &Value, id: &str) -> bool {
    match info.as_object().and_then(|o| o.get("id")) {
        Some(Value::String(s)) => s == id,
        Some(Value::Number(n)) => n.as_i64().map(|v| v.to_string() == id).unwrap_or(false),
        Some(Value::Null) | None => false,
        Some(other) => js_string(Some(other)) == id,
    }
}

#[derive(Debug, Clone, Default)]
pub struct ListDataOverwriteInput {
    pub love_list: Vec<Value>,
    /// 每项为 `UserListInfo` 且带 `list` 字段的歌曲数组（原版 listDataOverwrite 入参）。
    pub user_list: Vec<Value>,
    pub temp_list: Option<Vec<Value>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListDataOverwriteOutcome {
    pub updated_list_ids: Vec<String>,
    pub new_ids: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ListManager {
    pub user_lists: Vec<Value>,
    pub all_music_list: HashMap<String, Vec<Value>>,
}

impl ListManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_user_lists(&mut self, lists: Vec<Value>) -> &Vec<Value> {
        self.user_lists = lists;
        &self.user_lists
    }

    pub fn set_music_list(&mut self, list_id: &str, list: Vec<Value>) -> &Vec<Value> {
        self.all_music_list.insert(list_id.to_string(), list);
        self.all_music_list.get(list_id).unwrap()
    }

    pub fn remove_music_list(&mut self, id: &str) {
        self.all_music_list.remove(id);
    }

    pub fn get_list_music_sync(&self, id: Option<&str>) -> Vec<Value> {
        id.and_then(|i| self.all_music_list.get(i))
            .cloned()
            .unwrap_or_default()
    }

    pub fn has_music_list(&self, id: &str) -> bool {
        self.all_music_list.contains_key(id)
    }

    fn create_user_list(&mut self, info: Value, position: isize) {
        if position < 0 || position as usize >= self.user_lists.len() {
            self.user_lists.push(info);
        } else {
            self.user_lists.insert(position as usize, info);
        }
    }

    fn update_user_list(&mut self, info: &Value) {
        let id = match info.as_object().and_then(|o| o.get("id")).and_then(Value::as_str) {
            Some(id) => id.to_string(),
            None => return,
        };
        if id == LIST_IDS_LOVE {
            return;
        }
        let Some(index) = self
            .user_lists
            .iter()
            .position(|l| loose_eq_opt(l.as_object().and_then(|o| o.get("id")), info.as_object().and_then(|o| o.get("id"))))
        else {
            return;
        };
        let existing = self.user_lists[index].as_object().cloned().unwrap_or_default();
        let incoming = info.as_object().cloned().unwrap_or_default();
        let mut merged = existing.clone();
        for key in ["name", "source", "sourceListId", "locationUpdateTime"] {
            match incoming.get(key) {
                Some(v) => {
                    merged.insert(key.to_string(), v.clone());
                }
                None => {
                    merged.remove(key);
                }
            }
        }
        // 保留原对象其余字段（如 id）
        if !merged.contains_key("id") {
            if let Some(v) = existing.get("id") {
                merged.insert("id".to_string(), v.clone());
            }
        }
        self.user_lists[index] = Value::Object(merged);
    }

    fn remove_user_list(&mut self, id: &str) {
        if let Some(index) = self
            .user_lists
            .iter()
            .position(|l| info_id_eq(l, id))
        {
            self.user_lists.remove(index);
        }
    }

    /// 对应原 `listDataOverwrite`：返回 updatedListIds 和新的列表顺序 newIds。
    pub fn list_data_overwrite(&mut self, input: ListDataOverwriteInput) -> ListDataOverwriteOutcome {
        let mut updated: Vec<String> = Vec::new();
        let mut new_user_ids: Vec<String> = Vec::new();
        let mut new_user_list_infos: Vec<Value> = Vec::new();
        for item in input.user_list {
            let Some(obj) = item.as_object() else { continue };
            let list_id = obj
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let songs = obj
                .get("list")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if self.all_music_list.contains_key(&list_id) {
                updated.push(list_id.clone());
            }
            new_user_ids.push(list_id.clone());
            self.set_music_list(&list_id, songs);
            let mut info = obj.clone();
            info.remove("list");
            new_user_list_infos.push(Value::Object(info));
        }
        let existing_lists = self.user_lists.clone();
        for list in existing_lists {
            let Some(id) = list.as_object().and_then(|o| o.get("id")).and_then(Value::as_str) else {
                continue;
            };
            if !self.all_music_list.contains_key(id) || new_user_ids.iter().any(|x| x == id) {
                continue;
            }
            self.remove_music_list(id);
            updated.push(id.to_string());
        }
        self.user_lists = new_user_list_infos.clone();

        self.set_music_list(LIST_IDS_LOVE, input.love_list);
        updated.push(LIST_IDS_LOVE.to_string());

        let has_temp_param = input.temp_list.is_some();
        if let Some(temp) = input.temp_list {
            if self.all_music_list.contains_key(LIST_IDS_TEMP) {
                self.set_music_list(LIST_IDS_TEMP, temp);
                updated.push(LIST_IDS_TEMP.to_string());
            }
        }

        let mut new_ids: Vec<String> = vec![LIST_IDS_LOVE.to_string()];
        for info in &new_user_list_infos {
            if let Some(id) = info.as_object().and_then(|o| o.get("id")).and_then(Value::as_str) {
                new_ids.push(id.to_string());
            }
        }
        if has_temp_param {
            new_ids.push(LIST_IDS_TEMP.to_string());
        }
        ListDataOverwriteOutcome {
            updated_list_ids: updated,
            new_ids,
        }
    }

    pub fn user_list_create(
        &mut self,
        name: &str,
        id: &str,
        source: Option<&str>,
        source_list_id: Option<&str>,
        position: isize,
        location_update_time: Option<Value>,
    ) {
        if self.user_lists.iter().any(|item| info_id_eq(item, id)) {
            return;
        }
        let mut info = Map::new();
        info.insert("name".to_string(), Value::String(name.to_string()));
        info.insert("id".to_string(), Value::String(id.to_string()));
        if let Some(src) = source {
            info.insert("source".to_string(), Value::String(src.to_string()));
        }
        if let Some(sl) = source_list_id {
            info.insert("sourceListId".to_string(), Value::String(sl.to_string()));
        }
        if let Some(t) = location_update_time {
            info.insert("locationUpdateTime".to_string(), t);
        }
        self.create_user_list(Value::Object(info), position);
    }

    /// 返回实际移除的 id（原版只在音乐列表缓存中存在时清理持久化并记录 changedIds）。
    pub fn user_lists_remove(&mut self, ids: &[String]) -> Vec<String> {
        let mut changed: Vec<String> = Vec::new();
        for id in ids {
            self.remove_user_list(id);
            if !self.all_music_list.contains_key(id) {
                continue;
            }
            self.remove_music_list(id);
            changed.push(id.clone());
        }
        changed
    }

    pub fn user_lists_update(&mut self, list_infos: &[Value]) {
        for info in list_infos {
            self.update_user_list(info);
        }
    }

    pub fn user_lists_update_position(&mut self, position: usize, ids: &[String], now_ms: i64) {
        let mut map: HashMap<String, Value> = HashMap::new();
        let mut order: Vec<String> = Vec::new();
        for item in &self.user_lists {
            let key = item_id_key(item);
            if !map.contains_key(&key) {
                order.push(key.clone());
            }
            map.insert(key, item.clone());
        }
        let mut update_lists: Vec<Value> = Vec::new();
        for id in ids {
            if let Some(mut list_info) = map.remove(id) {
                if let Some(obj) = list_info.as_object_mut() {
                    obj.insert("locationUpdateTime".to_string(), Value::from(now_ms));
                }
                update_lists.push(list_info);
            }
        }
        let mut new_user_lists: Vec<Value> = order
            .iter()
            .filter_map(|key| map.remove(key))
            .collect();
        let at = position.min(new_user_lists.len());
        for (offset, item) in update_lists.into_iter().enumerate() {
            new_user_lists.insert(at + offset, item);
        }
        self.user_lists = new_user_lists;
    }

    pub fn list_music_overwrite(&mut self, list_id: &str, music_infos: Vec<Value>) -> Vec<String> {
        self.set_music_list(list_id, music_infos);
        vec![list_id.to_string()]
    }

    pub fn list_music_add(
        &mut self,
        list_id: &str,
        music_infos: Vec<Value>,
        add_music_location_type: &str,
    ) -> Vec<String> {
        let mut target_list = self.get_list_music_sync(Some(list_id));
        let mut seen: HashSet<String> = target_list.iter().map(item_id_key).collect();
        let mut to_add: Vec<Value> = Vec::new();
        for item in music_infos {
            let key = item_id_key(&item);
            if !seen.insert(key) {
                continue;
            }
            to_add.push(item);
        }
        match add_music_location_type {
            "top" => {
                arr_unshift(&mut target_list, &to_add);
            }
            _ => {
                arr_push(&mut target_list, &to_add);
            }
        }
        self.set_music_list(list_id, target_list);
        vec![list_id.to_string()]
    }

    pub fn list_music_remove(&mut self, list_id: &str, ids: &[String]) -> Vec<String> {
        let target_list = self.get_list_music_sync(Some(list_id));
        let mut seen: HashSet<String> = target_list.iter().map(item_id_key).collect();
        for id in ids {
            seen.remove(id);
        }
        let new_list: Vec<Value> = target_list
            .into_iter()
            .filter(|item| seen.contains(&item_id_key(item)))
            .collect();
        self.set_music_list(list_id, new_list);
        vec![list_id.to_string()]
    }

    pub fn list_music_move(
        &mut self,
        from_id: &str,
        to_id: &str,
        music_infos: &[Value],
        add_music_location_type: &str,
    ) -> Vec<String> {
        let ids: Vec<String> = music_infos.iter().map(item_id_key).collect();
        let mut changed = self.list_music_remove(from_id, &ids);
        changed.extend(self.list_music_add(to_id, music_infos.to_vec(), add_music_location_type));
        changed
    }

    /// 入参每项 `{"id": listId, "musicInfo": MusicInfo}`（原版 ListActionMusicUpdate）。
    pub fn list_music_update_info(&mut self, updates: &[Value]) -> Vec<String> {
        let mut update_ids: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for entry in updates {
            let Some(obj) = entry.as_object() else { continue };
            let Some(list_id) = obj.get("id").and_then(Value::as_str) else { continue };
            let Some(music_info) = obj.get("musicInfo").and_then(Value::as_object) else { continue };
            let mut target_list = self.get_list_music_sync(Some(list_id));
            if target_list.is_empty() {
                continue;
            }
            let music_id = music_info.get("id");
            let Some(index) = target_list
                .iter()
                .position(|l| loose_eq_opt(l.as_object().and_then(|o| o.get("id")), music_id))
            else {
                continue;
            };
            let mut info = target_list[index].as_object().cloned().unwrap_or_default();
            for key in ["name", "singer", "source", "interval", "meta"] {
                match music_info.get(key) {
                    Some(v) => {
                        info.insert(key.to_string(), v.clone());
                    }
                    None => {
                        info.remove(key);
                    }
                }
            }
            target_list[index] = Value::Object(info);
            self.set_music_list(list_id, target_list);
            if seen.insert(list_id.to_string()) {
                update_ids.push(list_id.to_string());
            }
        }
        update_ids
    }

    pub fn list_music_update_position(
        &mut self,
        list_id: &str,
        position: usize,
        ids: &[String],
    ) -> Vec<String> {
        let target_list = self.get_list_music_sync(Some(list_id));
        let mut map: HashMap<String, Value> = HashMap::new();
        let mut order: Vec<String> = Vec::new();
        for item in &target_list {
            let key = item_id_key(item);
            if !map.contains_key(&key) {
                order.push(key.clone());
            }
            map.insert(key, item.clone());
        }
        let mut infos: Vec<Value> = Vec::new();
        for id in ids {
            if let Some(info) = map.remove(id) {
                infos.push(info);
            }
        }
        let mut list: Vec<Value> = order
            .iter()
            .filter_map(|key| map.get(key).cloned())
            .collect();
        let at = position.min(list.len());
        arr_push_by_position(&mut list, &infos, at);
        self.set_music_list(list_id, list);
        vec![list_id.to_string()]
    }

    pub fn list_music_clear(&mut self, ids: &[String]) -> Vec<String> {
        let mut changed_ids: Vec<String> = Vec::new();
        for id in ids {
            let list = self.get_list_music_sync(Some(id));
            if list.is_empty() {
                continue;
            }
            self.set_music_list(id, Vec::new());
            changed_ids.push(id.clone());
        }
        changed_ids
    }
}



#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn creates_updates_and_reorders_lists() {
        let mut mgr = ListManager::new();
        mgr.user_list_create("List A", "u1", Some("kw"), Some("s1"), 0, Some(json!(10)));
        mgr.user_list_create("List B", "u2", None, None, 9, None);
        mgr.user_list_create("Dup", "u1", None, None, 0, None);
        assert_eq!(mgr.user_lists.len(), 2);
        assert_eq!(mgr.user_lists[0]["name"], json!("List A"));
        assert_eq!(mgr.user_lists[1]["id"], json!("u2"));
        mgr.user_lists_update(&[json!({"id": "u1", "name": "Renamed", "source": "wy", "sourceListId": "x", "locationUpdateTime": 20})]);
        assert_eq!(mgr.user_lists[0]["name"], json!("Renamed"));
        assert_eq!(mgr.user_lists[0]["source"], json!("wy"));
        mgr.user_lists_update_position(0, &["u2".to_string()], 123);
        assert_eq!(mgr.user_lists[0]["id"], json!("u2"));
        assert_eq!(mgr.user_lists[0]["locationUpdateTime"], json!(123));
        assert_eq!(mgr.user_lists[1]["id"], json!("u1"));
    }

    #[test]
    fn music_list_add_remove_move_update_and_clear() {
        let mut mgr = ListManager::new();
        let a = json!({"id": "1", "name": "A", "singer": "s", "source": "kw"});
        let b = json!({"id": "2", "name": "B", "singer": "s", "source": "kw"});
        let c = json!({"id": "3", "name": "C", "singer": "s", "source": "kw"});
        mgr.list_music_add("u1", vec![a.clone()], "bottom");
        assert_eq!(mgr.list_music_add("u1", vec![a.clone(), b.clone(), b.clone()], "top"), vec!["u1".to_string()]);
        assert_eq!(mgr.get_list_music_sync(Some("u1")).len(), 2);
        assert_eq!(mgr.get_list_music_sync(Some("u1"))[0]["id"], json!("2"));
        let moved = mgr.list_music_move("u1", "love", &[b.clone(), c.clone()], "bottom");
        assert_eq!(moved, vec!["u1".to_string(), "love".to_string()]);
        assert_eq!(mgr.get_list_music_sync(Some("u1")).len(), 1);
        assert_eq!(mgr.get_list_music_sync(Some("love")).len(), 2);

        let updated = mgr.list_music_update_info(&[json!({"id": "love", "musicInfo": {"id": "2", "name": "B2", "singer": "s2", "source": "kw", "interval": "3:00", "meta": {"albumName": "al"}}})]);
        assert_eq!(updated, vec!["love".to_string()]);
        assert_eq!(mgr.get_list_music_sync(Some("love"))[0]["name"], json!("B2"));
        assert_eq!(mgr.get_list_music_sync(Some("love"))[0]["meta"]["albumName"], json!("al"));

        mgr.list_music_update_position("love", 0, &["3".to_string()]);
        assert_eq!(mgr.get_list_music_sync(Some("love"))[0]["id"], json!("3"));
        assert_eq!(mgr.list_music_clear(&["love".to_string(), "missing".to_string()]), vec!["love".to_string()]);
        assert!(mgr.get_list_music_sync(Some("love")).is_empty());
    }

    #[test]
    fn overwrites_list_data_and_returns_updated_ids() {
        let mut mgr = ListManager::new();
        mgr.set_music_list("love", vec![json!({"id": "old"})]);
        mgr.set_music_list("u1", vec![json!({"id": "x"})]);
        mgr.set_user_lists(vec![json!({"id": "u1", "name": "old"}), json!({"id": "u2", "name": "gone"})]);
        let outcome = mgr.list_data_overwrite(ListDataOverwriteInput {
            love_list: vec![json!({"id": "l"})],
            user_list: vec![json!({"id": "u1", "name": "new", "list": [json!({"id": "y"})]})],
            temp_list: Some(vec![json!({"id": "t"})]),
        });
        assert_eq!(outcome.updated_list_ids, vec!["u1", "love"]);
        assert_eq!(outcome.new_ids, vec!["love", "u1", "temp"]);
        assert_eq!(mgr.user_lists.len(), 1);
        assert_eq!(mgr.user_lists[0]["name"], json!("new"));
        assert!(mgr.user_lists[0].get("list").is_none());
    }
}