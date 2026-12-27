//! 对应原 `src/utils/musicSdk/{kg,tx,wy,mg}/musicInfo.js`：
//! 歌曲详情查询与旧音乐信息结构归一化（含酷狗/咪咕 100 条分片、去重、档位与封面字段）。

use std::collections::HashSet;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use regex::Regex;
use serde_json::{json, Map, Value};

use crate::core::music::sdk_utils::{decode_name, format_singer_name};
use crate::utils::common::format_play_time as format_time_value;
use crate::utils::js::{js_string, js_truthy};
use crate::utils::music_sdk::{
    create_http_fetch_kg, create_http_fetch_mg, format_play_time, js_parse_int, loose_eq,
    loose_eq_zero, size_formate, strict_ne_zero, template_string, truthy, wy, SdkHttp,
};

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn value_key(value: Option<&Value>) -> String {
    serde_json::to_string(value.unwrap_or(&Value::Null)).unwrap_or_default()
}

fn size_from_js_parse_int(value: Option<&Value>) -> String {
    match js_parse_int(value) {
        Some(n) => crate::utils::common::size_formate(n as f64),
        None => crate::utils::common::size_formate(f64::NAN),
    }
}

// ---------------------------------------------------------------------------
// 酷狗
// ---------------------------------------------------------------------------

pub fn kg_filter_music_info_list(raw_list: &[Value]) -> Vec<Value> {
    let mut ids: HashSet<String> = HashSet::new();
    let mut list = Vec::new();
    for item in raw_list {
        if !js_truthy(item) {
            continue;
        }
        let audio_info = item.get("audio_info");
        let audio_id_key = value_key(audio_info.and_then(|v| v.get("audio_id")));
        if ids.contains(&audio_id_key) {
            continue;
        }
        ids.insert(audio_id_key);

        let mut types: Vec<Value> = Vec::new();
        let mut types_map = Map::new();
        let quality_specs = [
            ("128k", "filesize", "hash"),
            ("320k", "filesize_320", "hash_320"),
            ("flac", "filesize_flac", "hash_flac"),
            ("flac24bit", "filesize_high", "hash_high"),
        ];
        for (quality, size_key, hash_key) in quality_specs {
            let raw_size = audio_info.and_then(|v| v.get(size_key));
            if matches!(raw_size, Some(Value::String(s)) if s == "0") {
                continue;
            }
            let size = size_from_js_parse_int(raw_size);
            let hash = audio_info
                .and_then(|v| v.get(hash_key))
                .cloned()
                .unwrap_or(Value::Null);
            types.push(json!({ "type": quality, "size": size, "hash": hash }));
            let mut entry = Map::new();
            entry.insert("size".to_string(), json!(size));
            entry.insert("hash".to_string(), hash);
            types_map.insert(quality.to_string(), Value::Object(entry));
        }

        let timelength = js_parse_int(audio_info.and_then(|v| v.get("timelength")));
        let interval = format_time_value(
            timelength
                .map(|n| n as f64 / 1000.0)
                .unwrap_or(f64::NAN),
        );
        let singer = decode_name(item.get("author_name").and_then(Value::as_str));
        let name = decode_name(item.get("songname").and_then(Value::as_str));
        let album_info = item.get("album_info");
        let album_name = decode_name(
            album_info
                .and_then(|v| v.get("album_name"))
                .and_then(Value::as_str),
        );
        let album_id = album_info
            .and_then(|v| v.get("album_id"))
            .cloned()
            .unwrap_or(Value::Null);
        let songmid = audio_info
            .and_then(|v| v.get("audio_id"))
            .cloned()
            .unwrap_or(Value::Null);
        let hash = audio_info
            .and_then(|v| v.get("hash"))
            .cloned()
            .unwrap_or(Value::Null);

        list.push(json!({
            "singer": singer,
            "name": name,
            "albumName": album_name,
            "albumId": album_id,
            "songmid": songmid,
            "source": "kg",
            "interval": interval,
            "img": null,
            "lrc": null,
            "hash": hash,
            "otherSource": null,
            "types": types,
            "_types": types_map,
            "typeUrl": {},
        }));
    }
    list
}

/// 原 `createGetMusicInfosTask` + `getMusicInfos`：每 100 条一任务并发，按原顺序扁平化结果。
fn kg_get_music_infos_raw(http: &dyn SdkHttp, hashs: &[Value]) -> Result<Vec<Value>, String> {
    if hashs.is_empty() {
        return Ok(Vec::new());
    }
    let tasks: Vec<Vec<Value>> = hashs.chunks(100).map(|chunk| chunk.to_vec()).collect();
    let url = "http://gateway.kugou.com/v3/album_audio/audio";
    let headers = json!({
        "KG-THash": "13a3164",
        "KG-RC": "1",
        "KG-Fake": "0",
        "KG-RF": "00869891",
        "User-Agent": "Android712-AndroidPhone-11451-376-0-FeeCacheUpdate-wifi",
        "x-router": "kmr.service.kugou.com",
    });
    let mut all = Vec::new();
    for task_data in tasks {
        let body = json!({
            "data": task_data,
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
            "fields": "album_info,author_name,audio_info,ori_audio_name,base,songname,classification",
        });
        let options = json!({
            "method": "post",
            "body": body,
            "headers": headers,
        });
        let fetched = create_http_fetch_kg(http, url, &options)?;
        let entries = fetched
            .as_array()
            .ok_or_else(|| "data.map is not a function".to_string())?;
        for entry in entries {
            if let Some(first) = entry.as_array().and_then(|arr| arr.first()) {
                all.push(first.clone());
            } else {
                all.push(Value::Null);
            }
        }
    }
    Ok(all)
}

pub fn kg_get_music_infos(http: &dyn SdkHttp, hashs: &[Value]) -> Result<Vec<Value>, String> {
    let raw = kg_get_music_infos_raw(http, hashs)?;
    Ok(kg_filter_music_info_list(&raw))
}

pub fn kg_get_music_info_raw(
    http: &dyn SdkHttp,
    hash: &str,
) -> Result<Option<Value>, String> {
    let raw = kg_get_music_infos_raw(http, &[json!({ "hash": hash })])?;
    Ok(raw.into_iter().next())
}

pub fn kg_get_music_info(http: &dyn SdkHttp, hash: &str) -> Result<Option<Value>, String> {
    let list = kg_get_music_infos(http, &[json!({ "hash": hash })])?;
    Ok(list.into_iter().next())
}

// ---------------------------------------------------------------------------
// QQ 音乐
// ---------------------------------------------------------------------------

fn tx_get_singer(singers: Option<&Value>) -> String {
    let Some(items) = singers.and_then(Value::as_array) else {
        return String::new();
    };
    let arr: Vec<String> = items
        .iter()
        .map(|singer| match singer.get("name") {
            Some(Value::Null) | None => String::new(),
            Some(Value::String(s)) => s.clone(),
            Some(other) => js_string(Some(other)),
        })
        .collect();
    arr.join("、")
}

fn push_tx_quality(
    types: &mut Vec<Value>,
    types_map: &mut Map<String, Value>,
    file: &Value,
    quality: &str,
    key: &str,
    loose: bool,
) {
    let raw = file.get(key);
    let exists = if loose {
        !loose_eq_zero(raw)
    } else {
        strict_ne_zero(raw)
    };
    if !exists {
        return;
    }
    let size = size_formate(raw);
    types.push(json!({ "type": quality, "size": size }));
    let mut entry = Map::new();
    entry.insert("size".to_string(), json!(size));
    types_map.insert(quality.to_string(), Value::Object(entry));
}

pub fn tx_get_music_info(http: &dyn SdkHttp, songmid: &str) -> Result<Option<Value>, String> {
    let body = json!({
        "comm": {
            "ct": "19",
            "cv": "1859",
            "uin": "0",
        },
        "req": {
            "module": "music.pf_song_detail_svr",
            "method": "get_song_detail_yqq",
            "param": {
                "song_type": 0,
                "song_mid": songmid,
            },
        },
    });
    let options = json!({
        "method": "post",
        "headers": {
            "User-Agent": "Mozilla/5.0 (compatible; MSIE 9.0; Windows NT 6.1; WOW64; Trident/5.0)",
        },
        "body": body,
    });
    let response = http.fetch("https://u.y.qq.com/cgi-bin/musicu.fcg", &options)?;
    let body = &response.body;
    if !loose_eq(body.get("code"), &json!(0))
        || !loose_eq(body.pointer("/req/code"), &json!(0))
    {
        return Err("获取歌曲信息失败".to_string());
    }
    let item = body
        .pointer("/req/data/track_info")
        .ok_or_else(|| "Cannot read properties of undefined (reading 'track_info')".to_string())?;
    let media_mid = item.pointer("/file/media_mid");
    if !media_mid.map(|v| truthy(Some(v))).unwrap_or(false) {
        return Ok(None);
    }
    let file = item
        .get("file")
        .ok_or_else(|| "Cannot read properties of undefined (reading 'file')".to_string())?;
    let mut types = Vec::new();
    let mut types_map = Map::new();
    push_tx_quality(&mut types, &mut types_map, file, "128k", "size_128mp3", true);
    push_tx_quality(&mut types, &mut types_map, file, "320k", "size_320mp3", false);
    push_tx_quality(&mut types, &mut types_map, file, "flac", "size_flac", false);
    push_tx_quality(&mut types, &mut types_map, file, "flac24bit", "size_hires", false);

    let album = item.get("album").filter(|v| truthy(Some(v)));
    let (album_name, album_id) = match album {
        Some(album) => (
            album.get("name").cloned().unwrap_or(Value::Null),
            album.get("mid").cloned(),
        ),
        None => (Value::String(String::new()), Some(Value::String(String::new()))),
    };
    let album_id_text = template_string(album_id.as_ref());
    let singer = tx_get_singer(item.get("singer"));
    let singer_items = item.get("singer").and_then(Value::as_array);
    let img = if album_id_text.is_empty() || album_id_text == "空" {
        let singer_mid = match singer_items {
            Some(arr) if !arr.is_empty() => template_string(arr[0].get("mid")),
            _ => String::new(),
        };
        if singer_mid.is_empty() {
            String::new()
        } else {
            format!("https://y.gtimg.cn/music/photo_new/T001R500x500M000{singer_mid}.jpg")
        }
    } else {
        format!("https://y.gtimg.cn/music/photo_new/T002R500x500M000{album_id_text}.jpg")
    };
    let album_mid = match album.and_then(|a| a.get("mid")) {
        Some(v) if !v.is_null() => v.clone(),
        _ => Value::String(String::new()),
    };

    Ok(Some(json!({
        "singer": singer,
        "name": item.get("title").cloned().unwrap_or(Value::Null),
        "albumName": album_name,
        "albumId": album_id.unwrap_or(Value::Null),
        "source": "tx",
        "interval": format_play_time(item.get("interval")),
        "songId": item.get("id").cloned().unwrap_or(Value::Null),
        "albumMid": album_mid,
        "strMediaMid": media_mid.cloned().unwrap_or(Value::Null),
        "songmid": item.get("mid").cloned().unwrap_or(Value::Null),
        "img": img,
        "types": types,
        "_types": types_map,
        "typeUrl": {},
    })))
}

// ---------------------------------------------------------------------------
// 网易云音乐
// ---------------------------------------------------------------------------

pub fn wy_get_music_info(http: &dyn SdkHttp, songmid: &str) -> Result<Value, String> {
    let body = json!({
        "c": format!("[{{\"id\":{songmid}}}]"),
        "ids": format!("[{songmid}]"),
    });
    let options = json!({
        "method": "post",
        "headers": {
            "User-Agent": "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/60.0.3112.90 Safari/537.36",
            "Referer": format!("https://music.163.com/song?id={songmid}"),
            "origin": "https://music.163.com",
        },
        "form": Value::Object(wy::weapi(&body)),
    });
    let response = http.fetch("https://music.163.com/weapi/v3/song/detail", &options)?;
    let body = &response.body;
    let code_is_200 = matches!(body.get("code"), Some(Value::Number(n)) if n.as_f64() == Some(200.0));
    let songs = body.get("songs").and_then(Value::as_array);
    if !code_is_200 || songs.map(|s| s.is_empty()).unwrap_or(true) {
        return Err("获取歌曲信息失败".to_string());
    }
    Ok(songs.and_then(|s| s.first()).cloned().unwrap_or(Value::Null))
}

// ---------------------------------------------------------------------------
// 咪咕音乐
// ---------------------------------------------------------------------------

fn mg_formats_to_qualities(formats: Option<&Value>) -> (Vec<Value>, Map<String, Value>) {
    let mut types = Vec::new();
    let mut types_map = Map::new();
    let Some(items) = formats.and_then(Value::as_array) else {
        return (types, types_map);
    };
    for format in items {
        let quality = match format.get("formatType").and_then(Value::as_str) {
            Some("PQ") => "128k",
            Some("HQ") => "320k",
            Some("SQ") => "flac",
            Some("ZQ") => "flac24bit",
            _ => continue,
        };
        let raw_size = match format.get("size") {
            Some(v) if !v.is_null() => format.get("size"),
            _ => format.get("androidSize"),
        };
        let size = size_formate(raw_size);
        types.push(json!({ "type": quality, "size": size }));
        let mut entry = Map::new();
        entry.insert("size".to_string(), json!(size));
        types_map.insert(quality.to_string(), Value::Object(entry));
    }
    (types, types_map)
}

fn mg_interval_from_length(length: Option<&Value>) -> Option<Value> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(\d\d:\d\d)$").unwrap());
    let text = template_string(length);
    let caps = re.captures(&text)?;
    caps.get(1).map(|m| Value::String(m.as_str().to_string()))
}

pub fn mg_filter_music_info_list(raw_list: &[Value]) -> Vec<Value> {
    let mut ids: HashSet<String> = HashSet::new();
    let mut list = Vec::new();
    for item in raw_list {
        let song_id = item.get("songId");
        if !song_id.map(|v| js_truthy(v)).unwrap_or(false) {
            continue;
        }
        let key = value_key(song_id);
        if ids.contains(&key) {
            continue;
        }
        ids.insert(key);
        let (types, types_map) = mg_formats_to_qualities(item.get("newRateFormats"));
        let img = item
            .get("albumImgs")
            .and_then(Value::as_array)
            .and_then(|arr| if arr.is_empty() { None } else { Some(&arr[0]) })
            .map(|first| first.get("img").cloned().unwrap_or(Value::Null))
            .unwrap_or(Value::Null);
        list.push(json!({
            "singer": format_singer_name(item.get("artists"), "name", "、"),
            "name": item.get("songName").cloned().unwrap_or(Value::Null),
            "albumName": item.get("album").cloned().unwrap_or(Value::Null),
            "albumId": item.get("albumId").cloned().unwrap_or(Value::Null),
            "songmid": song_id.cloned().unwrap_or(Value::Null),
            "copyrightId": item.get("copyrightId").cloned().unwrap_or(Value::Null),
            "source": "mg",
            "interval": mg_interval_from_length(item.get("length")),
            "img": img,
            "lrc": null,
            "lrcUrl": item.get("lrcUrl").cloned().unwrap_or(Value::Null),
            "mrcUrl": item.get("mrcUrl").cloned().unwrap_or(Value::Null),
            "trcUrl": item.get("trcUrl").cloned().unwrap_or(Value::Null),
            "otherSource": null,
            "types": types,
            "_types": types_map,
            "typeUrl": {},
        }));
    }
    list
}

pub fn mg_filter_music_info_list_v5(raw_list: &[Value]) -> Vec<Value> {
    let mut ids: HashSet<String> = HashSet::new();
    let mut list = Vec::new();
    for item in raw_list {
        let song_id = item.get("songId");
        if !song_id.map(|v| js_truthy(v)).unwrap_or(false) {
            continue;
        }
        let key = value_key(song_id);
        if ids.contains(&key) {
            continue;
        }
        ids.insert(key);
        let (types, types_map) = mg_formats_to_qualities(item.get("audioFormats"));
        let img = ["img3", "img2", "img1"]
            .iter()
            .find_map(|key| item.get(*key).filter(|v| js_truthy(v)).cloned())
            .unwrap_or(Value::Null);
        list.push(json!({
            "singer": format_singer_name(item.get("singerList"), "name", "、"),
            "name": item.get("songName").cloned().unwrap_or(Value::Null),
            "albumName": item.get("album").cloned().unwrap_or(Value::Null),
            "albumId": item.get("albumId").cloned().unwrap_or(Value::Null),
            "songmid": song_id.cloned().unwrap_or(Value::Null),
            "copyrightId": item.get("copyrightId").cloned().unwrap_or(Value::Null),
            "source": "mg",
            "interval": format_play_time(item.get("duration")),
            "img": img,
            "lrc": null,
            "lrcUrl": item.get("lrcUrl").cloned().unwrap_or(Value::Null),
            "mrcUrl": item.get("mrcUrl").cloned().unwrap_or(Value::Null),
            "trcUrl": item.get("trcUrl").cloned().unwrap_or(Value::Null),
            "otherSource": null,
            "types": types,
            "_types": types_map,
            "typeUrl": {},
        }));
    }
    list
}

fn join_ids(ids: &[Value]) -> String {
    ids.iter()
        .map(|v| match v {
            Value::Null => String::new(),
            Value::String(s) => s.clone(),
            other => js_string(Some(other)),
        })
        .collect::<Vec<_>>()
        .join("|")
}

pub fn mg_get_music_infos(http: &dyn SdkHttp, ids: &[Value]) -> Result<Vec<Value>, String> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let url = "https://c.musicapp.migu.cn/MIGUM2.0/v1.0/content/resourceinfo.do?resourceType=2";
    let mut raw = Vec::new();
    for chunk in ids.chunks(100) {
        let options = json!({
            "method": "post",
            "form": { "resourceId": join_ids(chunk) },
        });
        let fetched = create_http_fetch_mg(http, url, &options)?;
        let resource = fetched
            .get("resource")
            .and_then(Value::as_array)
            .ok_or_else(|| "Cannot read properties of undefined (reading 'forEach')".to_string())?;
        raw.extend(resource.iter().cloned());
    }
    Ok(mg_filter_music_info_list(&raw))
}

pub fn mg_get_music_info(http: &dyn SdkHttp, copyright_id: &str) -> Result<Option<Value>, String> {
    let list = mg_get_music_infos(http, &[Value::String(copyright_id.to_string())])?;
    Ok(list.into_iter().next())
}