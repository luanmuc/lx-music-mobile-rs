//! 对应原 `src/utils/musicSdk/kw/musicSearch.js`、`kw/util.js#formatSinger`。

use std::sync::OnceLock;

use regex::Regex;
use serde_json::{json, Map, Value};

use crate::core::http_request::encode_uri_component;
use crate::core::music::sdk_utils::decode_name;
use crate::utils::music_sdk::{
    all_page_value, format_play_time, js_parse_int, truthy, SdkHttp, KW_DEFAULT_LIMIT,
};

fn m_info_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"level:(\w+),bitrate:(\d+),format:(\w+),size:([\w.]+)").unwrap())
}

fn format_singer(raw: &str) -> String {
    raw.replace('&', "、")
}

/// 对应 `handleResult(rawData)`：返回 None 表示原版 `list == null` 触发重试（N_MINFO 为空）。
pub fn handle_result(raw_data: Option<&Value>) -> Option<Vec<Value>> {
    let mut result = Vec::new();
    let Some(raw_data) = raw_data else {
        return Some(result);
    };
    if !truthy(Some(raw_data)) {
        return Some(result);
    }
    let Some(raw_list) = raw_data.as_array() else {
        return Some(result);
    };
    for info in raw_list {
        let Some(musicrid) = info.get("MUSICRID").and_then(Value::as_str) else {
            // typeof info.MUSICRID !== 'string'：跳过缺 id 的条目，保留其余结果。
            continue;
        };
        let song_id = musicrid.replacen("MUSIC_", "", 1);
        let n_minfo = info.get("N_MINFO");
        if !n_minfo.map(|v| truthy(Some(v))).unwrap_or(false) {
            return None;
        }
        let n_minfo = n_minfo.and_then(Value::as_str).unwrap_or("");
        let mut types: Vec<Value> = Vec::new();
        let mut types_map = Map::new();
        for entry in n_minfo.split(';') {
            let Some(caps) = m_info_regex().captures(entry) else {
                continue;
            };
            let bitrate = caps.get(2).map(|m| m.as_str()).unwrap_or("");
            let size = caps.get(4).map(|m| m.as_str()).unwrap_or("");
            let (quality, key) = match bitrate {
                "4000" => ("flac24bit", "flac24bit"),
                "2000" => ("flac", "flac"),
                "320" => ("320k", "320k"),
                "128" => ("128k", "128k"),
                _ => continue,
            };
            types.push(json!({ "type": quality, "size": size }));
            types_map.insert(
                key.to_string(),
                json!({ "size": size.to_uppercase() }),
            );
        }
        types.reverse();

        let duration = js_parse_int(info.get("DURATION"));
        let interval = if let Some(seconds) = duration {
            format_play_time(Some(&json!(seconds)))
        } else {
            format_play_time(Some(&json!(0)))
        };
        let singer = format_singer(&decode_name(info.get("ARTIST").and_then(Value::as_str)));
        let album_id = decode_name(info.get("ALBUMID").and_then(Value::as_str));
        let album_name = match info.get("ALBUM") {
            Some(v) if truthy(Some(v)) => decode_name(v.as_str()),
            _ => String::new(),
        };
        let name = decode_name(info.get("SONGNAME").and_then(Value::as_str));
        result.push(json!({
            "name": name,
            "singer": singer,
            "source": "kw",
            "songmid": song_id,
            "albumId": album_id,
            "interval": interval,
            "albumName": album_name,
            "lrc": null,
            "img": null,
            "otherSource": null,
            "types": types,
            "_types": types_map,
            "typeUrl": {},
        }));
    }
    Some(result)
}

pub fn search(
    http: &dyn SdkHttp,
    query: &str,
    page: u32,
    limit: Option<u32>,
) -> Result<Value, String> {
    let limit = limit.unwrap_or(KW_DEFAULT_LIMIT);
    let mut retry_num = 0u32;
    loop {
        if retry_num > 2 {
            return Err("try max num".to_string());
        }
        let url = format!(
            "http://search.kuwo.cn/r.s?client=kt&all={}&pn={}&rn={}&uid=794762570&ver=kwplayer_ar_9.2.2.1&vipver=1&show_copyright_off=1&newver=1&ft=music&cluster=0&strategy=2012&encoding=utf8&rformat=json&vermerge=1&mobi=1&issubtitle=1",
            encode_uri_component(query),
            page as i64 - 1,
            limit
        );
        let response = http.fetch(&url, &json!({}))?;
        let result = response.body;
        if !truthy(Some(&result)) {
            retry_num += 1;
            continue;
        }
        let total_is_zero_string = result.get("TOTAL").and_then(Value::as_str) == Some("0");
        let show_is_zero_string = result.get("SHOW").and_then(Value::as_str) == Some("0");
        if !total_is_zero_string && show_is_zero_string {
            retry_num += 1;
            continue;
        }
        let Some(list) = handle_result(result.get("abslist")) else {
            retry_num += 1;
            continue;
        };
        let total = js_parse_int(result.get("TOTAL"));
        let total_value = total.map(|n| json!(n)).unwrap_or(Value::Null);
        return Ok(json!({
            "list": list,
            "allPage": all_page_value(total, limit),
            "total": total_value,
            "limit": limit,
            "source": "kw",
        }));
    }
}
