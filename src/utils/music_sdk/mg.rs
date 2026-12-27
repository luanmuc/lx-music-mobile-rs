//! 对应原 `src/utils/musicSdk/mg/musicSearch.js`：咪咕搜索、签名与嵌套结果解析。

use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Map, Value};

use crate::core::http_request::encode_uri_component;
use crate::core::music::sdk_utils::format_singer_name;
use crate::utils::js::{js_string, js_truthy};
use crate::utils::music_sdk::{
    all_page_value, format_play_time, js_parse_int, size_formate, template_string, truthy, to_md5,
    SdkHttp, MG_DEFAULT_LIMIT,
};

const DEVICE_ID: &str = "963B7AA0D21511ED807EE5846EC87D20";
const SIGNATURE_MD5: &str = "6cdc72a439cef99a3418d2a78aa28c73";

/// 原版 `createSignature(time, str)`：返回 `(sign, deviceId)`。
pub fn create_signature(time: &str, query: &str) -> (String, String) {
    let sign = to_md5(&format!(
        "{query}{SIGNATURE_MD5}yyapp2d16148780a1dcc7408e06336b98cfd50{DEVICE_ID}{time}"
    ));
    (sign, DEVICE_ID.to_string())
}

fn now_millis_string() -> String {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis().to_string())
        .unwrap_or_else(|_| "0".to_string())
}

fn push_quality(
    types: &mut Vec<Value>,
    types_map: &mut Map<String, Value>,
    quality: &str,
    size: String,
) {
    types.push(json!({ "type": quality, "size": size }));
    let mut entry = Map::new();
    entry.insert("size".to_string(), json!(size));
    types_map.insert(quality.to_string(), Value::Object(entry));
}

fn format_size_value(audio_format: &Value) -> String {
    let chosen = match audio_format.get("asize") {
        Some(v) if !v.is_null() => Some(v),
        _ => audio_format.get("isize"),
    };
    size_formate(chosen)
}

/// 原版 `filterData(rawData)`：入参是二维数组（按搜索分组包裹的结果）。
pub fn filter_data(raw_data: &Value) -> Vec<Value> {
    let mut list = Vec::new();
    let mut ids: HashSet<String> = HashSet::new();
    let Some(groups) = raw_data.as_array() else {
        return list;
    };
    for group in groups {
        let Some(items) = group.as_array() else {
            continue;
        };
        for data in items {
            let song_id = data.get("songId");
            let copyright_id = data.get("copyrightId");
            if !song_id.map(js_truthy).unwrap_or(false)
                || !copyright_id.map(js_truthy).unwrap_or(false)
            {
                continue;
            }
            let id_key = serde_json::to_string(copyright_id.unwrap()).unwrap_or_default();
            if ids.contains(&id_key) {
                continue;
            }
            ids.insert(id_key);

            let mut types: Vec<Value> = Vec::new();
            let mut types_map = Map::new();
            if let Some(formats) = data.get("audioFormats").and_then(Value::as_array) {
                for audio_format in formats {
                    let format_type = audio_format.get("formatType").and_then(Value::as_str);
                    let quality = match format_type {
                        Some("PQ") => "128k",
                        Some("HQ") => "320k",
                        Some("SQ") => "flac",
                        Some("ZQ24") => "flac24bit",
                        _ => continue,
                    };
                    let size = format_size_value(audio_format);
                    push_quality(&mut types, &mut types_map, quality, size);
                }
            }

            let mut img_value: Option<Value> = None;
            for key in ["img3", "img2", "img1"] {
                if let Some(v) = data.get(key) {
                    if js_truthy(v) {
                        img_value = Some(v.clone());
                        break;
                    }
                }
            }
            let img = match img_value {
                None => Value::Null,
                Some(v) => {
                    let text = match &v {
                        Value::String(s) => s.clone(),
                        other => js_string(Some(other)),
                    };
                    if text.contains("http:") || text.contains("https:") {
                        v
                    } else {
                        Value::String(format!("http://d.musicapp.migu.cn{text}"))
                    }
                }
            };

            list.push(json!({
                "singer": format_singer_name(data.get("singerList"), "name", "、"),
                "name": data.get("name").cloned().unwrap_or(Value::Null),
                "albumName": data.get("album").cloned().unwrap_or(Value::Null),
                "albumId": data.get("albumId").cloned().unwrap_or(Value::Null),
                "songmid": data.get("songId").cloned().unwrap_or(Value::Null),
                "copyrightId": data.get("copyrightId").cloned().unwrap_or(Value::Null),
                "source": "mg",
                "interval": format_play_time(data.get("duration")),
                "img": img,
                "lrc": null,
                "lrcUrl": data.get("lrcUrl").cloned().unwrap_or(Value::Null),
                "mrcUrl": data.get("mrcurl").cloned().unwrap_or(Value::Null),
                "trcUrl": data.get("trcUrl").cloned().unwrap_or(Value::Null),
                "types": types,
                "_types": types_map,
                "typeUrl": {},
            }));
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
    let limit = limit.unwrap_or(MG_DEFAULT_LIMIT);
    let time = now_millis_string();
    let (sign, device_id) = create_signature(&time, query);
    let url = format!(
        "https://jadeite.migu.cn/music_search/v3/search/searchAll?isCorrect=0&isCopyright=1&searchSwitch=%7B%22song%22%3A1%2C%22album%22%3A0%2C%22singer%22%3A0%2C%22tagSong%22%3A1%2C%22mvSong%22%3A0%2C%22bestShow%22%3A1%2C%22songlist%22%3A0%2C%22lyricSong%22%3A0%7D&pageSize={}&text={}&pageNo={}&sort=0&sid=USS",
        limit,
        encode_uri_component(query),
        page
    );
    let headers = json!({
        "uiVersion": "A_music_3.6.1",
        "deviceId": device_id,
        "timestamp": time,
        "sign": sign,
        "channel": "0146921",
        "User-Agent": "Mozilla/5.0 (Linux; U; Android 11.0.0; zh-cn; MI 11 Build/OPR1.170623.032) AppleWebKit/534.30 (KHTML, like Gecko) Version/4.0 Mobile Safari/534.30",
    });
    let response = http.fetch(&url, &json!({ "headers": headers }))?;
    let result = response.body;
    if !truthy(Some(&result)) {
        return Err("搜索失败".to_string());
    }
    if result.get("code").and_then(Value::as_str) != Some("000000") {
        // 原版 `new Error(result ? result.info : '搜索失败')`：result 为真值时 message 为 info
        // （缺失 undefined 对应空 message），只有 result 本身为假值才用“搜索失败”。
        let info = match result.get("info") {
            None => String::new(),
            Some(v) => template_string(Some(v)),
        };
        return Err(info);
    }
    let empty_song_result = json!({ "resultList": [], "totalCount": 0 });
    let song_result = match result.get("songResultData") {
        Some(v) if js_truthy(v) => v.clone(),
        _ => empty_song_result,
    };
    let result_list = song_result
        .get("resultList")
        .cloned()
        .unwrap_or_else(|| json!([]));
    let list = filter_data(&result_list);
    let total = js_parse_int(song_result.get("totalCount"));
    let total_value = total.map(|n| json!(n)).unwrap_or(Value::Null);
    Ok(json!({
        "list": list,
        "allPage": all_page_value(total, limit),
        "limit": limit,
        "total": total_value,
        "source": "mg",
    }))
}
