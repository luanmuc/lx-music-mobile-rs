//! 对应原 `src/store/search/music/{state,action}.ts`：
//! 歌曲搜索结果状态（每源分页 + all 聚合）、关键词相似度排序、去重与分页统计。

use std::collections::BTreeMap;

use serde_json::{json, Value};

use crate::config::source_availability::is_search_source_enabled;
use crate::utils::common::{similar, sort_insert};
use crate::utils::js::{js_truthy, value_to_number};
use crate::utils::music_sdk::songlist_utils::js_number_value;
use crate::utils::music_info::{deduplication_list, to_new_music_info};
use crate::utils::music_sdk::{template_string, ALL_SOURCES};


fn set_field(info: &mut Value, key: &str, value: Value) {
    if let Some(obj) = info.as_object_mut() {
        obj.insert(key.to_string(), value);
    }
}

fn has_music_search(source: &str) -> bool {
    matches!(source, "kw" | "kg" | "tx" | "wy" | "mg" | "au")
}

fn list_info(key: Value) -> Value {
    json!({
        "list": [],
        "total": 0,
        "page": 1,
        "maxPage": 0,
        "limit": 30,
        "key": key,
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

fn result_raw_list(result: &Value) -> Vec<Value> {
    result
        .get("list")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// 按关键词相似度排序：`sortInsert` 后反转。
pub fn handle_sort_list(list: Vec<Value>, keyword: &str) -> Vec<Value> {
    let mut arr: Vec<(f64, Value)> = Vec::new();
    for item in list {
        let text = format!(
            "{} {}",
            template_string(item.get("name")),
            template_string(item.get("singer"))
        );
        sort_insert(&mut arr, (similar(keyword, &text), item));
    }
    let mut out: Vec<Value> = arr.into_iter().map(|(_, data)| data).collect();
    out.reverse();
    out
}

fn set_lists(state: &mut SearchMusicState, results: &[Value], page: u32, text: &str) -> Vec<Value> {
    let mut pages: Vec<Value> = Vec::new();
    let mut totals: Vec<Value> = Vec::new();
    let mut limit_num = 0.0f64;
    let mut list: Vec<Value> = Vec::new();
    for source in results {
        let source_id = template_string(source.get("source"));
        let all_page = source.get("allPage").cloned().unwrap_or(Value::Null);
        state.max_pages.insert(source_id.clone(), all_page.clone());
        let source_limit = value_to_number(source.get("limit"));
        limit_num = js_math_max(source_limit, limit_num);
        if value_to_number(Some(&all_page)) < page as f64 {
            continue;
        }
        if let Some(Value::Array(items)) = source.get("list") {
            list.extend(items.iter().cloned());
        }
        pages.push(all_page);
        totals.push(source.get("total").cloned().unwrap_or(Value::Null));
    }
    let normalized: Vec<Value> = list.iter().map(to_new_music_info).collect();
    let sorted = handle_sort_list(normalized, text);

    let max_page = math_max_zero(&pages);
    let total = math_max_zero(&totals);
    let list_info = state
        .list_infos
        .entry("all".to_string())
        .or_insert_with(|| list_info(Value::Null));
    set_field(list_info, "maxPage", max_page);
    let total_truthy = js_truthy(&total);
    let total_value = if page == 1 || (total_truthy && !sorted.is_empty()) {
        total
    } else {
        js_number_value(limit_num * page as f64)
    };
    set_field(list_info, "total", total_value);
    set_field(list_info, "page", json!(page));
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
    merged.extend(sorted.iter().cloned());
    let merged = deduplication_list(merged);
    set_field(list_info, "list", Value::Array(merged.clone()));
    state.source = "all".to_string();
    merged
}

fn set_list_single(
    state: &mut SearchMusicState,
    datas: &Value,
    page: u32,
    _text: &str,
) -> Vec<Value> {
    let source_id = template_string(datas.get("source"));
    let Some(list_info) = state.list_infos.get_mut(&source_id) else {
        return Vec::new();
    };
    let raw_list = result_raw_list(datas);
    let list: Vec<Value> = raw_list.iter().map(to_new_music_info).collect();
    let old_list = if page == 1 {
        Vec::new()
    } else {
        list_info
            .get("list")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let mut merged = old_list;
    merged.extend(list.iter().cloned());
    let merged = deduplication_list(merged);
    set_field(list_info, "list", Value::Array(merged.clone()));

    let total = datas.get("total").cloned().unwrap_or(Value::Null);
    let total_truthy = js_truthy(&total);
    let total_value = if page == 1 || (total_truthy && !raw_list.is_empty()) {
        total
    } else {
        js_number_value(value_to_number(datas.get("limit")) * page as f64)
    };
    set_field(list_info, "total", total_value);
    set_field(
        list_info,
        "maxPage",
        datas.get("allPage").cloned().unwrap_or(Value::Null),
    );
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
pub struct SearchMusicActions;

impl SearchMusicActions {
    pub fn set_source(state: &mut SearchMusicState, source: &str) {
        state.source = source.to_string();
    }

    pub fn set_search_text(state: &mut SearchMusicState, text: &str) {
        state.search_text = text.to_string();
    }

    pub fn set_list_info(
        state: &mut SearchMusicState,
        result: &Value,
        page: u32,
        text: &str,
    ) -> Vec<Value> {
        if let Some(results) = result.as_array() {
            set_lists(state, results, page, text)
        } else {
            set_list_single(state, result, page, text)
        }
    }

    pub fn clear_list_info(state: &mut SearchMusicState, source_id: &str) {
        if let Some(list_info) = state.list_infos.get_mut(source_id) {
            set_field(list_info, "list", json!([]));
            set_field(list_info, "page", json!(0));
            set_field(list_info, "maxPage", json!(0));
            set_field(list_info, "total", json!(0));
        }
    }
}

#[derive(Debug, Clone)]
pub struct SearchMusicState {
    pub search_text: String,
    pub source: String,
    pub sources: Vec<String>,
    pub list_infos: BTreeMap<String, Value>,
    pub max_pages: BTreeMap<String, Value>,
}

impl Default for SearchMusicState {
    fn default() -> Self {
        Self::new()
    }
}

impl SearchMusicState {
    pub fn new() -> Self {
        let mut list_infos = BTreeMap::new();
        list_infos.insert("all".to_string(), list_info(Value::Null));
        let mut sources = Vec::new();
        let mut max_pages = BTreeMap::new();
        for (id, _) in ALL_SOURCES {
            if !is_search_source_enabled(id) || !has_music_search(id) {
                continue;
            }
            sources.push(id.to_string());
            list_infos.insert(id.to_string(), list_info(Value::String(String::new())));
            max_pages.insert(id.to_string(), json!(0));
        }
        sources.push("all".to_string());
        Self {
            search_text: String::new(),
            source: "kw".to_string(),
            sources,
            list_infos,
            max_pages,
        }
    }

    pub fn set_source(&mut self, source: &str) {
        SearchMusicActions::set_source(self, source);
    }

    pub fn set_search_text(&mut self, text: &str) {
        SearchMusicActions::set_search_text(self, text);
    }

    pub fn set_list_info(&mut self, result: &Value, page: u32, text: &str) -> Vec<Value> {
        SearchMusicActions::set_list_info(self, result, page, text)
    }

    pub fn clear_list_info(&mut self, source_id: &str) {
        SearchMusicActions::clear_list_info(self, source_id);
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

    fn result(source: &str, total: u32, all_page: u32, list: Vec<Value>) -> Value {
        json!({
            "source": source,
            "total": total,
            "allPage": all_page,
            "limit": 30,
            "list": list,
        })
    }

    #[test]
    fn initializes_enabled_sources_and_all_entry() {
        let state = SearchMusicState::new();
        assert_eq!(state.sources, vec!["kw", "kg", "tx", "wy", "mg", "all"]);
        assert_eq!(state.list_infos["kw"]["key"], "");
        assert_eq!(state.list_infos["all"]["key"], Value::Null);
        assert_eq!(state.list_infos["all"]["limit"], 30);
        assert_eq!(state.max_pages["kw"], 0);
        assert_eq!(state.source, "kw");
    }

    #[test]
    fn single_source_replace_append_dedup_and_total_rules() {
        let mut state = SearchMusicState::new();
        let r1 = result(
            "kw",
            2,
            1,
            vec![
                json!({"songmid": "1", "name": "晴天", "singer": "周杰伦", "source": "kw"}),
                json!({"songmid": "2", "name": "七里香", "singer": "周杰伦", "source": "kw"}),
            ],
        );
        let list = state.set_list_info(&r1, 1, "晴天");
        assert_eq!(list.len(), 2);
        assert_eq!(state.source, "kw");
        assert_eq!(state.list_infos["kw"]["total"], 2);
        assert_eq!(state.list_infos["kw"]["maxPage"], 1);
        assert_eq!(state.list_infos["kw"]["page"], 1);
        assert_eq!(state.list_infos["kw"]["limit"], 30);

        // 第 2 页追加并去重。
        let r2 = result(
            "kw",
            40,
            2,
            vec![
                json!({"songmid": "2", "name": "七里香", "singer": "周杰伦", "source": "kw"}),
                json!({"songmid": "3", "name": "夜曲", "singer": "周杰伦", "source": "kw"}),
            ],
        );
        let list = state.set_list_info(&r2, 2, "晴天");
        assert_eq!(list.len(), 3);
        assert_eq!(state.list_infos["kw"]["total"], 40);
        assert_eq!(state.list_infos["kw"]["maxPage"], 2);

        // 空结果非第一页：total = limit * page。
        let r3 = result("kw", 0, 3, vec![]);
        let _ = state.set_list_info(&r3, 3, "晴天");
        assert_eq!(state.list_infos["kw"]["total"], 90);

        state.clear_list_info("kw");
        assert_eq!(state.list_infos["kw"]["list"], json!([]));
        assert_eq!(state.list_infos["kw"]["page"], 0);
        assert_eq!(state.list_infos["kw"]["maxPage"], 0);
        assert_eq!(state.list_infos["kw"]["total"], 0);
    }

    #[test]
    fn all_lists_sort_by_similarity_filter_pages_and_aggregate() {
        let mut state = SearchMusicState::new();
        let kw = result(
            "kw",
            10,
            2,
            vec![json!({"songmid": "1", "name": "晴天", "singer": "周杰伦", "source": "kw"})],
        );
        let kg = result(
            "kg",
            5,
            1,
            vec![json!({"songmid": "1", "name": "晴天 现场", "singer": "周杰伦", "source": "kg"})],
        );
        let results = vec![kw, kg];
        let list = state.set_list_info(&Value::Array(results), 2, "晴天");
        // kg allPage=1 < page2 被过滤；只保留 kw 第 2 页结果。
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["id"], "kw_1");
        assert_eq!(state.source, "all");
        assert_eq!(state.max_pages["kw"], 2);
        assert_eq!(state.max_pages["kg"], 1);
        assert_eq!(state.list_infos["all"]["page"], 2);
        assert_eq!(state.list_infos["all"]["maxPage"], 2);
        assert_eq!(state.list_infos["all"]["total"], 10);

        // 第一页按相似度倒序，完全匹配排前。
        let mut state = SearchMusicState::new();
        let kw = result(
            "kw",
            2,
            1,
            vec![
                json!({"songmid": "2", "name": "完全不同", "singer": "别人", "source": "kw"}),
                json!({"songmid": "1", "name": "晴天", "singer": "周杰伦", "source": "kw"}),
            ],
        );
        let list = state.set_list_info(&Value::Array(vec![kw]), 1, "晴天");
        assert_eq!(list[0]["id"], "kw_1");
    }
}