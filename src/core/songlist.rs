//! 对应原 `src/core/songlist.ts`：
//! 歌单排序/标签缓存、歌单列表页缓存、歌单详情按 30 条本地分页缓存（外层 50 条 LRU）、
//! 全部歌曲串联与状态写入。

use std::collections::{HashMap, VecDeque};
use std::fmt;

use serde_json::{json, Value};

use crate::store::songlist::SonglistState;
use crate::utils::js::{js_truthy, value_to_number};
use crate::utils::music_info::{deduplication_list, to_new_music_info};
use crate::utils::music_sdk::{songlist as songlist_sdk, SdkHttp};

const LIST_LOAD_LIMIT: usize = 30;
const MAX_LIST_CACHE: usize = 50;

#[derive(Debug, Clone)]
struct DetailPageCache {
    data: Value,
    source_page: u32,
}

#[derive(Debug, Clone)]
enum DetailEntry {
    Page(DetailPageCache),
    Temp(Vec<Value>),
}

type DetailCacheMap = HashMap<String, DetailEntry>;

#[derive(Debug, Clone)]
enum CacheValue {
    List(Value),
    Detail(DetailCacheMap),
}

/// 保持插入顺序的 Map，复刻 JS `Map` 的迭代顺序与 `setListCache` 的最早插入淘汰。
#[derive(Debug, Clone, Default)]
struct OrderedCache {
    order: VecDeque<String>,
    entries: HashMap<String, CacheValue>,
}

impl OrderedCache {
    fn get_list(&self, key: &str) -> Option<Value> {
        match self.entries.get(key) {
            Some(CacheValue::List(value)) => Some(value.clone()),
            _ => None,
        }
    }

    fn insert_direct(&mut self, key: &str, value: CacheValue) {
        if !self.entries.contains_key(key) {
            self.order.push_back(key.to_string());
        }
        self.entries.insert(key.to_string(), value);
    }

    fn set_list_cache(&mut self, key: &str, value: CacheValue) {
        if self.entries.len() >= MAX_LIST_CACHE && !self.entries.contains_key(key) {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            }
        }
        self.insert_direct(key, value);
    }

    fn delete(&mut self, key: &str) {
        if self.entries.remove(key).is_some() {
            self.order.retain(|k| k != key);
        }
    }
}

fn detail_list_key(source: &str, id: &str) -> String {
    format!("sdetail__{source}__{id}")
}

fn detail_page_key(source: &str, id: &str, page: u32) -> String {
    format!("sdetail__{source}__{id}__{page}")
}

fn detail_temp_key(source: &str, id: &str) -> String {
    format!("sdetail__{source}__{id}__temp")
}

fn list_page_key(source: &str, sort_id: &str, tag_id: &str, page: u32) -> String {
    format!("slist__{source}__{sort_id}__{tag_id}__{page}")
}

fn list_of(value: &Value) -> Vec<Value> {
    value
        .get("list")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn normalize_result_list(result: &mut Value) -> Result<(), String> {
    let raw = result
        .get("list")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(|| "Cannot read properties of undefined (reading 'map')".to_string())?;
    let normalized: Vec<Value> = raw.iter().map(to_new_music_info).collect();
    let deduped = deduplication_list(normalized);
    let obj = result
        .as_object_mut()
        .ok_or_else(|| "Invalid songlist result".to_string())?;
    obj.insert("list".to_string(), Value::Array(deduped));
    Ok(())
}

fn set_page_fields(data: &mut Value, list: Vec<Value>, page: u32, limit: u32) {
    if let Some(obj) = data.as_object_mut() {
        obj.insert("list".to_string(), Value::Array(list));
        obj.insert("page".to_string(), json!(page));
        obj.insert("limit".to_string(), json!(limit));
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SonglistError(pub String);

impl SonglistError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for SonglistError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for SonglistError {}

#[derive(Debug, Clone)]
pub struct SonglistCore {
    pub state: SonglistState,
    cache: OrderedCache,
}

impl Default for SonglistCore {
    fn default() -> Self {
        Self::new()
    }
}

impl SonglistCore {
    pub fn new() -> Self {
        Self {
            state: SonglistState::new(),
            cache: OrderedCache::default(),
        }
    }

    pub fn get_sort_list(&self, source: &str) -> Value {
        self.state
            .sort_list
            .get(source)
            .cloned()
            .unwrap_or(Value::Null)
    }

    /// 对应 `getTags(source)`：命中 state.tags 直接返回，否则调用 SDK 并写回。
    pub fn get_tags(&mut self, http: &dyn SdkHttp, source: &str) -> Result<Value, SonglistError> {
        if let Some(info) = self.state.tags.get(source).filter(|v| js_truthy(v)) {
            return Ok(info.clone());
        }
        let info = songlist_sdk::get_tags(http, source).map_err(SonglistError::new)?;
        self.state.set_tags(&info, source);
        Ok(info)
    }

    pub fn set_list_info(&mut self, source: &str, tag_id: &str, sort_id: &str) {
        self.clear_list();
        self.state.set_list_info(source, tag_id, sort_id);
    }

    pub fn set_list(&mut self, result: &Value, tag_id: &str, sort_id: &str, page: u32) -> Value {
        self.state.set_list(result, tag_id, sort_id, page)
    }

    pub fn clear_list(&mut self) {
        self.state.clear_list();
    }

    /// 对应 `getList(source, tabId, sortId, page, isRefresh = false)`。
    pub fn get_list(
        &mut self,
        http: &dyn SdkHttp,
        source: &str,
        tab_id: &str,
        sort_id: &str,
        page: u32,
        is_refresh: bool,
    ) -> Result<Value, SonglistError> {
        let page_key = list_page_key(source, sort_id, tab_id, page);
        if let Some(cached) = self.cache.get_list(&page_key) {
            if is_refresh {
                self.cache.delete(&page_key);
            } else {
                return Ok(cached);
            }
        }
        let result = songlist_sdk::get_list(http, source, sort_id, tab_id, page)
            .map_err(SonglistError::new)?;
        self.cache
            .insert_direct(&page_key, CacheValue::List(result.clone()));
        Ok(result)
    }

    pub fn set_list_detail_info(&mut self, source: &str, id: &str) {
        self.clear_list_detail();
        self.state.set_list_detail_info(source, id);
    }

    pub fn set_list_detail(&mut self, result: &Value, id: &str, page: u32) -> Value {
        self.state.set_list_detail(result, id, page)
    }

    pub fn clear_list_detail(&mut self) {
        self.state.clear_list_detail();
    }

    fn ensure_detail_cache(&mut self, list_key: &str, reset: bool) {
        let exists = matches!(
            self.cache.entries.get(list_key),
            Some(CacheValue::Detail(_))
        );
        if reset || !exists {
            self.cache.set_list_cache(
                list_key,
                CacheValue::Detail(HashMap::new()),
            );
        }
    }

    fn detail_page_data(&self, list_key: &str, page_key: &str) -> Option<Value> {
        match self.cache.entries.get(list_key) {
            Some(CacheValue::Detail(map)) => match map.get(page_key) {
                Some(DetailEntry::Page(page)) => Some(page.data.clone()),
                _ => None,
            },
            _ => None,
        }
    }

    /// 对应 `getListDetail(id, source, page, isRefresh = false)`。
    pub fn get_list_detail(
        &mut self,
        http: &dyn SdkHttp,
        id: &str,
        source: &str,
        page: u32,
        is_refresh: bool,
    ) -> Result<Value, SonglistError> {
        let lkey = detail_list_key(source, id);
        let pkey = detail_page_key(source, id, page);
        self.ensure_detail_cache(&lkey, is_refresh);
        if let Some(data) = self.detail_page_data(&lkey, &pkey) {
            return Ok(data);
        }
        self.get_list_detail_limit(http, source, id, page)
    }

    /// 对应 `getListDetailAll(source, id, isRefresh = false)`。
    pub fn get_list_detail_all(
        &mut self,
        http: &dyn SdkHttp,
        source: &str,
        id: &str,
        is_refresh: bool,
    ) -> Result<Value, SonglistError> {
        let lkey = detail_list_key(source, id);
        self.ensure_detail_cache(&lkey, is_refresh);
        let first = self.load_detail_page(http, source, id, &lkey, 1)?;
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
        for page in 2..=max_page {
            let result = self.load_detail_page(http, source, id, &lkey, page)?;
            all.extend(list_of(&result));
        }
        Ok(Value::Array(deduplication_list(all)))
    }

    fn load_detail_page(
        &mut self,
        http: &dyn SdkHttp,
        source: &str,
        id: &str,
        lkey: &str,
        page: u32,
    ) -> Result<Value, SonglistError> {
        let pkey = detail_page_key(source, id, page);
        if let Some(data) = self.detail_page_data(lkey, &pkey) {
            return Ok(data);
        }
        self.get_list_detail_limit(http, source, id, page)
    }

    fn get_list_detail_limit(
        &mut self,
        http: &dyn SdkHttp,
        source: &str,
        id: &str,
        page: u32,
    ) -> Result<Value, SonglistError> {
        let lkey = detail_list_key(source, id);
        let prev_key = detail_page_key(source, id, page.saturating_sub(1));
        let temp_key = detail_temp_key(source, id);
        let pkey = detail_page_key(source, id, page);
        self.ensure_detail_cache(&lkey, false);

        let mut source_page = match self.cache.entries.get(&lkey) {
            Some(CacheValue::Detail(map)) => match map.get(&prev_key) {
                Some(DetailEntry::Page(page)) => page.source_page,
                _ => 0,
            },
            _ => 0,
        };

        let mut result = songlist_sdk::get_list_detail(http, source, id, source_page + 1)
            .map_err(SonglistError::new)?;
        if !matches!(
            self.cache.entries.get(&lkey),
            Some(CacheValue::Detail(_))
        ) {
            return Err(SonglistError::new("undefined"));
        }
        normalize_result_list(&mut result).map_err(SonglistError::new)?;

        let mut p = page;
        let temp_list = match self.cache.entries.get(&lkey) {
            Some(CacheValue::Detail(map)) => match map.get(&temp_key) {
                Some(DetailEntry::Temp(list)) => Some(list.clone()),
                _ => None,
            },
            _ => None,
        };
        if let Some(temp) = temp_list {
            if let Some(CacheValue::Detail(map)) = self.cache.entries.get_mut(&lkey) {
                map.remove(&temp_key);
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
            if let Some(CacheValue::Detail(map)) = self.cache.entries.get_mut(&lkey) {
                map.insert(
                    detail_page_key(source, id, p),
                    DetailEntry::Page(DetailPageCache { data, source_page }),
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
                if let Some(CacheValue::Detail(map)) = self.cache.entries.get_mut(&lkey) {
                    map.insert(temp_key.clone(), DetailEntry::Temp(remaining));
                }
                break;
            }
            let take = LIST_LOAD_LIMIT.min(len);
            let chunk: Vec<Value> = remaining[..take].to_vec();
            let rest: Vec<Value> = remaining[take..].to_vec();
            let mut data = result.clone();
            set_page_fields(&mut data, chunk, p, LIST_LOAD_LIMIT as u32);
            if let Some(CacheValue::Detail(map)) = self.cache.entries.get_mut(&lkey) {
                map.insert(
                    detail_page_key(source, id, p),
                    DetailEntry::Page(DetailPageCache { data, source_page }),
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

        self.detail_page_data(&lkey, &pkey)
            .ok_or_else(|| SonglistError::new("Cannot read properties of undefined (reading 'data')"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::music_sdk::tests::MockHttp;

    fn track(id: &str, title: &str) -> Value {
        json!({
            "id": id,
            "title": title,
            "is_streamable": true,
            "duration": 185,
            "user": {"name": "歌手"},
            "artwork": {"480x480": "https://img/480"},
        })
    }

    fn playlist_item(id: &str, name: &str) -> Value {
        json!({
            "id": id,
            "playlist_name": name,
            "description": "简介",
            "total_play_count": 12345,
            "track_count": 2,
            "user": {"name": "作者"},
            "artwork": {"480x480": "https://img/p"},
        })
    }

    #[test]
    fn sort_and_tags_cache_without_network_for_audius() {
        let mut core = SonglistCore::new();
        assert_eq!(core.get_sort_list("kg").as_array().unwrap().len(), 5);
        assert_eq!(core.get_sort_list("xm"), Value::Null);
        let http = MockHttp::bodies(vec![]);
        let tags = core.get_tags(http.as_ref(), "au").unwrap();
        assert_eq!(tags["source"], "au");
        assert_eq!(tags["hotTag"].as_array().unwrap().len(), 8);
        assert!(core.state.tags.contains_key("au"));
        // 命中 state.tags，不再请求。
        let again = core.get_tags(http.as_ref(), "au").unwrap();
        assert_eq!(again, tags);
        assert!(http.requests().is_empty());
        assert!(core.get_tags(http.as_ref(), "xm").is_err());
    }

    #[test]
    fn list_page_cache_and_refresh() {
        let http = MockHttp::bodies(vec![
            json!({"data": [playlist_item("p1", "歌单一")]}),
            json!({"data": [playlist_item("p2", "歌单二")]}),
        ]);
        let mut core = SonglistCore::new();
        let first = core.get_list(http.as_ref(), "au", "", "week", 1, false).unwrap();
        assert_eq!(first["list"][0]["id"], "p1");
        let cached = core.get_list(http.as_ref(), "au", "", "week", 1, false).unwrap();
        assert_eq!(cached, first);
        assert_eq!(http.requests().len(), 1);
        let refreshed = core.get_list(http.as_ref(), "au", "", "week", 1, true).unwrap();
        assert_eq!(refreshed["list"][0]["id"], "p2");
        assert_eq!(http.requests().len(), 2);
    }

    #[test]
    fn detail_chunking_all_and_cached_pages() {
        let tracks: Vec<Value> = (0..35)
            .map(|i| track(&format!("t{i}"), &format!("歌{i}")))
            .collect();
        let http = MockHttp::bodies(vec![
            json!({"data": [playlist_item("p-core-35", "35首歌单")]}),
            json!({"data": tracks}),
        ]);
        let mut core = SonglistCore::new();
        let page1 = core
            .get_list_detail(http.as_ref(), "p-core-35", "au", 1, false)
            .unwrap();
        assert_eq!(page1["list"].as_array().unwrap().len(), 30);
        assert_eq!(page1["total"], 35);
        assert_eq!(page1["info"]["name"], "35首歌单");
        assert_eq!(http.requests().len(), 2);

        // 已由 30+5 切分缓存第 2 页，不再发请求。
        let page2 = core
            .get_list_detail(http.as_ref(), "p-core-35", "au", 2, false)
            .unwrap();
        assert_eq!(page2["list"].as_array().unwrap().len(), 5);
        assert_eq!(page2["list"][0]["id"], "au_t30");
        assert_eq!(http.requests().len(), 2);
    }

    #[test]
    fn detail_all_loads_every_page_and_dedupes() {
        let tracks: Vec<Value> = (0..35)
            .map(|i| track(&format!("d{i}"), &format!("全{i}")))
            .collect();
        let http = MockHttp::bodies(vec![
            json!({"data": [playlist_item("p-core-all", "全部歌单")]}),
            json!({"data": tracks}),
        ]);
        let mut core = SonglistCore::new();
        let all = core
            .get_list_detail_all(http.as_ref(), "au", "p-core-all", false)
            .unwrap();
        assert_eq!(all.as_array().unwrap().len(), 35);
        assert_eq!(all[0]["id"], "au_d0");
        assert_eq!(all[34]["id"], "au_d34");
        assert_eq!(http.requests().len(), 2);
        // 再取全量命中已缓存分页。
        let again = core
            .get_list_detail_all(http.as_ref(), "au", "p-core-all", false)
            .unwrap();
        assert_eq!(again.as_array().unwrap().len(), 35);
        assert_eq!(http.requests().len(), 2);
    }

    #[test]
    fn store_wrappers_and_unknown_source_errors() {
        let mut core = SonglistCore::new();
        core.set_list_info("kg", "t1", "hot");
        assert_eq!(core.state.list_info["source"], "kg");
        assert_eq!(core.state.list_info["tagId"], "t1");
        let page = core.set_list(
            &json!({"list": [{"id": "s1"}], "total": 1, "limit": 30, "source": "kg"}),
            "t1",
            "hot",
            1,
        );
        assert_eq!(page["maxPage"], 1);
        core.set_list_detail_info("kg", "k1");
        assert_eq!(core.state.list_detail_info["id"], "k1");
        let http = MockHttp::bodies(vec![]);
        let err = core.get_list(http.as_ref(), "xm", "", "", 1, false).unwrap_err();
        assert!(err.0.contains("unsupported songlist source"));
    }
}