//! 对应原 `src/store/search/songlist/{state,action}.ts`：
//! 歌单搜索结果状态（默认全量 limit 15、单源 18）、类似度排序、分页与清理。

use std::collections::BTreeMap;

use serde_json::{json, Value};

use crate::config::source_availability::is_playback_source_enabled;
use crate::utils::common::{similar, sort_insert};
use crate::utils::js::{js_truthy, value_to_number};
use crate::utils::music_sdk::songlist_utils::js_number_value;
use crate::utils::music_sdk::{template_string, ALL_SOURCES};


fn set_field(info: &mut Value, key: &str, value: Value) {
    if let Some(obj) = info.as_object_mut() {
        obj.insert(key.to_string(), value);
    }
}

fn has_songlist_search(source: &str) -> bool {
    matches!(source, "kw" | "kg" | "tx" | "wy" | "mg" | "au")
}

fn list_info(limit: u32) -> Value {
    json!({
        "page": 1,
        "limit": limit,
        "total": 0,
        "list": [],
        "key": null,
        "tagId": "",
        "sortId": "",
    })
}

fn js_math_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.max(b)
    }
}

fn math_max_zero(values: &[Value]) -> Value {
    let mut max = 0.0f64;
    for value in values {
        let n = value_to_number(Some(value));
        if n.is_nan() {
            return Value::Null;
        }
        if n > max {
            max = n;
        }
    }
    js_number_value(max)
}

fn result_list(result: &Value) -> Vec<Value> {
    result
        .get("list")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// 按关键词与歌单名 `name` 的相似度排序（sortInsert 后反转）。
pub fn handle_sort_list(list: Vec<Value>, keyword: &str) -> Vec<Value> {
    let mut arr: Vec<(f64, Value)> = Vec::new();
    for item in list {
        let name = template_string(item.get("name"));
        sort_insert(&mut arr, (similar(keyword, &name), item));
    }
    let mut out: Vec<Value> = arr.into_iter().map(|(_, data)| data).collect();
    out.reverse();
    out
}

fn set_lists(
    state: &mut SearchSonglistState,
    results: &[Value],
    page: u32,
    text: &str,
) -> Vec<Value> {
    let mut totals: Vec<Value> = Vec::new();
    let mut limit_num = 0.0f64;
    let mut list: Vec<Value> = Vec::new();
    for source in results {
        let source_id = template_string(source.get("source"));
        if let Some(Value::Array(items)) = source.get("list") {
            list.extend(items.iter().cloned());
        }
        let total = source.get("total").cloned().unwrap_or(Value::Null);
        totals.push(total.clone());
        let total_num = value_to_number(Some(&total));
        let source_limit = value_to_number(source.get("limit"));
        state.max_pages.insert(
            source_id,
            js_number_value((total_num / source_limit).ceil()),
        );
        limit_num = js_math_max(source_limit, limit_num);
    }

    let list_info = state
        .list_infos
        .entry("all".to_string())
        .or_insert_with(|| list_info(15));
    let total = math_max_zero(&totals);
    let total_truthy = js_truthy(&total);
    let total_value = if page == 1 || (total_truthy && !list.is_empty()) {
        total
    } else {
        js_number_value(limit_num * page as f64)
    };
    set_field(list_info, "total", total_value);
    set_field(list_info, "page", json!(page));
    let sorted = handle_sort_list(list, text);
    let old_list = if page > 1 {
        list_info
            .get("list")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let mut merged = old_list;
    merged.extend(sorted);
    set_field(list_info, "list", Value::Array(merged.clone()));
    state.source = "all".to_string();
    merged
}

fn set_list_single(state: &mut SearchSonglistState, datas: &Value, page: u32) -> Vec<Value> {
    let source_id = template_string(datas.get("source"));
    let Some(list_info) = state.list_infos.get_mut(&source_id) else {
        return Vec::new();
    };
    let incoming = result_list(datas);
    let merged = if page == 1 {
        incoming.clone()
    } else {
        let mut old = list_info
            .get("list")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        old.extend(incoming.iter().cloned());
        old
    };
    let total = datas.get("total").cloned().unwrap_or(Value::Null);
    let total_truthy = js_truthy(&total);
    let total_value = if page == 1 || (total_truthy && !incoming.is_empty()) {
        total
    } else {
        js_number_value(value_to_number(datas.get("limit")) * page as f64)
    };
    set_field(list_info, "list", Value::Array(merged.clone()));
    set_field(list_info, "total", total_value);
    set_field(list_info, "page", json!(page));
    set_field(
        list_info,
        "limit",
        datas.get("limit").cloned().unwrap_or(Value::Null),
    );
    state.source = source_id;
    merged
}

#[derive(Debug, Clone, Default)]
pub struct SearchSonglistActions;

impl SearchSonglistActions {
    pub fn set_source(state: &mut SearchSonglistState, source: &str) {
        state.source = source.to_string();
    }

    pub fn set_search_text(state: &mut SearchSonglistState, text: &str) {
        state.search_text = text.to_string();
    }

    pub fn set_list_info(
        state: &mut SearchSonglistState,
        result: &Value,
        page: u32,
        text: &str,
    ) -> Vec<Value> {
        if let Some(results) = result.as_array() {
            set_lists(state, results, page, text)
        } else {
            set_list_single(state, result, page)
        }
    }

    pub fn clear_list_info(state: &mut SearchSonglistState, source_id: &str) {
        if let Some(list_info) = state.list_infos.get_mut(source_id) {
            set_field(list_info, "page", json!(1));
            set_field(list_info, "limit", json!(20));
            set_field(list_info, "total", json!(0));
            set_field(list_info, "list", json!([]));
            set_field(list_info, "key", Value::Null);
            set_field(list_info, "tagId", Value::String(String::new()));
            set_field(list_info, "sortId", Value::String(String::new()));
        }
    }
}

#[derive(Debug, Clone)]
pub struct SearchSonglistState {
    pub search_text: String,
    pub source: String,
    pub sources: Vec<String>,
    pub list_infos: BTreeMap<String, Value>,
    /// 原版 `state.maxPages` 初始 `{}`（仅 all 聚合时写入），供 all 翻页跳过已到末页的源。
    pub max_pages: BTreeMap<String, Value>,
}

impl Default for SearchSonglistState {
    fn default() -> Self {
        Self::new()
    }
}

impl SearchSonglistState {
    pub fn new() -> Self {
        let mut list_infos = BTreeMap::new();
        list_infos.insert("all".to_string(), list_info(15));
        let mut sources = Vec::new();
        for (id, _) in ALL_SOURCES {
            if !is_playback_source_enabled(id) || !has_songlist_search(id) {
                continue;
            }
            sources.push(id.to_string());
            list_infos.insert(id.to_string(), list_info(18));
        }
        sources.push("all".to_string());
        Self {
            search_text: String::new(),
            source: "kw".to_string(),
            sources,
            list_infos,
            max_pages: BTreeMap::new(),
        }
    }

    pub fn set_source(&mut self, source: &str) {
        SearchSonglistActions::set_source(self, source);
    }

    pub fn set_search_text(&mut self, text: &str) {
        SearchSonglistActions::set_search_text(self, text);
    }

    pub fn set_list_info(&mut self, result: &Value, page: u32, text: &str) -> Vec<Value> {
        SearchSonglistActions::set_list_info(self, result, page, text)
    }

    pub fn clear_list_info(&mut self, source_id: &str) {
        SearchSonglistActions::clear_list_info(self, source_id);
    }

    pub fn to_json(&self) -> Value {
        json!({
            "searchText": self.search_text,
            "source": self.source,
            "sources": self.sources,
            "listInfos": crate::store::search::list_infos_to_json(&self.list_infos),
            "maxPages": crate::store::search::list_infos_to_json(&self.max_pages),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initializes_sources_limits_and_empty_max_pages() {
        let state = SearchSonglistState::new();
        assert_eq!(state.sources, vec!["kw", "kg", "tx", "wy", "mg", "all"]);
        assert_eq!(state.list_infos["all"]["limit"], 15);
        assert_eq!(state.list_infos["kw"]["limit"], 18);
        assert_eq!(state.list_infos["kw"]["key"], Value::Null);
        assert!(state.max_pages.is_empty());
    }

    #[test]
    fn single_source_append_total_rules_and_clear() {
        let mut state = SearchSonglistState::new();
        let p1 = json!({"source": "kw", "list": [{"id": "s1"}], "total": 21, "limit": 18});
        let list = state.set_list_info(&p1, 1, "歌单");
        assert_eq!(list.len(), 1);
        assert_eq!(state.list_infos["kw"]["total"], 21);
        assert_eq!(state.source, "kw");
        let p2 = json!({"source": "kw", "list": [{"id": "s2"}], "total": 21, "limit": 18});
        let list = state.set_list_info(&p2, 2, "歌单");
        assert_eq!(list.len(), 2);
        let empty = json!({"source": "kw", "list": [], "total": 0, "limit": 18});
        let _ = state.set_list_info(&empty, 3, "歌单");
        assert_eq!(state.list_infos["kw"]["total"], 54);

        state.clear_list_info("kw");
        assert_eq!(state.list_infos["kw"]["page"], 1);
        assert_eq!(state.list_infos["kw"]["limit"], 20);
        assert_eq!(state.list_infos["kw"]["total"], 0);
        assert_eq!(state.list_infos["kw"]["list"], json!([]));
    }

    #[test]
    fn all_aggregates_sorts_and_writes_max_pages() {
        let mut state = SearchSonglistState::new();
        let kw = json!({
            "source": "kw", "total": 36, "limit": 18,
            "list": [{"id": "k2", "name": "无关字"}, {"id": "k1", "name": "晴天"}]
        });
        let kg = json!({
            "source": "kg", "total": 10, "limit": 18,
            "list": [{"id": "g1", "name": "晴天 歌单"}]
        });
        let list = state.set_list_info(&Value::Array(vec![kw, kg]), 1, "晴天");
        assert_eq!(list[0]["id"], "k1");
        assert_eq!(state.source, "all");
        assert_eq!(state.max_pages["kw"], 2);
        assert_eq!(state.max_pages["kg"], 1);
        assert_eq!(state.list_infos["all"]["total"], 36);
    }
}