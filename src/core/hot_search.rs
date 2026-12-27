//! 对应原 `src/core/hotSearch.ts`：
//! 单源热搜缓存与 `all` 跨源聚合并写入热搜状态仓库。

use serde_json::Value;

use crate::store::hot_search::HotSearchState;
use crate::utils::js::js_string;
use crate::utils::music_sdk::{hot_search as hot_search_sdk, SdkHttp};

fn source_has_hot_search(source: &str) -> bool {
    matches!(source, "kw" | "kg" | "tx" | "wy" | "mg" | "au")
}

fn parse_list(data: &Value) -> Vec<String> {
    data.get("list")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| match item {
                    Value::String(s) => s.clone(),
                    other => js_string(Some(other)),
                })
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Debug, Clone, Default)]
pub struct HotSearchCore {
    pub state: HotSearchState,
}

impl HotSearchCore {
    pub fn new() -> Self {
        Self {
            state: HotSearchState::new(),
        }
    }

    /// 对应 `getList(source)`：
    /// - 单源：命中非空缓存直接返回；未知/无适配器源写入空数组并返回空；失败按空列表处理；
    /// - `all`：逐源复用非空缓存或请求（失败空列表），交给 `set_lists` 去重计频排序并写回。
    pub fn get_list(&mut self, http: &dyn SdkHttp, source: &str) -> Vec<String> {
        if source == "all" {
            let sources = self.state.sources.clone();
            let mut results: Vec<(String, Vec<String>)> = Vec::new();
            for s in sources {
                if s == "all" {
                    continue;
                }
                if let Some(cached) = self
                    .state
                    .source_list
                    .get(&s)
                    .filter(|list| !list.is_empty())
                    .cloned()
                {
                    results.push((s, cached));
                    continue;
                }
                let list = match hot_search_sdk::get_list(http, &s) {
                    Ok(data) => parse_list(&data),
                    Err(_) => Vec::new(),
                };
                results.push((s, list));
            }
            return self.state.set_lists(&results);
        }

        if let Some(cached) = self
            .state
            .source_list
            .get(source)
            .filter(|list| !list.is_empty())
            .cloned()
        {
            return cached;
        }
        if !source_has_hot_search(source) {
            self.state.set_list(source, &[]);
            return Vec::new();
        }
        let list = match hot_search_sdk::get_list(http, source) {
            Ok(data) => parse_list(&data),
            Err(_) => Vec::new(),
        };
        self.state.set_list(source, &list)
    }

    pub fn clear_list(&mut self, source: &str) {
        self.state.clear_list(source);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::music_sdk::tests::MockHttp;
    use serde_json::json;

    #[test]
    fn single_source_fetches_caches_and_slices() {
        let http = MockHttp::bodies(vec![
            json!({
                "status": "ok",
                "tagvalue": (0..25).map(|i| json!({"key": format!("热词{i}")})).collect::<Vec<_>>()
            }),
            json!({
                "status": "ok",
                "tagvalue": [{"key": "新词"}]
            }),
        ]);
        let mut core = HotSearchCore::new();
        let list = core.get_list(http.as_ref(), "kw");
        assert_eq!(list.len(), 20);
        assert_eq!(list[0], "热词0");
        assert_eq!(http.requests().len(), 1);
        // 命中非空缓存，不再发请求。
        assert_eq!(core.get_list(http.as_ref(), "kw"), list);
        assert_eq!(http.requests().len(), 1);
        // 清理后重新请求。
        core.clear_list("kw");
        let refreshed = core.get_list(http.as_ref(), "kw");
        assert_eq!(refreshed, vec!["新词".to_string()]);
        assert_eq!(http.requests().len(), 2);
    }

    #[test]
    fn errors_and_unknown_sources_return_empty_without_failing() {
        let http = MockHttp::bodies(vec![]);
        let mut core = HotSearchCore::new();
        assert!(core.get_list(http.as_ref(), "kw").is_empty());
        assert_eq!(http.requests().len(), 1);
        // 未知源直接写空，不发请求。
        assert!(core.get_list(http.as_ref(), "xm").is_empty());
        assert_eq!(http.requests().len(), 1);
        assert_eq!(core.state.source_list["xm"], Vec::<String>::new());
    }

    #[test]
    fn all_combines_cached_and_fetched_sources() {
        let mut core = HotSearchCore::new();
        core.state.set_list("kw", &["晴天".to_string(), "七里香".to_string()]);
        core.state.set_list("kg", &["晴天".to_string()]);
        core.state.set_list("tx", &["夜曲".to_string()]);
        core.state.set_list("wy", &["晴天".to_string()]);
        // 仅 mg 无缓存，需要请求。
        let http = MockHttp::bodies(vec![json!({
            "code": "000000",
            "data": {"hotwords": [{"hotwordList": [
                {"word": "夜曲", "resourceType": "song"},
                {"word": "晴天", "resourceType": "song"},
                {"word": "忽略", "resourceType": "news"}
            ]}]}
        })]);
        let words = core.get_list(http.as_ref(), "all");
        assert_eq!(http.requests().len(), 1);
        // 晴天=4、夜曲=2、七里香=1；同频按词名升序。
        assert_eq!(words[0], "晴天");
        assert_eq!(words[1], "夜曲");
        assert_eq!(words[2], "七里香");
        assert_eq!(core.state.source_list["all"], words);
        // mg 聚合后的前 20 写入缓存（源为空时）。
        assert_eq!(core.state.source_list["mg"], vec!["夜曲", "晴天"]);
    }
}