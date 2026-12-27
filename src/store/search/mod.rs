pub mod music;
pub mod songlist;

use std::collections::BTreeMap;

use serde_json::{json, Value};

/// 对应原 `store/search/state.ts` 的 `tipListInfo`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TipListInfo {
    pub text: String,
    pub source: String,
    pub list: Vec<String>,
}

impl Default for TipListInfo {
    fn default() -> Self {
        Self {
            text: String::new(),
            source: "kw".to_string(),
            list: Vec::new(),
        }
    }
}

/// 对应原 `store/search/state.ts`。
#[derive(Debug, Clone)]
pub struct SearchState {
    pub temp_source: String,
    pub search_type: String,
    pub search_text: String,
    pub tip_list_info: TipListInfo,
    pub history_list: Vec<String>,
}

impl Default for SearchState {
    fn default() -> Self {
        Self {
            temp_source: "kw".to_string(),
            search_type: "music".to_string(),
            search_text: String::new(),
            tip_list_info: TipListInfo::default(),
            history_list: Vec::new(),
        }
    }
}

/// 对应 `store/search/action.ts`。
#[derive(Debug, Clone, Default)]
pub struct SearchActions;

impl SearchActions {
    pub fn set_search_type(state: &mut SearchState, search_type: &str) {
        state.search_type = search_type.to_string();
    }

    pub fn set_search_text(state: &mut SearchState, text: &str) {
        state.search_text = text.to_string();
    }

    pub fn set_tip_list_info(state: &mut SearchState, text: &str, source: &str) {
        state.tip_list_info.text = text.to_string();
        state.tip_list_info.source = source.to_string();
    }

    pub fn set_tip_list(state: &mut SearchState, list: Vec<String>) {
        state.tip_list_info.list = list;
    }

    pub fn set_history_word(state: &mut SearchState, list: Vec<String>) {
        state.history_list = list;
    }

    /// 对应 `addHistoryWord(word)`：已在首位返回 `None`，否则去重、超过 15 条截到 14 条再头插，
    /// 返回更新后的完整列表。
    pub fn add_history_word(state: &mut SearchState, word: &str) -> Option<Vec<String>> {
        let index = state.history_list.iter().position(|item| item == word);
        if index == Some(0) {
            return None;
        }
        if let Some(i) = index {
            state.history_list.remove(i);
        }
        if state.history_list.len() >= 15 {
            state.history_list.truncate(14);
        }
        state.history_list.insert(0, word.to_string());
        Some(state.history_list.clone())
    }

    pub fn remove_history_word(state: &mut SearchState, index: usize) -> Vec<String> {
        if index < state.history_list.len() {
            state.history_list.remove(index);
        }
        state.history_list.clone()
    }

    pub fn clear_history_list(state: &mut SearchState) -> Vec<String> {
        state.history_list.clear();
        state.history_list.clone()
    }
}

impl SearchState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_search_type(&mut self, search_type: &str) {
        SearchActions::set_search_type(self, search_type);
    }

    pub fn set_search_text(&mut self, text: &str) {
        SearchActions::set_search_text(self, text);
    }

    pub fn set_tip_list_info(&mut self, text: &str, source: &str) {
        SearchActions::set_tip_list_info(self, text, source);
    }

    pub fn set_tip_list(&mut self, list: Vec<String>) {
        SearchActions::set_tip_list(self, list);
    }

    pub fn set_history_word(&mut self, list: Vec<String>) {
        SearchActions::set_history_word(self, list);
    }

    pub fn add_history_word(&mut self, word: &str) -> Option<Vec<String>> {
        SearchActions::add_history_word(self, word)
    }

    pub fn remove_history_word(&mut self, index: usize) -> Vec<String> {
        SearchActions::remove_history_word(self, index)
    }

    pub fn clear_history_list(&mut self) -> Vec<String> {
        SearchActions::clear_history_list(self)
    }

    pub fn to_json(&self) -> Value {
        json!({
            "temp_source": self.temp_source,
            "searchType": self.search_type,
            "searchText": self.search_text,
            "tipListInfo": {
                "text": self.tip_list_info.text,
                "source": self.tip_list_info.source,
                "list": self.tip_list_info.list,
            },
            "historyList": self.history_list,
        })
    }
}

/// 共享的分页 ListInfo/ListInfos 检查辅助（搜索歌曲/搜索歌单状态通用容器结构）。
pub fn list_infos_to_json(map: &BTreeMap<String, Value>) -> Value {
    Value::Object(map.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_state_actions_and_history_limit() {
        let mut state = SearchState::new();
        state.set_search_type("songlist");
        state.set_search_text("周杰伦");
        state.set_tip_list_info("周", "kw");
        state.set_tip_list(vec!["周杰伦".to_string()]);
        assert_eq!(state.search_type, "songlist");
        assert_eq!(state.tip_list_info.source, "kw");
        assert_eq!(state.to_json()["tipListInfo"]["list"][0], "周杰伦");

        assert_eq!(
            state.add_history_word("a"),
            Some(vec!["a".to_string()])
        );
        assert!(state.add_history_word("a").is_none());
        for i in 0..20 {
            state.add_history_word(&format!("w{i}"));
        }
        assert_eq!(state.history_list.len(), 15);
        assert_eq!(state.history_list[0], "w19");
        let removed = state.remove_history_word(1);
        assert_eq!(removed.len(), 14);
        assert_eq!(state.clear_history_list(), Vec::<String>::new());
    }
}