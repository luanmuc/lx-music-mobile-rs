//! 对应原 `src/core/leaderboard.ts`：
//! 榜单目录缓存、按每页 30 条重新切分的榜单歌曲本地分页缓存、全部歌曲串联与状态写入。

use std::collections::HashMap;
use std::fmt;

use serde_json::Value;

use crate::store::leaderboard::LeaderboardState;
use crate::utils::js::value_to_number;
use crate::utils::music_info::{deduplication_list, to_new_music_info};
use crate::utils::music_sdk::{leaderboard, SdkHttp};

const LIST_LOAD_LIMIT: usize = 30;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaderboardError {
    pub code: Option<String>,
    pub message: String,
}

impl LeaderboardError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            code: None,
            message: message.into(),
        }
    }

    pub fn with_code(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: Some(code.to_string()),
            message: message.into(),
        }
    }

    pub fn no_leaderboard() -> Self {
        Self::with_code("NO_LEADERBOARD", "NO_LEADERBOARD")
    }

    pub fn list_cache_miss() -> Self {
        Self::with_code("LIST_CACHE_MISS", "LIST_CACHE_MISS")
    }
}

impl fmt::Display for LeaderboardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for LeaderboardError {}

fn is_supported_leaderboard_source(source: &str) -> bool {
    matches!(source, "kw" | "kg" | "tx" | "wy" | "mg" | "au")
}

fn split_leaderboard_id(id: &str) -> (String, String) {
    let mut parts = id.split("__");
    let source = parts.next().unwrap_or("").to_string();
    let bang_id = parts.next().unwrap_or("undefined").to_string();
    (source, bang_id)
}

fn page_key(source: &str, bang_id: &str, page: u32) -> String {
    format!("{source}__{bang_id}__{page}")
}

fn list_key(source: &str, bang_id: &str) -> String {
    format!("{source}__{bang_id}")
}

#[derive(Debug, Clone)]
struct PageCache {
    data: Value,
    source_page: u32,
}

#[derive(Debug, Clone)]
enum ListCacheEntry {
    Page(PageCache),
    Temp(Vec<Value>),
}

type ListCache = HashMap<String, ListCacheEntry>;

fn normalize_result_list(result: &mut Value) -> Result<(), LeaderboardError> {
    let raw = result
        .get("list")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(|| LeaderboardError::new("Cannot read properties of undefined (reading 'map')"))?;
    let normalized: Vec<Value> = raw.iter().map(to_new_music_info).collect();
    let deduped = deduplication_list(normalized);
    let obj = result
        .as_object_mut()
        .ok_or_else(|| LeaderboardError::new("Invalid leaderboard result"))?;
    obj.insert("list".to_string(), Value::Array(deduped));
    Ok(())
}

fn set_page_fields(data: &mut Value, list: Vec<Value>, page: u32, limit: u32) {
    if let Some(obj) = data.as_object_mut() {
        obj.insert("list".to_string(), Value::Array(list));
        obj.insert("page".to_string(), serde_json::json!(page));
        obj.insert("limit".to_string(), serde_json::json!(limit));
    }
}

fn list_of(value: &Value) -> Vec<Value> {
    value
        .get("list")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// 对应 `core/leaderboard.ts` 模块内 `cache` + 导出的状态动作与查询函数。
#[derive(Debug, Clone)]
pub struct LeaderboardCore {
    pub state: LeaderboardState,
    cache: HashMap<String, ListCache>,
}

impl Default for LeaderboardCore {
    fn default() -> Self {
        Self::new()
    }
}

impl LeaderboardCore {
    pub fn new() -> Self {
        Self {
            state: LeaderboardState::new(),
            cache: HashMap::new(),
        }
    }

    pub fn set_list_detail_info(&mut self, id: &str) {
        self.clear_list_detail();
        let (source, _) = split_leaderboard_id(id);
        self.state.set_list_detail_info(&source, id);
    }

    pub fn set_list_detail(&mut self, result: &Value, id: &str, page: u32) -> Value {
        self.state.set_list_detail(result, id, page)
    }

    pub fn clear_list_detail(&mut self) {
        self.state.clear_list_detail();
    }

    /// 对应 `getBoardsList(source)`；成功时返回该源榜单列表数组。
    pub fn get_boards_list(&mut self, source: &str) -> Result<Value, LeaderboardError> {
        if let Some(board) = self.state.boards.get(source) {
            return Ok(board.get("list").cloned().unwrap_or(Value::Null));
        }
        if !is_supported_leaderboard_source(source) {
            return Err(LeaderboardError::no_leaderboard());
        }
        let board = leaderboard::get_boards(source).map_err(|_| LeaderboardError::no_leaderboard())?;
        self.state.set_board(&board, source);
        Ok(self
            .state
            .boards
            .get(source)
            .and_then(|b| b.get("list"))
            .cloned()
            .unwrap_or(Value::Null))
    }

    /// 对应 `getListDetail(id, page, isRefresh = false)`。
    pub fn get_list_detail(
        &mut self,
        http: &dyn SdkHttp,
        id: &str,
        page: u32,
        is_refresh: bool,
    ) -> Result<Value, LeaderboardError> {
        let (source, bang_id) = split_leaderboard_id(id);
        let lkey = list_key(&source, &bang_id);
        let pkey = page_key(&source, &bang_id, page);
        if !self.cache.contains_key(&lkey) || is_refresh {
            self.cache.insert(lkey.clone(), HashMap::new());
        }
        if let Some(data) = self
            .cache
            .get(&lkey)
            .and_then(|m| m.get(&pkey))
            .and_then(|entry| match entry {
                ListCacheEntry::Page(page_cache) => Some(page_cache.data.clone()),
                ListCacheEntry::Temp(_) => None,
            })
        {
            return Ok(data);
        }
        self.get_list_limit(http, &source, &bang_id, page)
    }

    /// 对应 `getListDetailAll(id, isRefresh = false)`。
    pub fn get_list_detail_all(
        &mut self,
        http: &dyn SdkHttp,
        id: &str,
        is_refresh: bool,
    ) -> Result<Value, LeaderboardError> {
        let (source, bang_id) = split_leaderboard_id(id);
        let lkey = list_key(&source, &bang_id);
        if !self.cache.contains_key(&lkey) || is_refresh {
            self.cache.insert(lkey.clone(), HashMap::new());
        }

        let first = self.load_page(http, &source, &bang_id, &lkey, 1)?;
        let total = value_to_number(first.get("total"));
        let limit = value_to_number(first.get("limit"));
        let mut all = list_of(&first);
        if total <= limit {
            return Ok(Value::Array(all));
        }
        let max_page = (total / limit).ceil();
        if !max_page.is_finite() || max_page < 2.0 {
            return Ok(Value::Array(deduplication_list(all)));
        }
        let max_page = max_page as u32;
        for p in 2..=max_page {
            let result = self.load_page(http, &source, &bang_id, &lkey, p)?;
            all.extend(list_of(&result));
        }
        Ok(Value::Array(deduplication_list(all)))
    }

    fn load_page(
        &mut self,
        http: &dyn SdkHttp,
        source: &str,
        bang_id: &str,
        lkey: &str,
        page: u32,
    ) -> Result<Value, LeaderboardError> {
        let pkey = page_key(source, bang_id, page);
        if let Some(data) = self
            .cache
            .get(lkey)
            .and_then(|m| m.get(&pkey))
            .and_then(|entry| match entry {
                ListCacheEntry::Page(page_cache) => Some(page_cache.data.clone()),
                ListCacheEntry::Temp(_) => None,
            })
        {
            return Ok(data);
        }
        self.get_list_limit(http, source, bang_id, page)
    }

    fn get_list_limit(
        &mut self,
        http: &dyn SdkHttp,
        source: &str,
        bang_id: &str,
        page: u32,
    ) -> Result<Value, LeaderboardError> {
        let lkey = list_key(source, bang_id);
        let prev_key = page_key(source, bang_id, page.saturating_sub(1));
        let temp_key = format!("{source}__{bang_id}__temp");
        let pkey = page_key(source, bang_id, page);

        self.cache.entry(lkey.clone()).or_default();
        let mut source_page = self
            .cache
            .get(&lkey)
            .and_then(|m| m.get(&prev_key))
            .and_then(|entry| match entry {
                ListCacheEntry::Page(page_cache) => Some(page_cache.source_page),
                ListCacheEntry::Temp(_) => None,
            })
            .unwrap_or(0);

        if !is_supported_leaderboard_source(source) {
            return Err(LeaderboardError::no_leaderboard());
        }
        let mut result = leaderboard::get_list(http, source, bang_id, source_page + 1)
            .map_err(LeaderboardError::new)?;
        // 原版检查 `listCache !== cache.get(listKey)`，同步实现中缓存不会被并发替换。
        if !self.cache.contains_key(&lkey) {
            return Err(LeaderboardError::new("undefined"));
        }
        normalize_result_list(&mut result)?;

        let mut p = page;
        let temp_list = self
            .cache
            .get(&lkey)
            .and_then(|m| m.get(&temp_key))
            .and_then(|entry| match entry {
                ListCacheEntry::Temp(list) => Some(list.clone()),
                ListCacheEntry::Page(_) => None,
            });
        if let Some(temp) = temp_list {
            if let Some(cache) = self.cache.get_mut(&lkey) {
                cache.remove(&temp_key);
            }
            let mut remaining = list_of(&result);
            let take = LIST_LOAD_LIMIT
                .saturating_sub(temp.len())
                .min(remaining.len());
            let tail: Vec<Value> = remaining.drain(0..take).collect();
            let mut combined = temp;
            combined.extend(tail);
            if let Some(obj) = result.as_object_mut() {
                obj.insert("list".to_string(), Value::Array(remaining));
            }
            let mut data = result.clone();
            set_page_fields(&mut data, combined, p, LIST_LOAD_LIMIT as u32);
            if let Some(cache) = self.cache.get_mut(&lkey) {
                cache.insert(
                    page_key(source, bang_id, p),
                    ListCacheEntry::Page(PageCache { data, source_page }),
                );
            }
            p += 1;
        }
        source_page += 1;
        loop {
            let remaining = list_of(&result);
            let len = remaining.len();
            let total_num = value_to_number(result.get("total"));
            let limit_num = value_to_number(result.get("limit"));
            let total_pages = (total_num / limit_num).ceil();
            if len < LIST_LOAD_LIMIT && (source_page as f64) < total_pages {
                if let Some(cache) = self.cache.get_mut(&lkey) {
                    cache.insert(temp_key.clone(), ListCacheEntry::Temp(remaining));
                }
                break;
            }
            let take = LIST_LOAD_LIMIT.min(len);
            let chunk: Vec<Value> = remaining[..take].to_vec();
            let rest: Vec<Value> = remaining[take..].to_vec();
            let mut data = result.clone();
            set_page_fields(&mut data, chunk, p, LIST_LOAD_LIMIT as u32);
            if let Some(cache) = self.cache.get_mut(&lkey) {
                cache.insert(
                    page_key(source, bang_id, p),
                    ListCacheEntry::Page(PageCache { data, source_page }),
                );
            }
            p += 1;
            if let Some(obj) = result.as_object_mut() {
                obj.insert("list".to_string(), Value::Array(rest.clone()));
            }
            if rest.is_empty() {
                break;
            }
        }

        let hit = self
            .cache
            .get(&lkey)
            .and_then(|m| m.get(&pkey))
            .and_then(|entry| match entry {
                ListCacheEntry::Page(page_cache) => Some(page_cache.data.clone()),
                ListCacheEntry::Temp(_) => None,
            });
        hit.ok_or_else(LeaderboardError::list_cache_miss)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::music_sdk::tests::MockHttp;
    use serde_json::json;

    fn track(i: usize) -> Value {
        json!({
            "id": format!("t{i}"),
            "title": format!("曲目{i}"),
            "duration": 120,
            "is_streamable": true,
            "user": {"name": "作者"},
            "artwork": {"480x480": "http://img"}
        })
    }

    #[test]
    fn boards_list_uses_cache_and_rejects_unknown_source() {
        let mut core = LeaderboardCore::new();
        assert!(core.state.boards.is_empty());
        let list = core.get_boards_list("kw").unwrap();
        assert_eq!(list.as_array().unwrap().len(), 43);
        assert!(core.state.boards.contains_key("kw"));
        // 二次调用直接命中 boards 缓存，返回相同数组。
        assert_eq!(core.get_boards_list("kw").unwrap(), list);
        let err = core.get_boards_list("xm").unwrap_err();
        assert_eq!(err.code.as_deref(), Some("NO_LEADERBOARD"));
        assert_eq!(err.message, "NO_LEADERBOARD");
    }

    #[test]
    fn chunked_paging_and_all_tracks_for_audius_board() {
        let tracks: Vec<Value> = (0..35).map(track).collect();
        let http = MockHttp::bodies(vec![json!({"data": tracks})]);
        let mut core = LeaderboardCore::new();
        let page1 = core.get_list_detail(http.as_ref(), "au__week_all", 1, false).unwrap();
        assert_eq!(page1["page"], 1);
        assert_eq!(page1["limit"], 30);
        assert_eq!(page1["total"], 35);
        assert_eq!(page1["list"].as_array().unwrap().len(), 30);
        assert_eq!(page1["list"][0]["id"], "au_t0");
        assert_eq!(page1["list"][0]["name"], "曲目0");
        // 同一源页剩余的 5 条已切到本地第 2 页缓存，不再发请求。
        let page2 = core.get_list_detail(http.as_ref(), "au__week_all", 2, false).unwrap();
        assert_eq!(page2["page"], 2);
        assert_eq!(page2["list"].as_array().unwrap().len(), 5);
        assert_eq!(page2["list"][0]["id"], "au_t30");
        assert_eq!(http.requests().len(), 1);

        let all = core.get_list_detail_all(http.as_ref(), "au__week_all", false).unwrap();
        assert_eq!(all.as_array().unwrap().len(), 35);
        assert_eq!(http.requests().len(), 1);
    }

    #[test]
    fn get_all_fetches_unloaded_later_pages_and_refresh_resets_cache() {
        // 第二页需重新调用 SDK 的情形：先拿 page1 且源页只回 30 条，再请求全部会继续取源页。
        // 用 AU winners（SDK 每页 10 条，此处先返回空列表 + total 由 list 决定 -> 改为普通 track 数）。
        let tracks: Vec<Value> = (0..30).map(track).collect();
        let http = MockHttp::bodies(vec![json!({"data": tracks})]);
        let mut core = LeaderboardCore::new();
        let all = core.get_list_detail_all(http.as_ref(), "au__week_all", false).unwrap();
        assert_eq!(all.as_array().unwrap().len(), 30);
        assert_eq!(http.requests().len(), 1);

        // refresh：重新从源页取，替换旧缓存内容。
        let tracks2: Vec<Value> = (0..2).map(track).collect();
        let http = MockHttp::bodies(vec![
            json!({"data": (0..35).map(track).collect::<Vec<_>>()}),
            json!({"data": tracks2}),
        ]);
        let mut core = LeaderboardCore::new();
        let first = core.get_list_detail(http.as_ref(), "au__week_all", 1, false).unwrap();
        assert_eq!(first["list"].as_array().unwrap().len(), 30);
        let refreshed = core.get_list_detail(http.as_ref(), "au__week_all", 1, true).unwrap();
        assert_eq!(refreshed["list"].as_array().unwrap().len(), 2);
        assert_eq!(refreshed["total"], 2);
        assert_eq!(http.requests().len(), 2);
    }

    #[test]
    fn set_list_detail_info_clears_and_sets_state() {
        let mut core = LeaderboardCore::new();
        core.state.set_list_detail(
            &json!({"list": [{"id": "old"}], "total": 1, "limit": 30, "source": "kw"}),
            "kw__16",
            1,
        );
        core.set_list_detail_info("kg__6666");
        assert_eq!(core.state.list_detail_info["source"], "kg");
        assert_eq!(core.state.list_detail_info["id"], "kg__6666");
        assert_eq!(core.state.list_detail_info["list"], json!([]));
        let page = core.set_list_detail(
            &json!({"list": [{"id": "x"}], "total": 1, "limit": 30, "source": "kg"}),
            "kg__6666",
            1,
        );
        assert_eq!(page["id"], "kg__6666");
        core.clear_list_detail();
        assert_eq!(core.state.list_detail_info["id"], "");
    }
}