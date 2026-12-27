//! 对应原 `src/store/download/{state,action}.ts`：
//! 下载任务列表状态与增删改动作（按 id 定位；原版 `updateItem` 找不到时静默忽略）。

use serde_json::{json, Value};

#[derive(Debug, Clone, Default)]
pub struct DownloadState {
    pub list: Vec<Value>,
}

impl DownloadState {
    pub fn new() -> Self {
        Self { list: Vec::new() }
    }

    pub fn set_list(&mut self, list: Vec<Value>) {
        DownloadActions::set_list(self, list);
    }

    pub fn add_item(&mut self, item: Value) {
        DownloadActions::add_item(self, item);
    }

    pub fn update_item(&mut self, item: Value) {
        DownloadActions::update_item(self, item);
    }

    pub fn remove_item(&mut self, id: &str) {
        DownloadActions::remove_item(self, id);
    }

    pub fn to_json(&self) -> Value {
        json!({ "list": self.list })
    }
}

#[derive(Debug, Clone, Default)]
pub struct DownloadActions;

impl DownloadActions {
    pub fn set_list(state: &mut DownloadState, list: Vec<Value>) {
        state.list = list;
    }

    pub fn add_item(state: &mut DownloadState, item: Value) {
        state.list.push(item);
    }

    pub fn update_item(state: &mut DownloadState, item: Value) {
        let Some(index) = state
            .list
            .iter()
            .position(|t| t.get("id") == item.get("id"))
        else {
            return;
        };
        state.list[index] = item;
    }

    pub fn remove_item(state: &mut DownloadState, id: &str) {
        let Some(index) = state.list.iter().position(|t| {
            t.get("id")
                .map(|v| v.as_str() == Some(id))
                .unwrap_or(false)
        }) else {
            return;
        };
        state.list.remove(index);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_actions_find_by_id_and_ignore_missing_updates() {
        let mut state = DownloadState::new();
        state.set_list(vec![json!({"id": "a", "status": "waiting"})]);
        state.add_item(json!({"id": "b", "status": "waiting"}));
        assert_eq!(state.list.len(), 2);
        state.update_item(json!({"id": "a", "status": "run"}));
        assert_eq!(state.list[0]["status"], "run");
        state.update_item(json!({"id": "missing", "status": "run"}));
        assert_eq!(state.list.len(), 2);
        state.remove_item("missing");
        assert_eq!(state.list.len(), 2);
        state.remove_item("a");
        assert_eq!(state.list.len(), 1);
        assert_eq!(state.list[0]["id"], "b");
        assert_eq!(state.to_json()["list"].as_array().unwrap().len(), 1);
    }
}