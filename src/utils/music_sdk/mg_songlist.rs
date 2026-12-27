//! 对应原 `src/utils/musicSdk/mg/songList.js`：咪咕歌单标签、推荐/分类列表、详情与搜索。

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use regex::Regex;
use serde_json::{json, Value};

use crate::core::http_request::encode_uri_component;
use crate::utils::common::format_play_count;
use crate::utils::js::{js_string, js_truthy};
use crate::utils::music_sdk::mg::create_signature;
use crate::utils::music_sdk::music_info::mg_filter_music_info_list_v5;
use crate::utils::music_sdk::songlist_utils::{
    format_play_count_value, parse_int_value, value_key,
};
use crate::utils::music_sdk::{create_http_fetch_mg, js_parse_int, loose_eq, SdkHttp};

pub const LIMIT_LIST: u32 = 30;
pub const LIMIT_SONG: u32 = 30;
pub const SUCCESS_CODE: &str = "000000";

pub const TAGS_URL: &str =
    "https://app.c.nf.migu.cn/pc/v1.0/template/musiclistplaza-taglist/release";

pub fn sort_list() -> Value {
    json!([
        {
            "name": "推荐",
            "id": "15127315",
            "tid": "recommend",
        }
    ])
}

fn default_headers() -> Value {
    json!({
        "User-Agent": "Mozilla/5.0 (iPhone; CPU iPhone OS 13_2_3 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/13.0.3 Mobile/15E148 Safari/604.1",
        "Referer": "https://m.music.migu.cn/",
    })
}

fn cached_detail_info() -> &'static Mutex<HashMap<String, Value>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Value>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cached_url() -> &'static Mutex<HashMap<String, String>> {
    static CACHE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn playlist_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"/playlist[/?]").unwrap())
}

fn id_param_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?:playlistId|id)=(\d+)").unwrap())
}

fn list_detail_link_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^.+?/playlist/(\d+)(?:\?.*|&.*$|#.*$|$)").unwrap())
}

fn playlist_index_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r".*(?:\?|&)id=(\d+)(?:&.*|$)").unwrap())
}

pub fn get_song_list_url(_sort_id: &str, tag_id: Option<&str>, page: u32) -> String {
    match tag_id {
        Some(tag) if !tag.is_empty() => format!(
            "https://app.c.nf.migu.cn/pc/v1.0/template/musiclistplaza-listbytag/release?pageNumber={page}&templateVersion=2&tagId={tag}"
        ),
        _ => format!(
            "https://app.c.nf.migu.cn/pc/bmw/page-data/playlist-square-recommend/v1.0?templateVersion=2&pageNo={page}"
        ),
    }
}

pub fn get_song_list_detail_url(id: &str, page: u32) -> String {
    format!(
        "https://app.c.nf.migu.cn/MIGUM3.0/resource/playlist/song/v2.0?pageNo={page}&pageSize={LIMIT_SONG}&playlistId={id}"
    )
}

pub fn get_list_detail_list(
    http: &dyn SdkHttp,
    id: &str,
    page: u32,
    try_num: u32,
) -> Result<Value, String> {
    if try_num > 2 {
        return Err("try max num".to_string());
    }
    let url = get_song_list_detail_url(id, page);
    let options = json!({"headers": default_headers()});
    let body = http.fetch(&url, &options)?.body;
    if body.get("code").and_then(Value::as_str) != Some(SUCCESS_CODE) {
        return get_list_detail_list(http, id, page, try_num + 1);
    }
    let song_list = body
        .pointer("/data/songList")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(json!({
        "list": mg_filter_music_info_list_v5(&song_list),
        "page": page,
        "limit": LIMIT_SONG,
        "total": body.pointer("/data/totalCount").cloned().unwrap_or(Value::Null),
        "source": "mg",
    }))
}

pub fn get_list_detail_info(
    http: &dyn SdkHttp,
    id: &str,
    try_num: u32,
) -> Result<Value, String> {
    if try_num > 2 {
        return Err("try max num".to_string());
    }
    if let Some(cached) = cached_detail_info().lock().unwrap().get(id).cloned() {
        return Ok(cached);
    }
    let url = format!("https://c.musicapp.migu.cn/MIGUM3.0/resource/playlist/v2.0?playlistId={id}");
    let options = json!({"headers": default_headers()});
    let body = http.fetch(&url, &options)?.body;
    if body.get("code").and_then(Value::as_str) != Some(SUCCESS_CODE) {
        return get_list_detail_info(http, id, try_num + 1);
    }
    let info = json!({
        "name": body.pointer("/data/title").cloned().unwrap_or(Value::Null),
        "img": body.pointer("/data/imgItem/img").cloned().unwrap_or(Value::Null),
        "desc": body.pointer("/data/summary").cloned().unwrap_or(Value::Null),
        "author": body.pointer("/data/ownerName").cloned().unwrap_or(Value::Null),
        "play_count": format_play_count_value(body.pointer("/data/opNumItem/playNum")),
    });
    cached_detail_info()
        .lock()
        .unwrap()
        .insert(id.to_string(), info.clone());
    Ok(info)
}

pub fn get_detail_url(
    http: &dyn SdkHttp,
    link: &str,
    page: u32,
    retry_num: u32,
) -> Result<Value, String> {
    if retry_num > 3 {
        return Err("link try max num".to_string());
    }
    let options = json!({
        "headers": {
            "User-Agent": "Mozilla/5.0 (iPhone; CPU iPhone OS 9_1 like Mac OS X) AppleWebKit/601.1.46 (KHTML, like Gecko) Version/9.0 Mobile/13B143 Safari/601.1",
            "Referer": link,
        }
    });
    let response = http.fetch(link, &options)?;
    let location = response.url;
    if response.status_code > 400 {
        return get_detail_url(http, link, page, retry_num + 1);
    }
    if location.split('?').next().unwrap_or("") != link.split('?').next().unwrap_or("") {
        cached_url()
            .lock()
            .unwrap()
            .insert(link.to_string(), location.clone());
        return get_list_detail(http, &location, page, 0);
    }
    Err("link get failed".to_string())
}

pub fn get_list_detail(
    http: &dyn SdkHttp,
    raw_id: &str,
    page: u32,
    retry_num: u32,
) -> Result<Value, String> {
    let mut id = raw_id.to_string();
    if playlist_re().is_match(&id) {
        let Some(captures) = id_param_re().captures(&id) else {
            return Err("list detail id parse failed".to_string());
        };
        id = captures.get(1).map(|m| m.as_str().to_string()).unwrap_or_default();
    } else if list_detail_link_re().is_match(&id) {
        id = list_detail_link_re().replace(&id, "$1").to_string();
    } else if id.contains(['?', '&', ':', '/']) {
        let cached = cached_url().lock().unwrap().get(&id).cloned();
        return match cached {
            Some(url) => get_list_detail(http, &url, page, 0),
            None => get_detail_url(http, &id, page, 0),
        };
    }
    let mut list_data = get_list_detail_list(http, &id, page, retry_num)?;
    let info = get_list_detail_info(http, &id, retry_num)?;
    if let Some(map) = list_data.as_object_mut() {
        map.insert("info".to_string(), info);
    }
    Ok(list_data)
}

pub fn filter_list2(list_data: &[Value]) -> Vec<Value> {
    fn walk(list_data: &[Value], list: &mut Vec<Value>, ids: &mut HashSet<String>) {
        for item in list_data {
            if item.get("contents").map(js_truthy).unwrap_or(false) {
                if let Some(contents) = item.get("contents").and_then(Value::as_array) {
                    walk(contents, list, ids);
                }
            } else if loose_eq(item.get("resType"), &json!("2021")) {
                let res_id = item.get("resId");
                let key = value_key(res_id.unwrap_or(&Value::Null));
                if ids.contains(&key) {
                    continue;
                }
                ids.insert(key);
                list.push(json!({
                    "id": js_string(res_id),
                    "author": "",
                    "name": item.get("txt").cloned().unwrap_or(Value::Null),
                    "img": item.get("img").cloned().unwrap_or(Value::Null),
                    "desc": item.get("txt2").cloned().unwrap_or(Value::Null),
                    "source": "mg",
                }));
            }
        }
    }
    let mut list = Vec::new();
    let mut ids = HashSet::new();
    walk(list_data, &mut list, &mut ids);
    list
}

pub fn filter_list(raw_data: &[Value]) -> Vec<Value> {
    raw_data
        .iter()
        .map(|item| {
            json!({
                "play_count": item.pointer("/barList/0/title").cloned().unwrap_or(Value::Null),
                "id": js_string(item.pointer("/logEvent/contentId")),
                "author": "",
                "name": item.get("title").cloned().unwrap_or(Value::Null),
                "img": item.get("imageUrl").cloned().unwrap_or(Value::Null),
                "desc": "",
                "source": "mg",
            })
        })
        .collect()
}

pub fn get_list(
    http: &dyn SdkHttp,
    sort_id: &str,
    tag_id: Option<&str>,
    page: u32,
    try_num: u32,
) -> Result<Value, String> {
    if try_num > 2 {
        return Err("try max num".to_string());
    }
    let url = get_song_list_url(sort_id, tag_id, page);
    let options = json!({"headers": default_headers()});
    let body = http.fetch(&url, &options)?.body;
    if body.get("code").and_then(Value::as_str) != Some(SUCCESS_CODE) {
        return get_list(http, sort_id, tag_id, page, try_num + 1);
    }
    let list = if body.pointer("/data/contents").map(js_truthy).unwrap_or(false) {
        let contents = body
            .pointer("/data/contents")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        filter_list2(&contents)
    } else {
        let items = body
            .pointer("/data/contentItemList/1/itemList")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        filter_list(&items)
    };
    Ok(json!({
        "list": list,
        "total": 99999,
        "page": page,
        "limit": LIMIT_LIST,
        "source": "mg",
    }))
}

pub fn filter_tag_info(raw_list: &[Value]) -> Value {
    fn tag_entry(item: &Value) -> Value {
        let texts = item.get("texts").and_then(Value::as_array);
        let name = texts.and_then(|t| t.first()).cloned().unwrap_or(Value::Null);
        let id = texts.and_then(|t| t.get(1)).cloned().unwrap_or(Value::Null);
        json!({
            "id": id,
            "name": name,
            "source": "mg",
        })
    }
    let hot_tag: Vec<Value> = raw_list
        .first()
        .and_then(|item| item.get("content"))
        .and_then(Value::as_array)
        .map(|items| items.iter().map(tag_entry).collect())
        .unwrap_or_default();
    let tags: Vec<Value> = raw_list
        .iter()
        .skip(1)
        .map(|item| {
            let list: Vec<Value> = item
                .get("content")
                .and_then(Value::as_array)
                .map(|items| items.iter().map(tag_entry).collect())
                .unwrap_or_default();
            json!({
                "name": item.pointer("/header/title").cloned().unwrap_or(Value::Null),
                "list": list,
            })
        })
        .collect();
    json!({
        "hotTag": hot_tag,
        "tags": tags,
        "source": "mg",
    })
}

pub fn get_tag(http: &dyn SdkHttp, try_num: u32) -> Result<Value, String> {
    if try_num > 2 {
        return Err("try max num".to_string());
    }
    let options = json!({"headers": default_headers()});
    let body = http.fetch(TAGS_URL, &options)?.body;
    if body.get("code").and_then(Value::as_str) != Some(SUCCESS_CODE) {
        return get_tag(http, try_num + 1);
    }
    let raw = body
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(filter_tag_info(&raw))
}

pub fn get_tags(http: &dyn SdkHttp) -> Result<Value, String> {
    get_tag(http, 0)
}

pub fn get_detail_page_url(raw_id: &str) -> String {
    let mut id = raw_id.to_string();
    if raw_id.contains("playlist/index.html?") {
        id = playlist_index_re().replace(raw_id, "$1").to_string();
    } else if list_detail_link_re().is_match(raw_id) {
        id = list_detail_link_re().replace(raw_id, "$1").to_string();
    }
    format!("https://music.migu.cn/v3/music/playlist/{id}")
}

pub fn filter_song_list_result(raw: &[Value]) -> Vec<Value> {
    let mut list = Vec::new();
    for item in raw {
        let id = item.get("id");
        if !id.map(js_truthy).unwrap_or(false) {
            continue;
        }
        let play_count = match js_parse_int(item.get("playNum")) {
            Some(parsed) => json!(format_play_count(parsed as f64)),
            None => json!(0),
        };
        list.push(json!({
            "play_count": play_count,
            "id": id.cloned().unwrap_or(Value::Null),
            "author": item.get("userName").cloned().unwrap_or(Value::Null),
            "name": item.get("name").cloned().unwrap_or(Value::Null),
            "img": item.get("musicListPicUrl").cloned().unwrap_or(Value::Null),
            "total": item.get("musicNum").cloned().unwrap_or(Value::Null),
            "source": "mg",
        }));
    }
    list
}

fn now_millis_string() -> String {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis().to_string())
        .unwrap_or_else(|_| "0".to_string())
}

pub fn search(
    http: &dyn SdkHttp,
    text: &str,
    page: u32,
    limit: u32,
) -> Result<Value, String> {
    let time_str = now_millis_string();
    let (sign, device_id) = create_signature(&time_str, text);
    let url = format!(
        "https://jadeite.migu.cn/music_search/v3/search/searchAll?isCorrect=1&isCopyright=1&searchSwitch=%7B%22song%22%3A0%2C%22album%22%3A0%2C%22singer%22%3A0%2C%22tagSong%22%3A0%2C%22mvSong%22%3A0%2C%22bestShow%22%3A0%2C%22songlist%22%3A1%2C%22lyricSong%22%3A0%7D&pageSize={limit}&text={}&pageNo={page}&sort=0&sid=USS",
        encode_uri_component(text)
    );
    let options = json!({
        "headers": {
            "uiVersion": "A_music_3.6.1",
            "deviceId": device_id,
            "timestamp": time_str,
            "sign": sign,
            "channel": "0146921",
            "User-Agent": "Mozilla/5.0 (Linux; U; Android 11.0.0; zh-cn; MI 11 Build/OPR1.170623.032) AppleWebKit/534.30 (KHTML, like Gecko) Version/4.0 Mobile Safari/534.30",
        }
    });
    let body = create_http_fetch_mg(http, &url, &options)?;
    let song_list_result = body.get("songListResultData");
    if !song_list_result.map(js_truthy).unwrap_or(false) {
        return Err("get song list faild.".to_string());
    }
    let result = song_list_result
        .and_then(|v| v.get("result"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(json!({
        "list": filter_song_list_result(&result),
        "limit": limit,
        "total": parse_int_value(song_list_result.and_then(|v| v.get("totalCount"))),
        "source": "mg",
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::http_client::HttpResponse;
    use crate::utils::music_sdk::tests::{ok_response, MockHttp};

    fn response_with_url(body: Value, url: &str, status: u16) -> Result<HttpResponse, String> {
        Ok(HttpResponse {
            headers: serde_json::Map::new(),
            body,
            status_code: status,
            status_message: "OK".to_string(),
            url: url.to_string(),
            ok: status == 200,
        })
    }

    #[test]
    fn tags_filter_and_urls() {
        let tags = json!([
            {"content": [
                {"texts": ["热门", "hot-1"]},
                {"texts": ["推荐", "hot-2"]},
            ]},
            {"header": {"title": "风格"}, "content": [
                {"texts": ["流行", "tag-1"]},
            ]},
        ]);
        let result = filter_tag_info(tags.as_array().unwrap());
        assert_eq!(result["source"], "mg");
        assert_eq!(result["hotTag"][0]["id"], "hot-1");
        assert_eq!(result["hotTag"][0]["name"], "热门");
        assert_eq!(result["tags"][0]["name"], "风格");
        assert_eq!(result["tags"][0]["list"][0]["id"], "tag-1");
        assert!(truthy_list(&result));

        assert_eq!(
            get_song_list_url("15127315", None, 2),
            "https://app.c.nf.migu.cn/pc/bmw/page-data/playlist-square-recommend/v1.0?templateVersion=2&pageNo=2"
        );
        assert_eq!(
            get_song_list_url("15127315", Some("tag-1"), 3),
            "https://app.c.nf.migu.cn/pc/v1.0/template/musiclistplaza-listbytag/release?pageNumber=3&templateVersion=2&tagId=tag-1"
        );
        assert_eq!(
            get_song_list_detail_url("pl-1", 2),
            "https://app.c.nf.migu.cn/MIGUM3.0/resource/playlist/song/v2.0?pageNo=2&pageSize=30&playlistId=pl-1"
        );
        assert_eq!(
            get_detail_page_url("https://music.migu.cn/v3/music/playlist/161044573?page=1"),
            "https://music.migu.cn/v3/music/playlist/161044573"
        );
        assert_eq!(
            get_detail_page_url("https://m.migu.cn/playlist/index.html?id=123&x=1"),
            "https://music.migu.cn/v3/music/playlist/123"
        );
    }

    fn truthy_list(value: &Value) -> bool {
        value["tags"][0]["list"].is_array()
    }

    #[test]
    fn list_filter_variants_and_retry() {
        let contents = json!([
            {"contents": [
                {"resType": 2021, "resId": 101, "txt": "歌单一", "img": "http://i1", "txt2": "简介"},
                {"resType": "2021", "resId": 101, "txt": "重复", "img": "x", "txt2": "x"},
                {"resType": "2021", "resId": "102", "txt": "歌单二"},
                {"resType": "9999", "resId": 1},
            ]}
        ]);
        let filtered = filter_list2(contents.as_array().unwrap());
        assert_eq!(filtered.len(), 2);
        assert_eq!(filtered[0]["id"], "101");
        assert_eq!(filtered[0]["name"], "歌单一");
        assert_eq!(filtered[1]["id"], "102");

        let raw = json!([{
            "barList": [{"title": "1.2万"}],
            "logEvent": {"contentId": 555},
            "title": "歌单",
            "imageUrl": "http://img",
        }]);
        let fallback = filter_list(raw.as_array().unwrap());
        assert_eq!(fallback[0]["id"], "555");
        assert_eq!(fallback[0]["play_count"], "1.2万");

        let http = MockHttp::bodies(vec![
            json!({"code": "500"}),
            json!({"code": "000000", "data": {"contents": contents}}),
        ]);
        let result = get_list(http.as_ref(), "15127315", None, 1, 0).unwrap();
        assert_eq!(result["total"], 99999);
        assert_eq!(result["list"].as_array().unwrap().len(), 2);
        assert_eq!(http.requests().len(), 2);
    }

    #[test]
    fn detail_list_and_cached_info() {
        let body = json!({
            "code": "000000",
            "data": {
                "songList": [
                    {
                        "songId": "S1",
                        "songName": "曲目",
                        "singerList": [{"name": "歌手"}],
                        "duration": 200,
                        "audioFormats": [{"formatType": "PQ", "size": 1024}],
                    }
                ],
                "totalCount": 1,
            }
        });
        let info = json!({
            "code": "000000",
            "data": {
                "title": "歌单名",
                "imgItem": {"img": "http://cover"},
                "summary": "简介",
                "ownerName": "作者",
                "opNumItem": {"playNum": 12345},
            }
        });
        let http = MockHttp::bodies(vec![body.clone(), info, body]);
        let result = get_list_detail(http.as_ref(), "pl-55", 1, 0).unwrap();
        assert_eq!(result["total"], 1);
        assert_eq!(result["info"]["name"], "歌单名");
        assert_eq!(result["info"]["play_count"], "1.2万");
        assert_eq!(result["list"][0]["songmid"], "S1");
        assert_eq!(http.requests().len(), 2);

        // 缓存命中，不再发 info 请求。
        let list_only = get_list_detail_list(http.as_ref(), "pl-55", 1, 0).unwrap();
        assert_eq!(list_only["list"].as_array().unwrap().len(), 1);
        assert_eq!(http.requests().len(), 3);
        let cached = get_list_detail_info(http.as_ref(), "pl-55", 0).unwrap();
        assert_eq!(cached["name"], "歌单名");
        assert_eq!(http.requests().len(), 3);
    }

    #[test]
    fn detail_url_resolution_and_cache() {
        let list_body = json!({"code": "000000", "data": {"songList": [], "totalCount": 0}});
        let http = MockHttp::new(vec![
            response_with_url(
                json!({}),
                "https://music.migu.cn/v3/music/playlist?playlistId=777",
                200,
            ),
            ok_response(list_body.clone()),
            ok_response(json!({
                "code": "000000",
                "data": {"title": "重定向歌单", "opNumItem": {"playNum": 0}}
            })),
            ok_response(list_body.clone()),
        ]);
        let result = get_list_detail(http.as_ref(), "http://c.migu.cn/00bTY6", 1, 0).unwrap();
        assert_eq!(result["info"]["name"], "重定向歌单");
        assert_eq!(http.requests().len(), 3);
        // 再次用原短链：cachedUrl 命中，不再请求短链。
        let result2 = get_list_detail(http.as_ref(), "http://c.migu.cn/00bTY6", 1, 0).unwrap();
        assert_eq!(result2["info"]["name"], "重定向歌单");
        assert_eq!(http.requests().len(), 4);
    }

    #[test]
    fn search_wraps_and_parses_song_lists() {
        let body = json!({
            "code": "000000",
            "songListResultData": {
                "totalCount": "12",
                "result": [
                    {"id": "L1", "playNum": "12345", "userName": "u", "name": "n", "musicListPicUrl": "p", "musicNum": 8},
                    {"id": "", "playNum": "10"},
                    {"id": "L2", "playNum": "not-a-number", "userName": "u2", "name": "n2", "musicListPicUrl": "p2", "musicNum": 2},
                ],
            }
        });
        let http = MockHttp::bodies(vec![body]);
        let result = search(http.as_ref(), "晴天 周杰伦", 1, 20).unwrap();
        assert_eq!(result["total"], 12);
        assert_eq!(result["limit"], 20);
        assert_eq!(result["list"].as_array().unwrap().len(), 2);
        assert_eq!(result["list"][0]["play_count"], "1.2万");
        assert_eq!(result["list"][0]["id"], "L1");
        assert_eq!(result["list"][1]["play_count"], 0);
        let req = &http.requests()[0];
        assert!(req.0.contains("text=%E6%99%B4%E5%A4%A9%20%E5%91%A8%E6%9D%B0%E4%BC%A6"));
        assert_eq!(req.1["headers"]["uiVersion"], "A_music_3.6.1");
        assert_eq!(req.1["headers"]["channel"], "0146921");
        assert!(req.1["headers"]["sign"].as_str().unwrap().len() == 32);
        assert_eq!(req.1["cache"], "default");

        let http = MockHttp::bodies(vec![json!({"code": "000000"})]);
        assert_eq!(
            search(http.as_ref(), "x", 1, 20).unwrap_err(),
            "get song list faild."
        );
    }
}