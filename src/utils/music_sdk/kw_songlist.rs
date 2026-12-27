//! 对应原 `src/utils/musicSdk/kw/songList.js` 与 `kw/album.js`：
//! 酷我歌单标签、列表、详情（digest-8 / digest-5 / BD 链接）、专辑详情与搜索。

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use regex::Regex;
use serde_json::{json, Map, Value};

use crate::core::http_request::encode_uri_component;
use crate::utils::common::{format_play_count, format_play_time};
use crate::utils::js::{js_string, js_truthy, value_to_number};
use crate::utils::music_sdk::songlist_utils::{
    decode_name_value, field_or_null, first_truthy, js_number_value, parse_int_value, strict_eq,
};
use crate::utils::music_sdk::{js_parse_int, loose_eq, template_string, SdkHttp};

pub const LIMIT_LIST: u32 = 36;
pub const LIMIT_SONG: u32 = 1000;
pub const SUCCESS_CODE: i64 = 200;

pub const TAGS_URL: &str = "http://wapi.kuwo.cn/api/pc/classify/playlist/getTagList?cmd=rcm_keyword_playlist&user=0&prod=kwplayer_pc_9.0.5.0&vipver=9.0.5.0&source=kwplayer_pc_9.0.5.0&loginUid=0&loginSid=0&appUid=76039576";
pub const HOT_TAG_URL: &str =
    "http://wapi.kuwo.cn/api/pc/classify/playlist/getRcmTagList?loginUid=0&loginSid=0&appUid=76039576";

const BD_UA: &str = "Mozilla/5.0 (Windows NT 10.0; WOW64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/86.0.4240.198 Safari/537.36";

pub fn sort_list() -> Value {
    json!([
        {"name": "最新", "tid": "new", "id": "new"},
        {"name": "最热", "tid": "hot", "id": "hot"},
    ])
}

fn m_info_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"level:(\w+),bitrate:(\d+),format:(\w+),size:([\w.]+)").unwrap())
}

fn list_detail_link_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^.+/playlist(?:_detail)?/(\d+)(?:\?.*|&.*$|#.*$|$)").unwrap())
}

fn uid_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"uid=(\d+)").unwrap())
}

fn playlist_id_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"playlistId=(\d+)").unwrap())
}

fn source_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"source=(\d+)").unwrap())
}

/// 原版 `kw/util.js#formatSinger`：`&` 统一替换为 `、`。
pub fn format_singer(raw: &str) -> String {
    raw.replace('&', "、")
}

/// 原版 `kw/util.js#objStr2JSON` 的结构性单引号替换后 JSON.parse。
pub fn kw_obj_str_to_json(input: &str) -> Result<Value, String> {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    for (idx, ch) in input.char_indices() {
        if ch != '\'' {
            out.push(ch);
            continue;
        }
        let mut should_replace = false;
        // '(?=:)
        if bytes.get(idx + 1) == Some(&b':') {
            should_replace = true;
        }
        // '(?=})
        if bytes.get(idx + 1) == Some(&b'}') {
            should_replace = true;
        }
        // '(?=(,\s*'))
        if bytes.get(idx + 1) == Some(&b',') {
            let mut j = idx + 2;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if bytes.get(j) == Some(&b'\'') {
                should_replace = true;
            }
        }
        // (?<={)'
        if idx > 0 && bytes[idx - 1] == b'{' {
            should_replace = true;
        }
        // (?<=([:,]\s*))'
        if !should_replace && idx > 0 {
            let mut j = idx;
            while j > 0 && bytes[j - 1].is_ascii_whitespace() {
                j -= 1;
            }
            if j > 0 && matches!(bytes[j - 1], b':' | b',') {
                should_replace = true;
            }
        }
        if should_replace {
            out.push('"');
        } else {
            out.push(ch);
        }
    }
    serde_json::from_str(&out).map_err(|err| format!("objStr2JSON failed: {err}"))
}

pub fn get_list_url(
    sort_id: &str,
    id: Option<&str>,
    type_: Option<&str>,
    page: u32,
) -> Result<String, String> {
    let id = match id {
        Some(value) if !value.is_empty() => value,
        _ => {
            return Ok(format!(
                "http://wapi.kuwo.cn/api/pc/classify/playlist/getRcmPlayList?loginUid=0&loginSid=0&appUid=76039576&&pn={page}&rn={LIMIT_LIST}&order={sort_id}"
            ))
        }
    };
    match type_ {
        Some("10000") => Ok(format!(
            "http://wapi.kuwo.cn/api/pc/classify/playlist/getTagPlayList?loginUid=0&loginSid=0&appUid=76039576&pn={page}&id={id}&rn={LIMIT_LIST}"
        )),
        Some("43") => Ok(format!(
            "http://mobileinterfaces.kuwo.cn/er.s?type=get_pc_qz_data&f=web&id={id}&prod=pc"
        )),
        _ => Err("invalid kw playlist tag type".to_string()),
    }
}

pub fn get_list_detail_url(id: &str, page: u32) -> String {
    format!(
        "http://nplserver.kuwo.cn/pl.svc?op=getlistinfo&pid={id}&pn={}&rn={LIMIT_SONG}&encode=utf8&keyset=pl2012&identity=kuwo&pcmp4=1&vipver=MUSIC_9.0.5.0_W1&newver=1",
        page as i64 - 1
    )
}

/// 原版 `kw/songList.js` 内部的 `formatPlayCount`：大数返回带单位字符串，小数值原样返回。
pub fn kw_format_play_count(value: Option<&Value>) -> Value {
    let number = value_to_number(value);
    if number > 100_000_000.0 || number > 10_000.0 {
        Value::String(format_play_count(number))
    } else {
        value.cloned().unwrap_or(Value::Null)
    }
}

pub fn filter_info_hot_tag(raw_list: &[Value]) -> Vec<Value> {
    raw_list
        .iter()
        .map(|item| {
            json!({
                "id": format!(
                    "{}-{}",
                    template_string(item.get("id")),
                    template_string(item.get("digest"))
                ),
                "name": field_or_null(item, "name"),
                "source": "kw",
            })
        })
        .collect()
}

pub fn filter_tag_info(raw_list: &[Value]) -> Vec<Value> {
    raw_list
        .iter()
        .map(|kind| {
            let name = field_or_null(kind, "name");
            let list: Vec<Value> = kind
                .get("data")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .map(|item| {
                            json!({
                                "parent_id": field_or_null(kind, "id"),
                                "parent_name": name,
                                "id": format!(
                                    "{}-{}",
                                    template_string(item.get("id")),
                                    template_string(item.get("digest"))
                                ),
                                "name": field_or_null(item, "name"),
                                "source": "kw",
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            json!({
                "name": name,
                "list": list,
            })
        })
        .collect()
}

pub fn get_tag(http: &dyn SdkHttp, try_num: u32) -> Result<Value, String> {
    if try_num > 2 {
        return Err("try max num".to_string());
    }
    let body = http.fetch(TAGS_URL, &json!({}))?.body;
    if !strict_eq(body.get("code"), &json!(SUCCESS_CODE)) {
        return get_tag(http, try_num + 1);
    }
    let raw = body
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(Value::Array(filter_tag_info(&raw)))
}

pub fn get_hot_tag(http: &dyn SdkHttp, try_num: u32) -> Result<Value, String> {
    if try_num > 2 {
        return Err("try max num".to_string());
    }
    let body = http.fetch(HOT_TAG_URL, &json!({}))?.body;
    if !strict_eq(body.get("code"), &json!(SUCCESS_CODE)) {
        return get_hot_tag(http, try_num + 1);
    }
    let raw = body
        .pointer("/data/0/data")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(Value::Array(filter_info_hot_tag(&raw)))
}

pub fn get_tags(http: &dyn SdkHttp) -> Result<Value, String> {
    let tags = get_tag(http, 0)?;
    let hot_tag = get_hot_tag(http, 0)?;
    Ok(json!({
        "tags": tags,
        "hotTag": hot_tag,
        "source": "kw",
    }))
}

pub fn filter_list(raw_data: &[Value]) -> Vec<Value> {
    raw_data
        .iter()
        .map(|item| {
            json!({
                "play_count": kw_format_play_count(item.get("listencnt")),
                "id": format!(
                    "digest-{}__{}",
                    template_string(item.get("digest")),
                    template_string(item.get("id"))
                ),
                "author": field_or_null(item, "uname"),
                "name": field_or_null(item, "name"),
                "total": field_or_null(item, "total"),
                "img": field_or_null(item, "img"),
                "grade": js_number_value(value_to_number(item.get("favorcnt")) / 10.0),
                "desc": field_or_null(item, "desc"),
                "source": "kw",
            })
        })
        .collect()
}

pub fn filter_list2(raw_data: &[Value]) -> Vec<Value> {
    let allowed_types = ["songlist", "list", "album"];
    let mut list = Vec::new();
    for group in raw_data {
        let Some(items) = group.get("list").and_then(Value::as_array) else {
            continue;
        };
        for item in items {
            let kind = item.get("type").and_then(Value::as_str);
            if !matches!(kind, Some(kind) if allowed_types.contains(&kind)) {
                continue;
            }
            let play_count = if js_truthy(item.get("play_count").unwrap_or(&Value::Null)) {
                kw_format_play_count(item.get("listencnt"))
            } else {
                field_or_null(item, "play_count")
            };
            let grade = if js_truthy(item.get("favorcnt").unwrap_or(&Value::Null)) {
                js_number_value(value_to_number(item.get("favorcnt")) / 10.0)
            } else {
                field_or_null(item, "favorcnt")
            };
            list.push(json!({
                "play_count": play_count,
                "id": format!(
                    "digest-{}__{}",
                    template_string(item.get("digest")),
                    template_string(item.get("id"))
                ),
                "author": field_or_null(item, "uname"),
                "name": field_or_null(item, "name"),
                "total": field_or_null(item, "total"),
                "img": field_or_null(item, "img"),
                "grade": grade,
                "desc": field_or_null(item, "desc"),
                "source": "kw",
            }));
        }
    }
    list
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
    let mut id: Option<String> = None;
    let mut kind: Option<String> = None;
    if let Some(tag_id) = tag_id {
        if !tag_id.is_empty() {
            let mut parts = tag_id.split('-');
            id = parts.next().map(|s| s.to_string());
            kind = parts.next().map(|s| s.to_string());
        }
    }
    let url = get_list_url(sort_id, id.as_deref(), kind.as_deref(), page)?;
    let body = http.fetch(&url, &json!({}))?.body;
    let id_is_none = id.as_deref().map(|s| s.is_empty()).unwrap_or(true);
    if id_is_none || kind.as_deref() == Some("10000") {
        if !strict_eq(body.get("code"), &json!(SUCCESS_CODE)) {
            return get_list(http, sort_id, tag_id, page, try_num + 1);
        }
        let data = body.get("data").cloned().unwrap_or(Value::Null);
        let raw = data
            .get("data")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        return Ok(json!({
            "list": filter_list(&raw),
            "total": field_or_null(&data, "total"),
            "page": field_or_null(&data, "pn"),
            "limit": field_or_null(&data, "rn"),
            "source": "kw",
        }));
    }
    match &body {
        Value::Array(items) if !items.is_empty() => Ok(json!({
            "list": filter_list2(items),
            "total": 1000,
            "page": page,
            "limit": 1000,
            "source": "kw",
        })),
        _ => get_list(http, sort_id, tag_id, page, try_num + 1),
    }
}

pub fn filter_list_detail(raw_data: &[Value]) -> Vec<Value> {
    raw_data
        .iter()
        .map(|item| {
            let mut types: Vec<Value> = Vec::new();
            let mut types_map = Map::new();
            let minfo = item.get("N_MINFO").and_then(Value::as_str).unwrap_or("");
            for part in minfo.split(';') {
                let Some(captures) = m_info_re().captures(part) else {
                    continue;
                };
                let bitrate = captures.get(2).map(|m| m.as_str()).unwrap_or("");
                let size_raw = captures.get(4).map(|m| m.as_str()).unwrap_or("");
                let size_upper = size_raw.to_uppercase();
                let quality = match bitrate {
                    "4000" => "flac24bit",
                    "2000" => "flac",
                    "320" => "320k",
                    "128" => "128k",
                    _ => continue,
                };
                types.push(json!({"type": quality, "size": size_raw}));
                let mut entry = Map::new();
                entry.insert("size".to_string(), json!(size_upper));
                types_map.insert(quality.to_string(), Value::Object(entry));
            }
            types.reverse();
            let interval = format_play_time(
                js_parse_int(item.get("duration"))
                    .map(|n| n as f64)
                    .unwrap_or(f64::NAN),
            );
            let artist = decode_name_value(item.get("artist"));
            json!({
                "singer": format_singer(&artist),
                "name": decode_name_value(item.get("name")),
                "albumName": decode_name_value(item.get("album")),
                "albumId": field_or_null(item, "albumid"),
                "songmid": field_or_null(item, "id"),
                "source": "kw",
                "interval": interval,
                "img": null,
                "lrc": null,
                "otherSource": null,
                "types": types,
                "_types": types_map,
                "typeUrl": {},
            })
        })
        .collect()
}

fn detail_result(body: &Value, page: u32) -> Value {
    let raw = body
        .get("musiclist")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    json!({
        "list": filter_list_detail(&raw),
        "page": page,
        "limit": field_or_null(body, "rn"),
        "total": field_or_null(body, "total"),
        "source": "kw",
        "info": {
            "name": field_or_null(body, "title"),
            "img": field_or_null(body, "pic"),
            "desc": field_or_null(body, "info"),
            "author": field_or_null(body, "uname"),
            "play_count": kw_format_play_count(body.get("playnum")),
        },
    })
}

pub fn get_list_detail_digest8(
    http: &dyn SdkHttp,
    id: &str,
    page: u32,
    try_num: u32,
) -> Result<Value, String> {
    if try_num > 2 {
        return Err("try max num".to_string());
    }
    let body = http.fetch(&get_list_detail_url(id, page), &json!({}))?.body;
    if body.get("result").and_then(Value::as_str) != Some("ok") {
        return get_list_detail(http, id, page, try_num + 1);
    }
    Ok(detail_result(&body, page))
}

pub fn get_list_detail_digest5_info(
    http: &dyn SdkHttp,
    id: &str,
    try_num: u32,
) -> Result<Value, String> {
    if try_num > 2 {
        return Err("try max num".to_string());
    }
    let url = format!(
        "http://qukudata.kuwo.cn/q.k?op=query&cont=ninfo&node={id}&pn=0&rn=1&fmt=json&src=mbox&level=2"
    );
    let response = http.fetch(&url, &json!({}))?;
    let body = response.body;
    let has_child = body.get("child").map(js_truthy).unwrap_or(false);
    if response.status_code != 200 || !has_child {
        return get_list_detail_digest5_info(http, id, try_num + 1);
    }
    let Some(children) = body.get("child").and_then(Value::as_array) else {
        return Ok(Value::Null);
    };
    if children.is_empty() {
        return Ok(Value::Null);
    }
    Ok(children[0].get("sourceid").cloned().unwrap_or(Value::Null))
}

pub fn get_list_detail_digest5_music(
    http: &dyn SdkHttp,
    detail_id: Option<&Value>,
    page: u32,
    try_num: u32,
) -> Result<Value, String> {
    if try_num > 2 {
        return Err("try max num".to_string());
    }
    let id_text = template_string(detail_id);
    let url = format!(
        "http://nplserver.kuwo.cn/pl.svc?op=getlistinfo&pid={id_text}&pn={}}}&rn={LIMIT_SONG}&encode=utf-8&keyset=pl2012&identity=kuwo&pcmp4=1",
        page as i64 - 1
    );
    let body = http.fetch(&url, &json!({}))?.body;
    if body.get("result").and_then(Value::as_str) != Some("ok") {
        return get_list_detail(http, &id_text, page, try_num + 1);
    }
    Ok(detail_result(&body, page))
}

pub fn get_list_detail_digest5(
    http: &dyn SdkHttp,
    id: &str,
    page: u32,
    retry_num: u32,
) -> Result<Value, String> {
    let detail_id = get_list_detail_digest5_info(http, id, retry_num)?;
    get_list_detail_digest5_music(http, Some(&detail_id), page, retry_num)
}

fn get_req_id() -> String {
    static SEED: AtomicU64 = AtomicU64::new(0);
    let count = SEED.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let mut x = nanos ^ count.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut out = String::with_capacity(32);
    for _ in 0..8 {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        let value = (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 48) as u16;
        out.push_str(&format!("{value:04x}"));
    }
    out
}

fn bd_headers() -> Value {
    json!({
        "User-Agent": BD_UA,
        "plat": "h5",
    })
}

pub fn filter_bd_list_detail(raw_list: &[Value]) -> Vec<Value> {
    raw_list
        .iter()
        .map(|item| {
            let mut types: Vec<Value> = Vec::new();
            let mut types_map = Map::new();
            if let Some(audios) = item.get("audios").and_then(Value::as_array) {
                for info in audios {
                    let size_value = match info.get("size") {
                        None | Some(Value::Null) => Value::Null,
                        Some(Value::String(s)) => json!(s.to_uppercase()),
                        Some(other) => json!(js_string(Some(other)).to_uppercase()),
                    };
                    let quality = match info.get("bitrate").and_then(Value::as_str) {
                        Some("4000") => "flac24bit",
                        Some("2000") => "flac",
                        Some("320") => "320k",
                        Some("128") => "128k",
                        _ => continue,
                    };
                    types.push(json!({"type": quality, "size": size_value}));
                    let mut entry = Map::new();
                    entry.insert("size".to_string(), size_value);
                    types_map.insert(quality.to_string(), Value::Object(entry));
                }
            }
            types.reverse();
            let singer = item
                .get("artists")
                .and_then(Value::as_array)
                .map(|artists| {
                    artists
                        .iter()
                        .map(|artist| match artist.get("name") {
                            None | Some(Value::Null) => String::new(),
                            Some(Value::String(s)) => s.clone(),
                            Some(other) => js_string(Some(other)),
                        })
                        .collect::<Vec<_>>()
                        .join("、")
                })
                .unwrap_or_default();
            json!({
                "singer": singer,
                "name": field_or_null(item, "name"),
                "albumName": field_or_null(item, "album"),
                "albumId": field_or_null(item, "albumId"),
                "songmid": field_or_null(item, "id"),
                "source": "kw",
                "interval": crate::utils::music_sdk::format_play_time(item.get("duration")),
                "img": field_or_null(item, "albumPic"),
                "releaseDate": field_or_null(item, "releaseDate"),
                "lrc": null,
                "otherSource": null,
                "types": types,
                "_types": types_map,
                "typeUrl": {},
            })
        })
        .collect()
}

fn bd_list_info(http: &dyn SdkHttp, id: &str, source: &str) -> Option<Value> {
    let url = format!(
        "https://bd-api.kuwo.cn/api/service/playlist/info/{id}?reqId={}&source={source}",
        get_req_id()
    );
    let body = http
        .fetch(&url, &json!({"headers": bd_headers()}))
        .ok()?
        .body;
    if !loose_eq(body.get("code"), &json!(200)) {
        return None;
    }
    let data = body.get("data").cloned().unwrap_or(Value::Null);
    Some(json!({
        "name": field_or_null(&data, "name"),
        "img": field_or_null(&data, "pic"),
        "desc": field_or_null(&data, "description"),
        "author": field_or_null(&data, "creatorName"),
        "play_count": field_or_null(&data, "playNum"),
    }))
}

fn bd_user_pub(http: &dyn SdkHttp, id: &str) -> Option<Value> {
    let url = format!(
        "https://bd-api.kuwo.cn/api/ucenter/users/pub/{id}?reqId={}",
        get_req_id()
    );
    let body = http
        .fetch(&url, &json!({"headers": bd_headers()}))
        .ok()?
        .body;
    if !loose_eq(body.get("code"), &json!(200)) {
        return None;
    }
    let user_info = body.pointer("/data/userInfo").cloned().unwrap_or(Value::Null);
    let nickname = template_string(user_info.get("nickname"));
    Some(json!({
        "name": format!("{nickname}喜欢的音乐"),
        "img": field_or_null(&user_info, "headImg"),
        "desc": "",
        "author": user_info.get("nickname").cloned().unwrap_or(Value::Null),
        "play_count": "",
    }))
}

fn bd_list(
    http: &dyn SdkHttp,
    id: &str,
    source: &str,
    page: u32,
    try_num: u32,
) -> Result<Value, String> {
    let url = format!(
        "https://bd-api.kuwo.cn/api/service/playlist/{id}/musicList?reqId={}&source={source}&pn={page}&rn={LIMIT_SONG}",
        get_req_id()
    );
    let response = match http.fetch(&url, &json!({"headers": bd_headers()})) {
        Ok(response) => response,
        Err(_) => {
            if try_num > 2 {
                return Err("try max num".to_string());
            }
            return bd_list(http, id, source, page, try_num + 1);
        }
    };
    let body = response.body;
    if !strict_eq(body.get("code"), &json!(200)) {
        return Err("failed".to_string());
    }
    let data = body.get("data").cloned().unwrap_or(Value::Null);
    let raw = data
        .get("list")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(json!({
        "list": filter_bd_list_detail(&raw),
        "page": page,
        "limit": field_or_null(&data, "pageSize"),
        "total": field_or_null(&data, "total"),
        "source": "kw",
    }))
}

fn get_list_detail_by_bd(http: &dyn SdkHttp, id: &str, page: u32) -> Result<Value, String> {
    let uid = uid_re().captures(id).and_then(|c| c.get(1)).map(|m| m.as_str().to_string());
    let list_id = playlist_id_re()
        .captures(id)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string());
    let source = source_re()
        .captures(id)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string());
    let Some(list_id) = list_id else {
        return Err("failed".to_string());
    };
    let source_text = source.clone().unwrap_or_else(|| "undefined".to_string());
    let mut list_data = bd_list(http, &list_id, &source_text, page, 0)?;
    let info = match source.as_deref() {
        Some("4") => bd_list_info(http, &list_id, &source_text),
        Some("5") => {
            let target = uid.unwrap_or_else(|| list_id.clone());
            bd_user_pub(http, &target)
        }
        _ => None,
    };
    let info = info.unwrap_or_else(|| {
        json!({
            "name": "",
            "img": "",
            "desc": "",
            "author": "",
            "play_count": "",
        })
    });
    if let Some(map) = list_data.as_object_mut() {
        map.insert("info".to_string(), info);
    }
    Ok(list_data)
}

pub fn get_list_detail(
    http: &dyn SdkHttp,
    raw_id: &str,
    page: u32,
    retry_num: u32,
) -> Result<Value, String> {
    if raw_id.contains("/bodian/") {
        return get_list_detail_by_bd(http, raw_id, page);
    }
    let mut id = raw_id.to_string();
    if id.contains(['?', '&', ':', '/']) {
        id = list_detail_link_re().replace(&id, "$1").to_string();
    } else if id.starts_with("digest-") {
        let mut parts = id.split("__");
        let digest_part = parts.next().unwrap_or("");
        let digest = digest_part.replacen("digest-", "", 1);
        id = parts.next().unwrap_or("undefined").to_string();
        match digest.as_str() {
            "8" => {}
            "13" => return get_album_list_detail(http, &id, page, retry_num),
            "5" => return get_list_detail_digest5(http, &id, page, retry_num),
            _ => return get_list_detail_digest5(http, &id, page, retry_num),
        }
    }
    get_list_detail_digest8(http, &id, page, retry_num)
}

pub fn get_detail_page_url(raw_id: &str) -> String {
    let mut id = raw_id.to_string();
    if id.contains(['?', '&', ':', '/']) {
        id = list_detail_link_re().replace(&id, "$1").to_string();
    } else if id.starts_with("digest-") {
        let mut parts = id.split("__");
        let _ = parts.next();
        id = parts.next().unwrap_or("undefined").to_string();
    }
    format!("http://www.kuwo.cn/playlist_detail/{id}")
}

pub fn filter_album_list_detail(
    raw_list: &[Value],
    album_name: &Value,
    album_id: &Value,
) -> Vec<Value> {
    raw_list
        .iter()
        .map(|item| {
            let formats: HashSet<&str> = item
                .get("formats")
                .and_then(Value::as_str)
                .map(|value| value.split('|').collect())
                .unwrap_or_default();
            let mut types: Vec<Value> = Vec::new();
            let mut types_map = Map::new();
            for (format, quality) in [
                ("MP3128", "128k"),
                ("MP3H", "320k"),
                ("ALFLAC", "flac"),
                ("HIRFLAC", "flac24bit"),
            ] {
                if formats.contains(format) {
                    types.push(json!({"type": quality, "size": null}));
                    let mut entry = Map::new();
                    entry.insert("size".to_string(), Value::Null);
                    types_map.insert(quality.to_string(), Value::Object(entry));
                }
            }
            let artist = decode_name_value(item.get("artist"));
            json!({
                "singer": format_singer(&artist),
                "name": decode_name_value(item.get("name")),
                "albumName": album_name,
                "albumId": album_id,
                "songmid": field_or_null(item, "id"),
                "source": "kw",
                "interval": null,
                "img": field_or_null(item, "pic"),
                "lrc": null,
                "otherSource": null,
                "types": types,
                "_types": types_map,
                "typeUrl": {},
            })
        })
        .collect()
}

pub fn get_album_list_detail(
    http: &dyn SdkHttp,
    id: &str,
    page: u32,
    retry_num: u32,
) -> Result<Value, String> {
    if retry_num > 2 {
        return Err("try max num".to_string());
    }
    let url = format!(
        "http://search.kuwo.cn/r.s?pn={}&rn={LIMIT_SONG}&stype=albuminfo&albumid={id}&show_copyright_off=0&encoding=utf&vipver=MUSIC_9.1.0",
        page as i64 - 1
    );
    let response = http.fetch(&url, &json!({}))?;
    if response.status_code != 200 {
        return get_album_list_detail(http, id, page, retry_num + 1);
    }
    let body = match &response.body {
        Value::String(text) => kw_obj_str_to_json(text)?,
        other => other.clone(),
    };
    let musiclist = body.get("musiclist");
    if !musiclist.map(js_truthy).unwrap_or(false) {
        return get_album_list_detail(http, id, page, retry_num + 1);
    }
    let name = decode_name_value(body.get("name"));
    let raw = musiclist.and_then(Value::as_array).cloned().unwrap_or_default();
    let album_id = body.get("albumid").cloned().unwrap_or(Value::Null);
    Ok(json!({
        "list": filter_album_list_detail(&raw, &json!(name), &album_id),
        "page": page,
        "limit": LIMIT_SONG,
        "total": parse_int_value(body.get("songnum")),
        "source": "kw",
        "info": {
            "name": name,
            "img": first_truthy(body.get("img"), body.get("hts_img")),
            "desc": decode_name_value(body.get("info")),
            "author": decode_name_value(body.get("artist")),
        },
    }))
}

pub fn search(
    http: &dyn SdkHttp,
    text: &str,
    page: u32,
    limit: u32,
) -> Result<Value, String> {
    let url = format!(
        "http://search.kuwo.cn/r.s?all={}&pn={}&rn={limit}&rformat=json&encoding=utf8&ver=mbox&vipver=MUSIC_8.7.7.0_BCS37&plat=pc&devid=28156413&ft=playlist&pay=0&needliveshow=0",
        encode_uri_component(text),
        page as i64 - 1
    );
    let response = http.fetch(&url, &json!({}))?;
    let body = match &response.body {
        Value::String(text) => kw_obj_str_to_json(text)?,
        other => other.clone(),
    };
    let raw = body
        .get("abslist")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let list: Vec<Value> = raw
        .iter()
        .map(|item| {
            json!({
                "play_count": kw_format_play_count(item.get("playcnt")),
                "id": field_or_null(item, "playlistid"),
                "author": decode_name_value(item.get("nickname")),
                "name": decode_name_value(item.get("name")),
                "total": field_or_null(item, "songnum"),
                "img": field_or_null(item, "pic"),
                "desc": decode_name_value(item.get("intro")),
                "source": "kw",
            })
        })
        .collect();
    Ok(json!({
        "list": list,
        "limit": limit,
        "total": parse_int_value(body.get("TOTAL")),
        "source": "kw",
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::music_sdk::tests::MockHttp;

    fn sample_detail_body() -> Value {
        json!({
            "result": "ok",
            "rn": "1000",
            "total": "2",
            "title": "歌单",
            "pic": "http://cover",
            "info": "简介",
            "uname": "作者",
            "playnum": 12345,
            "musiclist": [{
                "N_MINFO": "level:standard,bitrate:128,format:mp3,size:1kb;level:hires,bitrate:4000,format:flac,size:2mb;level:exhigh,bitrate:320,format:mp3,size:3mb",
                "artist": "A&amp;B&amp;C",
                "name": "曲目&amp;1",
                "album": "专辑",
                "albumid": 7,
                "id": 88,
                "duration": "245",
            }],
        })
    }

    #[test]
    fn obj_str_to_json_replaces_structural_quotes() {
        let value = kw_obj_str_to_json("{'TOTAL':'2','abslist':[{'name':'晴天','id':'1'}]}").unwrap();
        assert_eq!(value["TOTAL"], "2");
        assert_eq!(value["abslist"][0]["id"], "1");
        assert_eq!(value["abslist"][0]["name"], "晴天");
    }

    #[test]
    fn tags_and_hot_tags_and_urls() {
        let raw = json!([
            {"id": 1, "name": "风格", "data": [{"id": 10, "digest": 10000, "name": "流行"}]}
        ]);
        let tags = filter_tag_info(raw.as_array().unwrap());
        assert_eq!(tags[0]["name"], "风格");
        assert_eq!(tags[0]["list"][0]["id"], "10-10000");
        assert_eq!(tags[0]["list"][0]["parent_id"], 1);
        assert_eq!(tags[0]["list"][0]["source"], "kw");

        let hot = filter_info_hot_tag(&json!([{"id": 5, "digest": 43, "name": "热门"}]).as_array().unwrap().clone());
        assert_eq!(hot[0]["id"], "5-43");

        let http = MockHttp::bodies(vec![
            json!({"code": 200, "data": raw}),
            json!({"code": 200, "data": [{"data": [{"id": 5, "digest": 43, "name": "热门"}]}]}),
        ]);
        let result = get_tags(http.as_ref()).unwrap();
        assert_eq!(result["source"], "kw");
        assert_eq!(result["hotTag"][0]["name"], "热门");
        assert!(result["tags"][0]["list"].is_array());

        assert_eq!(
            get_list_url("new", None, None, 2).unwrap(),
            "http://wapi.kuwo.cn/api/pc/classify/playlist/getRcmPlayList?loginUid=0&loginSid=0&appUid=76039576&&pn=2&rn=36&order=new"
        );
        assert!(get_list_url("hot", Some("173"), Some("10000"), 1).unwrap().contains("pn=1&id=173&rn=36"));
        assert!(get_list_url("hot", Some("173"), Some("43"), 1).unwrap().contains("id=173&prod=pc"));
        assert_eq!(
            get_detail_page_url("http://www.kuwo.cn/playlist_detail/123?x=1"),
            "http://www.kuwo.cn/playlist_detail/123"
        );
        assert_eq!(
            get_detail_page_url("digest-8__456"),
            "http://www.kuwo.cn/playlist_detail/456"
        );
    }

    #[test]
    fn list_variants() {
        let raw = json!([
            {
                "listencnt": "12345",
                "digest": 8,
                "id": 99,
                "uname": "作者",
                "name": "歌单",
                "total": 5,
                "img": "http://i",
                "favorcnt": 100,
                "desc": "简介",
            }
        ]);
        let list = filter_list(raw.as_array().unwrap());
        assert_eq!(list[0]["id"], "digest-8__99");
        assert_eq!(list[0]["play_count"], "1.2万");
        assert_eq!(list[0]["grade"], 10);

        let http = MockHttp::bodies(vec![json!({
            "code": 200,
            "data": {"data": raw, "total": 20, "pn": 2, "rn": 36}
        })]);
        let result = get_list(http.as_ref(), "hot", None, 2, 0).unwrap();
        assert_eq!(result["total"], 20);
        assert_eq!(result["page"], 2);
        assert_eq!(result["limit"], 36);
        assert_eq!(result["list"][0]["id"], "digest-8__99");

        let er_array = json!([
            {"list": [
                {"type": "songlist", "play_count": 1, "listencnt": 20000, "digest": 8, "id": 1, "uname": "u", "name": "n", "total": 2, "img": "i", "favorcnt": 50},
                {"type": "artist", "digest": 4, "id": 2},
                {"type": "album", "play_count": 0, "digest": 13, "id": 3, "uname": "u", "name": "n", "img": "i", "favorcnt": 0},
            ]}
        ]);
        let http = MockHttp::bodies(vec![er_array]);
        let result = get_list(http.as_ref(), "hot", Some("173-43"), 1, 0).unwrap();
        assert_eq!(result["limit"], 1000);
        assert_eq!(result["list"].as_array().unwrap().len(), 2);
        assert_eq!(result["list"][0]["play_count"], "2万");
        assert_eq!(result["list"][0]["grade"], 5);
        assert_eq!(result["list"][1]["play_count"], 0);
        assert_eq!(result["list"][1]["id"], "digest-13__3");
    }

    #[test]
    fn detail_filter_qualities_and_digest8() {
        let body = sample_detail_body();
        let http = MockHttp::bodies(vec![body.clone()]);
        let result = get_list_detail(http.as_ref(), "digest-8__88", 1, 0).unwrap();
        assert_eq!(result["total"], "2");
        assert_eq!(result["info"]["play_count"], "1.2万");
        let item = &result["list"][0];
        assert_eq!(item["singer"], "A、B、C");
        assert_eq!(item["name"], "曲目&1");
        assert_eq!(item["interval"], "04:05");
        let types: Vec<&str> = item["types"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["type"].as_str().unwrap())
            .collect();
        assert_eq!(types, vec!["320k", "flac24bit", "128k"]);
        assert_eq!(item["types"][1]["size"], "2mb");
        assert_eq!(item["_types"]["flac24bit"]["size"], "2MB");

        // digest-8 失败后走 getListDetail 重试。
        let http = MockHttp::bodies(vec![json!({"result": "fail"}), body]);
        let result = get_list_detail(http.as_ref(), "digest-8__88", 1, 0).unwrap();
        assert_eq!(result["list"].as_array().unwrap().len(), 1);
        assert_eq!(http.requests().len(), 2);
    }

    #[test]
    fn digest5_resolves_source_id_and_keeps_url_typo() {
        let http = MockHttp::bodies(vec![
            json!({"child": [{"sourceid": 777}]}),
            sample_detail_body(),
        ]);
        let result = get_list_detail(http.as_ref(), "digest-5__55", 2, 0).unwrap();
        assert_eq!(result["list"].as_array().unwrap().len(), 1);
        let reqs = http.requests();
        assert!(reqs[0].0.contains("node=55"));
        assert!(reqs[1].0.contains("pid=777&pn=1}&rn=1000"));
    }

    #[test]
    fn bd_playlist_flow_and_filter() {
        let http = MockHttp::bodies(vec![
            json!({
                "code": 200,
                "data": {
                    "list": [{
                        "name": "BD曲目",
                        "album": "BD专辑",
                        "albumId": 2,
                        "id": 3,
                        "albumPic": "http://p",
                        "releaseDate": "2024-01-01",
                        "duration": 61,
                        "artists": [{"name": "歌手1"}, {"name": "歌手2"}],
                        "audios": [
                            {"bitrate": "128", "size": "1kb"},
                            {"bitrate": "4000", "size": "2mb"},
                        ],
                    }],
                    "pageSize": 1000,
                    "total": 1,
                }
            }),
            json!({
                "code": 200,
                "data": {"name": "BD歌单", "pic": "http://c", "description": "d", "creatorName": "a", "playNum": 9}
            }),
        ]);
        let result = get_list_detail(
            http.as_ref(),
            "https://h5app.kuwo.cn/m/bodian/collection.html?uid=1&playlistId=9&source=4",
            1,
            0,
        )
        .unwrap();
        assert_eq!(result["info"]["name"], "BD歌单");
        let item = &result["list"][0];
        assert_eq!(item["singer"], "歌手1、歌手2");
        assert_eq!(item["interval"], "01:01");
        assert_eq!(item["releaseDate"], "2024-01-01");
        let types: Vec<&str> = item["types"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["type"].as_str().unwrap())
            .collect();
        assert_eq!(types, vec!["flac24bit", "128k"]);
        assert_eq!(item["_types"]["128k"]["size"], "1KB");
        assert_eq!(item["_types"]["flac24bit"]["size"], "2MB");
        assert!(http.requests()[0].0.contains("playlist/9/musicList"));
        assert!(http.requests()[1].0.contains("playlist/info/9?"));
    }

    #[test]
    fn search_parses_single_quoted_body() {
        let body = "{'TOTAL':'2','abslist':[{'playcnt':'12345','playlistid':'10','nickname':'A&amp;B','name':'歌单','songnum':'4','pic':'http://p','intro':'简介'}]}";
        let http = MockHttp::bodies(vec![json!(body)]);
        let result = search(http.as_ref(), "晴天", 1, 20).unwrap();
        assert_eq!(result["total"], 2);
        assert_eq!(result["list"][0]["id"], "10");
        assert_eq!(result["list"][0]["author"], "A&B");
        assert_eq!(result["list"][0]["play_count"], "1.2万");
        assert!(http.requests()[0].0.contains("pn=0&rn=20"));
    }

    #[test]
    fn album_detail_parses_and_formats() {
        let body = "{'name':'专辑&amp;名','albumid':'7','songnum':'1','artist':'A&amp;B','info':'专辑简介','img':'http://i','musiclist':[{'formats':'MP3128|ALFLAC|HIRFLAC|MP3H','artist':'A&amp;B','name':'曲目','id':'1','pic':'http://p'}]}";
        let http = MockHttp::bodies(vec![json!(body)]);
        let result = get_list_detail(http.as_ref(), "digest-13__7", 1, 0).unwrap();
        assert_eq!(result["total"], 1);
        assert_eq!(result["info"]["name"], "专辑&名");
        assert_eq!(result["info"]["author"], "A&B");
        assert_eq!(result["info"]["img"], "http://i");
        let item = &result["list"][0];
        assert_eq!(item["singer"], "A、B");
        assert_eq!(item["albumName"], "专辑&名");
        assert_eq!(item["interval"], Value::Null);
        let types: Vec<&str> = item["types"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["type"].as_str().unwrap())
            .collect();
        assert_eq!(types, vec!["128k", "320k", "flac", "flac24bit"]);
    }
}