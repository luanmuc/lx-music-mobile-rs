//! 对应原 `src/utils/musicSdk/wy/songList.js`：网易云歌单分类、列表、详情、标签与搜索。

use std::sync::OnceLock;

use regex::Regex;
use serde_json::{json, Map, Value};

use crate::core::music::sdk_utils::format_singer_name;
use crate::utils::common::{date_format, format_play_time};
use crate::utils::js::{js_string, js_truthy, value_to_number};
use crate::utils::music_sdk::songlist_utils::{
    field_or_null, format_play_count_value, parse_int_value, strict_eq,
};
use crate::utils::music_sdk::wy::{eapi_request_with_cookie, weapi};
use crate::utils::music_sdk::wy_music_detail::wy_music_detail_get_list;
use crate::utils::music_sdk::{loose_eq, size_formate, SdkHttp};

pub const LIMIT_LIST: u32 = 30;
pub const LIMIT_SONG: u32 = 100_000;
pub const SUCCESS_CODE: i64 = 200;

fn list_detail_link_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^.+(?:\?|&)id=(\d+)(?:&.*$|#.*$|$)").unwrap())
}

fn list_detail_link2_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^.+/playlist/(\d+)/\d+/.+$").unwrap())
}

pub fn sort_list() -> Value {
    json!([
        {
            "name": "最热",
            "tid": "hot",
            "id": "hot",
        }
    ])
}

fn handle_parse_id(http: &dyn SdkHttp, link: &str, retry_num: u32) -> Result<String, String> {
    if retry_num > 2 {
        return Err("link try max num".to_string());
    }
    let response = http.fetch(link, &json!({}))?;
    if response.status_code > 400 {
        return handle_parse_id(http, link, retry_num + 1);
    }
    let url = response.url;
    if list_detail_link_re().is_match(&url) {
        Ok(list_detail_link_re().replace(&url, "$1").to_string())
    } else {
        Ok(list_detail_link2_re().replace(&url, "$1").to_string())
    }
}

/// 返回 `(id, cookie)`；`###token` 后缀携带 MUSIC_U。
pub fn get_list_id(
    http: &dyn SdkHttp,
    raw_id: &str,
) -> Result<(String, Option<String>), String> {
    let mut id = raw_id.to_string();
    let mut cookie: Option<String> = None;
    if id.contains("###") {
        let mut parts = id.split("###");
        let url = parts.next().unwrap_or("").to_string();
        let token = parts.next().unwrap_or("undefined").to_string();
        id = url;
        cookie = Some(format!("MUSIC_U={token}"));
    }
    if id.contains(['?', '&', ':', '/']) {
        if list_detail_link_re().is_match(&id) {
            id = list_detail_link_re().replace(&id, "$1").to_string();
        } else if list_detail_link2_re().is_match(&id) {
            id = list_detail_link2_re().replace(&id, "$1").to_string();
        } else {
            id = handle_parse_id(http, &id, 0)?;
        }
    }
    Ok((id, cookie))
}

fn push_quality(
    types: &mut Vec<Value>,
    types_map: &mut Map<String, Value>,
    quality: &str,
    size: Value,
) {
    types.push(json!({"type": quality, "size": size}));
    let mut entry = Map::new();
    entry.insert("size".to_string(), size);
    types_map.insert(quality.to_string(), Value::Object(entry));
}

fn optional_size(item: &Value, key: &str) -> Value {
    match item.get(key) {
        Some(container) if js_truthy(container) => {
            Value::String(size_formate(container.get("size")))
        }
        _ => Value::Null,
    }
}

fn nullish_field_or_empty(value: &Value, key: &str) -> Value {
    match value.get(key) {
        None | Some(Value::Null) => Value::String(String::new()),
        Some(other) => other.clone(),
    }
}

/// 对应 `filterListDetail({ playlist: { tracks }, privileges })`。
pub fn filter_list_detail(body: &Value) -> Vec<Value> {
    let Some(tracks) = body.pointer("/playlist/tracks").and_then(Value::as_array) else {
        return Vec::new();
    };
    let privileges = body
        .get("privileges")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut list = Vec::new();
    for (index, item) in tracks.iter().enumerate() {
        let mut types: Vec<Value> = Vec::new();
        let mut types_map = Map::new();
        let item_id = item.get("id");
        let mut privilege: Option<&Value> = privileges.get(index);
        if !matches!(privilege, Some(p) if strict_eq(p.get("id"), item_id.unwrap_or(&Value::Null))) {
            privilege = privileges
                .iter()
                .find(|p| strict_eq(p.get("id"), item_id.unwrap_or(&Value::Null)));
        }
        let Some(privilege) = privilege else {
            continue;
        };

        if privilege.get("maxBrLevel").and_then(Value::as_str) == Some("hires") {
            let size = optional_size(item, "hr");
            push_quality(&mut types, &mut types_map, "flac24bit", size);
        }
        let maxbr = privilege.get("maxbr").and_then(Value::as_f64);
        if maxbr == Some(999000.0) {
            push_quality(&mut types, &mut types_map, "flac", Value::Null);
        }
        if matches!(maxbr, Some(999000.0) | Some(320000.0)) {
            let size = optional_size(item, "h");
            push_quality(&mut types, &mut types_map, "320k", size);
        }
        if matches!(
            maxbr,
            Some(999000.0) | Some(320000.0) | Some(192000.0) | Some(128000.0)
        ) {
            let size = optional_size(item, "l");
            push_quality(&mut types, &mut types_map, "128k", size);
        }
        types.reverse();

        let album = item.get("al");
        let dt = value_to_number(item.get("dt")) / 1000.0;
        let interval = format_play_time(dt);
        if item.get("pc").map(js_truthy).unwrap_or(false) {
            let pc = item.get("pc").unwrap_or(&Value::Null);
            list.push(json!({
                "singer": nullish_field_or_empty(pc, "ar"),
                "name": nullish_field_or_empty(pc, "sn"),
                "albumName": nullish_field_or_empty(pc, "alb"),
                "albumId": album.and_then(|a| a.get("id")).cloned().unwrap_or(Value::Null),
                "source": "wy",
                "interval": interval,
                "songmid": item.get("id").cloned().unwrap_or(Value::Null),
                "img": album.and_then(|a| a.get("picUrl")).map(|v| if v.is_null() { json!("") } else { v.clone() }).unwrap_or_else(|| json!("")),
                "lrc": null,
                "otherSource": null,
                "types": types,
                "_types": types_map,
                "typeUrl": {},
            }));
        } else {
            list.push(json!({
                "singer": format_singer_name(item.get("ar"), "name", "、"),
                "name": item.get("name").cloned().unwrap_or_else(|| json!("")),
                "albumName": album.and_then(|a| a.get("name")).cloned().unwrap_or(Value::Null),
                "albumId": album.and_then(|a| a.get("id")).cloned().unwrap_or(Value::Null),
                "source": "wy",
                "interval": interval,
                "songmid": item.get("id").cloned().unwrap_or(Value::Null),
                "img": album.and_then(|a| a.get("picUrl")).cloned().unwrap_or(Value::Null),
                "lrc": null,
                "otherSource": null,
                "types": types,
                "_types": types_map,
                "typeUrl": {},
            }));
        }
    }
    list
}

pub fn get_list_detail(
    http: &dyn SdkHttp,
    raw_id: &str,
    page: u32,
    try_num: u32,
) -> Result<Value, String> {
    if try_num > 2 {
        return Err("try max num".to_string());
    }
    let (id, cookie) = get_list_id(http, raw_id)?;
    let cookie_value = cookie.unwrap_or_else(|| "MUSIC_U=".to_string());
    let params = json!({
        "id": id,
        "n": LIMIT_SONG,
        "s": 8,
    });
    let body = eapi_request_with_cookie(
        http,
        "/api/v3/playlist/detail",
        &params,
        Some(cookie_value.as_str()),
    )?;
    if !strict_eq(body.get("code"), &json!(SUCCESS_CODE)) {
        return get_list_detail(http, &id, page, try_num + 1);
    }
    let limit = 1000usize;
    let range_start = (page as i64 - 1) * limit as i64;
    let track_ids = body
        .pointer("/playlist/trackIds")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let privilege_count = body
        .get("privileges")
        .and_then(Value::as_array)
        .map(|v| v.len())
        .unwrap_or(0);
    let list: Vec<Value> = if track_ids.len() == privilege_count {
        filter_list_detail(&body)
    } else {
        let start = range_start.max(0) as usize;
        let end = (limit as i64 * page as i64).max(0) as usize;
        let ids: Vec<Value> = if start >= track_ids.len() {
            Vec::new()
        } else {
            track_ids[start..end.min(track_ids.len())]
                .iter()
                .map(|track| track.get("id").cloned().unwrap_or(Value::Null))
                .collect()
        };
        match wy_music_detail_get_list(http, &ids, 0) {
            Ok(detail) => detail
                .get("list")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
            Err(err) => {
                if err == "try max num" {
                    return Err(err);
                }
                return get_list_detail(http, &id, page, try_num + 1);
            }
        }
    };
    let playlist = body.get("playlist").cloned().unwrap_or(Value::Null);
    Ok(json!({
        "list": list,
        "page": page,
        "limit": limit,
        "total": track_ids.len(),
        "source": "wy",
        "info": {
            "play_count": format_play_count_value(playlist.get("playCount")),
            "name": field_or_null(&playlist, "name"),
            "img": field_or_null(&playlist, "coverImgUrl"),
            "desc": field_or_null(&playlist, "description"),
            "author": playlist.pointer("/creator/nickname").cloned().unwrap_or(Value::Null),
        },
    }))
}

fn filter_list_item(item: &Value) -> Value {
    let create_time = item.get("createTime");
    let time = if create_time.map(js_truthy).unwrap_or(false) {
        date_format(create_time.unwrap(), Some("Y-M-D"))
    } else {
        String::new()
    };
    json!({
        "play_count": format_play_count_value(item.get("playCount")),
        "id": js_string(item.get("id")),
        "author": item.pointer("/creator/nickname").cloned().unwrap_or(Value::Null),
        "name": field_or_null(item, "name"),
        "time": time,
        "img": field_or_null(item, "coverImgUrl"),
        "grade": field_or_null(item, "grade"),
        "total": field_or_null(item, "trackCount"),
        "desc": field_or_null(item, "description"),
        "source": "wy",
    })
}

pub fn filter_list(raw_data: &[Value]) -> Vec<Value> {
    raw_data.iter().map(filter_list_item).collect()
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
    let cat = match tag_id {
        Some(tag) if !tag.is_empty() => tag,
        _ => "全部",
    };
    let params = json!({
        "cat": cat,
        "order": sort_id,
        "limit": LIMIT_LIST,
        "offset": LIMIT_LIST as i64 * (page as i64 - 1),
        "total": true,
    });
    let options = json!({
        "method": "post",
        "form": Value::Object(weapi(&params)),
    });
    let body = http.fetch("https://music.163.com/weapi/playlist/list", &options)?.body;
    if !strict_eq(body.get("code"), &json!(SUCCESS_CODE)) {
        return get_list(http, sort_id, tag_id, page, try_num + 1);
    }
    let raw = body
        .get("playlists")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(json!({
        "list": filter_list(&raw),
        "total": parse_int_value(body.get("total")),
        "page": page,
        "limit": LIMIT_LIST,
        "source": "wy",
    }))
}

/// 对应 `filterTagInfo({ sub, categories })`，返回分类数组（不含外层 `tags` 包装）。
pub fn filter_tag_info(body: &Value) -> Value {
    let sub = body
        .get("sub")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let categories = body
        .get("categories")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut sub_map: std::collections::HashMap<String, Vec<Value>> =
        std::collections::HashMap::new();
    for item in &sub {
        let category_key = js_string(item.get("category"));
        let parent = categories.get(&category_key).cloned().unwrap_or(Value::Null);
        let name = field_or_null(item, "name");
        let entry = json!({
            "parent_id": parent,
            "parent_name": parent_val(&categories, &category_key),
            "id": name,
            "name": name,
            "source": "wy",
        });
        sub_map.entry(category_key).or_default().push(entry);
    }
    let mut list = Vec::new();
    for (key, category_name) in &categories {
        let sub_list = sub_map
            .remove(key)
            .map(Value::Array)
            .unwrap_or(Value::Null);
        list.push(json!({
            "name": category_name,
            "list": sub_list,
            "source": "wy",
        }));
    }
    Value::Array(list)
}

fn parent_val(
    categories: &serde_json::Map<String, Value>,
    key: &str,
) -> Value {
    categories.get(key).cloned().unwrap_or(Value::Null)
}

pub fn get_tag(http: &dyn SdkHttp, try_num: u32) -> Result<Value, String> {
    if try_num > 2 {
        return Err("try max num".to_string());
    }
    let options = json!({
        "method": "post",
        "form": Value::Object(weapi(&json!({}))),
    });
    let body = http.fetch("https://music.163.com/weapi/playlist/catalogue", &options)?.body;
    if !strict_eq(body.get("code"), &json!(SUCCESS_CODE)) {
        return get_tag(http, try_num + 1);
    }
    Ok(filter_tag_info(&body))
}

pub fn get_hot_tag(http: &dyn SdkHttp, try_num: u32) -> Result<Value, String> {
    if try_num > 2 {
        return Err("try max num".to_string());
    }
    let options = json!({
        "method": "post",
        "form": Value::Object(weapi(&json!({}))),
    });
    let body = http.fetch("https://music.163.com/weapi/playlist/hottags", &options)?.body;
    if !strict_eq(body.get("code"), &json!(SUCCESS_CODE)) {
        return get_hot_tag(http, try_num + 1);
    }
    let raw = body
        .get("tags")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(Value::Array(
        raw.iter()
            .map(|item| {
                let name = item.pointer("/playlistTag/name").cloned().unwrap_or(Value::Null);
                json!({
                    "id": name,
                    "name": item.pointer("/playlistTag/name").cloned().unwrap_or(Value::Null),
                    "source": "wy",
                })
            })
            .collect(),
    ))
}

pub fn get_tags(http: &dyn SdkHttp) -> Result<Value, String> {
    let tags = get_tag(http, 0)?;
    let hot_tag = get_hot_tag(http, 0)?;
    Ok(json!({
        "tags": tags,
        "hotTag": hot_tag,
        "source": "wy",
    }))
}

pub fn get_detail_page_url(http: &dyn SdkHttp, raw_id: &str) -> Result<String, String> {
    let (id, _) = get_list_id(http, raw_id)?;
    Ok(format!("https://music.163.com/#/playlist?id={id}"))
}

pub fn search(
    http: &dyn SdkHttp,
    text: &str,
    page: u32,
    limit: u32,
) -> Result<Value, String> {
    let params = json!({
        "s": text,
        "type": 1000,
        "limit": limit,
        "total": page == 1,
        "offset": limit as i64 * (page as i64 - 1),
    });
    let body = eapi_request_with_cookie(http, "/api/cloudsearch/pc", &params, None)?;
    if !loose_eq(body.get("code"), &json!(SUCCESS_CODE)) {
        return Err("filed".to_string());
    }
    let raw = body
        .pointer("/result/playlists")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(json!({
        "list": filter_list(&raw),
        "limit": limit,
        "total": body.pointer("/result/playlistCount").cloned().unwrap_or(Value::Null),
        "source": "wy",
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::http_client::HttpResponse;
    use crate::utils::music_sdk::tests::MockHttp;

    fn response_with_url(body: Value, url: &str) -> Result<HttpResponse, String> {
        Ok(HttpResponse {
            headers: Map::new(),
            body,
            status_code: 200,
            status_message: "OK".to_string(),
            url: url.to_string(),
            ok: true,
        })
    }

    fn sample_playlist() -> Value {
        json!({
            "id": 123,
            "name": "测试歌单",
            "playCount": 12345,
            "createTime": 1700000000000i64,
            "coverImgUrl": "https://img/cover",
            "grade": 3,
            "trackCount": 2,
            "description": "简介",
            "creator": {"nickname": "作者"},
        })
    }

    #[test]
    fn filter_list_and_tags_shapes() {
        let list = filter_list(&[sample_playlist()]);
        assert_eq!(list[0]["id"], "123");
        assert_eq!(list[0]["play_count"], "1.2万");
        assert_eq!(list[0]["time"], "2023-11-15");
        assert_eq!(list[0]["desc"], "简介");
        assert_eq!(list[0]["grade"], 3);

        let body = json!({
            "categories": {"0": "全部", "1": "流行"},
            "sub": [
                {"category": 0, "name": "全部"},
                {"category": 1, "name": "华语"},
                {"category": 1, "name": "欧美"},
            ],
        });
        let filtered = filter_tag_info(&body);
        assert_eq!(filtered[0]["name"], "全部");
        assert_eq!(filtered[0]["list"][0]["parent_id"], "全部");
        assert_eq!(filtered[0]["list"][0]["id"], "全部");
        assert_eq!(filtered[1]["name"], "流行");
        assert_eq!(filtered[1]["list"].as_array().unwrap().len(), 2);
        assert_eq!(filtered[1]["list"][0]["parent_name"], "流行");
    }

    #[test]
    fn filter_list_detail_branches() {
        let body = json!({
            "playlist": {
                "tracks": [
                    {
                        "id": 1,
                        "name": "普通",
                        "ar": [{"name": "A &amp; B"}],
                        "al": {"id": 11, "name": "专辑", "picUrl": "http://pic"},
                        "dt": 245000,
                        "h": {"size": 2048},
                        "l": {"size": 512},
                        "hr": {"size": 4096},
                    },
                    {
                        "id": 2,
                        "name": "orig",
                        "pc": {"sn": "PC名", "ar": "PC歌手", "alb": "PC专辑"},
                        "al": {"id": 22, "picUrl": "http://pc"},
                        "dt": 1000,
                    },
                    {
                        "id": 3,
                        "name": "无权限",
                        "ar": [],
                        "al": {},
                        "dt": 0,
                    },
                ],
            },
            "privileges": [
                {"id": 1, "maxBrLevel": "hires", "maxbr": 999000},
                {"id": 2, "maxbr": 128000},
            ],
        });
        let list = filter_list_detail(&body);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0]["singer"], "A & B");
        assert_eq!(list[0]["interval"], "04:05");
        let types: Vec<&str> = list[0]["types"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["type"].as_str().unwrap())
            .collect();
        assert_eq!(types, vec!["128k", "320k", "flac", "flac24bit"]);
        assert_eq!(list[0]["types"][0]["size"], "512.00 B");
        assert_eq!(list[0]["_types"]["flac"]["size"], Value::Null);
        assert_eq!(list[0]["_types"]["flac24bit"]["size"], "4.00 KiB");

        assert_eq!(list[1]["singer"], "PC歌手");
        assert_eq!(list[1]["name"], "PC名");
        assert_eq!(list[1]["albumName"], "PC专辑");
        assert_eq!(list[1]["img"], "http://pc");
        assert_eq!(list[1]["types"][0]["type"], "128k");
        assert_eq!(list[1]["types"][0]["size"], Value::Null);
    }

    #[test]
    fn list_id_and_detail_page_url() {
        let http = MockHttp::new(vec![response_with_url(
            json!({}),
            "https://music.163.com/playlist?id=123",
        )]);
        assert_eq!(
            get_list_id(http.as_ref(), "https://music.163.com/playlist?id=456&userid=1").unwrap(),
            ("456".to_string(), None)
        );
        assert_eq!(
            get_list_id(http.as_ref(), "https://music.163.com/#/playlist/789/123/abc").unwrap(),
            ("789".to_string(), None)
        );
        assert_eq!(
            get_list_id(
                http.as_ref(),
                "https://music.163.com/playlist?id=321###token-value"
            )
            .unwrap(),
            ("321".to_string(), Some("MUSIC_U=token-value".to_string()))
        );
        assert!(http.requests().is_empty());
        let url = get_detail_page_url(http.as_ref(), "https://x.test/abc?foo=1").unwrap();
        assert_eq!(url, "https://music.163.com/#/playlist?id=123");
        assert_eq!(http.requests().len(), 1);
    }

    #[test]
    fn handle_parse_id_follows_redirect_and_retries() {
        let http = MockHttp::new(vec![
            Ok(HttpResponse {
                headers: Map::new(),
                body: json!({}),
                status_code: 500,
                status_message: "ERR".to_string(),
                url: "https://x.test/fail".to_string(),
                ok: false,
            }),
            response_with_url(
                json!({}),
                "https://music.163.com/playlist?id=888&from=share",
            ),
        ]);
        let id = handle_parse_id(http.as_ref(), "https://x.test/short", 0).unwrap();
        assert_eq!(id, "888");
        assert_eq!(http.requests().len(), 2);
    }

    #[test]
    fn detail_uses_cookie_and_filters_when_counts_match() {
        let body = json!({
            "code": 200,
            "playlist": {
                "name": "歌单",
                "playCount": 99999,
                "coverImgUrl": "http://cover",
                "description": "desc",
                "creator": {"nickname": "nick"},
                "trackIds": [{"id": 10}],
                "tracks": [{
                    "id": 10,
                    "name": "曲目",
                    "ar": [{"name": "歌手"}],
                    "al": {"id": 1, "name": "专辑", "picUrl": "http://pic"},
                    "dt": 61000,
                    "l": {"size": 1000},
                    "h": {"size": 4000},
                }],
            },
            "privileges": [{"id": 10, "maxbr": 320000}],
        });
        let http = MockHttp::bodies(vec![body]);
        let result = get_list_detail(
            http.as_ref(),
            "https://music.163.com/playlist?id=77###abc",
            1,
            0,
        )
        .unwrap();
        assert_eq!(result["limit"], 1000);
        assert_eq!(result["total"], 1);
        assert_eq!(result["info"]["name"], "歌单");
        assert_eq!(result["info"]["play_count"], "9.9万");
        assert_eq!(result["info"]["author"], "nick");
        assert_eq!(result["list"][0]["name"], "曲目");
        let req = &http.requests()[0];
        assert_eq!(req.0, "http://interface.music.163.com/eapi/batch");
        assert_eq!(req.1["headers"]["cookie"], "MUSIC_U=abc");
        let form_params = req.1["form"]["params"].as_str().unwrap();
        assert!(!form_params.is_empty());
        assert!(form_params.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn detail_falls_back_to_song_detail_api() {
        let body = json!({
            "code": 200,
            "playlist": {
                "name": "歌单",
                "trackIds": [{"id": 10}, {"id": 11}],
                "creator": {},
            },
            "privileges": [{"id": 10}],
        });
        let detail = json!({
            "code": 200,
            "songs": [],
            "privileges": [],
        });
        let http = MockHttp::bodies(vec![body, detail]);
        let result = get_list_detail(http.as_ref(), "55", 1, 0).unwrap();
        assert_eq!(result["list"], json!([]));
        assert_eq!(result["total"], 2);
        assert_eq!(http.requests().len(), 2);
        assert_eq!(
            http.requests()[1].0,
            "https://music.163.com/weapi/v3/song/detail"
        );
    }

    #[test]
    fn detail_retry_drops_cookie_after_first_attempt() {
        let bad = json!({"code": 500});
        let good = json!({
            "code": 200,
            "playlist": {"trackIds": [], "creator": {}},
            "privileges": [],
        });
        let http = MockHttp::bodies(vec![bad, good]);
        let result = get_list_detail(
            http.as_ref(),
            "https://music.163.com/playlist?id=66###secret",
            1,
            0,
        )
        .unwrap();
        assert_eq!(result["list"], json!([]));
        let requests = http.requests();
        assert_eq!(requests[0].1["headers"]["cookie"], "MUSIC_U=secret");
        assert_eq!(requests[1].1["headers"]["cookie"], "MUSIC_U=");
    }

    #[test]
    fn list_and_tags_and_search() {
        let http = MockHttp::bodies(vec![json!({
            "code": 200,
            "total": "2",
            "playlists": [sample_playlist()],
        })]);
        let result = get_list(http.as_ref(), "hot", Some("华语"), 2, 0).unwrap();
        assert_eq!(result["total"], 2);
        assert_eq!(result["page"], 2);
        assert_eq!(result["list"][0]["name"], "测试歌单");
        let req = &http.requests()[0];
        assert_eq!(req.0, "https://music.163.com/weapi/playlist/list");
        assert!(req.1["form"]["params"].as_str().unwrap().len() > 10);

        let http = MockHttp::bodies(vec![
            json!({"code": 200, "categories": {"0": "全部"}, "sub": [{"category": 0, "name": "全部"}]}),
            json!({"code": 200, "tags": [{"playlistTag": {"name": "伤感"}}]}),
        ]);
        let tags = get_tags(http.as_ref()).unwrap();
        assert_eq!(tags["source"], "wy");
        assert_eq!(tags["tags"][0]["list"][0]["id"], "全部");
        assert_eq!(tags["hotTag"][0]["id"], "伤感");
        assert_eq!(tags["hotTag"][0]["source"], "wy");

        let http = MockHttp::bodies(vec![json!({
            "code": 200,
            "result": {"playlists": [sample_playlist()], "playlistCount": 9}
        })]);
        let search_result = search(http.as_ref(), "周杰伦", 1, 20).unwrap();
        assert_eq!(search_result["total"], 9);
        assert_eq!(search_result["limit"], 20);
        assert_eq!(search_result["list"][0]["id"], "123");
        assert!(http.requests()[0].1["headers"].get("cookie").is_none());

        let http = MockHttp::bodies(vec![json!({"code": 500})]);
        assert_eq!(search(http.as_ref(), "x", 1, 20).unwrap_err(), "filed");
    }
}