//! 对应原 `src/store/songlist/{state,action}.ts`：
//! 歌单来源/排序目录、标签缓存、歌单列表与歌单详情状态及动作。

use std::collections::BTreeMap;

use serde_json::{json, Map, Value};

use crate::config::source_availability::is_playback_source_enabled;
use crate::utils::js::{js_truthy, value_to_number};
use crate::utils::music_sdk::songlist as songlist_sdk;
use crate::utils::music_sdk::songlist_utils::js_number_value;
use crate::utils::music_sdk::ALL_SOURCES;

pub fn default_list_info() -> Value {
    json!({
        "list": [],
        "total": 0,
        "page": 1,
        "limit": 30,
        "maxPage": 1,
        "key": null,
        "source": "kw",
        "tagId": "",
        "sortId": "",
    })
}

pub fn default_list_detail_info() -> Value {
    json!({
        "list": [],
        "id": "",
        "total": 0,
        "page": 1,
        "limit": 30,
        "maxPage": 1,
        "key": null,
        "source": "kw",
        "info": {},
    })
}

fn calc_max_page(total: &Value, limit: &Value) -> Value {
    let total_num = value_to_number(Some(total));
    let limit_num = value_to_number(Some(limit));
    js_number_value((total_num / limit_num).ceil())
}

fn incoming_list(result: &Value) -> Vec<Value> {
    result
        .get("list")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// 对应 `songlist/action.ts` 的全部动作。
#[derive(Debug, Clone, Default)]
pub struct SonglistActions;

impl SonglistActions {
    pub fn set_tags(tags: &mut BTreeMap<String, Value>, tag_info: &Value, source: &str) {
        tags.insert(source.to_string(), tag_info.clone());
    }

    pub fn set_list_info(info: &mut Value, source: &str, tag_id: &str, sort_id: &str) {
        if let Some(obj) = info.as_object_mut() {
            obj.insert("source".to_string(), Value::String(source.to_string()));
            obj.insert("tagId".to_string(), Value::String(tag_id.to_string()));
            obj.insert("sortId".to_string(), Value::String(sort_id.to_string()));
        }
    }

    pub fn set_list(
        info: &mut Value,
        result: &Value,
        tag_id: &str,
        sort_id: &str,
        page: u32,
    ) -> Value {
        let incoming = incoming_list(result);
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
        let result_total = result.get("total").cloned().unwrap_or(Value::Null);
        let total_truthy = js_truthy(&result_total);
        let total = if page == 1 || (total_truthy && !incoming.is_empty()) {
            result_total
        } else {
            js_number_value(value_to_number(result.get("limit")) * page as f64)
        };
        let limit = result.get("limit").cloned().unwrap_or(Value::Null);
        let max_page = calc_max_page(&total, &limit);
        let source = result.get("source").cloned().unwrap_or(Value::Null);

        let obj = info.as_object_mut().expect("listInfo must be object");
        obj.insert("list".to_string(), Value::Array(std::mem::take(&mut list)));
        obj.insert("total".to_string(), total);
        obj.insert("limit".to_string(), limit);
        obj.insert("page".to_string(), json!(page));
        obj.insert("source".to_string(), source);
        obj.insert("tagId".to_string(), Value::String(tag_id.to_string()));
        obj.insert("sortId".to_string(), Value::String(sort_id.to_string()));
        obj.insert("maxPage".to_string(), max_page);
        info.clone()
    }

    /// 原版 clearList：只重置 list/total/page/key/maxPage（源/标签/排序/limit 保留）。
    pub fn clear_list(info: &mut Value) {
        if let Some(obj) = info.as_object_mut() {
            obj.insert("list".to_string(), json!([]));
            obj.insert("total".to_string(), json!(0));
            obj.insert("page".to_string(), json!(1));
            obj.insert("key".to_string(), Value::String(String::new()));
            obj.insert("maxPage".to_string(), json!(1));
        }
    }

    pub fn set_list_detail_info(info: &mut Value, source: &str, id: &str) {
        if let Some(obj) = info.as_object_mut() {
            obj.insert("source".to_string(), Value::String(source.to_string()));
            obj.insert("id".to_string(), Value::String(id.to_string()));
        }
    }

    pub fn set_list_detail(
        info: &mut Value,
        result: &Value,
        id: &str,
        page: u32,
    ) -> Value {
        let incoming = incoming_list(result);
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
        let result_total = result.get("total").cloned().unwrap_or(Value::Null);
        let total_truthy = js_truthy(&result_total);
        let total = if page == 1 || (total_truthy && !incoming.is_empty()) {
            result_total
        } else {
            js_number_value(value_to_number(result.get("limit")) * page as f64)
        };
        let limit = result.get("limit").cloned().unwrap_or(Value::Null);
        let max_page = calc_max_page(&total, &limit);
        let source = result.get("source").cloned().unwrap_or(Value::Null);
        let detail_info = match result.get("info") {
            Some(Value::Object(map)) => Value::Object(map.clone()),
            Some(Value::Null) | None => Value::Object(Map::new()),
            Some(other) => other.clone(),
        };

        let obj = info.as_object_mut().expect("listDetailInfo must be object");
        obj.insert("list".to_string(), Value::Array(std::mem::take(&mut list)));
        obj.insert("id".to_string(), Value::String(id.to_string()));
        obj.insert("source".to_string(), source);
        obj.insert("total".to_string(), total);
        obj.insert("limit".to_string(), limit);
        obj.insert("page".to_string(), json!(page));
        obj.insert("info".to_string(), detail_info);
        obj.insert("maxPage".to_string(), max_page);
        info.clone()
    }

    pub fn clear_list_detail(info: &mut Value) {
        *info = default_list_detail_info();
    }
}

#[derive(Debug, Clone)]
pub struct SonglistState {
    pub sources: Vec<String>,
    pub sort_list: BTreeMap<String, Value>,
    pub tags: BTreeMap<String, Value>,
    pub list_info: Value,
    pub list_detail_info: Value,
}

impl Default for SonglistState {
    fn default() -> Self {
        Self::new()
    }
}

impl SonglistState {
    pub fn new() -> Self {
        let mut sources = Vec::new();
        let mut sort_list = BTreeMap::new();
        for (id, _) in ALL_SOURCES {
            if !is_playback_source_enabled(id) {
                continue;
            }
            let Some(list) = songlist_sdk::sort_list(id) else {
                continue;
            };
            sources.push(id.to_string());
            sort_list.insert(id.to_string(), list);
        }
        Self {
            sources,
            sort_list,
            tags: BTreeMap::new(),
            list_info: default_list_info(),
            list_detail_info: default_list_detail_info(),
        }
    }

    pub fn set_tags(&mut self, tag_info: &Value, source: &str) {
        SonglistActions::set_tags(&mut self.tags, tag_info, source);
    }

    pub fn set_list_info(&mut self, source: &str, tag_id: &str, sort_id: &str) {
        SonglistActions::set_list_info(&mut self.list_info, source, tag_id, sort_id);
    }

    pub fn set_list(&mut self, result: &Value, tag_id: &str, sort_id: &str, page: u32) -> Value {
        SonglistActions::set_list(&mut self.list_info, result, tag_id, sort_id, page)
    }

    pub fn clear_list(&mut self) {
        SonglistActions::clear_list(&mut self.list_info);
    }

    pub fn set_list_detail_info(&mut self, source: &str, id: &str) {
        SonglistActions::set_list_detail_info(&mut self.list_detail_info, source, id);
    }

    pub fn set_list_detail(&mut self, result: &Value, id: &str, page: u32) -> Value {
        SonglistActions::set_list_detail(&mut self.list_detail_info, result, id, page)
    }

    pub fn clear_list_detail(&mut self) {
        SonglistActions::clear_list_detail(&mut self.list_detail_info);
    }

    pub fn to_json(&self) -> Value {
        fn map_json(map: &BTreeMap<String, Value>) -> Value {
            Value::Object(map.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        }
        json!({
            "sources": self.sources,
            "sortList": map_json(&self.sort_list),
            "tags": map_json(&self.tags),
            "listInfo": self.list_info,
            "listDetailInfo": self.list_detail_info,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initializes_sources_sort_lists_and_defaults() {
        let state = SonglistState::new();
        assert_eq!(state.sources, vec!["kw", "kg", "tx", "wy", "mg"]);
        assert_eq!(state.sort_list["kg"].as_array().unwrap().len(), 5);
        assert_eq!(state.sort_list["kw"][0]["tid"], "new");
        assert_eq!(state.list_info["source"], "kw");
        assert_eq!(state.list_info["limit"], 30);
        assert_eq!(state.list_detail_info["info"], json!({}));
        assert_eq!(state.list_detail_info["source"], "kw");
    }

    #[test]
    fn list_actions_append_and_clear_preserve_fields() {
        let mut state = SonglistState::new();
        state.set_list_info("kw", "t1", "hot");
        let p1 = json!({
            "list": [{"id": "s1"}],
            "total": "61",
            "limit": 30,
            "source": "kw",
        });
        let out = state.set_list(&p1, "t1", "hot", 1);
        assert_eq!(out["list"].as_array().unwrap().len(), 1);
        assert_eq!(out["total"], "61");
        assert_eq!(out["maxPage"], 3);
        let p2 = json!({"list": [{"id": "s2"}], "total": "61", "limit": 30, "source": "kw"});
        let out2 = state.set_list(&p2, "t2", "new", 2);
        assert_eq!(out2["list"].as_array().unwrap().len(), 2);
        assert_eq!(out2["tagId"], "t2");
        assert_eq!(out2["sortId"], "new");

        state.clear_list();
        assert_eq!(state.list_info["list"], json!([]));
        assert_eq!(state.list_info["page"], 1);
        assert_eq!(state.list_info["key"], "");
        assert_eq!(state.list_info["total"], 0);
        assert_eq!(state.list_info["limit"], 30);
        assert_eq!(state.list_info["source"], "kw");
        assert_eq!(state.list_info["tagId"], "t2");
    }

    #[test]
    fn detail_actions_and_clear() {
        let mut state = SonglistState::new();
        state.set_tags(&json!({"tags": [], "hotTag": [], "source": "au"}), "au");
        assert_eq!(state.tags["au"]["source"], "au");
        state.set_list_detail_info("kg", "k1");
        assert_eq!(state.list_detail_info["id"], "k1");
        let p1 = json!({
            "list": [{"id": "m1"}],
            "total": 50,
            "limit": 30,
            "source": "kg",
            "info": {"name": "歌单"},
        });
        let out = state.set_list_detail(&p1, "k1", 1);
        assert_eq!(out["info"]["name"], "歌单");
        assert_eq!(out["maxPage"], 2);
        let p2 = json!({"list": [], "total": 0, "limit": 30, "source": "kg", "info": {"name": "x"}});
        let out2 = state.set_list_detail(&p2, "k1", 2);
        assert_eq!(out2["list"].as_array().unwrap().len(), 1);
        assert_eq!(out2["total"], 60);
        assert_eq!(out2["maxPage"], 2);
        state.clear_list_detail();
        assert_eq!(state.list_detail_info["source"], "kw");
        assert_eq!(state.list_detail_info["info"], json!({}));
        assert_eq!(state.list_detail_info["limit"], 30);
        assert_eq!(state.list_detail_info["page"], 1);
    }
}