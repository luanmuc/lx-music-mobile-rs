//! 对应原 `src/utils/musicSdk/kg/songList.js` + `kg/vendors/infSign.min.js`（H5/CDN 签名分支）
//! 与 `kg/util.js#signatureParams`：酷狗歌单分类、推荐、详情多入口（编码/chain/gcid/分享链）、搜索。

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use regex::Regex;
use serde_json::{json, Map, Value};

use crate::core::http_request::encode_uri_component;
use crate::core::music::sdk_utils::decode_name;
use crate::utils::common::{date_format, format_play_time};
use crate::utils::js::{js_string, js_truthy, utf16_len, value_to_number};
use crate::utils::music_sdk::songlist_utils::{
    field_or_null, first_truthy, format_play_count_value, parse_int_value, strict_eq, value_key,
};
use crate::utils::music_sdk::{
    js_parse_int, loose_eq, size_formate, strict_ne_zero, template_string, to_md5, SdkHttp,
};

pub const LIST_DETAIL_LIMIT: u32 = 10_000;

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn sort_list() -> Value {
    json!([
        {"name": "推荐", "tid": "recommend", "id": "5"},
        {"name": "最热", "tid": "hot", "id": "6"},
        {"name": "最新", "tid": "new", "id": "7"},
        {"name": "热藏", "tid": "hot_collect", "id": "3"},
        {"name": "飙升", "tid": "rise", "id": "8"},
    ])
}

fn list_data_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"global\.data = (\[.+\]);").unwrap())
}

fn list_info_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"global = \{[\s\S]+?name: "(.+)"[\s\S]+?pic: "(.+)"[\s\S]+?};"#).unwrap())
}

fn list_detail_link_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^.+/(\d+)\.html(?:\?.*|&.*$|#.*$|$)").unwrap())
}

fn hash_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"#.*$").unwrap())
}

fn global_collection_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^.*?global_collection_id=([A-Za-z0-9_]+)(?:&.*$|#.*$|$)").unwrap())
}

fn chain_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^.*?chain=([A-Za-z0-9_]+)(?:&.*$|#.*$|$)").unwrap())
}

fn gcid_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"gcid_[A-Za-z0-9_]+").unwrap())
}

fn zlist_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(.*)zlist\.html").unwrap())
}

fn html_code_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r".+/([A-Za-z0-9_]+)\.html(?:\?.*|&.*$|#.*$|$)").unwrap())
}

fn http_prefix_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^.*?http").unwrap())
}

fn php_param_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"var\sphpParam\s=\s(\{.+?\});").unwrap())
}

fn smarty_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"var\sdataFromSmarty\s=\s(\[.+?\])").unwrap())
}

fn global_json_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"^[\s\S]+?"global_collection_id":"([A-Za-z0-9_]+)"[\s\S]+?$"#).unwrap())
}

fn pagesize_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"pagesize=\d+").unwrap())
}

fn page_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"page=\d+").unwrap())
}

fn playlist_cache() -> &'static Mutex<HashMap<String, Value>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Value>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

#[derive(Clone)]
struct CurrentTagInfo {
    id: Option<String>,
    info: Option<Value>,
}

fn current_tag_info() -> &'static Mutex<CurrentTagInfo> {
    static STATE: OnceLock<Mutex<CurrentTagInfo>> = OnceLock::new();
    STATE.get_or_init(|| {
        Mutex::new(CurrentTagInfo {
            id: None,
            info: None,
        })
    })
}

fn body_text(body: &Value) -> String {
    match body {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

/// `kg/util.js#signatureParams(params, platform, body)`。
pub fn signature_params(params: &str, platform: &str, body: &str) -> String {
    let keyparam = if platform == "web" {
        "NVPh5oo715z5DIWAeQlhMDsWXXQV4hwt"
    } else {
        "OIlwieks28dk2k092lksi2UIkp"
    };
    let mut param_list: Vec<&str> = params.split('&').collect();
    param_list.sort();
    to_md5(&format!("{keyparam}{}{body}{keyparam}", param_list.join("")))
}

/// 对应 `handleSignature(id, page, limit)` → `infSign(..., { useH5: true, isCDN: true })`。
/// CDN 分支会移除 clienttime/mid/uuid/dfid；H5 固定 key 为 NVPh5...，按 key 排序后拼接。
pub fn handle_signature(id: &str, page: u32, limit: u32) -> String {
    let page_text = page.to_string();
    let limit_text = limit.to_string();
    let mut fields: Vec<(&str, &str)> = vec![
        ("appid", "1058"),
        ("clientver", "20000"),
        ("module", "playlist"),
        ("page", page_text.as_str()),
        ("pagesize", limit_text.as_str()),
        ("specialid", id),
        ("srcappid", "2919"),
        ("type", "0"),
    ];
    fields.sort_by(|a, b| a.0.cmp(b.0));
    let joined = fields
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<String>();
    to_md5(&format!(
        "NVPh5oo715z5DIWAeQlhMDsWXXQV4hwt{joined}NVPh5oo715z5DIWAeQlhMDsWXXQV4hwt"
    ))
}

/// 对应原 `parseHtmlDesc(html)`。
pub fn parse_html_desc(html: &str) -> Option<String> {
    const PREFIX: &str = r#"<div class="pc_specail_text pc_singer_tab_content" id="specailIntroduceWrap">"#;
    let index = html.find(PREFIX)?;
    let after = &html[index + PREFIX.len()..];
    let end = after.find("</div>")?;
    Some(decode_name(Some(&after[..end])))
}

pub fn get_info_url(tag_id: Option<&str>) -> String {
    match tag_id {
        Some(tag) if !tag.is_empty() => format!(
            "http://www2.kugou.kugou.com/yueku/v9/special/getSpecial?is_smarty=1&cdn=cdn&t=5&c={tag}"
        ),
        _ => "http://www2.kugou.kugou.com/yueku/v9/special/getSpecial?is_smarty=1&".to_string(),
    }
}

pub fn get_song_list_url(sort_id: &str, tag_id: Option<&str>, page: u32) -> String {
    let tag = tag_id.unwrap_or("");
    format!(
        "http://www2.kugou.kugou.com/yueku/v9/special/getSpecial?is_ajax=1&cdn=cdn&t={sort_id}&c={tag}&p={page}"
    )
}

pub fn get_song_list_detail_url(id: &str) -> String {
    format!("http://www2.kugou.kugou.com/yueku/v9/special/single/{id}-5-9999.html")
}

pub fn filter_info_hot_tag(raw_data: &Value) -> Vec<Value> {
    let mut result = Vec::new();
    if !strict_eq(raw_data.get("status"), &json!(1)) {
        return result;
    }
    if let Some(data) = raw_data.get("data") {
        match data {
            Value::Object(map) => {
                for tag in map.values() {
                    result.push(json!({
                        "id": field_or_null(tag, "special_id"),
                        "name": field_or_null(tag, "special_name"),
                        "source": "kg",
                    }));
                }
            }
            Value::Array(arr) => {
                for tag in arr {
                    result.push(json!({
                        "id": field_or_null(tag, "special_id"),
                        "name": field_or_null(tag, "special_name"),
                        "source": "kg",
                    }));
                }
            }
            _ => {}
        }
    }
    result
}

pub fn filter_tag_info(raw_data: &Value) -> Vec<Value> {
    let mut result = Vec::new();
    let Some(groups) = raw_data.as_object() else {
        return result;
    };
    for (name, value) in groups {
        let mut list = Vec::new();
        if let Some(tags) = value.get("data").and_then(Value::as_array) {
            for tag in tags {
                list.push(json!({
                    "parent_id": field_or_null(tag, "parent_id"),
                    "parent_name": field_or_null(tag, "pname"),
                    "id": field_or_null(tag, "id"),
                    "name": field_or_null(tag, "name"),
                    "source": "kg",
                }));
            }
        }
        result.push(json!({
            "name": name,
            "list": list,
        }));
    }
    result
}

pub fn filter_list(raw_data: &Value) -> Vec<Value> {
    let Some(raw_list) = raw_data.as_array() else {
        return Vec::new();
    };
    raw_list
        .iter()
        .map(|item| {
            let time_value = first_truthy(item.get("publish_time"), item.get("publishtime"));
            let time = date_format(&time_value, Some("Y-M-D"));
            let play_count = match item.get("total_play_count") {
                Some(v) if js_truthy(v) => v.clone(),
                _ => Value::String(format_play_count_value(item.get("play_count"))),
            };
            let img = first_truthy(item.get("img"), item.get("imgurl"));
            json!({
                "play_count": play_count,
                "id": format!("id_{}", template_string(item.get("specialid"))),
                "author": field_or_null(item, "nickname"),
                "name": field_or_null(item, "specialname"),
                "time": time,
                "img": img,
                "total": field_or_null(item, "songcount"),
                "grade": field_or_null(item, "grade"),
                "desc": field_or_null(item, "intro"),
                "source": "kg",
            })
        })
        .collect()
}

/// 原 `songList.js` 内的严格 `createHttp`：error_code ?? errcode ?? err_code 必须严格等于数字 0，最多 3 次。
fn create_http(
    http: &dyn SdkHttp,
    url: &str,
    options: &Value,
    retry_num: u32,
) -> Result<Value, String> {
    if retry_num > 2 {
        return Err("try max num".to_string());
    }
    let mut opts = options.clone();
    if let Value::Object(map) = &mut opts {
        map.insert("cache".to_string(), Value::String("default".to_string()));
    }
    let response = match http.fetch(url, &opts) {
        Ok(res) => res,
        Err(_) => return create_http(http, url, options, retry_num + 1),
    };
    let code = if response.body.get("error_code").is_some() {
        response.body.get("error_code")
    } else if response.body.get("errcode").is_some() {
        response.body.get("errcode")
    } else {
        response.body.get("err_code")
    };
    let code_ok = matches!(code, Some(Value::Number(n)) if n.as_f64() == Some(0.0));
    if response.status_code != 200 || !code_ok {
        return create_http(http, url, options, retry_num + 1);
    }
    let body = response.body;
    if let Some(data) = body.get("data") {
        if js_truthy(data) {
            return Ok(data.clone());
        }
    }
    if body.get("info").map(Value::is_array).unwrap_or(false) {
        return Ok(body);
    }
    Ok(body.get("info").cloned().unwrap_or(Value::Null))
}

fn de_duplication(datas: &[Value]) -> Vec<Value> {
    let mut ids: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for item in datas {
        let key = match item.get("hash") {
            Some(v) => value_key(v),
            None => "missing".to_string(),
        };
        if ids.contains(&key) {
            continue;
        }
        ids.insert(key);
        out.push(item.clone());
    }
    out
}

fn build_create_task_body(data: &[Value]) -> Value {
    json!({
        "data": data,
        "area_code": "1",
        "show_privilege": 1,
        "show_album_info": "1",
        "is_publish": "",
        "appid": 1005,
        "clientver": 11451,
        "mid": "1",
        "dfid": "-",
        "clienttime": now_ms(),
        "key": "OIlwieks28dk2k092lksi2UIkp",
        "fields": "album_info,author_name,audio_info,ori_audio_name,base,songname",
    })
}

fn create_task(http: &dyn SdkHttp, hashs: &[Value]) -> Result<Vec<Vec<Value>>, String> {
    let url = "http://gateway.kugou.com/v2/album_audio/audio";
    let headers = json!({
        "KG-THash": "13a3164",
        "KG-RC": "1",
        "KG-Fake": "0",
        "KG-RF": "00869891",
        "User-Agent": "Android712-AndroidPhone-11451-376-0-FeeCacheUpdate-wifi",
        "x-router": "kmr.service.kugou.com",
    });
    let mut tasks = Vec::new();
    for chunk in hashs.chunks(100) {
        let options = json!({
            "method": "POST",
            "body": build_create_task_body(chunk),
            "headers": headers,
        });
        let data = create_http(http, url, &options, 0)?;
        let entries = data
            .as_array()
            .ok_or_else(|| "data.map is not a function".to_string())?;
        let mut firsts = Vec::new();
        for entry in entries {
            firsts.push(
                entry
                    .as_array()
                    .and_then(|arr| arr.first())
                    .cloned()
                    .unwrap_or(Value::Null),
            );
        }
        tasks.push(firsts);
    }
    Ok(tasks)
}

fn get_music_infos(http: &dyn SdkHttp, raw_list: &Value) -> Result<Vec<Value>, String> {
    let Some(items) = raw_list.as_array() else {
        return Err("Cannot read properties of undefined (reading 'map')".to_string());
    };
    let unique = de_duplication(items);
    let hashs: Vec<Value> = unique
        .iter()
        .map(|item| json!({"hash": field_or_null(item, "hash")}))
        .collect();
    let mut flat = Vec::new();
    for task in create_task(http, &hashs)? {
        flat.extend(task);
    }
    Ok(filter_data2(&flat))
}

/// 原 `filterData(rawList)`（v9 旧接口字段）。
pub fn filter_data(raw_list: &[Value]) -> Vec<Value> {
    raw_list
        .iter()
        .map(|item| {
            let mut types = Vec::new();
            let mut types_map = Map::new();
            let mut push = |quality: &str, size_value: Option<&Value>, hash_value: Option<&Value>| {
                let size = if strict_ne_zero(size_value) {
                    size_formate(size_value)
                } else {
                    return;
                };
                let hash = hash_value.cloned().unwrap_or(Value::Null);
                types.push(json!({"type": quality, "size": size, "hash": hash}));
                let mut entry = Map::new();
                entry.insert("size".to_string(), json!(size));
                entry.insert("hash".to_string(), hash);
                types_map.insert(quality.to_string(), Value::Object(entry));
            };
            push("128k", item.get("filesize"), item.get("hash"));
            push("320k", item.get("filesize_320"), item.get("hash_320"));
            push("ape", item.get("filesize_ape"), item.get("hash_ape"));
            push("flac", item.get("filesize_flac"), item.get("hash_flac"));
            let duration = value_to_number(item.get("duration")) / 1000.0;
            json!({
                "singer": decode_name(item.get("singername").and_then(Value::as_str)),
                "name": decode_name(item.get("songname").and_then(Value::as_str)),
                "albumName": decode_name(item.get("album_name").and_then(Value::as_str)),
                "albumId": field_or_null(item, "album_id"),
                "songmid": field_or_null(item, "audio_id"),
                "source": "kg",
                "interval": format_play_time(duration),
                "img": null,
                "lrc": null,
                "hash": field_or_null(item, "hash"),
                "types": types,
                "_types": types_map,
                "typeUrl": {},
            })
        })
        .collect()
}

fn not_string_zero(value: Option<&Value>) -> bool {
    !matches!(value, Some(Value::String(s)) if s == "0")
}

/// 原 `filterData2(rawList)`（album_audio/audio hash 详情字段）。
pub fn filter_data2(raw_list: &[Value]) -> Vec<Value> {
    let mut ids: HashSet<String> = HashSet::new();
    let mut list = Vec::new();
    for item in raw_list {
        if !js_truthy(item) {
            continue;
        }
        let audio = item.get("audio_info").unwrap_or(&Value::Null);
        let audio_id = audio.get("audio_id");
        let key = audio_id.map(value_key).unwrap_or_else(|| "null".to_string());
        if ids.contains(&key) {
            continue;
        }
        ids.insert(key);
        let mut types = Vec::new();
        let mut types_map = Map::new();
        let mut push = |quality: &str, size_field: &str, hash_field: &str| {
            let raw_size = audio.get(size_field);
            if !not_string_zero(raw_size) {
                return;
            }
            let parsed = parse_int_value(raw_size);
            let size = size_formate(Some(&parsed));
            let hash = field_or_null(audio, hash_field);
            types.push(json!({"type": quality, "size": size, "hash": hash}));
            let mut entry = Map::new();
            entry.insert("size".to_string(), json!(size));
            entry.insert("hash".to_string(), hash);
            types_map.insert(quality.to_string(), Value::Object(entry));
        };
        push("128k", "filesize", "hash");
        push("320k", "filesize_320", "hash_320");
        push("flac", "filesize_flac", "hash_flac");
        push("flac24bit", "filesize_high", "hash_high");
        let time_seconds = js_parse_int(audio.get("timelength"))
            .map(|v| v as f64)
            .unwrap_or(f64::NAN)
            / 1000.0;
        let album = item.get("album_info").unwrap_or(&Value::Null);
        list.push(json!({
            "singer": decode_name(item.get("author_name").and_then(Value::as_str)),
            "name": decode_name(item.get("songname").and_then(Value::as_str)),
            "albumName": decode_name(album.get("album_name").and_then(Value::as_str)),
            "albumId": field_or_null(album, "album_id"),
            "songmid": field_or_null(audio, "audio_id"),
            "source": "kg",
            "interval": format_play_time(time_seconds),
            "img": null,
            "lrc": null,
            "hash": field_or_null(audio, "hash"),
            "otherSource": null,
            "types": types,
            "_types": types_map,
            "typeUrl": {},
        }));
    }
    list
}

fn decode_gcid(http: &dyn SdkHttp, gcid: &str) -> Result<Option<String>, String> {
    let params = "dfid=-&appid=1005&mid=0&clientver=20109&clienttime=640612895&uuid=-";
    let body = json!({
        "ret_info": 1,
        "data": [{"id": gcid, "id_type": 2}],
    });
    let body_text = serde_json::to_string(&body).unwrap_or_default();
    let url = format!(
        "https://t.kugou.com/v1/songlist/batch_decode?{params}&signature={}",
        signature_params(params, "android", &body_text)
    );
    let options = json!({
        "method": "POST",
        "headers": {
            "User-Agent": "Mozilla/5.0 (Linux; Android 10; HUAWEI HMA-AL00) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/83.0.4103.106 Mobile Safari/537.36",
            "Referer": "https://m.kugou.com/",
        },
        "body": body,
    });
    let result = create_http(http, &url, &options, 0)?;
    let first = result
        .get("list")
        .and_then(Value::as_array)
        .and_then(|list| list.first())
        .ok_or_else(|| "Cannot read properties of undefined (reading '0')".to_string())?;
    let gid = first.get("global_collection_id");
    match gid {
        Some(v) if js_truthy(v) => Ok(Some(template_string(Some(v)))),
        _ => Ok(None),
    }
}

fn replaced_size_240(value: Option<&Value>) -> Value {
    match value {
        Some(v) if js_truthy(v) => Value::String(template_string(Some(v)).replacen("{size}", "240", 1)),
        Some(v) => v.clone(),
        None => Value::Null,
    }
}

fn image_with_fallback(size_field: Option<&Value>, fallback: Option<&Value>) -> Value {
    if let Some(v) = size_field {
        if js_truthy(v) {
            let replaced = template_string(Some(v)).replacen("{size}", "240", 1);
            if !replaced.is_empty() {
                return Value::String(replaced);
            }
        }
    }
    fallback.cloned().unwrap_or(Value::Null)
}

fn num_text(n: f64) -> String {
    js_string(Some(&json!(n)))
}

pub fn get_song_list_detail_by_global_special_id(
    http: &dyn SdkHttp,
    id: &str,
    page: u32,
    limit: u32,
    retry_num: u32,
) -> Result<Vec<Value>, String> {
    if retry_num + 1 > 2 {
        return Err("failed".to_string());
    }
    let params = format!(
        "specialid=0&need_sort=1&module=CloudMusic&clientver=11409&pagesize={limit}&global_collection_id={id}&userid=0&page={page}&type=1&area_code=1&appid=1005"
    );
    let url = format!(
        "http://pubsongscdn.tx.kugou.com/v2/get_other_list_file?{params}&signature={}",
        signature_params(&params, "android", "")
    );
    let body = http.fetch(&url, &json!({"cache": "default"}))?.body;
    let info = body.pointer("/data/info");
    let is_null = match info {
        None | Some(Value::Null) => true,
        _ => false,
    };
    if is_null {
        return get_song_list_detail_by_global_special_id(http, id, page, limit, retry_num + 1);
    }
    Ok(info
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default())
}

pub fn get_list_detail_by_special_id(
    http: &dyn SdkHttp,
    id: &str,
    page: u32,
    try_num: u32,
) -> Result<Value, String> {
    if try_num > 2 {
        return Err("try max num".to_string());
    }
    let url = get_song_list_detail_url(id);
    let body = http.fetch(&url, &json!({}))?.body;
    let text = body_text(&body);
    let Some(list_data) = list_data_re()
        .captures(&text)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
    else {
        return get_list_detail_by_special_id(http, id, page, try_num + 1);
    };
    let parsed: Value = serde_json::from_str(&list_data).map_err(|e| e.to_string())?;
    let list = get_music_infos(http, &parsed)?;
    let (name, pic) = match list_info_re().captures(&text) {
        Some(caps) => (
            Value::String(caps.get(1).map(|m| m.as_str()).unwrap_or("").to_string()),
            Value::String(caps.get(2).map(|m| m.as_str()).unwrap_or("").to_string()),
        ),
        None => (Value::Null, Value::Null),
    };
    let desc = parse_html_desc(&text)
        .map(Value::String)
        .unwrap_or(Value::Null);
    Ok(json!({
        "list": list,
        "page": 1,
        "limit": LIST_DETAIL_LIMIT,
        "total": list.len(),
        "source": "kg",
        "info": {
            "name": name,
            "img": pic,
            "desc": desc,
        },
    }))
}

pub fn get_song_list(
    http: &dyn SdkHttp,
    sort_id: &str,
    tag_id: Option<&str>,
    page: u32,
    try_num: u32,
) -> Result<Vec<Value>, String> {
    if try_num > 2 {
        return Err("try max num".to_string());
    }
    let url = get_song_list_url(sort_id, tag_id, page);
    let body = http.fetch(&url, &json!({}))?.body;
    if !js_truthy(&body) || !strict_eq(body.get("status"), &json!(1)) {
        return get_song_list(http, sort_id, tag_id, page, try_num + 1);
    }
    let raw = body
        .get("special_db")
        .ok_or_else(|| "Cannot read properties of undefined (reading 'map')".to_string())?;
    Ok(filter_list(raw))
}

pub fn get_song_list_recommend(http: &dyn SdkHttp, _try_num: u32) -> Result<Vec<Value>, String> {
    let url = "http://everydayrec.service.kugou.com/guess_special_recommend";
    let options = json!({
        "method": "post",
        "headers": {"User-Agent": "KuGou2012-8275-web_browser_event_handler"},
        "body": {
            "appid": 1001,
            "clienttime": 1566798337219i64,
            "clientver": 8275,
            "key": "f1f93580115bb106680d2375f8032d96",
            "mid": "21511157a05844bd085308bc76ef3343",
            "platform": "pc",
            "userid": "262643156",
            "return_min": 6,
            "return_max": 15,
        },
    });
    loop {
        let body = http.fetch(url, &options)?.body;
        if !strict_eq(body.get("status"), &json!(1)) {
            continue;
        }
        let raw = body
            .pointer("/data/special_list")
            .ok_or_else(|| "Cannot read properties of undefined (reading 'map')".to_string())?;
        return Ok(filter_list(raw));
    }
}

pub fn get_list_info(
    http: &dyn SdkHttp,
    tag_id: Option<&str>,
    try_num: u32,
) -> Result<Value, String> {
    if try_num > 2 {
        return Err("try max num".to_string());
    }
    let url = get_info_url(tag_id);
    let body = http.fetch(&url, &json!({}))?.body;
    if !strict_eq(body.get("status"), &json!(1)) {
        return get_list_info(http, tag_id, try_num + 1);
    }
    Ok(json!({
        "limit": body.pointer("/data/params/pagesize").cloned().unwrap_or(Value::Null),
        "page": body.pointer("/data/params/p").cloned().unwrap_or(Value::Null),
        "total": body.pointer("/data/params/total").cloned().unwrap_or(Value::Null),
        "source": "kg",
    }))
}

pub fn get_list(
    http: &dyn SdkHttp,
    sort_id: &str,
    tag_id: Option<&str>,
    page: u32,
) -> Result<Value, String> {
    let mut list = get_song_list(http, sort_id, tag_id, page, 0)?;
    let info = {
        let state = current_tag_info().lock().unwrap();
        let hit = state.id.as_deref() == tag_id;
        if hit {
            state.info.clone()
        } else {
            drop(state);
            let fetched = get_list_info(http, tag_id, 0)?;
            let mut state = current_tag_info().lock().unwrap();
            state.id = tag_id.map(str::to_string);
            state.info = Some(fetched.clone());
            Some(fetched)
        }
    };
    let tag_empty = match tag_id {
        None => true,
        Some(tag) => tag.is_empty(),
    };
    if tag_empty && page == 1 && sort_id == "5" {
        let recommend = get_song_list_recommend(http, 0)?;
        let mut merged = recommend;
        merged.append(&mut list);
        list = merged;
    }
    let mut map = Map::new();
    map.insert("list".to_string(), Value::Array(list));
    if let Some(Value::Object(info_map)) = info {
        for (key, value) in info_map {
            map.insert(key, value);
        }
    }
    Ok(Value::Object(map))
}

pub fn get_tags(http: &dyn SdkHttp, try_num: u32) -> Result<Value, String> {
    if try_num > 2 {
        return Err("try max num".to_string());
    }
    let url = get_info_url(None);
    let body = http.fetch(&url, &json!({}))?.body;
    if !strict_eq(body.get("status"), &json!(1)) {
        return get_tags(http, try_num + 1);
    }
    let hot_tag = body
        .pointer("/data/hotTag")
        .map(filter_info_hot_tag)
        .unwrap_or_default();
    let tags = body
        .pointer("/data/tagids")
        .map(filter_tag_info)
        .unwrap_or_default();
    Ok(json!({
        "hotTag": hot_tag,
        "tags": tags,
        "source": "kg",
    }))
}

pub fn get_detail_page_url(id: &Value) -> String {
    let mut id_text = match id {
        Value::String(s) => {
            if Regex::new(r"^https?://").unwrap().is_match(s) {
                return s.clone();
            }
            s.replacen("id_", "", 1)
        }
        Value::Null => "null".to_string(),
        other => template_string(Some(other)),
    };
    if id_text.is_empty() {
        id_text = "undefined".to_string();
    }
    format!("https://www.kugou.com/yy/special/single/{id_text}.html")
}

pub fn search(
    http: &dyn SdkHttp,
    text: &str,
    page: u32,
    limit: u32,
) -> Result<Value, String> {
    let url = format!(
        "http://msearchretry.kugou.com/api/v3/search/special?keyword={}&page={page}&pagesize={limit}&showtype=10&filter=0&version=7910&sver=2",
        encode_uri_component(text)
    );
    let body = http.fetch(&url, &json!({}))?.body;
    if !loose_eq(body.get("errcode"), &json!(0)) {
        return Err("filed".to_string());
    }
    let raw_list = body
        .pointer("/data/info")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let list: Vec<Value> = raw_list
        .iter()
        .map(|item| {
            let time = date_format(&field_or_null(item, "publishtime"), Some("Y-M-D"));
            json!({
                "play_count": format_play_count_value(item.get("playcount")),
                "id": format!("id_{}", template_string(item.get("specialid"))),
                "author": field_or_null(item, "nickname"),
                "name": field_or_null(item, "specialname"),
                "time": time,
                "img": field_or_null(item, "imgurl"),
                "grade": field_or_null(item, "grade"),
                "desc": field_or_null(item, "intro"),
                "total": field_or_null(item, "songcount"),
                "source": "kg",
            })
        })
        .collect();
    Ok(json!({
        "list": list,
        "limit": limit,
        "total": body.pointer("/data/total").cloned().unwrap_or(Value::Null),
        "source": "kg",
    }))
}

pub fn get_user_list_detail_by_code(http: &dyn SdkHttp, id: &str) -> Result<Value, String> {
    let command_url = "http://t.kugou.com/command/";
    let command_options = json!({
        "method": "POST",
        "headers": {
            "KG-RC": 1,
            "KG-THash": "network_super_call.cpp:3676261689:379",
            "User-Agent": "",
        },
        "body": {
            "appid": 1001,
            "clientver": 9020,
            "mid": "21511157a05844bd085308bc76ef3343",
            "clienttime": 640612895,
            "key": "36164c4015e704673c588ee202b9ecb8",
            "data": id,
        },
    });
    let song_info = create_http(http, command_url, &command_options, 0)?;
    let info = song_info.get("info").cloned().unwrap_or(Value::Null);
    let info_type = info.get("type");
    if strict_eq(info_type, &json!(2)) {
        let gcid = info.get("global_collection_id");
        if !gcid.map(js_truthy).unwrap_or(false) {
            let special_id = template_string(info.get("id"));
            return get_list_detail_by_special_id(http, &special_id, 1, 0);
        }
    }
    if let Some(gcid) = info.get("global_collection_id") {
        if js_truthy(gcid) {
            return get_user_list_detail2(http, &template_string(Some(gcid)));
        }
    }
    let mut song_list: Option<Value> = None;
    if matches!(info.get("userid"), Some(v) if !v.is_null()) {
        let app_url = "http://www2.kugou.kugou.com/apps/kucodeAndShare/app/";
        let app_options = json!({
            "method": "POST",
            "headers": {
                "KG-RC": 1,
                "KG-THash": "network_super_call.cpp:3676261689:379",
                "User-Agent": "",
            },
            "body": {
                "appid": 1001,
                "clientver": 9020,
                "mid": "21511157a05844bd085308bc76ef3343",
                "clienttime": 640612895,
                "key": "36164c4015e704673c588ee202b9ecb8",
                "data": {
                    "id": field_or_null(&info, "id"),
                    "type": 3,
                    "userid": field_or_null(&info, "userid"),
                    "collect_type": 0,
                    "page": 1,
                    "pagesize": field_or_null(&info, "count"),
                },
            },
        });
        song_list = Some(create_http(http, app_url, &app_options, 0)?);
    }
    let source_list = match song_list {
        Some(v) if js_truthy(&v) => v,
        _ => song_info.get("list").cloned().unwrap_or(Value::Null),
    };
    let list = get_music_infos(http, &source_list)?;
    Ok(json!({
        "list": list,
        "page": 1,
        "limit": field_or_null(&info, "count"),
        "total": list.len(),
        "source": "kg",
        "info": {
            "name": field_or_null(&info, "name"),
            "img": image_with_fallback(info.get("img_size"), info.get("img")),
            "author": field_or_null(&info, "username"),
        },
    }))
}

fn get_user_list_detail_by_link(
    http: &dyn SdkHttp,
    info: &Value,
    link: &str,
) -> Result<Value, String> {
    let list_info = info.get("0").cloned().unwrap_or(Value::Null);
    let mut total = value_to_number(list_info.get("count"));
    let mut page = 0u32;
    let mut raw_items: Vec<Value> = Vec::new();
    let headers = json!({
        "User-Agent": "Mozilla/5.0 (iPhone; CPU iPhone OS 9_1 like Mac OS X) AppleWebKit/601.1.46 (KHTML, like Gecko) Version/9.0 Mobile/13B143 Safari/601.1",
        "Referer": link,
    });
    while !total.is_nan() && total != 0.0 {
        let limit = if total > 90.0 { 90.0 } else { total };
        total -= limit;
        page += 1;
        let page_url = pagesize_re().replacen(link, 1, format!("pagesize={}", num_text(limit)));
        let page_url = page_re().replacen(&page_url, 1, format!("page={page}"));
        let data = create_http(http, &page_url, &json!({"headers": headers}), 0)?;
        if let Some(items) = data.pointer("/list/info").and_then(Value::as_array) {
            raw_items.extend(items.iter().cloned());
        } else {
            return Err("Cannot read properties of undefined (reading 'info')".to_string());
        }
    }
    let list = get_music_infos(http, &Value::Array(raw_items))?;
    Ok(json!({
        "list": list,
        "page": page,
        "limit": LIST_DETAIL_LIMIT,
        "total": list.len(),
        "source": "kg",
        "info": {
            "name": field_or_null(&list_info, "name"),
            "img": replaced_size_240(list_info.get("pic")),
            "author": field_or_null(&list_info, "list_create_username"),
        },
    }))
}

fn create_get_list_detail_2_task(
    http: &dyn SdkHttp,
    id: &str,
    total: &Value,
) -> Result<Vec<Value>, String> {
    let mut remaining = value_to_number(Some(total));
    let limit = if remaining > 300.0 { 300.0 } else { remaining };
    let mut page = 0u32;
    let mut all = Vec::new();
    if remaining > 0.0 && limit <= 0.0 {
        return Err("get list error".to_string());
    }
    while remaining > 0.0 {
        remaining -= limit;
        page += 1;
        let batch = get_song_list_detail_by_global_special_id(http, id, page, limit as u32, 0)?;
        all.extend(batch);
    }
    Ok(all)
}

pub fn get_list_detail_by_gcid_chain(
    http: &dyn SdkHttp,
    id: &str,
    chain: &str,
) -> Result<Value, String> {
    let headers = json!({
        "mid": "1586163263991",
        "Referer": "https://m3ws.kugou.com/share/index.php",
        "User-Agent": "Mozilla/5.0 (iPhone; CPU iPhone OS 11_0 like Mac OS X) AppleWebKit/604.1.38 (KHTML, like Gecko) Version/11.0 Mobile/15A372 Safari/604.1",
        "dfid": "-",
        "clienttime": "1586163263991",
    });
    let params = format!(
        "srcappid=2919&clientver=20000&clienttime=1789566751657&mid=1789566751657&uuid=1789566751657&dfid=-&listid=15&type=0&pagesize=50&global_collection_id={id}&page=1&share_type=collect&appid=1058&chain={chain}"
    );
    let url = format!(
        "https://m3ws.kugou.com/v2/zlist/list?{params}&signature={}",
        signature_params(&params, "web", "")
    );
    let data = create_http(http, &url, &json!({"headers": headers}), 0)?;
    let info = data
        .pointer("/info/0")
        .cloned()
        .filter(|v| js_truthy(v))
        .ok_or_else(|| "get list error".to_string())?;
    let mut hashes: Vec<Value> = data
        .pointer("/list/info")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut page = 1u32;
    let total_page = (value_to_number(info.get("count")) / 50.0).ceil();
    while (page as f64) < total_page {
        page += 1;
        let params = format!(
            "srcappid=2919&clientver=20000&clienttime=1789566751657&mid=1789566751657&uuid=1789566751657&dfid=-&listid=15&type=0&pagesize=50&global_collection_id={id}&page={page}&share_type=collect&appid=1058&chain={chain}"
        );
        let url = format!(
            "https://m3ws.kugou.com/v2/zlist/list?{params}&signature={}",
            signature_params(&params, "web", "")
        );
        let page_data = create_http(http, &url, &json!({"headers": headers}), 0)?;
        if let Some(items) = page_data.pointer("/list/info").and_then(Value::as_array) {
            hashes.extend(items.iter().cloned());
        }
    }
    let list = get_music_infos(http, &Value::Array(hashes))?;
    Ok(json!({
        "list": list,
        "page": 1,
        "limit": LIST_DETAIL_LIMIT,
        "total": field_or_null(&info, "count"),
        "source": "kg",
        "info": {
            "name": field_or_null(&info, "name"),
            "img": replaced_size_240(info.get("pic")),
            "desc": field_or_null(&info, "intro"),
            "author": field_or_null(&info, "list_create_username"),
        },
    }))
}

pub fn get_user_list_detail2(http: &dyn SdkHttp, global_collection_id: &str) -> Result<Value, String> {
    let id = global_collection_id;
    if utf16_len(id) > 1000 {
        return Err("get list error".to_string());
    }
    let params = format!(
        "appid=1058&specialid=0&global_specialid={id}&format=jsonp&srcappid=2919&clientver=20000&clienttime=1586163242519&mid=1586163242519&uuid=1586163242519&dfid=-"
    );
    let url = format!(
        "https://mobiles.kugou.com/api/v5/special/info_v2?{params}&signature={}",
        signature_params(&params, "web", "")
    );
    let headers = json!({
        "mid": "1586163242519",
        "Referer": "https://m3ws.kugou.com/share/index.php",
        "User-Agent": "Mozilla/5.0 (iPhone; CPU iPhone OS 11_0 like Mac OS X) AppleWebKit/604.1.38 (KHTML, like Gecko) Version/11.0 Mobile/15A372 Safari/604.1",
        "dfid": "-",
        "clienttime": "1586163242519",
    });
    let info = create_http(http, &url, &json!({"headers": headers}), 0)?;
    let song_info = create_get_list_detail_2_task(http, id, info.get("songcount").unwrap_or(&Value::Null))?;
    let list = get_music_infos(http, &Value::Array(song_info))?;
    Ok(json!({
        "list": list,
        "page": 1,
        "limit": LIST_DETAIL_LIMIT,
        "total": list.len(),
        "source": "kg",
        "info": {
            "name": field_or_null(&info, "specialname"),
            "img": replaced_size_240(info.get("imgurl")),
            "desc": field_or_null(&info, "intro"),
            "author": field_or_null(&info, "nickname"),
            "play_count": format_play_count_value(info.get("playcount")),
        },
    }))
}

pub fn get_list_info_by_chain(http: &dyn SdkHttp, chain: &str) -> Result<Value, String> {
    if let Some(cached) = playlist_cache().lock().unwrap().get(chain).cloned() {
        return Ok(cached);
    }
    let url = format!("https://m.kugou.com/share/?chain={chain}&id={chain}");
    let headers = json!({
        "User-Agent": "Mozilla/5.0 (iPhone; CPU iPhone OS 13_2_3 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/13.0.3 Mobile/15E148 Safari/604.1",
    });
    let body = http.fetch(&url, &json!({"headers": headers}))?.body;
    let text = body_text(&body);
    let result = match php_param_re().captures(&text) {
        Some(caps) => {
            let raw = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            serde_json::from_str(raw).unwrap_or(Value::Null)
        }
        None => Value::Null,
    };
    playlist_cache()
        .lock()
        .unwrap()
        .insert(chain.to_string(), result.clone());
    Ok(result)
}

pub fn get_user_list_detail_by_pc_chain(
    http: &dyn SdkHttp,
    chain: &str,
) -> Result<Vec<Value>, String> {
    let key = format!("{chain}_pc_list");
    if let Some(cached) = playlist_cache().lock().unwrap().get(&key).cloned() {
        if let Some(arr) = cached.as_array() {
            return Ok(arr.clone());
        }
        // 缓存命中后仍走入原流程会被后续 getMusicInfos 处理；保留原版语义。
    }
    let url = format!("http://www.kugou.com/share/{chain}.html");
    let headers = json!({
        "User-Agent": "Mozilla/5.0 (Windows NT 10.0; WOW64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/86.0.4240.198 Safari/537.36",
    });
    let body = http.fetch(&url, &json!({"headers": headers}))?.body;
    let text = body_text(&body);
    let result = match smarty_re().captures(&text) {
        Some(caps) => {
            let raw = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            serde_json::from_str(raw).unwrap_or(Value::Null)
        }
        None => Value::Null,
    };
    // 原版 bug 保留：检查 `${chain}_pc_list`，但写入 key 是 chain。
    playlist_cache()
        .lock()
        .unwrap()
        .insert(chain.to_string(), result.clone());
    get_music_infos(http, &result)
}

pub fn get_user_list_detail_by_id(
    http: &dyn SdkHttp,
    id: &str,
    page: u32,
    limit: u32,
) -> Result<Vec<Value>, String> {
    let signature = handle_signature(id, page, limit);
    let url = format!(
        "https://pubsongscdn.kugou.com/v2/get_other_list_file?srcappid=2919&clientver=20000&appid=1058&type=0&module=playlist&page={page}&pagesize={limit}&specialid={id}&signature={signature}"
    );
    let headers = json!({
        "Referer": "https://m3ws.kugou.com/share/index.php",
        "User-Agent": "Mozilla/5.0 (iPhone; CPU iPhone OS 11_0 like Mac OS X) AppleWebKit/604.1.38 (KHTML, like Gecko) Version/11.0 Mobile/15A372 Safari/604.1",
        "dfid": "-",
    });
    let data = create_http(http, &url, &json!({"headers": headers}), 0)?;
    let info_list = data.get("info").cloned().unwrap_or(Value::Null);
    get_music_infos(http, &info_list)
}

pub fn get_user_list_detail3(
    http: &dyn SdkHttp,
    chain: &str,
    page: u32,
) -> Result<Value, String> {
    let url = format!(
        "http://m.kugou.com/schain/transfer?pagesize={LIST_DETAIL_LIMIT}&chain={chain}&su=1&page={page}&n=0.7928855356604456"
    );
    let headers = json!({
        "User-Agent": "Mozilla/5.0 (iPhone; CPU iPhone OS 9_1 like Mac OS X) AppleWebKit/601.1.46 (KHTML, like Gecko) Version/9.0 Mobile/13B143 Safari/601.1",
    });
    let song_info = create_http(http, &url, &json!({"headers": headers}), 0)?;
    if !song_info.get("list").map(js_truthy).unwrap_or(false) {
        if let Some(gcid) = song_info.get("global_collection_id") {
            if js_truthy(gcid) {
                let gcid_text = template_string(Some(gcid));
                return match get_list_detail_by_gcid_chain(http, &gcid_text, chain) {
                    Ok(result) => Ok(result),
                    Err(_) => get_user_list_detail2(http, &gcid_text),
                };
            }
        }
        return match get_user_list_detail4(http, &song_info, chain, page) {
            Ok(result) => Ok(result),
            Err(_) => get_user_list_detail5(http, chain),
        };
    }
    let list = get_music_infos(http, song_info.get("list").unwrap_or(&Value::Null))?;
    let info = song_info.get("info").unwrap_or(&Value::Null);
    Ok(json!({
        "list": list,
        "page": 1,
        "limit": LIST_DETAIL_LIMIT,
        "total": list.len(),
        "source": "kg",
        "info": {
            "name": field_or_null(info, "name"),
            "img": field_or_null(info, "img"),
            "author": field_or_null(info, "username"),
        },
    }))
}

fn get_user_list_detail4(
    http: &dyn SdkHttp,
    song_info: &Value,
    chain: &str,
    page: u32,
) -> Result<Value, String> {
    let limit = 100u32;
    let list_info = get_list_info_by_chain(http, chain)?;
    let id = template_string(song_info.get("id"));
    let list = get_user_list_detail_by_id(http, &id, page, limit)?;
    let total = list.len();
    Ok(json!({
        "list": list,
        "page": page,
        "limit": limit,
        "total": total,
        "source": "kg",
        "info": {
            "name": field_or_null(&list_info, "specialname"),
            "img": replaced_size_240(list_info.get("imgurl")),
            "author": field_or_null(&list_info, "nickname"),
        },
    }))
}

fn get_user_list_detail5(http: &dyn SdkHttp, chain: &str) -> Result<Value, String> {
    let list_info = get_list_info_by_chain(http, chain)?;
    let list = get_user_list_detail_by_pc_chain(http, chain)?;
    let total = list.len();
    Ok(json!({
        "list": list,
        "page": 1,
        "limit": LIST_DETAIL_LIMIT,
        "total": total,
        "source": "kg",
        "info": {
            "name": field_or_null(&list_info, "specialname"),
            "img": replaced_size_240(list_info.get("imgurl")),
            "author": field_or_null(&list_info, "nickname"),
        },
    }))
}

pub fn get_user_list_detail(
    http: &dyn SdkHttp,
    link: &str,
    page: u32,
    retry_num: u32,
) -> Result<Value, String> {
    if retry_num > 3 {
        return Err("link try max num".to_string());
    }
    let mut link = link.to_string();
    if link.contains('#') {
        link = hash_re().replace(&link, "").to_string();
    }
    if link.contains("global_collection_id") && link.contains("chain") {
        let gid = global_collection_re()
            .replace(&link, "$1")
            .to_string();
        let chain = chain_re().replace(&link, "$1").to_string();
        return get_list_detail_by_gcid_chain(http, &gid, &chain);
    }
    if link.contains("chain=") {
        let chain = chain_re().replace(&link, "$1").to_string();
        return get_user_list_detail3(http, &chain, page);
    }
    if link.contains("gcid_") {
        if let Some(m) = gcid_re().find(&link) {
            let gcid = m.as_str().to_string();
            if let Some(gid) = decode_gcid(http, &gcid)? {
                return get_user_list_detail2(http, &gid);
            }
        }
    }
    if link.contains(".html") {
        if link.contains("zlist.html") {
            link = zlist_re()
                .replace(&link, "https://m3ws.kugou.com/zlist/list")
                .to_string();
            if link.contains("pagesize") {
                link = link.replacen("pagesize=30", &format!("pagesize={LIST_DETAIL_LIMIT}"), 1);
                link = link.replacen("page=1", &format!("page={page}"), 1);
            } else {
                link.push_str(&format!("&pagesize={LIST_DETAIL_LIMIT}&page={page}"));
            }
        } else if !link.contains("song.html") {
            let chain = html_code_re().replace(&link, "$1").to_string();
            return get_user_list_detail3(http, &chain, page);
        }
    }
    if link.contains("global_collection_id") {
        let gid = global_collection_re().replace(&link, "$1").to_string();
        return get_user_list_detail2(http, &gid);
    }

    let headers = json!({
        "User-Agent": "Mozilla/5.0 (iPhone; CPU iPhone OS 9_1 like Mac OS X) AppleWebKit/601.1.46 (KHTML, like Gecko) Version/9.0 Mobile/13B143 Safari/601.1",
        "Referer": link,
    });
    let response = http.fetch(&link, &json!({"headers": headers}))?;
    if response.status_code > 400 {
        return get_user_list_detail(http, &link, page, retry_num + 1);
    }
    let location = response.url;
    let link_base = link.split('?').next().unwrap_or("");
    let loc_base = location.split('?').next().unwrap_or("");
    if loc_base != link_base {
        if location.contains("global_collection_id") && location.contains("chain") {
            let gid = global_collection_re()
                .replace(&location, "$1")
                .to_string();
            let chain = chain_re().replace(&location, "$1").to_string();
            return get_list_detail_by_gcid_chain(http, &gid, &chain);
        }
        if location.contains("chain=") {
            let chain = chain_re().replace(&location, "$1").to_string();
            return get_user_list_detail3(http, &chain, page);
        }
        if location.contains("gcid_") {
            if let Some(m) = gcid_re().find(&location) {
                let gcid = m.as_str().to_string();
                if let Some(gid) = decode_gcid(http, &gcid)? {
                    return get_user_list_detail2(http, &gid);
                }
            }
        }
        if location.contains(".html") {
            if location.contains("zlist.html") {
                let mut new_link = zlist_re()
                    .replace(&location, "https://m3ws.kugou.com/zlist/list")
                    .to_string();
                if new_link.contains("pagesize") {
                    new_link = new_link
                        .replacen("pagesize=30", &format!("pagesize={LIST_DETAIL_LIMIT}"), 1);
                    new_link = new_link.replacen("page=1", &format!("page={page}"), 1);
                } else {
                    new_link.push_str(&format!("&pagesize={LIST_DETAIL_LIMIT}&page={page}"));
                }
                return get_user_list_detail(http, &new_link, page, retry_num + 1);
            }
            let chain = html_code_re().replace(&location, "$1").to_string();
            return get_user_list_detail3(http, &chain, page);
        }
        if location.contains("global_collection_id") {
            let gid = global_collection_re().replace(&location, "$1").to_string();
            return get_user_list_detail2(http, &gid);
        }
    }
    if let Value::String(ref text) = response.body {
        let gid = global_json_re().replace(text, "$1").to_string();
        return get_user_list_detail2(http, &gid);
    }
    let errcode_zero = matches!(
        response.body.get("errcode"),
        Some(Value::Number(n)) if n.as_f64() == Some(0.0)
    );
    if !errcode_zero {
        return get_user_list_detail(http, &link, page, retry_num + 1);
    }
    get_user_list_detail_by_link(http, &response.body, &link)
}

pub fn get_list_detail(http: &dyn SdkHttp, id: &str, page: u32) -> Result<Value, String> {
    let mut id = id.to_string();
    if id.contains("special/single/") {
        if let Some(caps) = list_detail_link_re().captures(&id) {
            if let Some(m) = caps.get(1) {
                id = m.as_str().to_string();
            }
        }
    } else if Regex::new(r"https?:").unwrap().is_match(&id) {
        let normalized = http_prefix_re().replace(&id, "http").to_string();
        return get_user_list_detail(http, &normalized, page, 0);
    } else if !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()) {
        return get_user_list_detail_by_code(http, &id);
    } else if id.starts_with("id_") {
        id = id.replacen("id_", "", 1);
    }
    get_list_detail_by_special_id(http, &id, page, 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::http_client::HttpResponse;
    use crate::utils::music_sdk::tests::{ok_response, MockHttp};
    use serde_json::Map;

    fn response_with_url(body: Value, url: &str, status: u16) -> Result<HttpResponse, String> {
        Ok(HttpResponse {
            headers: Map::new(),
            body,
            status_code: status,
            status_message: "OK".to_string(),
            url: url.to_string(),
            ok: (200..300).contains(&status),
        })
    }

    fn audio_item(audio_id: &str, hash: &str) -> Value {
        json!({
            "audio_info": {
                "audio_id": audio_id,
                "hash": hash,
                "timelength": "200000",
                "filesize": "1024",
                "hash_320": "h320",
                "filesize_320": "2048",
                "hash_flac": "hflac",
                "filesize_flac": "0",
                "hash_high": "hhigh",
                "filesize_high": "4096",
            },
            "author_name": "A &amp; B",
            "songname": "歌 &amp; 曲",
            "album_info": {"album_name": "专辑", "album_id": 7},
        })
    }

    #[test]
    fn signature_vectors_match_original_infsign_and_params() {
        // Node 运行原版 infSign（Date.now=1700000000000，CDN 分支）得到：
        assert_eq!(
            handle_signature("12345", 1, 100),
            "80788b0e40e49a45944a7c08884c491e"
        );
        // 固定 params 与 Node 原版 signatureParams 一致。
        let params = "specialid=0&need_sort=1&module=CloudMusic&clientver=11409&pagesize=100&global_collection_id=g1&userid=0&page=1&type=1&area_code=1&appid=1005";
        assert_eq!(
            signature_params(params, "android", ""),
            "4d4eef9fd237d9dbeab658d7f3dce7ae"
        );
    }

    #[test]
    fn filter_helpers_tags_recommend_list_and_detail_url() {
        let body = json!({
            "status": 1,
            "data": {
                "hotTag": {
                    "status": 1,
                    "data": {
                        "a": {"special_id": 1, "special_name": "热一"},
                        "b": {"special_id": "2", "special_name": "热二"},
                    }
                },
                "tagids": {
                    "主题": {"data": [{"parent_id": 0, "pname": "全部", "id": 5, "name": "流行"}]},
                    "心情": {"data": []},
                }
            }
        });
        let hot = filter_info_hot_tag(body.pointer("/data/hotTag").unwrap());
        assert_eq!(hot.len(), 2);
        assert_eq!(hot[0]["id"], 1);
        assert_eq!(hot[1]["name"], "热二");
        let tags = filter_tag_info(body.pointer("/data/tagids").unwrap());
        assert_eq!(tags[0]["name"], "主题");
        assert_eq!(tags[0]["list"][0]["parent_name"], "全部");
        assert_eq!(tags[0]["list"][0]["source"], "kg");
        assert_eq!(tags[1]["name"], "心情");

        let raw = json!([{
            "specialid": 99,
            "nickname": "作者",
            "specialname": "歌单",
            "publish_time": 1700000000000i64,
            "img": "",
            "imgurl": "http://img",
            "songcount": 12,
            "grade": 3,
            "intro": "desc",
            "total_play_count": 0,
            "play_count": 12345,
        }]);
        let list = filter_list(&raw);
        assert_eq!(list[0]["id"], "id_99");
        assert_eq!(list[0]["play_count"], "1.2万");
        assert_eq!(list[0]["img"], "http://img");
        assert_eq!(list[0]["time"], "2023-11-15");
        assert_eq!(list[0]["source"], "kg");

        assert_eq!(get_info_url(Some("5")).contains("c=5"), true);
        assert_eq!(get_info_url(Some("")).ends_with("is_smarty=1&"), true);
        assert!(get_song_list_url("6", None, 2).contains("t=6&c=&p=2"));
        assert_eq!(
            get_song_list_detail_url("88"),
            "http://www2.kugou.kugou.com/yueku/v9/special/single/88-5-9999.html"
        );
        assert_eq!(
            get_detail_page_url(&json!("id_123")),
            "https://www.kugou.com/yy/special/single/123.html"
        );
        assert_eq!(
            get_detail_page_url(&json!("https://x.test/a")),
            "https://x.test/a"
        );
    }

    #[test]
    fn create_http_strict_retry_and_envelopes() {
        let http = MockHttp::new(vec![
            ok_response(json!({"errcode": "0", "data": {"a": 1}})),
            ok_response(json!({"errcode": 0, "data": {"a": 2}})),
        ]);
        let result = create_http(
            http.as_ref(),
            "http://x.test",
            &json!({"method": "GET", "cache": "no-store"}),
            0,
        )
        .unwrap();
        assert_eq!(result["a"], 2);
        assert_eq!(http.requests().len(), 2);
        assert_eq!(http.requests()[0].1["cache"], "default");

        let http = MockHttp::new(vec![
            ok_response(json!({"error_code": 0, "info": [{"x": 1}]})),
        ]);
        let result = create_http(http.as_ref(), "http://x.test", &json!({}), 0).unwrap();
        assert_eq!(result["info"][0]["x"], 1);

        let http = MockHttp::new(vec![
            ok_response(json!({"error_code": 0, "info": {"k": "v"}})),
        ]);
        let result = create_http(http.as_ref(), "http://x.test", &json!({}), 0).unwrap();
        assert_eq!(result["k"], "v");
    }

    #[test]
    fn filter_data_and_data2_qualities() {
        let old = filter_data(&[json!({
            "filesize": 100,
            "filesize_320": 0,
            "filesize_ape": 300,
            "filesize_flac": 400,
            "hash": "h1",
            "hash_ape": "hape",
            "hash_flac": "hflac",
            "singername": "S",
            "songname": "N",
            "album_name": "AL",
            "album_id": "1",
            "audio_id": "a1",
            "duration": 61000,
        })]);
        assert_eq!(old[0]["interval"], "01:01");
        assert_eq!(old[0]["types"].as_array().unwrap().len(), 3);
        assert_eq!(old[0]["types"][0]["type"], "128k");
        assert_eq!(old[0]["types"][1]["type"], "ape");
        assert_eq!(old[0]["types"][2]["type"], "flac");
        assert!(old[0].get("otherSource").is_none());

        let raw = json!([
            null,
            audio_item("a1", "h1"),
            audio_item("a1", "h2"),
            audio_item("a2", "h3"),
        ]);
        let list = filter_data2(raw.as_array().unwrap());
        assert_eq!(list.len(), 2);
        assert_eq!(list[0]["singer"], "A & B");
        assert_eq!(list[0]["interval"], "03:20");
        assert_eq!(list[0]["albumId"], 7);
        assert_eq!(list[0]["types"].as_array().unwrap().len(), 3);
        assert_eq!(list[0]["types"][0]["type"], "128k");
        assert_eq!(list[0]["types"][1]["type"], "320k");
        assert_eq!(list[0]["types"][2]["type"], "flac24bit");
        assert_eq!(list[0]["otherSource"], Value::Null);
    }

    #[test]
    fn song_list_tags_and_list_info_retry() {
        let http = MockHttp::bodies(vec![
            json!({"status": 0}),
            json!({"status": 1, "special_db": [{"specialid": 1, "specialname": "S"}]}),
        ]);
        let list = get_song_list(http.as_ref(), "5", Some(""), 1, 0).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(http.requests().len(), 2);

        let http = MockHttp::bodies(vec![
            json!({"status": 0}),
            json!({"status": 1, "data": {"params": {"pagesize": 30, "p": 1, "total": 9}}}),
        ]);
        let info = get_list_info(http.as_ref(), Some("5"), 0).unwrap();
        assert_eq!(info["limit"], 30);
        assert_eq!(info["page"], 1);
        assert_eq!(info["total"], 9);
        assert_eq!(info["source"], "kg");

        let http = MockHttp::bodies(vec![
            json!({"status": 0}),
            json!({"status": 1, "data": {
                "hotTag": {"status": 1, "data": {}},
                "tagids": {"A": {"data": []}}
            }}),
        ]);
        let tags = get_tags(http.as_ref(), 0).unwrap();
        assert_eq!(tags["tags"][0]["name"], "A");
        assert_eq!(http.requests().len(), 2);
    }

    #[test]
    fn get_list_merges_recommend_and_caches_tag_info() {
        let http = MockHttp::bodies(vec![
            json!({"status": 1, "special_db": [{"specialid": 1, "specialname": "列表"}]}),
            json!({"status": 1, "data": {"special_list": [{"specialid": 2, "specialname": "推荐"}]}}),
            json!({"status": 1, "special_db": [{"specialid": 3, "specialname": "列表2"}]}),
            json!({"status": 1, "data": {"params": {"pagesize": 30, "p": 1, "total": 100}}}),
            json!({"status": 1, "special_db": [{"specialid": 4, "specialname": "列表3"}]}),
        ]);
        let result = get_list(http.as_ref(), "5", None, 1).unwrap();
        // 原版初始 currentTagInfo.id 为 undefined，与 tagId undefined 相同，命中 undefined info。
        assert_eq!(result["list"].as_array().unwrap().len(), 2);
        assert_eq!(result["list"][0]["name"], "推荐");
        assert_eq!(result.get("total"), None);
        assert_eq!(http.requests().len(), 2);
        let result = get_list(http.as_ref(), "5", Some("tag-77"), 1).unwrap();
        assert_eq!(result["list"][0]["name"], "列表2");
        assert_eq!(result["total"], 100);
        assert_eq!(http.requests().len(), 4);

        // 再用同一 tag：只请求列表，info 走缓存。
        let result = get_list(http.as_ref(), "5", Some("tag-77"), 1).unwrap();
        assert_eq!(result["list"][0]["name"], "列表3");
        assert_eq!(result["total"], 100);
        assert_eq!(http.requests().len(), 5);
    }

    #[test]
    fn special_detail_parses_html_info_and_retries() {
        let html = r#"<div class="pc_specail_text pc_singer_tab_content" id="specailIntroduceWrap">简介 &amp; 说明</div>
<script>global = {
  name: "我的歌单",
  pic: "http://pic",
  other: "x"
};
global.data = [{"hash":"h1"}];</script>"#;
        let http = MockHttp::bodies(vec![
            json!("no data"),
            json!(html),
            json!({"error_code": 0, "data": [[{
                "audio_info": {
                    "audio_id": "a1", "hash": "h1", "timelength": "120000",
                    "filesize": "100", "filesize_320": "0", "filesize_flac": "0", "filesize_high": "0"
                },
                "author_name": "S", "songname": "N",
                "album_info": {"album_name": "AL", "album_id": 1}
            }]]}),
        ]);
        let result = get_list_detail_by_special_id(http.as_ref(), "88", 1, 0).unwrap();
        assert_eq!(result["info"]["name"], "我的歌单");
        assert_eq!(result["info"]["img"], "http://pic");
        assert_eq!(result["info"]["desc"], "简介 & 说明");
        assert_eq!(result["total"], 1);
        assert_eq!(http.requests().len(), 3);
        assert!(http.requests()[0].0.contains("/special/single/88-5-9999.html"));

        let http = MockHttp::bodies(vec![json!({"status": 0}); 3]);
        assert_eq!(
            get_list_detail_by_special_id(http.as_ref(), "88", 1, 0).unwrap_err(),
            "try max num"
        );
    }

    #[test]
    fn code_detail_and_type2_special_fallback() {
        let http = MockHttp::bodies(vec![
            json!({"errcode": 0, "data": {
                "info": {"type": 2, "id": "88", "name": "n", "username": "u", "count": 1, "img": "http://i", "img_size": "http://i/{size}.jpg"},
                "list": [{"hash": "h1"}]
            }}),
            json!(r#"global = {
  name: "子歌单",
  pic: "http://s/240.jpg"
};
global.data = [{"hash":"h1"}];"#),
            json!({"error_code": 0, "data": [[{
                "audio_info": {"audio_id": "a1", "hash": "h1", "timelength": "1000", "filesize": "10"},
                "author_name": "S", "songname": "N", "album_info": {"album_name": "A", "album_id": 1}
            }]]}),
        ]);
        let result = get_user_list_detail_by_code(http.as_ref(), "123").unwrap();
        assert_eq!(result["info"]["name"], "子歌单");
        assert_eq!(result["info"]["img"], "http://s/240.jpg");
        assert_eq!(result["limit"], 10000);
        assert_eq!(http.requests().len(), 3);
    }

    #[test]
    fn gcid_chain_and_global_collection_flows() {
        let params = "srcappid=2919&clientver=20000&clienttime=1789566751657&mid=1789566751657&uuid=1789566751657&dfid=-&listid=15&type=0&pagesize=50&global_collection_id=g1&page=1&share_type=collect&appid=1058&chain=c1";
        let expected_sig = signature_params(params, "web", "");
        let http = MockHttp::new(vec![
            ok_response(json!({"errcode": 0, "data": {
                "info": [{"count": "51", "name": "链歌单", "pic": "http://p/{size}", "intro": "d", "list_create_username": "u"}],
                "list": {"info": [{"hash": "h1"}]}
            }})),
            ok_response(json!({"errcode": 0, "data": {
                "info": [{"count": 0}],
                "list": {"info": [{"hash": "h2"}]}
            }})),
            ok_response(json!({"error_code": 0, "data": [[{
                "audio_info": {"audio_id": "a1", "hash": "h3", "timelength": "2000", "filesize": "10"},
                "author_name": "S", "songname": "N", "album_info": {"album_name": "A", "album_id": 1}
            }]]})),
        ]);
        let result = get_list_detail_by_gcid_chain(http.as_ref(), "g1", "c1").unwrap();
        // 第二页是两个 hash 拼在同一音乐详情 POST 的 data 中。
        assert!(http.requests()[0].0.contains(&format!("signature={expected_sig}")));
        assert!(http.requests()[1].0.contains("page=2"));
        let body = &http.requests()[2].1["body"];
        assert_eq!(body["data"].as_array().unwrap().len(), 2);
        assert_eq!(result["info"]["img"], "http://p/240");
        assert_eq!(result["info"]["desc"], "d");
        assert_eq!(result["total"], "51");
    }

    #[test]
    fn global_collection_detail_and_short_id_length() {
        let http = MockHttp::bodies(vec![
            json!({"errcode": 0, "data": {
                "specialname": "收藏", "imgurl": "http://i/{size}", "intro": "d",
                "nickname": "u", "playcount": 10001, "songcount": 1
            }}),
            json!({"errcode": 0, "data": {"info": [{"hash": "h1"}]}}),
            json!({"error_code": 0, "data": [[{
                "audio_info": {"audio_id": "a1", "hash": "h1", "timelength": "2000", "filesize": "10"},
                "author_name": "S", "songname": "N", "album_info": {"album_name": "A", "album_id": 1}
            }]]}),
        ]);
        let result = get_user_list_detail2(http.as_ref(), "g1").unwrap();
        assert_eq!(result["info"]["play_count"], "1万");
        assert_eq!(result["info"]["img"], "http://i/240");
        assert_eq!(result["total"], 1);

        let long_id = "a".repeat(1001);
        assert_eq!(
            get_user_list_detail2(http.as_ref(), &long_id).unwrap_err(),
            "get list error"
        );
    }

    #[test]
    fn chain_html_cache_and_pc_chain_bug_compatible() {
        let share_html = r#"<script>var phpParam = {"specialname":"链名","imgurl":"http://i/{size}","nickname":"作者"};</script>"#;
        let pc_html = r#"<script>var dataFromSmarty = [{"hash":"h1"}];</script>"#;
        let http = MockHttp::bodies(vec![
            json!(share_html),
            json!(pc_html),
            json!({"error_code": 0, "data": [[{
                "audio_info": {"audio_id": "a1", "hash": "h1", "timelength": "2000", "filesize": "10"},
                "author_name": "S", "songname": "N", "album_info": {"album_name": "A", "album_id": 1}
            }]]}),
        ]);
        let result = get_user_list_detail5(http.as_ref(), "chain-x").unwrap();
        assert_eq!(result["info"]["name"], "链名");
        assert_eq!(result["info"]["img"], "http://i/240");
        assert_eq!(result["total"], 1);
        // 缓存已写入 chain（原版 bug），再次请求 share 页直接命中。
        let cached = get_list_info_by_chain(http.as_ref(), "chain-x").unwrap();
        assert_eq!(cached[0]["hash"], "h1");
    }

    #[test]
    fn user_list_detail_by_link_pages_and_replaces_url() {
        let link = "https://m3ws.kugou.com/zlist/list?id=1&pagesize=30&page=1";
        let http = MockHttp::bodies(vec![
            json!({"error_code": 0, "data": {"list": {"info": [{"hash": "h1"}]}}}),
            json!({"error_code": 0, "data": {"list": {"info": [{"hash": "h2"}]}}}),
            json!({"error_code": 0, "data": [[{
                "audio_info": {"audio_id": "a1", "hash": "h1", "timelength": "2000", "filesize": "10"},
                "author_name": "S", "songname": "N", "album_info": {"album_name": "A", "album_id": 1}
            }]]}),
        ]);
        let info = json!({"0": {"count": 95, "name": "长列表", "pic": "http://p/{size}", "list_create_username": "u"}});
        let result = get_user_list_detail_by_link(http.as_ref(), &info, link).unwrap();
        assert_eq!(result["page"], 2);
        assert_eq!(http.requests()[0].0, "https://m3ws.kugou.com/zlist/list?id=1&pagesize=90&page=1");
        assert_eq!(http.requests()[1].0, "https://m3ws.kugou.com/zlist/list?id=1&pagesize=5&page=2");
        assert_eq!(result["total"], 1);
    }

    #[test]
    fn list_detail_dispatch_handles_html_redirect_and_err() {
        // special/single URL → 直接解析 special id
        let html = r#"<script>global = {
  name: "N",
  pic: "P"
};
global.data = [{"hash":"h1"}];</script>"#;
        let http = MockHttp::bodies(vec![
            json!(html),
            json!({"error_code": 0, "data": [[{
                "audio_info": {"audio_id": "a1", "hash": "h1", "timelength": "2000", "filesize": "10"},
                "author_name": "S", "songname": "N", "album_info": {"album_name": "A", "album_id": 1}
            }]]}),
        ]);
        let result = get_list_detail(
            http.as_ref(),
            "https://www.kugou.com/yy/special/single/88.html",
            1,
        )
        .unwrap();
        assert_eq!(result["info"]["name"], "N");
        assert!(http.requests()[0].0.contains("single/88-5-9999.html"));

        // 短链 302 到带 global_collection_id 的链接 → 走 info_v2
        let http = MockHttp::new(vec![
            response_with_url(json!({}), "https://x.test/landing?global_collection_id=g9&x=1", 200),
            ok_response(json!({"errcode": 0, "data": {
                "specialname": "跳转", "imgurl": "http://i/{size}", "intro": "d",
                "nickname": "u", "playcount": 10, "songcount": 0
            }})),
            ok_response(json!({"error_code": 0, "data": []})),
        ]);
        let result = get_list_detail(http.as_ref(), "https://x.test/short", 1).unwrap();
        assert_eq!(result["info"]["name"], "跳转");
        assert_eq!(result["info"]["play_count"], "10");
        assert_eq!(http.requests()[1].0.contains("global_specialid=g9"), true);

        // 字符串 body 提取 global_collection_id
        let http = MockHttp::new(vec![
            response_with_url(json!("{\"data\":{\"global_collection_id\":\"g10\"}}"), "https://x.test/short", 200),
        ]);
        // 响应 URL 与请求一致，直接走 body 字符串分支，随后会继续请求 info_v2；只验证发出的目标 URL。
        let err = get_list_detail(http.as_ref(), "https://x.test/short", 1).unwrap_err();
        assert_eq!(err, "try max num");
        assert!(http.requests()[1].0.contains("global_specialid=g10"));
    }
}