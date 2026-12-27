//! 对应原 `src/utils/musicSdk/kg/musicSearch.js`。

use std::collections::HashSet;
use serde_json::{json, Map, Value};

use crate::core::http_request::encode_uri_component;
use crate::core::music::sdk_utils::{decode_name, format_singer_name};
use crate::utils::music_sdk::{
    all_page_of, format_play_time, size_formate, strict_ne_zero, template_string, truthy,
    SdkHttp, KG_DEFAULT_LIMIT,
};

fn filter_data(raw_data: &Value) -> Value {
    let mut types: Vec<Value> = Vec::new();
    let mut types_map = Map::new();
    let mut push_quality = |quality: &str, size: String, hash: Value| {
        let hash_for_entry = hash.clone();
        types.push(json!({ "type": quality, "size": size, "hash": hash }));
        let mut entry = Map::new();
        entry.insert("size".to_string(), json!(size));
        entry.insert("hash".to_string(), hash_for_entry);
        types_map.insert(quality.to_string(), Value::Object(entry));
    };
    if strict_ne_zero(raw_data.get("FileSize")) {
        let size = size_formate(raw_data.get("FileSize"));
        push_quality(
            "128k",
            size,
            raw_data.get("FileHash").cloned().unwrap_or(Value::Null),
        );
    }
    if strict_ne_zero(raw_data.get("HQFileSize")) {
        let size = size_formate(raw_data.get("HQFileSize"));
        push_quality(
            "320k",
            size,
            raw_data.get("HQFileHash").cloned().unwrap_or(Value::Null),
        );
    }
    if strict_ne_zero(raw_data.get("SQFileSize")) {
        let size = size_formate(raw_data.get("SQFileSize"));
        push_quality(
            "flac",
            size,
            raw_data.get("SQFileHash").cloned().unwrap_or(Value::Null),
        );
    }
    if strict_ne_zero(raw_data.get("ResFileSize")) {
        let size = size_formate(raw_data.get("ResFileSize"));
        push_quality(
            "flac24bit",
            size,
            raw_data.get("ResFileHash").cloned().unwrap_or(Value::Null),
        );
    }

    let singer_raw = format_singer_name(raw_data.get("Singers"), "name", "、");
    let singer = decode_name(Some(&singer_raw));
    let ori_name = match raw_data.get("OriSongName") {
        None => "undefined".to_string(),
        Some(Value::Null) => "null".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => crate::utils::js::js_string(Some(other)),
    };
    let suffix = match raw_data.get("Suffix") {
        Some(v) if truthy(Some(v)) => format!(" {}", template_string(Some(v))),
        _ => String::new(),
    };
    let name = decode_name(Some(&format!("{ori_name}{suffix}")));
    let album_name = decode_name(raw_data.get("AlbumName").and_then(Value::as_str));

    json!({
        "singer": singer,
        "name": name,
        "albumName": album_name,
        "albumId": raw_data.get("AlbumID").cloned().unwrap_or(Value::Null),
        "songmid": raw_data.get("Audioid").cloned().unwrap_or(Value::Null),
        "source": "kg",
        "interval": format_play_time(raw_data.get("Duration")),
        "_interval": raw_data.get("Duration").cloned().unwrap_or(Value::Null),
        "img": null,
        "lrc": null,
        "otherSource": null,
        "hash": raw_data.get("FileHash").cloned().unwrap_or(Value::Null),
        "types": types,
        "_types": types_map,
        "typeUrl": {},
    })
}

fn concat_key(item: &Value) -> String {
    let audio_id = match item.get("Audioid") {
        None => "undefined".to_string(),
        Some(Value::Null) => "null".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => crate::utils::js::js_string(Some(other)),
    };
    let file_hash = match item.get("FileHash") {
        None => "undefined".to_string(),
        Some(Value::Null) => "null".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => crate::utils::js::js_string(Some(other)),
    };
    format!("{audio_id}{file_hash}")
}

/// 对应 `handleResult(rawData)`：按 `Audioid + FileHash` 去重，并把 `Grp` 子项一并展开。
pub fn handle_result(raw_data: Option<&Value>) -> Vec<Value> {
    let mut ids: HashSet<String> = HashSet::new();
    let mut list: Vec<Value> = Vec::new();
    let Some(raw_list) = raw_data.and_then(Value::as_array) else {
        return list;
    };
    for item in raw_list {
        let key = concat_key(item);
        if ids.contains(&key) {
            continue;
        }
        ids.insert(key);
        list.push(filter_data(item));
        if let Some(children) = item.get("Grp").and_then(Value::as_array) {
            for child in children {
                let child_key = concat_key(child);
                if ids.contains(&child_key) {
                    continue;
                }
                ids.insert(child_key);
                list.push(filter_data(child));
            }
        }
    }
    list
}

pub fn search(
    http: &dyn SdkHttp,
    query: &str,
    page: u32,
    limit: Option<u32>,
) -> Result<Value, String> {
    let limit = limit.unwrap_or(KG_DEFAULT_LIMIT);
    let mut retry_num = 0u32;
    loop {
        retry_num += 1;
        if retry_num > 3 {
            return Err("try max num".to_string());
        }
        let url = format!(
            "https://songsearch.kugou.com/song_search_v2?keyword={}&page={}&pagesize={}&userid=0&clientver=&platform=WebFilter&filter=2&iscorrection=1&privilege_filter=0&area_code=1",
            encode_uri_component(query),
            page,
            limit
        );
        let response = http.fetch(&url, &json!({}))?;
        let result = response.body;
        if !truthy(Some(&result)) {
            continue;
        }
        let error_code_is_zero = matches!(
            result.get("error_code"),
            Some(Value::Number(n)) if n.as_f64() == Some(0.0)
        );
        if !error_code_is_zero {
            continue;
        }
        let lists = result.pointer("/data/lists");
        match lists {
            Some(v) if v.is_array() => {}
            _ => {
                return Err(
                    "Cannot read properties of undefined (reading 'forEach')".to_string(),
                );
            }
        }
        let list = handle_result(lists);
        let total_value = result.pointer("/data/total").cloned().unwrap_or(Value::Null);
        return Ok(json!({
            "list": list,
            "allPage": all_page_of(result.pointer("/data/total"), limit),
            "limit": limit,
            "total": total_value,
            "source": "kg",
        }));
    }
}
