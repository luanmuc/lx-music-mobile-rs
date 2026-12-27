//! 对应原 `src/utils/musicSdk/au/songList.js`：Audius 歌单标签、推荐/分类列表、搜索与歌单曲目。

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};

use serde_json::{json, Value};

use crate::core::http_request::encode_uri_component;
use crate::utils::music_sdk::au_utils::{
    fetch_audius, filter_playlists, filter_tracks, to_playlist_info, GENRES, MAX_LIMIT,
    SONG_PAGE_LIMIT,
};
use crate::utils::music_sdk::SdkHttp;

const MAX_PLAYLIST_CACHE: usize = 20;

struct PlaylistCache {
    order: VecDeque<String>,
    values: HashMap<String, Value>,
}

fn playlist_cache() -> &'static Mutex<PlaylistCache> {
    static CACHE: OnceLock<Mutex<PlaylistCache>> = OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new(PlaylistCache {
            order: VecDeque::new(),
            values: HashMap::new(),
        })
    })
}

pub fn sort_list() -> Value {
    json!([
        {
            "name": "推荐",
            "tid": "recommend",
            "id": "week",
        }
    ])
}

/// 对应 `getTags()`：返回固定风格标签与热度前 8 项。
pub fn get_tags() -> Value {
    let list: Vec<Value> = GENRES
        .iter()
        .map(|(name, value)| {
            json!({
                "parent_id": "genre",
                "parent_name": "风格",
                "id": value,
                "name": name,
                "source": "au",
            })
        })
        .collect();
    let hot_tag: Vec<Value> = list.iter().take(8).cloned().collect();
    json!({
        "tags": [{
            "name": "风格",
            "list": list,
        }],
        "hotTag": hot_tag,
        "source": "au",
    })
}

pub fn get_list(
    http: &dyn SdkHttp,
    sort_id: Option<&str>,
    tag_id: Option<&str>,
    page: u32,
) -> Result<Value, String> {
    let offset = (page as i64 - 1) * SONG_PAGE_LIMIT as i64;
    let has_tag = tag_id.map(|s| !s.is_empty()).unwrap_or(false);
    let path = if has_tag {
        "/playlists/search"
    } else {
        "/playlists/trending"
    };
    let time = match sort_id {
        Some("week") => "week",
        Some("month") => "month",
        Some("year") => "year",
        _ => "week",
    };
    let limit_value = json!(SONG_PAGE_LIMIT);
    let offset_value = json!(offset);
    let params: Vec<(&str, Value)> = if has_tag {
        vec![
            ("genre", json!(tag_id.unwrap_or(""))),
            ("sort_method", json!("popular")),
            ("limit", limit_value),
            ("offset", offset_value),
        ]
    } else {
        vec![
            ("time", json!(time)),
            ("limit", limit_value),
            ("offset", offset_value),
        ]
    };
    let data = fetch_audius(http, path, &params, 0)?;
    let list = filter_playlists(Some(&data));
    let has_more = data
        .as_array()
        .map(|items| items.len() >= SONG_PAGE_LIMIT as usize)
        .unwrap_or(false);
    let total = offset + list.len() as i64 + if has_more { 1 } else { 0 };
    Ok(json!({
        "list": list,
        "total": total,
        "page": page,
        "limit": SONG_PAGE_LIMIT,
        "source": "au",
    }))
}

pub fn search(
    http: &dyn SdkHttp,
    text: &str,
    page: u32,
    limit: u32,
) -> Result<Value, String> {
    let query = text.trim();
    if query.is_empty() {
        return Ok(json!({
            "list": [],
            "total": 0,
            "limit": limit,
            "source": "au",
        }));
    }
    let limit = limit.min(MAX_LIMIT);
    let offset = (page as i64 - 1) * limit as i64;
    let params = vec![
        ("query", json!(query)),
        ("sort_method", json!("popular")),
        ("limit", json!(limit)),
        ("offset", json!(offset)),
    ];
    let data = fetch_audius(http, "/playlists/search", &params, 0)?;
    let list = filter_playlists(Some(&data));
    let has_more = data
        .as_array()
        .map(|items| items.len() >= limit as usize)
        .unwrap_or(false);
    let total = offset + list.len() as i64 + if has_more { 1 } else { 0 };
    Ok(json!({
        "list": list,
        "total": total,
        "limit": limit,
        "source": "au",
    }))
}

fn set_playlist_cache(id: &str, value: Value) {
    let mut cache = playlist_cache().lock().unwrap();
    if cache.values.len() >= MAX_PLAYLIST_CACHE && !cache.values.contains_key(id) {
        if let Some(oldest) = cache.order.pop_front() {
            cache.values.remove(&oldest);
        }
    }
    if !cache.values.contains_key(id) {
        cache.order.push_back(id.to_string());
    }
    cache.values.insert(id.to_string(), value);
}

fn cache_get(id: &str) -> Option<Value> {
    playlist_cache().lock().unwrap().values.get(id).cloned()
}

pub fn get_playlist(http: &dyn SdkHttp, id: &str) -> Result<Value, String> {
    if let Some(cached) = cache_get(id) {
        return Ok(cached);
    }
    let encoded = encode_uri_component(id);
    let detail = fetch_audius(http, &format!("/playlists/{encoded}"), &[], 0)
        .unwrap_or(Value::Null);
    let tracks = fetch_audius(http, &format!("/playlists/{encoded}/tracks"), &[], 0)?;
    let raw_playlist = match &detail {
        Value::Array(items) => items.first().cloned().unwrap_or(Value::Null),
        _ => detail,
    };
    let result = json!({
        "list": filter_tracks(Some(&tracks)),
        "info": to_playlist_info(if raw_playlist.is_null() { None } else { Some(&raw_playlist) }),
    });
    set_playlist_cache(id, result.clone());
    Ok(result)
}

pub fn get_list_detail(http: &dyn SdkHttp, id: &str, page: u32) -> Result<Value, String> {
    let playlist = get_playlist(http, id)?;
    let offset = (page as i64 - 1) * SONG_PAGE_LIMIT as i64;
    let items = playlist
        .get("list")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let start = offset.max(0) as usize;
    let end = (offset + SONG_PAGE_LIMIT as i64).max(0) as usize;
    let list: Vec<Value> = if start >= items.len() {
        Vec::new()
    } else {
        items[start..end.min(items.len())].to_vec()
    };
    Ok(json!({
        "list": list,
        "page": page,
        "limit": SONG_PAGE_LIMIT,
        "total": items.len(),
        "source": "au",
        "info": playlist.get("info").cloned().unwrap_or(Value::Null),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::music_sdk::tests::{ok_response, MockHttp};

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
    fn tags_and_list_requests() {
        let tags = get_tags();
        assert_eq!(tags["source"], "au");
        assert_eq!(tags["tags"][0]["name"], "风格");
        assert_eq!(tags["tags"][0]["list"].as_array().unwrap().len(), 12);
        assert_eq!(tags["hotTag"].as_array().unwrap().len(), 8);
        assert_eq!(tags["hotTag"][0]["id"], "Electronic");
        assert_eq!(tags["hotTag"][0]["parent_id"], "genre");

        let http = MockHttp::bodies(vec![json!({
            "data": [playlist_item("p1", "歌单一"), playlist_item("p2", "歌单二")]
        })]);
        let result = get_list(http.as_ref(), Some("month"), None, 2).unwrap();
        assert_eq!(result["total"], 30 + 2);
        assert_eq!(result["page"], 2);
        assert_eq!(result["limit"], 30);
        assert_eq!(result["list"][0]["id"], "p1");
        assert_eq!(result["list"][0]["play_count"], "1.2万");
        let req = &http.requests()[0];
        assert!(req.0.contains("/playlists/trending?"));
        assert!(req.0.contains("app_name=LxSource"));
        assert!(req.0.contains("time=month"));
        assert!(req.0.contains("offset=30"));
        assert!(!req.0.contains("sort_method"));

        let full_page: Vec<Value> = (0..30)
            .map(|i| playlist_item(&format!("p{i}"), "x"))
            .collect();
        let http = MockHttp::bodies(vec![json!({"data": full_page})]);
        let result = get_list(http.as_ref(), None, Some("Electronic"), 1).unwrap();
        assert_eq!(result["total"], 31);
        let url = &http.requests()[0].0;
        assert!(url.contains("/playlists/search?"));
        assert!(url.contains("genre=Electronic"));
        assert!(url.contains("sort_method=popular"));
    }

    #[test]
    fn search_empty_and_limit_clamp() {
        let empty_http = MockHttp::bodies(vec![]);
        let empty = search(empty_http.as_ref(), "   ", 1, 20).unwrap();
        assert_eq!(empty["list"], json!([]));
        assert!(empty_http.requests().is_empty());

        let http = MockHttp::bodies(vec![json!({"data": [playlist_item("p1", "歌单")]})]);
        let result = search(http.as_ref(), " 周杰伦 ", 2, 500).unwrap();
        assert_eq!(result["limit"], 100);
        assert_eq!(result["total"], 101);
        let url = &http.requests()[0].0;
        assert!(url.contains("query=%E5%91%A8%E6%9D%B0%E4%BC%A6"));
        assert!(url.contains("limit=100"));
        assert!(url.contains("offset=100"));
    }

    #[test]
    fn playlist_detail_cache_and_paging() {
        let http = MockHttp::bodies(vec![
            json!({"data": [playlist_item("p-cache", "缓存歌单")]}),
            json!({"data": [
                track("t1", "一"),
                track("t2", "二"),
                track("t3", "三"),
            ]}),
        ]);
        let first = get_list_detail(http.as_ref(), "p-cache", 1).unwrap();
        assert_eq!(first["list"].as_array().unwrap().len(), 3);
        assert_eq!(first["limit"], 30);
        assert_eq!(first["total"], 3);
        assert_eq!(first["info"]["name"], "缓存歌单");
        assert_eq!(http.requests().len(), 2);

        // 命中缓存，不再发请求；分页切片按 30 条计算。
        let second = get_list_detail(http.as_ref(), "p-cache", 2).unwrap();
        assert_eq!(second["list"], json!([]));
        assert_eq!(second["total"], 3);
        assert_eq!(http.requests().len(), 2);
        assert_eq!(first["list"][0]["types"][0]["type"], "128k");
    }

    #[test]
    fn playlist_detail_keeps_null_info_when_detail_fails() {
        let http = MockHttp::new(vec![
            Err("detail failed".to_string()),
            Err("detail failed".to_string()),
            Err("detail failed".to_string()),
            ok_response(json!({"data": [track("t1", "一")]})),
        ]);
        let result = get_playlist(http.as_ref(), "p-no-detail").unwrap();
        assert_eq!(result["info"]["name"], "");
        assert_eq!(result["list"][0]["songmid"], "t1");
    }
}