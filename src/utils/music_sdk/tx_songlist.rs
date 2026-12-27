//! 对应原 `src/utils/musicSdk/tx/songList.js`：QQ 音乐歌单标签、推荐流、分类列表、详情与搜索。

use std::sync::OnceLock;

use regex::Regex;
use serde_json::{json, Value};

use crate::core::http_request::encode_uri_component;
use crate::core::music::sdk_utils::format_singer_name;
use crate::utils::common::date_format;
use crate::utils::js::{js_string, js_truthy, value_to_number};
use crate::utils::music_sdk::songlist_utils::{
    decode_name_br, decode_name_value, field_or_null, first_truthy, format_play_count_value,
    strict_eq,
};
use crate::utils::music_sdk::{
    format_play_time, js_parse_int, loose_eq, size_formate, strict_ne_zero, template_string, SdkHttp,
};

pub const LIMIT_LIST: u32 = 36;
pub const LIMIT_SONG: u32 = 100_000;
pub const SUCCESS_CODE: i64 = 0;

pub const TAGS_URL: &str = "https://u.y.qq.com/cgi-bin/musicu.fcg?loginUin=0&hostUin=0&format=json&inCharset=utf-8&outCharset=utf-8&notice=0&platform=wk_v15.json&needNewCode=0&data=%7B%22tags%22%3A%7B%22method%22%3A%22get_all_categories%22%2C%22param%22%3A%7B%22qq%22%3A%22%22%7D%2C%22module%22%3A%22playlist.PlaylistAllCategoriesServer%22%7D%7D";
pub const HOT_TAG_URL: &str = "https://c.y.qq.com/node/pc/wk_v15/category_playlist.html";
pub const MUSICU_URL: &str = "https://u.y.qq.com/cgi-bin/musicu.fcg?loginUin=0&hostUin=0&format=json&inCharset=utf-8&outCharset=utf-8&notice=0&platform=wk_v15.json&needNewCode=0&data=";

pub fn sort_list() -> Value {
    json!([
        {"name": "推荐", "tid": "recommend", "id": "-1"},
        {"name": "最热", "tid": "hot", "id": "3"},
        {"name": "最新", "tid": "new", "id": "2"},
    ])
}

fn hot_tag_html_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"class="c_bg_link js_tag_item" data-id="\w+">.+?</a>"#).unwrap())
}

fn hot_tag_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"data-id="(\w+)">(.+?)</a>"#).unwrap())
}

fn list_detail_link_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"/playlist/(\d+)").unwrap())
}

fn list_detail_link2_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"id=(\d+)").unwrap())
}

pub fn get_list_url(id: &str, page: u32) -> String {
    let parsed_id = match js_parse_int(Some(&json!(id))) {
        Some(number) => json!(number),
        None => Value::Null,
    };
    let body = json!({
        "comm": {"cv": 1602, "ct": 20},
        "playlist": {
            "method": "get_category_content",
            "param": {
                "titleid": parsed_id,
                "caller": "0",
                "category_id": parsed_id,
                "size": LIMIT_LIST,
                "page": page as i64 - 1,
                "use_page": 1,
            },
            "module": "playlist.PlayListCategoryServer",
        }
    });
    format!(
        "{MUSICU_URL}{}",
        encode_uri_component(&serde_json::to_string(&body).unwrap_or_default())
    )
}

pub fn get_list_detail_url(id: &str) -> String {
    format!(
        "https://c.y.qq.com/qzone/fcg-bin/fcg_ucc_getcdinfo_byids_cp.fcg?type=1&json=1&utf8=1&onlysong=0&new_format=1&disstid={id}&loginUin=0&hostUin=0&format=json&inCharset=utf8&outCharset=utf-8&notice=0&platform=yqq.json&needNewCode=0"
    )
}

pub fn filter_tag_info(raw_list: &[Value]) -> Vec<Value> {
    raw_list
        .iter()
        .map(|group| {
            let group_name = field_or_null(group, "group_name");
            let list: Vec<Value> = group
                .get("v_item")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .map(|item| {
                            json!({
                                "parent_id": field_or_null(group, "group_id"),
                                "parent_name": group_name,
                                "id": field_or_null(item, "id"),
                                "name": field_or_null(item, "name"),
                                "source": "tx",
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            json!({
                "name": group_name,
                "list": list,
            })
        })
        .collect()
}

pub fn filter_info_hot_tag(html: &str) -> Vec<Value> {
    let mut tags = Vec::new();
    for tag_html in hot_tag_html_re().find_iter(html) {
        let block = tag_html.as_str();
        let Some(captures) = hot_tag_re().captures(block) else {
            continue;
        };
        let id_text = captures.get(1).map(|m| m.as_str()).unwrap_or("");
        let id = match js_parse_int(Some(&json!(id_text))) {
            Some(number) => json!(number),
            None => Value::Null,
        };
        tags.push(json!({
            "id": id,
            "name": captures.get(2).map(|m| m.as_str()).unwrap_or(""),
            "source": "tx",
        }));
    }
    tags
}

pub fn get_tag(http: &dyn SdkHttp, try_num: u32) -> Result<Value, String> {
    if try_num > 2 {
        return Err("try max num".to_string());
    }
    let body = http.fetch(TAGS_URL, &json!({}))?.body;
    if !strict_eq(body.get("code"), &json!(SUCCESS_CODE)) {
        return get_tag(http, try_num + 1);
    }
    let groups = body
        .pointer("/tags/data/v_group")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(Value::Array(filter_tag_info(&groups)))
}

pub fn get_hot_tag(http: &dyn SdkHttp, try_num: u32) -> Result<Value, String> {
    if try_num > 2 {
        return Err("try max num".to_string());
    }
    let response = http.fetch(HOT_TAG_URL, &json!({}))?;
    if response.status_code != 200 {
        return get_hot_tag(http, try_num + 1);
    }
    let html = match &response.body {
        Value::String(text) => text.clone(),
        other => js_string(Some(other)),
    };
    Ok(Value::Array(filter_info_hot_tag(&html)))
}

pub fn get_tags(http: &dyn SdkHttp) -> Result<Value, String> {
    let tags = get_tag(http, 0)?;
    let hot_tag = get_hot_tag(http, 0)?;
    Ok(json!({
        "tags": tags,
        "hotTag": hot_tag,
        "source": "tx",
    }))
}

pub fn get_recommend_list(http: &dyn SdkHttp, page: u32) -> Result<Value, String> {
    let body = json!({
        "comm": {"cv": 1602, "ct": 20},
        "playlist": {
            "module": "music.playlist.PlaylistSquare",
            "method": "GetRecommendWhole",
            "param": {
                "IsReqFeed": true,
                "FeedReq": {
                    "From": (page as i64 - 1) * LIMIT_LIST as i64,
                    "Size": LIMIT_LIST,
                },
            },
        }
    });
    let url = format!(
        "{MUSICU_URL}{}",
        encode_uri_component(&serde_json::to_string(&body).unwrap_or_default())
    );
    let body = http.fetch(&url, &json!({}))?.body;
    if !strict_eq(body.get("code"), &json!(SUCCESS_CODE)) {
        return Err("tx getRecommendList failed".to_string());
    }
    let feed = body.pointer("/playlist/data/FeedRsp").cloned().unwrap_or(Value::Null);
    let list: Vec<Value> = feed
        .get("List")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|entry| entry.get("Playlist"))
                .map(|playlist| {
                    let basic = playlist.get("basic").cloned().unwrap_or(Value::Null);
                    let cover = basic.get("cover").cloned().unwrap_or(Value::Null);
                    let modify_time = basic.get("modify_time");
                    let time = if modify_time.map(js_truthy).unwrap_or(false) {
                        date_format(
                            &json!(value_to_number(modify_time) * 1000.0),
                            Some("Y-M-D"),
                        )
                    } else {
                        String::new()
                    };
                    json!({
                        "play_count": format_play_count_value(basic.get("play_cnt")),
                        "id": js_string(basic.get("tid")),
                        "author": decode_name_value(basic.pointer("/creator/nick")),
                        "name": decode_name_value(basic.get("title")),
                        "time": time,
                        "img": first_truthy(cover.get("medium_url"), cover.get("default_url")),
                        "total": field_or_null(&basic, "song_cnt"),
                        "desc": decode_name_br(basic.get("desc")),
                        "source": "tx",
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(json!({
        "list": list,
        "total": field_or_null(&feed, "FromLimit"),
        "limit": LIMIT_LIST,
        "page": page,
        "source": "tx",
    }))
}

pub fn filter_list(data: &Value, page: u32) -> Value {
    let content = data.get("content").cloned().unwrap_or(Value::Null);
    let list: Vec<Value> = content
        .get("v_item")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|entry| entry.get("basic"))
                .map(|basic| {
                    let cover = basic.get("cover").cloned().unwrap_or(Value::Null);
                    json!({
                        "play_count": format_play_count_value(basic.get("play_cnt")),
                        "id": js_string(basic.get("tid")),
                        "author": basic.pointer("/creator/nick").cloned().unwrap_or(Value::Null),
                        "name": field_or_null(basic, "title"),
                        "img": first_truthy(cover.get("medium_url"), cover.get("default_url")),
                        "desc": decode_name_br(basic.get("desc")),
                        "source": "tx",
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    json!({
        "list": list,
        "total": field_or_null(&content, "total_cnt"),
        "page": page,
        "limit": LIMIT_LIST,
        "source": "tx",
    })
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
    let mut effective_tag = tag_id.filter(|s| !s.is_empty()).map(str::to_string);
    if effective_tag.is_none() {
        if loose_eq(Some(&json!(sort_id)), &json!(-1)) {
            return get_recommend_list(http, page);
        }
        effective_tag = Some(sort_id.to_string());
    }
    let tag = effective_tag.unwrap_or_default();
    let url = get_list_url(&tag, page);
    let body = http.fetch(&url, &json!({}))?.body;
    if !strict_eq(body.get("code"), &json!(SUCCESS_CODE)) {
        return get_list(http, sort_id, Some(&tag), page, try_num + 1);
    }
    let data = body.pointer("/playlist/data").cloned().unwrap_or(Value::Null);
    Ok(filter_list(&data, page))
}

pub fn handle_parse_id(http: &dyn SdkHttp, link: &str, retry_num: u32) -> Result<String, String> {
    if retry_num > 2 {
        return Err("link try max num".to_string());
    }
    let response = http.fetch(link, &json!({}))?;
    if response.status_code > 400 {
        return handle_parse_id(http, link, retry_num + 1);
    }
    Ok(response.url)
}

pub fn get_list_id(http: &dyn SdkHttp, raw_id: &str) -> Result<String, String> {
    let mut id = raw_id.to_string();
    if id.contains(['?', '&', ':', '/']) {
        if !list_detail_link_re().is_match(&id) {
            id = handle_parse_id(http, &id, 0)?;
        }
        let captures = list_detail_link_re()
            .captures(&id)
            .or_else(|| list_detail_link2_re().captures(&id));
        let Some(captures) = captures else {
            return Err("failed".to_string());
        };
        id = captures.get(1).map(|m| m.as_str().to_string()).unwrap_or_default();
    }
    Ok(id)
}

fn push_quality(
    types: &mut Vec<Value>,
    types_map: &mut serde_json::Map<String, Value>,
    quality: &str,
    size: Value,
) {
    types.push(json!({"type": quality, "size": size}));
    let mut entry = serde_json::Map::new();
    entry.insert("size".to_string(), size);
    types_map.insert(quality.to_string(), Value::Object(entry));
}

pub fn filter_list_detail(raw_list: &[Value]) -> Vec<Value> {
    raw_list
        .iter()
        .map(|item| {
            let mut types: Vec<Value> = Vec::new();
            let mut types_map = serde_json::Map::new();
            let file = item.get("file").cloned().unwrap_or(Value::Null);
            let album = item.get("album").cloned().unwrap_or(Value::Null);
            if strict_ne_zero(file.get("size_128mp3")) {
                let size = size_formate(file.get("size_128mp3"));
                push_quality(&mut types, &mut types_map, "128k", json!(size));
            }
            if strict_ne_zero(file.get("size_320mp3")) {
                let size = size_formate(file.get("size_320mp3"));
                push_quality(&mut types, &mut types_map, "320k", json!(size));
            }
            if strict_ne_zero(file.get("size_flac")) {
                let size = size_formate(file.get("size_flac"));
                push_quality(&mut types, &mut types_map, "flac", json!(size));
            }
            if strict_ne_zero(file.get("size_hires")) {
                let size = size_formate(file.get("size_hires"));
                push_quality(&mut types, &mut types_map, "flac24bit", json!(size));
            }
            let album_name = album.get("name");
            let img = if matches!(album_name.and_then(Value::as_str), Some("") | Some("空")) {
                if let Some(singers) = item.get("singer").and_then(Value::as_array) {
                    if !singers.is_empty() {
                        format!(
                            "https://y.gtimg.cn/music/photo_new/T001R500x500M000{}.jpg",
                            template_string(singers[0].get("mid"))
                        )
                    } else {
                        String::new()
                    }
                } else {
                    String::new()
                }
            } else {
                format!(
                    "https://y.gtimg.cn/music/photo_new/T002R500x500M000{}.jpg",
                    template_string(album.get("mid"))
                )
            };
            json!({
                "singer": format_singer_name(item.get("singer"), "name", "、"),
                "name": field_or_null(item, "title"),
                "albumName": album_name.cloned().unwrap_or(Value::Null),
                "albumId": album.get("mid").cloned().unwrap_or(Value::Null),
                "source": "tx",
                "interval": format_play_time(item.get("interval")),
                "songId": field_or_null(item, "id"),
                "albumMid": album.get("mid").cloned().unwrap_or(Value::Null),
                "strMediaMid": file.get("media_mid").cloned().unwrap_or(Value::Null),
                "songmid": field_or_null(item, "mid"),
                "img": img,
                "lrc": null,
                "otherSource": null,
                "types": types,
                "_types": types_map,
                "typeUrl": {},
            })
        })
        .collect()
}

pub fn get_list_detail_2(
    http: &dyn SdkHttp,
    id: &str,
    try_num: u32,
) -> Result<Value, String> {
    if try_num > 2 {
        return Err("try max num".to_string());
    }
    let disstid = match js_parse_int(Some(&json!(id))) {
        Some(number) => json!(number),
        None => Value::Null,
    };
    let body = json!({
        "comm": {
            "cv": 4747474,
            "ct": 24,
            "format": "json",
            "inCharset": "utf-8",
            "outCharset": "utf-8",
            "platform": "yqq.json",
            "needNewCode": 1,
            "uin": 0,
        },
        "req_1": {
            "module": "music.srfDissInfo.aiDissInfo",
            "method": "uniform_get_Dissinfo",
            "param": {
                "disstid": disstid,
                "userinfo": 1,
                "tag": 1,
                "orderlist": 1,
                "song_begin": 0,
                "song_num": LIMIT_SONG,
                "onlysonglist": 0,
                "enc_host_uin": "",
            },
        },
    });
    let options = json!({
        "method": "post",
        "headers": {
            "Origin": "https://y.qq.com",
            "Referer": format!("https://y.qq.com/n/yqq/playsquare/{id}.html"),
        },
        "body": body,
    });
    let response = http.fetch("https://u.y.qq.com/cgi-bin/musicu.fcg", &options)?.body;
    if !strict_eq(response.get("code"), &json!(SUCCESS_CODE)) {
        return get_list_detail_2(http, id, try_num + 1);
    }
    if !strict_eq(response.pointer("/req_1/code"), &json!(SUCCESS_CODE)) {
        return Err("failed".to_string());
    }
    let result = response.pointer("/req_1/data").cloned().unwrap_or(Value::Null);
    let dirinfo = result.get("dirinfo").cloned().unwrap_or(Value::Null);
    let songlist = result
        .get("songlist")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(json!({
        "list": filter_list_detail(&songlist),
        "page": 1,
        "limit": LIMIT_SONG,
        "total": field_or_null(&result, "total_song_num"),
        "source": "tx",
        "info": {
            "name": field_or_null(&dirinfo, "title"),
            "img": field_or_null(&dirinfo, "picurl"),
            "desc": decode_name_br(dirinfo.get("desc")),
            "author": field_or_null(&dirinfo, "host_nick"),
            "play_count": format_play_count_value(dirinfo.get("listennum")),
        },
    }))
}

pub fn get_list_detail(
    http: &dyn SdkHttp,
    raw_id: &str,
    try_num: u32,
) -> Result<Value, String> {
    if try_num > 2 {
        return Err("try max num".to_string());
    }
    let id = get_list_id(http, raw_id)?;
    let options = json!({
        "headers": {
            "Origin": "https://y.qq.com",
            "Referer": format!("https://y.qq.com/n/yqq/playsquare/{id}.html"),
        }
    });
    let body = http.fetch(&get_list_detail_url(&id), &options)?.body;
    if !strict_eq(body.get("code"), &json!(SUCCESS_CODE)) {
        return get_list_detail(http, &id, try_num + 1);
    }
    let cdlist = body.get("cdlist").and_then(Value::as_array);
    if !strict_eq(body.get("subcode"), &json!(SUCCESS_CODE)) || cdlist.is_none() {
        return get_list_detail_2(http, &id, 0);
    }
    let cdlist = cdlist.and_then(|items| items.first()).cloned();
    let Some(cdlist) = cdlist else {
        return get_list_detail_2(http, &id, 0);
    };
    let songlist = cdlist
        .get("songlist")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(json!({
        "list": filter_list_detail(&songlist),
        "page": 1,
        "limit": songlist.len() + 1,
        "total": songlist.len(),
        "source": "tx",
        "info": {
            "name": field_or_null(&cdlist, "dissname"),
            "img": field_or_null(&cdlist, "logo"),
            "desc": decode_name_br(cdlist.get("desc")),
            "author": field_or_null(&cdlist, "nickname"),
            "play_count": format_play_count_value(cdlist.get("visitnum")),
        },
    }))
}

pub fn get_detail_page_url(http: &dyn SdkHttp, raw_id: &str) -> Result<String, String> {
    let id = get_list_id(http, raw_id)?;
    Ok(format!("https://y.qq.com/n/ryqq/playlist/{id}"))
}

pub fn search(
    http: &dyn SdkHttp,
    text: &str,
    page: u32,
    limit: u32,
    retry_num: u32,
) -> Result<Value, String> {
    if retry_num > 5 {
        return Err("max retry".to_string());
    }
    let url = format!(
        "http://c.y.qq.com/soso/fcgi-bin/client_music_search_songlist?page_no={}&num_per_page={limit}&format=json&query={}&remoteplace=txt.yqq.playlist&inCharset=utf8&outCharset=utf-8",
        page as i64 - 1,
        encode_uri_component(text)
    );
    let options = json!({
        "headers": {
            "User-Agent": "Mozilla/5.0 (compatible; MSIE 9.0; Windows NT 6.1; WOW64; Trident/5.0)",
            "Referer": "http://y.qq.com/portal/search.html",
        }
    });
    let body = http.fetch(&url, &options)?.body;
    if !loose_eq(body.get("code"), &json!(0)) {
        return search(http, text, page, limit, retry_num + 1);
    }
    let raw = body
        .pointer("/data/list")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let list: Vec<Value> = raw
        .iter()
        .map(|item| {
            let introduction = decode_name_value(item.get("introduction"));
            let introduction = crate::utils::html_entities::decode_html_entities(&introduction)
                .replace("<br>", "\n");
            json!({
                "play_count": format_play_count_value(item.get("listennum")),
                "id": js_string(item.get("dissid")),
                "author": decode_name_value(item.pointer("/creator/name")),
                "name": decode_name_value(item.get("dissname")),
                "time": date_format(item.get("createtime").unwrap_or(&Value::Null), Some("Y-M-D")),
                "img": field_or_null(item, "imgurl"),
                "total": field_or_null(item, "song_count"),
                "desc": introduction,
                "source": "tx",
            })
        })
        .collect();
    Ok(json!({
        "list": list,
        "limit": limit,
        "total": body.pointer("/data/sum").cloned().unwrap_or(Value::Null),
        "source": "tx",
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::http_client::HttpResponse;
    use crate::utils::music_sdk::tests::MockHttp;
    use serde_json::Map;

    fn response_with_url(body: Value, url: &str, status: u16) -> Result<HttpResponse, String> {
        Ok(HttpResponse {
            headers: Map::new(),
            body,
            status_code: status,
            status_message: "OK".to_string(),
            url: url.to_string(),
            ok: status == 200,
        })
    }

    fn basic_playlist() -> Value {
        json!({
            "basic": {
                "tid": 12345,
                "title": "歌单 &amp;",
                "creator": {"nick": "作者"},
                "cover": {"medium_url": "http://cover"},
                "song_cnt": 8,
                "play_cnt": 12345,
                "desc": "简介&lt;br&gt;第二行",
                "modify_time": 1700000000,
            }
        })
    }

    #[test]
    fn tags_and_hot_tag_html() {
        let groups = json!([
            {"group_id": 1, "group_name": "风格", "v_item": [
                {"id": 10, "name": "流行"},
            ]}
        ]);
        let filtered = filter_tag_info(groups.as_array().unwrap());
        assert_eq!(filtered[0]["name"], "风格");
        assert_eq!(filtered[0]["list"][0]["parent_id"], 1);
        assert_eq!(filtered[0]["list"][0]["id"], 10);
        assert_eq!(filtered[0]["list"][0]["source"], "tx");

        let html = r#"<a class="c_bg_link js_tag_item" data-id="123">热门</a><a class="c_bg_link js_tag_item" data-id="456">新歌</a>"#;
        let tags = filter_info_hot_tag(html);
        assert_eq!(tags.len(), 2);
        assert_eq!(tags[0]["id"], 123);
        assert_eq!(tags[0]["name"], "热门");
        assert_eq!(tags[1]["name"], "新歌");

        let http = MockHttp::bodies(vec![
            json!({"code": 0, "tags": {"data": {"v_group": groups}}}),
            json!(html),
        ]);
        let result = get_tags(http.as_ref()).unwrap();
        assert_eq!(result["tags"][0]["list"][0]["name"], "流行");
        assert_eq!(result["hotTag"][1]["id"], 456);
        assert_eq!(result["source"], "tx");
    }

    #[test]
    fn recommend_and_category_list() {
        let http = MockHttp::bodies(vec![json!({
            "code": 0,
            "playlist": {
                "data": {
                    "FeedRsp": {
                        "List": [{"Playlist": basic_playlist()}],
                        "FromLimit": 99,
                    }
                }
            }
        })]);
        let result = get_recommend_list(http.as_ref(), 2).unwrap();
        assert_eq!(result["total"], 99);
        assert_eq!(result["page"], 2);
        assert_eq!(result["list"][0]["id"], "12345");
        assert_eq!(result["list"][0]["name"], "歌单 &");
        assert_eq!(result["list"][0]["desc"], "简介\n第二行");
        assert_eq!(result["list"][0]["play_count"], "1.2万");
        let req = &http.requests()[0];
        assert!(req.0.contains("GetRecommendWhole"));
        assert!(req.0.contains("From%22%3A36"));

        let http = MockHttp::bodies(vec![json!({
            "code": 0,
            "playlist": {
                "data": {
                    "content": {
                        "v_item": [basic_playlist()],
                        "total_cnt": 5,
                    }
                }
            }
        })]);
        let result = get_list(http.as_ref(), "3", None, 2, 0).unwrap();
        assert_eq!(result["total"], 5);
        assert_eq!(result["limit"], 36);
        assert_eq!(result["list"][0]["author"], "作者");
        let url = &http.requests()[0].0;
        assert!(url.contains("get_category_content"));
        assert!(url.contains("%22category_id%22%3A3"));
        assert!(url.contains("%22page%22%3A1"));

        // 推荐排序走 GetRecommendWhole，不发分类接口。
        let http = MockHttp::bodies(vec![json!({
            "code": 0,
            "playlist": {"data": {"FeedRsp": {"List": [], "FromLimit": 0}}}
        })]);
        let result = get_list(http.as_ref(), "-1", None, 1, 0).unwrap();
        assert_eq!(result["list"], json!([]));
        assert!(http.requests()[0].0.contains("GetRecommendWhole"));
    }

    #[test]
    fn detail_filter_and_fallback() {
        let raw = json!([{
            "singer": [{"name": "A &amp; B", "mid": "singer-mid"}],
            "title": "曲目",
            "album": {"name": "空", "mid": "alb-mid"},
            "interval": 245,
            "id": 9,
            "mid": "song-mid",
            "file": {
                "media_mid": "media-mid",
                "size_128mp3": 1024,
                "size_320mp3": 2048,
                "size_flac": 0,
                "size_hires": 4096,
            },
        }]);
        let list = filter_list_detail(raw.as_array().unwrap());
        let item = &list[0];
        assert_eq!(item["singer"], "A & B");
        assert_eq!(item["interval"], "04:05");
        assert_eq!(
            item["img"],
            "https://y.gtimg.cn/music/photo_new/T001R500x500M000singer-mid.jpg"
        );
        let types: Vec<&str> = item["types"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["type"].as_str().unwrap())
            .collect();
        assert_eq!(types, vec!["128k", "320k", "flac24bit"]);
        assert_eq!(item["_types"]["128k"]["size"], "1.00 KiB");

        let http = MockHttp::bodies(vec![json!({
            "code": 0,
            "subcode": 0,
            "cdlist": [{
                "dissname": "详情歌单",
                "logo": "http://logo",
                "desc": "简介&lt;br&gt;尾",
                "nickname": "作者",
                "visitnum": 20000,
                "songlist": [],
            }]
        })]);
        let result = get_list_detail(http.as_ref(), "https://y.qq.com/n/yqq/playlist/321.html", 0).unwrap();
        assert_eq!(result["limit"], 1);
        assert_eq!(result["total"], 0);
        assert_eq!(result["info"]["name"], "详情歌单");
        assert_eq!(result["info"]["desc"], "简介\n尾");
        assert_eq!(result["info"]["play_count"], "2万");

        // subcode 非 0 -> 回退 getListDetail2。
        let http = MockHttp::bodies(vec![
            json!({"code": 0, "subcode": 1}),
            json!({
                "code": 0,
                "req_1": {
                    "code": 0,
                    "data": {
                        "dirinfo": {
                            "title": "回退歌单",
                            "picurl": "http://p",
                            "desc": "d<br>e",
                            "host_nick": "h",
                            "listennum": 500,
                        },
                        "songlist": [],
                        "total_song_num": 0,
                    }
                }
            }),
        ]);
        let result = get_list_detail(http.as_ref(), "321", 0).unwrap();
        assert_eq!(result["info"]["name"], "回退歌单");
        assert_eq!(result["info"]["desc"], "d\ne");
        assert_eq!(http.requests()[1].1["body"]["req_1"]["param"]["disstid"], 321);
    }

    #[test]
    fn detail_id_redirect_and_page_url() {
        let http = MockHttp::new(vec![
            response_with_url(
                json!({}),
                "https://i.y.qq.com/n2/m/share/details/taoge.html?id=888&from=share",
                200,
            ),
        ]);
        let url = get_detail_page_url(http.as_ref(), "https://i.y.qq.com/short").unwrap();
        assert_eq!(url, "https://y.qq.com/n/ryqq/playlist/888");
        assert_eq!(http.requests().len(), 1);
        assert_eq!(get_list_id(http.as_ref(), "https://y.qq.com/n/yqq/playlist/777.html").unwrap(), "777");
    }

    #[test]
    fn search_retries_and_decodes() {
        let http = MockHttp::bodies(vec![
            json!({"code": 1}),
            json!({
                "code": 0,
                "data": {
                    "sum": 3,
                    "list": [
                        {
                            "listennum": 12345,
                            "dissid": 42,
                            "creator": {"name": "A &amp; B"},
                            "dissname": "歌单 &lt;x&gt;",
                            "createtime": 1700000000000i64,
                            "imgurl": "http://img",
                            "song_count": 9,
                            "introduction": "&amp;lt;br&amp;gt;new",
                        }
                    ]
                }
            }),
        ]);
        let result = search(http.as_ref(), "周杰伦", 1, 20, 0).unwrap();
        assert_eq!(result["total"], 3);
        assert_eq!(result["limit"], 20);
        let item = &result["list"][0];
        assert_eq!(item["id"], "42");
        assert_eq!(item["author"], "A & B");
        assert_eq!(item["name"], "歌单 <x>");
        assert_eq!(item["time"], "2023-11-15");
        assert_eq!(item["play_count"], "1.2万");
        assert_eq!(http.requests().len(), 2);
        assert!(http.requests()[0].0.contains("page_no=0"));
        assert!(http.requests()[0].0.contains("query=%E5%91%A8%E6%9D%B0%E4%BC%A6"));
    }
}