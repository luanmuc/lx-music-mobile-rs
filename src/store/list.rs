//! 对应原 `src/store/list/{state,action}.ts`：
//! 列表展示状态（收藏/临时/用户列表、activeListId、tempListMeta、fetchingListStatus）与动作。
//! B27 起试听列表（default）已移除，allList = [loveList, ...userList]。

use std::collections::BTreeMap;

use serde_json::{json, Map, Value};

use crate::config::constant::{LIST_IDS_LOVE, LIST_IDS_TEMP};

fn love_list() -> Value {
    json!({
        "id": LIST_IDS_LOVE,
        "name": "我的收藏",
    })
}

fn temp_list() -> Value {
    json!({
        "id": LIST_IDS_TEMP,
        "name": "播放列表",
        "meta": {},
    })
}

/// 对应 `store/list/action.ts`。
#[derive(Debug, Clone, Default)]
pub struct ListActions;

impl ListActions {
    pub fn set_user_lists(state: &mut ListState, user_list: Vec<Value>) {
        state.user_list = user_list;
        let mut all = Vec::with_capacity(1 + state.user_list.len());
        all.push(state.love_list.clone());
        all.extend(state.user_list.iter().cloned());
        state.all_list = all;
    }

    pub fn set_active_list(state: &mut ListState, active_list_id: &str) {
        state.active_list_id = active_list_id.to_string();
    }

    pub fn set_temp_list_meta(state: &mut ListState, meta: &Value) {
        state.temp_list_meta = meta.clone();
    }

    pub fn set_fetching_list_status(state: &mut ListState, id: &str, status: bool) {
        state.fetching_list_status.insert(id.to_string(), status);
    }
}

#[derive(Debug, Clone)]
pub struct ListState {
    pub all_music_list: BTreeMap<String, Vec<Value>>,
    pub love_list: Value,
    pub temp_list: Value,
    pub user_list: Vec<Value>,
    pub active_list_id: String,
    pub all_list: Vec<Value>,
    pub temp_list_meta: Value,
    pub fetching_list_status: BTreeMap<String, bool>,
}

impl Default for ListState {
    fn default() -> Self {
        Self::new()
    }
}

impl ListState {
    pub fn new() -> Self {
        let love_list = love_list();
        Self {
            all_music_list: BTreeMap::new(),
            love_list: love_list.clone(),
            temp_list: temp_list(),
            user_list: Vec::new(),
            active_list_id: String::new(),
            all_list: vec![love_list],
            temp_list_meta: json!({"id": ""}),
            fetching_list_status: BTreeMap::new(),
        }
    }

    pub fn set_user_lists(&mut self, user_list: Vec<Value>) {
        ListActions::set_user_lists(self, user_list);
    }

    pub fn set_active_list(&mut self, active_list_id: &str) {
        ListActions::set_active_list(self, active_list_id);
    }

    pub fn set_temp_list_meta(&mut self, meta: &Value) {
        ListActions::set_temp_list_meta(self, meta);
    }

    pub fn set_fetching_list_status(&mut self, id: &str, status: bool) {
        ListActions::set_fetching_list_status(self, id, status);
    }

    pub fn to_json(&self) -> Value {
        let music_lists: Map<String, Value> = self
            .all_music_list
            .iter()
            .map(|(k, v)| (k.clone(), Value::Array(v.clone())))
            .collect();
        let fetching: Map<String, Value> = self
            .fetching_list_status
            .iter()
            .map(|(k, v)| (k.clone(), Value::Bool(*v)))
            .collect();
        json!({
            "allMusicList": Value::Object(music_lists),
            "loveList": self.love_list,
            "tempList": self.temp_list,
            "userList": self.user_list,
            "activeListId": self.active_list_id,
            "allList": self.all_list,
            "tempListMeta": self.temp_list_meta,
            "fetchingListStatus": Value::Object(fetching),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_user_list_actions() {
        let mut state = ListState::new();
        assert_eq!(state.active_list_id, "");
        assert_eq!(state.all_list.len(), 1);
        assert_eq!(state.all_list[0]["id"], "love");
        assert_eq!(state.all_list[0]["name"], "我的收藏");
        assert_eq!(state.temp_list["name"], "播放列表");
        assert!(state.to_json().get("defaultList").is_none());
        assert_eq!(state.temp_list_meta["id"], "");

        state.set_user_lists(vec![json!({"id": "u1", "name": "列表1"})]);
        assert_eq!(state.user_list.len(), 1);
        assert_eq!(state.all_list.len(), 2);
        assert_eq!(state.all_list[1]["id"], "u1");

        state.set_active_list("u1");
        state.set_temp_list_meta(&json!({"id": "kw__1"}));
        state.set_fetching_list_status("u1", true);
        assert_eq!(state.active_list_id, "u1");
        assert_eq!(state.temp_list_meta["id"], "kw__1");
        assert_eq!(state.fetching_list_status["u1"], true);
        assert_eq!(state.to_json()["fetchingListStatus"]["u1"], true);
    }
}