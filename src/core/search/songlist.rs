//! 对应原 `src/core/search/songlist.ts`：
//! 单源/全源歌单搜索：缓存键 `page__sourceId__text`、all 按 maxPages 跳过已达末页源、失败清理与汇总。

use serde_json::{json, Value};

use crate::store::search::songlist::SearchSonglistState;
use crate::utils::js::value_to_number;
use crate::utils::music_sdk::{songlist as songlist_sdk, SdkHttp};

fn key_matches(info: &Value, key: &str) -> bool {
    info.get("key").and_then(Value::as_str) == Some(key)
}

fn list_non_empty(info: &Value) -> bool {
    info.get("list")
        .and_then(Value::as_array)
        .map(|l| !l.is_empty())
        .unwrap_or(false)
}

fn limit_u32(info: &Value) -> Option<u32> {
    let n = value_to_number(info.get("limit"));
    if n.is_finite() && n > 0.0 {
        Some(n.trunc() as u32)
    } else {
        None
    }
}

#[derive(Debug, Clone, Default)]
pub struct SearchSonglistCore {
    pub state: SearchSonglistState,
}

impl SearchSonglistCore {
    pub fn new() -> Self {
        Self {
            state: SearchSonglistState::new(),
        }
    }

    pub fn set_source(&mut self, source: &str) {
        self.state.set_source(source);
    }

    pub fn set_search_text(&mut self, text: &str) {
        self.state.set_search_text(text);
    }

    pub fn set_list_info(&mut self, result: &Value, page: u32, text: &str) -> Vec<Value> {
        self.state.set_list_info(result, page, text)
    }

    pub fn clear_list_info(&mut self, source_id: &str) {
        self.state.clear_list_info(source_id);
    }

    /// 对应 `search(text, page, sourceId)`；返回本次页面结果数组。
    pub fn search(
        &mut self,
        http: &dyn SdkHttp,
        text: &str,
        page: u32,
        source_id: &str,
    ) -> Result<Vec<Value>, String> {
        if !self.state.list_infos.contains_key(source_id) {
            return Err(format!("source not found: {source_id}"));
        }
        let key = format!("{page}__{source_id}__{text}");
        let info_snapshot = self
            .state
            .list_infos
            .get(source_id)
            .cloned()
            .unwrap();
        if key_matches(&info_snapshot, &key) && list_non_empty(&info_snapshot) {
            return Ok(info_snapshot
                .get("list")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default());
        }

        if source_id == "all" {
            if let Some(info) = self.state.list_infos.get_mut("all") {
                if let Some(obj) = info.as_object_mut() {
                    obj.insert("key".to_string(), Value::String(key.clone()));
                }
            }
            let all_limit = self
                .state
                .list_infos
                .get("all")
                .and_then(limit_u32)
                .unwrap_or(15);
            let sources = self.state.sources.clone();
            let mut results: Vec<Value> = Vec::new();
            for source in sources {
                if source == "all" {
                    continue;
                }
                if page > 1 {
                    if let Some(max_page) = self.state.max_pages.get(&source) {
                        let max_num = value_to_number(Some(max_page));
                        if !max_num.is_nan() && page as f64 > max_num {
                            continue;
                        }
                    }
                }
                match songlist_sdk::search(http, &source, text, page, all_limit) {
                    Ok(result) => results.push(result),
                    Err(_) => results.push(json!({
                        "list": [],
                        "total": 0,
                        "limit": all_limit,
                        "source": source,
                    })),
                }
            }
            let still_matches = self
                .state
                .list_infos
                .get("all")
                .map(|info| key_matches(info, &key))
                .unwrap_or(false);
            if !still_matches {
                return Ok(Vec::new());
            }
            self.set_search_text(text);
            self.set_source(source_id);
            return Ok(self.state.set_list_info(&Value::Array(results), page, text));
        }

        if let Some(info) = self.state.list_infos.get_mut(source_id) {
            if let Some(obj) = info.as_object_mut() {
                obj.insert("key".to_string(), Value::String(key.clone()));
            }
        }
        let limit = limit_u32(&info_snapshot).unwrap_or(18);
        match songlist_sdk::search(http, source_id, text, page, limit) {
            Ok(data) => {
                let still_matches = self
                    .state
                    .list_infos
                    .get(source_id)
                    .map(|info| key_matches(info, &key))
                    .unwrap_or(false);
                if !still_matches {
                    return Ok(Vec::new());
                }
                Ok(self.state.set_list_info(&data, page, text))
            }
            Err(err) => {
                if list_non_empty(&info_snapshot) && page == 1 {
                    self.clear_list_info(source_id);
                }
                Err(err)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::music_sdk::tests::MockHttp;

    fn kw_songlist_body() -> Value {
        json!("{'TOTAL':'2','abslist':[{'playcnt':'12345','playlistid':'10','nickname':'A&amp;B','name':'歌单','songnum':'4','pic':'http://p','intro':'简介'}]}")
    }

    #[test]
    fn single_source_searches_caches_and_uses_limit_18() {
        let http = MockHttp::bodies(vec![kw_songlist_body()]);
        let mut core = SearchSonglistCore::new();
        let list = core.search(http.as_ref(), "晴天", 1, "kw").unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["id"], "10");
        assert_eq!(list[0]["name"], "歌单");
        assert_eq!(core.state.source, "kw");
        assert_eq!(core.state.list_infos["kw"]["total"], 2);
        assert_eq!(core.state.list_infos["kw"]["limit"], 18);
        assert_eq!(core.state.list_infos["kw"]["key"], "1__kw__晴天");
        assert!(http.requests()[0].0.contains("pn=0&rn=18"));

        let cached = core.search(http.as_ref(), "晴天", 1, "kw").unwrap();
        assert_eq!(cached, list);
        assert_eq!(http.requests().len(), 1);
    }

    #[test]
    fn missing_source_and_failed_refresh_clear() {
        let http = MockHttp::bodies(vec![kw_songlist_body()]);
        let mut core = SearchSonglistCore::new();
        assert!(core.search(http.as_ref(), "x", 1, "xm").is_err());
        core.search(http.as_ref(), "晴天", 1, "kw").unwrap();
        let err = core.search(http.as_ref(), "其他", 1, "kw").unwrap_err();
        assert!(!err.is_empty());
        assert_eq!(core.state.list_infos["kw"]["list"], json!([]));
        assert_eq!(core.state.list_infos["kw"]["page"], 1);
        assert_eq!(core.state.list_infos["kw"]["limit"], 20);
        assert_eq!(core.state.list_infos["kw"]["total"], 0);
        assert_eq!(core.state.list_infos["kw"]["key"], Value::Null);
    }

    #[test]
    fn all_fallbacks_and_page2_skips_finished_sources() {
        let http = MockHttp::bodies(vec![]);
        let mut core = SearchSonglistCore::new();
        let list = core.search(http.as_ref(), "x", 1, "all").unwrap();
        assert!(list.is_empty());
        assert_eq!(core.state.source, "all");
        assert_eq!(core.state.list_infos["all"]["page"], 1);
        for source in ["kw", "kg", "tx", "wy", "mg"] {
            assert_eq!(core.state.max_pages[source], 0);
        }
        let requests_after_all = http.requests().len();
        assert!(requests_after_all > 0);
        // 第 2 页：所有源 maxPages=0，全部跳过，不再发请求。
        let page2 = core.search(http.as_ref(), "x", 2, "all").unwrap();
        assert!(page2.is_empty());
        assert_eq!(http.requests().len(), requests_after_all);
    }
}