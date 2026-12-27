//! 对应原 `src/store/leaderboard/{state,action}.ts`：
//! 榜单状态仓库与动作（初始 sources、boards、listDetailInfo 及分页拼接/清理语义）。

use std::collections::BTreeMap;

use serde_json::{json, Map, Value};

use crate::config::source_availability::is_playback_source_enabled;
use crate::utils::js::{js_truthy, value_to_number};
use crate::utils::music_sdk::songlist_utils::js_number_value;
use crate::utils::music_sdk::{leaderboard, ALL_SOURCES};

/// 初始 `listDetailInfo`（页面清理/初始值）。
pub fn default_list_detail_info() -> Value {
    json!({
        "list": [],
        "total": 0,
        "page": 1,
        "maxPage": 1,
        "limit": 30,
        "key": null,
        "source": null,
        "id": "",
    })
}

fn calc_max_page(total: &Value, limit: &Value) -> Value {
    let total_num = value_to_number(Some(total));
    let limit_num = value_to_number(Some(limit));
    js_number_value((total_num / limit_num).ceil())
}

fn result_list(result: &Value) -> Vec<Value> {
    result
        .get("list")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// 对应 `state.boards[source] = board` 与 `listDetailInfo` 动作。
#[derive(Debug, Clone, Default)]
pub struct LeaderboardActions;

impl LeaderboardActions {
    pub fn set_board(boards: &mut BTreeMap<String, Value>, board: &Value, source: &str) {
        boards.insert(source.to_string(), board.clone());
    }

    pub fn set_list_detail_info(info: &mut Value, source: &str, id: &str) {
        if let Some(obj) = info.as_object_mut() {
            obj.insert("source".to_string(), Value::String(source.to_string()));
            obj.insert("id".to_string(), Value::String(id.to_string()));
        }
    }

    pub fn clear_list_detail(info: &mut Value) {
        *info = default_list_detail_info();
    }

    pub fn set_list_detail(
        info: &mut Value,
        result: &Value,
        id: &str,
        page: u32,
    ) -> Value {
        let incoming = result_list(result);
        let mut list = if page == 1 {
            incoming.clone()
        } else {
            let mut prev = info
                .get("list")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            prev.extend(incoming.iter().cloned());
            prev
        };
        let source = result.get("source").cloned().unwrap_or(Value::Null);
        let limit = result.get("limit").cloned().unwrap_or(Value::Null);
        let result_total = result.get("total").cloned().unwrap_or(Value::Null);
        let total_truthy = js_truthy(&result_total);
        let total = if page == 1 || (total_truthy && !incoming.is_empty()) {
            result_total
        } else {
            let limit_num = value_to_number(result.get("limit"));
            js_number_value(limit_num * page as f64)
        };
        let max_page = calc_max_page(&total, &limit);

        let obj = info.as_object_mut().expect("listDetailInfo must be object");
        obj.insert("list".to_string(), Value::Array(std::mem::take(&mut list)));
        obj.insert("id".to_string(), Value::String(id.to_string()));
        obj.insert("source".to_string(), source);
        obj.insert("total".to_string(), total);
        obj.insert("limit".to_string(), limit);
        obj.insert("page".to_string(), json!(page));
        obj.insert("maxPage".to_string(), max_page);
        info.clone()
    }
}

#[derive(Debug, Clone)]
pub struct LeaderboardState {
    pub sources: Vec<String>,
    pub boards: BTreeMap<String, Value>,
    pub list_detail_info: Value,
}

impl Default for LeaderboardState {
    fn default() -> Self {
        Self::new()
    }
}

impl LeaderboardState {
    pub fn new() -> Self {
        let mut sources = Vec::new();
        for (id, _) in ALL_SOURCES {
            if !is_playback_source_enabled(id) {
                continue;
            }
            if leaderboard::get_boards(id).is_ok() {
                sources.push(id.to_string());
            }
        }
        Self {
            sources,
            boards: BTreeMap::new(),
            list_detail_info: default_list_detail_info(),
        }
    }

    pub fn set_board(&mut self, board: &Value, source: &str) {
        LeaderboardActions::set_board(&mut self.boards, board, source);
    }

    pub fn set_list_detail_info(&mut self, source: &str, id: &str) {
        LeaderboardActions::set_list_detail_info(&mut self.list_detail_info, source, id);
    }

    pub fn set_list_detail(&mut self, result: &Value, id: &str, page: u32) -> Value {
        LeaderboardActions::set_list_detail(&mut self.list_detail_info, result, id, page)
    }

    pub fn clear_list_detail(&mut self) {
        LeaderboardActions::clear_list_detail(&mut self.list_detail_info);
    }

    /// 供 UI/持久化读取的状态快照。
    pub fn to_json(&self) -> Value {
        let boards: Map<String, Value> = self
            .boards
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        json!({
            "sources": self.sources,
            "boards": Value::Object(boards),
            "listDetailInfo": self.list_detail_info,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initializes_enabled_sources_and_defaults() {
        let state = LeaderboardState::new();
        assert_eq!(state.sources, vec!["kw", "kg", "tx", "wy", "mg"]);
        assert!(!state.sources.contains(&"au".to_string()));
        assert_eq!(state.list_detail_info["page"], 1);
        assert_eq!(state.list_detail_info["limit"], 30);
        assert_eq!(state.list_detail_info["source"], Value::Null);
        assert_eq!(state.to_json()["sources"], json!(["kw", "kg", "tx", "wy", "mg"]));
    }

    #[test]
    fn set_list_detail_appends_and_calculates_total_and_max_page() {
        let mut state = LeaderboardState::new();
        let page1 = json!({
            "list": [{"id": "a"}, {"id": "b"}],
            "total": 55,
            "limit": 30,
            "source": "kw",
        });
        let out1 = state.set_list_detail(&page1, "kw__16", 1);
        assert_eq!(out1["list"].as_array().unwrap().len(), 2);
        assert_eq!(out1["total"], 55);
        assert_eq!(out1["maxPage"], 2);
        assert_eq!(out1["source"], "kw");
        assert_eq!(out1["id"], "kw__16");

        let page2 = json!({
            "list": [{"id": "c"}],
            "total": 55,
            "limit": 30,
            "source": "kw",
        });
        let out2 = state.set_list_detail(&page2, "kw__16", 2);
        assert_eq!(out2["list"].as_array().unwrap().len(), 3);
        assert_eq!(out2["page"], 2);

        // 空结果且非第一页：total = limit * page。
        let empty = json!({"list": [], "total": 0, "limit": 30, "source": "kw"});
        let out3 = state.set_list_detail(&empty, "kw__16", 3);
        assert_eq!(out3["total"], 90);
        assert_eq!(out3["maxPage"], 3);
    }

    #[test]
    fn set_info_set_board_and_clear() {
        let mut state = LeaderboardState::new();
        state.set_board(&json!({"list": [{"id": "kw__16"}], "source": "kw"}), "kw");
        assert_eq!(state.boards["kw"]["list"][0]["id"], "kw__16");
        state.set_list_detail_info("kw", "kw__16");
        assert_eq!(state.list_detail_info["source"], "kw");
        assert_eq!(state.list_detail_info["id"], "kw__16");
        state.set_list_detail(
            &json!({"list": [{"id": "x"}], "total": 1, "limit": 30, "source": "kw"}),
            "kw__16",
            1,
        );
        state.clear_list_detail();
        assert_eq!(state.list_detail_info["list"], json!([]));
        assert_eq!(state.list_detail_info["source"], Value::Null);
        assert_eq!(state.list_detail_info["id"], "");
        assert_eq!(state.list_detail_info["limit"], 30);
        assert_eq!(state.list_detail_info["maxPage"], 1);
    }
}