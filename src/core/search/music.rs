//! 对应原 `src/core/search/music.ts`：
//! 单源/全源歌曲搜索：缓存键 `page__text`、在途结果回写、请求失败清理与 `all` 并发结果汇总。

use serde_json::{json, Value};

use crate::store::search::music::SearchMusicState;
use crate::utils::js::value_to_number;
use crate::utils::music_sdk::{search_platform, SdkHttp};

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
pub struct SearchMusicCore {
    pub state: SearchMusicState,
}

impl SearchMusicCore {
    pub fn new() -> Self {
        Self {
            state: SearchMusicState::new(),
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
            return Ok(Vec::new());
        }
        if text.is_empty() {
            return Ok(Vec::new());
        }
        let key = format!("{page}__{text}");
        if source_id == "all" {
            if let Some(all_info) = self.state.list_infos.get_mut("all") {
                if let Some(obj) = all_info.as_object_mut() {
                    obj.insert("key".to_string(), Value::String(key.clone()));
                }
            }
            let limit = self
                .state
                .list_infos
                .get("all")
                .and_then(limit_u32);
            let sources = self.state.sources.clone();
            let mut results: Vec<Value> = Vec::new();
            for source in sources {
                if source == "all" {
                    continue;
                }
                match search_platform(http, &source, text, page, limit) {
                    Ok(result) => results.push(result),
                    Err(_) => results.push(json!({
                        "allPage": 1,
                        "limit": 30,
                        "list": [],
                        "source": source,
                        "total": 0,
                    })),
                }
            }
            let key_still_matches = self
                .state
                .list_infos
                .get("all")
                .map(|info| key_matches(info, &key))
                .unwrap_or(false);
            if !key_still_matches {
                return Ok(Vec::new());
            }
            self.set_search_text(text);
            self.set_source(source_id);
            return Ok(self.state.set_list_info(&Value::Array(results), page, text));
        }

        let Some(info_snapshot) = self.state.list_infos.get(source_id).cloned() else {
            return Ok(Vec::new());
        };
        if key_matches(&info_snapshot, &key) && list_non_empty(&info_snapshot) {
            return Ok(info_snapshot
                .get("list")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default());
        }
        if let Some(info) = self.state.list_infos.get_mut(source_id) {
            if let Some(obj) = info.as_object_mut() {
                obj.insert("key".to_string(), Value::String(key.clone()));
            }
        }
        let limit = limit_u32(&info_snapshot);
        match search_platform(http, source_id, text, page, limit) {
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

    fn kw_body() -> Value {
        json!({
            "TOTAL": "2",
            "SHOW": "1",
            "abslist": [{
                "MUSICRID": "MUSIC_123",
                "N_MINFO": "level:A,bitrate:128,format:mp3,size:3.2mb;level:B,bitrate:320,format:mp3,size:8.0mb",
                "DURATION": "245",
                "SONGNAME": "A &amp; B",
                "ARTIST": "X&amp;Y",
                "ALBUMID": "9",
                "ALBUM": "Alb &amp; Z"
            }]
        })
    }

    #[test]
    fn single_source_searches_caches_and_maps_result() {
        let http = MockHttp::bodies(vec![kw_body()]);
        let mut core = SearchMusicCore::new();
        assert_eq!(core.state.list_infos["kw"]["limit"], 30);
        let list = core.search(http.as_ref(), "A B", 1, "kw").unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["id"], "kw_123");
        assert_eq!(list[0]["name"], "A & B");
        assert_eq!(core.state.source, "kw");
        assert_eq!(core.state.list_infos["kw"]["total"], 2);
        assert_eq!(core.state.list_infos["kw"]["maxPage"], 1);
        assert_eq!(core.state.list_infos["kw"]["key"], "1__A B");
        assert_eq!(http.requests().len(), 1);

        // 同 key 且列表非空命中缓存，不再请求。
        let again = core.search(http.as_ref(), "A B", 1, "kw").unwrap();
        assert_eq!(again.len(), 1);
        assert_eq!(http.requests().len(), 1);
    }

    #[test]
    fn guards_empty_text_and_missing_or_disabled_source() {
        let http = MockHttp::bodies(vec![]);
        let mut core = SearchMusicCore::new();
        assert!(core.search(http.as_ref(), "", 1, "kw").unwrap().is_empty());
        assert!(core.search(http.as_ref(), "x", 1, "xm").unwrap().is_empty());
        // au 搜索关闭时不在 listInfos 中（A02-015 返回空）。
        assert!(core.search(http.as_ref(), "x", 1, "au").unwrap().is_empty());
        assert!(http.requests().is_empty());
    }

    #[test]
    fn failed_refresh_of_non_empty_page1_clears_list() {
        // 第一次成功，第二次 HTTP 无响应触发失败并清理分页状态。
        let http = MockHttp::bodies(vec![kw_body()]);
        let mut core = SearchMusicCore::new();
        core.search(http.as_ref(), "A B", 1, "kw").unwrap();
        assert!(!core.state.list_infos["kw"]["list"]
            .as_array()
            .unwrap()
            .is_empty());
        let err = core.search(http.as_ref(), "other", 1, "kw").unwrap_err();
        assert!(!err.is_empty());
        assert_eq!(core.state.list_infos["kw"]["list"], json!([]));
        assert_eq!(core.state.list_infos["kw"]["page"], 0);
        assert_eq!(core.state.list_infos["kw"]["maxPage"], 0);
        assert_eq!(core.state.list_infos["kw"]["total"], 0);
    }

    #[test]
    fn all_sources_collects_fallbacks_and_updates_max_pages() {
        let http = MockHttp::bodies(vec![]);
        let mut core = SearchMusicCore::new();
        let list = core.search(http.as_ref(), "x", 1, "all").unwrap();
        assert!(list.is_empty());
        assert_eq!(core.state.source, "all");
        assert_eq!(core.state.search_text, "x");
        assert_eq!(core.state.list_infos["all"]["page"], 1);
        assert_eq!(core.state.list_infos["all"]["maxPage"], 1);
        assert_eq!(core.state.list_infos["all"]["total"], 0);
        for source in ["kw", "kg", "tx", "wy", "mg"] {
            assert_eq!(core.state.max_pages[source], 1);
        }
    }
}