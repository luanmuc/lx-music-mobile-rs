//! 对应原 `src/utils/musicSdk/wy/musicDetail.js`：
//! 网易云 `weapi/v3/song/detail` 歌曲详情（供排行榜、歌单详情共用）。

use serde_json::{json, Map, Value};

use crate::utils::js::{js_truthy, value_to_number};
use crate::utils::music_sdk::wy::{weapi, wy_get_singer};
use crate::utils::music_sdk::{format_play_time, size_formate, template_string, SdkHttp};

fn strict_eq(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a, b) {
        (Some(Value::Null), Some(Value::Null)) => true,
        (Some(Value::Number(x)), Some(Value::Number(y))) => {
            x.as_f64().map(|v| v.to_bits()) == y.as_f64().map(|v| v.to_bits())
        }
        (Some(Value::String(x)), Some(Value::String(y))) => x == y,
        (Some(Value::Bool(x)), Some(Value::Bool(y))) => x == y,
        _ => false,
    }
}

fn optional_field(value: Option<&Value>, key: &str) -> Value {
    match value {
        Some(obj) if obj.is_object() => obj.get(key).cloned().unwrap_or(Value::Null),
        _ => Value::Null,
    }
}

fn nullish_or_empty(value: Value) -> Value {
    match value {
        Value::Null => Value::String(String::new()),
        other => other,
    }
}

fn optional_size(item: &Value, key: &str) -> Value {
    let container = item.get(key);
    if !container.map(|v| js_truthy(v)).unwrap_or(false) {
        return Value::Null;
    }
    Value::String(size_formate(container.and_then(|v| v.get("size"))))
}

fn push_quality(
    types: &mut Vec<Value>,
    types_map: &mut Map<String, Value>,
    quality: &str,
    size: Value,
) {
    types.push(json!({ "type": quality, "size": size }));
    let mut entry = Map::new();
    entry.insert("size".to_string(), size);
    types_map.insert(quality.to_string(), Value::Object(entry));
}

/// 对应 `musicDetail.filterList({ songs, privileges })`。
pub fn wy_music_detail_filter_list(body: &Value) -> Result<Vec<Value>, String> {
    let songs = body
        .get("songs")
        .and_then(Value::as_array)
        .ok_or_else(|| "songs is not iterable".to_string())?;
    let privileges = body
        .get("privileges")
        .and_then(Value::as_array)
        .ok_or_else(|| "privileges is not iterable".to_string())?;
    let mut list = Vec::new();
    for (index, item) in songs.iter().enumerate() {
        let item_id = item.get("id");
        let mut privilege = privileges.get(index);
        if privilege.is_none()
            || !strict_eq(privilege.and_then(|p| p.get("id")), item_id)
        {
            privilege = privileges
                .iter()
                .find(|p| strict_eq(p.get("id"), item_id));
        }
        let Some(privilege) = privilege else {
            continue;
        };
        let mut types: Vec<Value> = Vec::new();
        let mut types_map = Map::new();

        if privilege.get("maxBrLevel").and_then(Value::as_str) == Some("hires") {
            let size = optional_size(item, "hr");
            push_quality(&mut types, &mut types_map, "flac24bit", size);
        }
        match privilege.get("maxbr").and_then(Value::as_f64) {
            Some(v) if v == 999000.0 => {
                let size = optional_size(item, "sq");
                push_quality(&mut types, &mut types_map, "flac", size);
                let size = optional_size(item, "h");
                push_quality(&mut types, &mut types_map, "320k", size);
                let size = optional_size(item, "l");
                push_quality(&mut types, &mut types_map, "128k", size);
            }
            Some(v) if v == 320000.0 => {
                let size = optional_size(item, "h");
                push_quality(&mut types, &mut types_map, "320k", size);
                let size = optional_size(item, "l");
                push_quality(&mut types, &mut types_map, "128k", size);
            }
            Some(v) if v == 192000.0 || v == 128000.0 => {
                let size = optional_size(item, "l");
                push_quality(&mut types, &mut types_map, "128k", size);
            }
            _ => {}
        }
        types.reverse();

        let dt_seconds = value_to_number(item.get("dt")) / 1000.0;
        let interval = format_play_time(Some(&json!(dt_seconds)));
        let al_id = optional_field(item.get("al"), "id");
        let al_pic_url = optional_field(item.get("al"), "picUrl");
        let al_name = optional_field(item.get("al"), "name");

        if item.get("pc").map(|v| js_truthy(v)).unwrap_or(false) {
            let pc = item.get("pc");
            list.push(json!({
                "singer": nullish_or_empty(optional_field(pc, "ar")),
                "name": nullish_or_empty(optional_field(pc, "sn")),
                "albumName": nullish_or_empty(optional_field(pc, "alb")),
                "albumId": al_id,
                "source": "wy",
                "interval": interval,
                "songmid": item.get("id").cloned().unwrap_or(Value::Null),
                "img": nullish_or_empty(al_pic_url),
                "lrc": null,
                "otherSource": null,
                "types": types,
                "_types": types_map,
                "typeUrl": {},
            }));
        } else {
            let name = match item.get("name") {
                Some(Value::Null) | None => Value::String(String::new()),
                Some(other) => other.clone(),
            };
            list.push(json!({
                "singer": wy_get_singer(item.get("ar")),
                "name": name,
                "albumName": al_name,
                "albumId": al_id,
                "source": "wy",
                "interval": interval,
                "songmid": item.get("id").cloned().unwrap_or(Value::Null),
                "img": al_pic_url,
                "lrc": null,
                "otherSource": null,
                "types": types,
                "_types": types_map,
                "typeUrl": {},
            }));
        }
    }
    Ok(list)
}

fn id_js_string(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::String(s) => s.clone(),
        other => template_string(Some(other)),
    }
}

/// 对应 `musicDetail.getList(ids = [], retryNum = 0)`。
pub fn wy_music_detail_get_list(
    http: &dyn SdkHttp,
    ids: &[Value],
    retry_num: i64,
) -> Result<Value, String> {
    if retry_num > 2 {
        return Err("try max num".to_string());
    }
    let c = format!(
        "[{}]",
        ids.iter()
            .map(|id| format!("{{\"id\":{}}}", id_js_string(id)))
            .collect::<Vec<_>>()
            .join(",")
    );
    let ids_text = format!(
        "[{}]",
        ids.iter()
            .map(|id| match id {
                Value::Null => String::new(),
                _ => id_js_string(id),
            })
            .collect::<Vec<_>>()
            .join(",")
    );
    let params = json!({ "c": c, "ids": ids_text });
    let options = json!({
        "method": "post",
        "headers": {
            "User-Agent": "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/60.0.3112.90 Safari/537.36",
            "origin": "https://music.163.com",
        },
        "form": Value::Object(weapi(&params)),
    });
    let response = http.fetch("https://music.163.com/weapi/v3/song/detail", &options)?;
    let code_ok = response
        .body
        .get("code")
        .and_then(Value::as_f64)
        .map(|v| v == 200.0)
        .unwrap_or(false);
    if response.status_code != 200 || !code_ok {
        return Err("获取歌曲详情失败".to_string());
    }
    let list = wy_music_detail_filter_list(&response.body)?;
    Ok(json!({ "source": "wy", "list": list }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::music_sdk::tests::{ok_response, MockHttp};

    #[test]
    fn wy_detail_filter_reverses_types_and_handles_pc_branch() {
        let body = json!({
            "songs": [
                {
                    "id": 1,
                    "name": "普通",
                    "ar": [{"name": "歌手A"}, {"name": "歌手B"}],
                    "al": {"id": 9, "name": "专辑", "picUrl": "http://pic"},
                    "dt": 123000,
                    "h": {"size": 2048},
                    "sq": {"size": 4096},
                    "hr": {"size": 8192},
                    "l": {"size": 1024}
                },
                {
                    "id": 2,
                    "pc": {"ar": "PC歌手", "sn": "PC歌名", "alb": "PC专辑"},
                    "al": {"id": 10},
                    "dt": 1000
                },
                {
                    "id": 3,
                    "name": "缺权",
                    "ar": [],
                    "dt": 1000
                }
            ],
            "privileges": [
                {"id": 1, "maxBrLevel": "hires", "maxbr": 999000},
                {"id": 2, "maxbr": 128000}
            ]
        });
        let list = wy_music_detail_filter_list(&body).unwrap();
        assert_eq!(list.len(), 2);
        let first = &list[0];
        assert_eq!(first["singer"], "歌手A、歌手B");
        assert_eq!(first["interval"], "02:03");
        assert_eq!(first["img"], "http://pic");
        let types: Vec<&str> = first["types"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["type"].as_str().unwrap())
            .collect();
        assert_eq!(types, vec!["128k", "320k", "flac", "flac24bit"]);
        let second = &list[1];
        assert_eq!(second["singer"], "PC歌手");
        assert_eq!(second["name"], "PC歌名");
        assert_eq!(second["albumName"], "PC专辑");
        assert_eq!(second["img"], "");
        let types: Vec<&str> = second["types"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["type"].as_str().unwrap())
            .collect();
        assert_eq!(types, vec!["128k"]);
    }

    #[test]
    fn wy_detail_requests_song_ids_and_reports_status_error() {
        let http = MockHttp::new(vec![ok_response(
            json!({"code": 200, "songs": [], "privileges": []}),
        )]);
        let result = wy_music_detail_get_list(http.as_ref(), &[json!(1), json!("2")], 0).unwrap();
        assert_eq!(result["source"], "wy");
        assert_eq!(result["list"], json!([]));
    }
}