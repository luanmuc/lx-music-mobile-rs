//! 对应原 `src/utils/musicSdk/au/utils.js`：Audius 公共请求、曲目/歌单过滤与格式转换。

use std::collections::HashSet;

use serde_json::{json, Value};

use crate::core::http_request::encode_uri_component;
use crate::utils::common::format_play_count;
use crate::utils::js::{js_truthy, value_to_number};
use crate::utils::music_sdk::{format_play_time, template_string, SdkHttp};

pub const AUDIUS_API: &str = "https://api.audius.co/v1";
pub const APP_NAME: &str = "LxSource";
pub const MAX_LIMIT: u32 = 100;
pub const SONG_PAGE_LIMIT: u32 = 30;

pub const GENRES: [(&str, &str); 12] = [
    ("电子", "Electronic"),
    ("嘻哈", "Hip-Hop/Rap"),
    ("流行", "Pop"),
    ("摇滚", "Rock"),
    ("另类", "Alternative"),
    ("R&B/灵魂", "R&B/Soul"),
    ("Lo-Fi", "Lo-Fi"),
    ("House", "House"),
    ("Techno", "Techno"),
    ("Drum & Bass", "Drum & Bass"),
    ("Dubstep", "Dubstep"),
    ("Trap", "Trap"),
];

pub fn get_artwork(artwork: Option<&Value>) -> Value {
    let Some(artwork) = artwork else {
        return Value::Null;
    };
    if !js_truthy(artwork) {
        return Value::Null;
    }
    for key in [
        "480x480",
        "_480x480",
        "150x150",
        "_150x150",
        "1000x1000",
        "_1000x1000",
    ] {
        if let Some(v) = artwork.get(key) {
            if js_truthy(v) {
                return v.clone();
            }
        }
    }
    Value::Null
}

fn param_string(value: &Value) -> Option<String> {
    match value {
        Value::Null => None,
        Value::String(s) => {
            if s.is_empty() {
                None
            } else {
                Some(s.clone())
            }
        }
        Value::Number(_) | Value::Bool(_) => Some(template_string(Some(value))),
        _ => Some(template_string(Some(value))),
    }
}

pub fn build_url(path: &str, params: &[(&str, Value)]) -> String {
    let mut parts: Vec<String> = Vec::new();
    parts.push(format!("app_name={APP_NAME}"));
    for (key, value) in params {
        if let Some(text) = param_string(value) {
            parts.push(format!("{key}={}", encode_uri_component(&text)));
        }
    }
    format!("{AUDIUS_API}{path}?{}", parts.join("&"))
}

/// 对应 `fetchAudius(path, params = {}, retryNum = 0)`：失败（含网络/HTTP/响应错误）最多重试 3 次。
pub fn fetch_audius(
    http: &dyn SdkHttp,
    path: &str,
    params: &[(&str, Value)],
    retry_num: i64,
) -> Result<Value, String> {
    let url = build_url(path, params);
    let options = json!({
        "method": "get",
        "headers": { "User-Agent": "LX-Music-Mobile" },
    });
    let result = (|| -> Result<Value, String> {
        let response = http.fetch(&url, &options)?;
        if response.status_code != 200 {
            return Err(format!("Audius HTTP {}", response.status_code));
        }
        let body = &response.body;
        let has_error = body.get("error").map(js_truthy).unwrap_or(false);
        let has_data = body.get("data").map(js_truthy).unwrap_or(false);
        if !js_truthy(body) || (has_error && !has_data) {
            return Err("Audius response error".to_string());
        }
        Ok(body.get("data").cloned().unwrap_or(Value::Null))
    })();
    match result {
        Ok(data) => Ok(data),
        Err(err) => {
            if retry_num >= 2 {
                Err(err)
            } else {
                fetch_audius(http, path, params, retry_num + 1)
            }
        }
    }
}

fn value_set_key(value: &Value) -> String {
    match value {
        Value::String(s) => format!("s:{s}"),
        Value::Number(n) => format!("n:{}", n.as_f64().unwrap_or(f64::NAN)),
        Value::Bool(b) => format!("b:{b}"),
        Value::Null => "null".to_string(),
        other => format!("o:{other}"),
    }
}

fn truthy_or_empty(value: Option<&Value>) -> Value {
    match value {
        Some(v) if js_truthy(v) => v.clone(),
        _ => Value::String(String::new()),
    }
}

pub fn filter_track(track: &Value) -> Option<Value> {
    let id = track.get("id")?;
    if !js_truthy(id) {
        return None;
    }
    if track.get("is_streamable") != Some(&Value::Bool(true)) {
        return None;
    }
    let user_name = match track.get("user") {
        Some(user) if js_truthy(user) => truthy_or_empty(user.get("name")),
        _ => Value::String(String::new()),
    };
    let mut duration = value_to_number(track.get("duration"));
    if duration == 0.0 || duration.is_nan() {
        duration = 0.0;
    }
    let interval = format_play_time(Some(&json!(duration)));
    Some(json!({
        "songmid": id.clone(),
        "name": truthy_or_empty(track.get("title")),
        "singer": user_name,
        "source": "au",
        "albumId": "",
        "albumName": "",
        "interval": interval,
        "lrc": null,
        "img": get_artwork(track.get("artwork")),
        "otherSource": null,
        "types": [{"type": "128k", "size": null}, {"type": "320k", "size": null}],
        "_types": {"128k": {"size": null}, "320k": {"size": null}},
        "typeUrl": {},
    }))
}

pub fn filter_tracks(raw_list: Option<&Value>) -> Vec<Value> {
    let mut list = Vec::new();
    let mut ids: HashSet<String> = HashSet::new();
    let Some(items) = raw_list.and_then(Value::as_array) else {
        return list;
    };
    for track in items {
        if !track.is_object() {
            continue;
        }
        let Some(id) = track.get("id") else {
            continue;
        };
        if !js_truthy(id) {
            continue;
        }
        let key = value_set_key(id);
        if ids.contains(&key) {
            continue;
        }
        let Some(item) = filter_track(track) else {
            continue;
        };
        ids.insert(key);
        list.push(item);
    }
    list
}

pub fn filter_playlist(playlist: &Value) -> Option<Value> {
    let id = playlist.get("id")?;
    if !js_truthy(id) {
        return None;
    }
    let name = playlist.get("playlist_name")?;
    if !js_truthy(name) {
        return None;
    }
    for key in ["is_album", "is_delete", "is_private", "is_stream_gated"] {
        if playlist.get(key) == Some(&Value::Bool(true)) {
            return None;
        }
    }
    let play_count_num = value_to_number(playlist.get("total_play_count"));
    let play_count = format_play_count(if play_count_num.is_nan() || play_count_num == 0.0 {
        0.0
    } else {
        play_count_num
    });
    let mut total = value_to_number(playlist.get("track_count"));
    if total == 0.0 || total.is_nan() {
        total = 0.0;
    }
    let total_value = if total.fract() == 0.0 {
        json!(total as i64)
    } else {
        json!(total)
    };
    let author = match playlist.get("user") {
        Some(user) if js_truthy(user) => truthy_or_empty(user.get("name")),
        _ => Value::String(String::new()),
    };
    Some(json!({
        "play_count": play_count,
        "id": id.clone(),
        "author": author,
        "name": name.clone(),
        "total": total_value,
        "img": get_artwork(playlist.get("artwork")),
        "desc": truthy_or_empty(playlist.get("description")),
        "source": "au",
    }))
}

pub fn filter_playlists(raw_list: Option<&Value>) -> Vec<Value> {
    let mut list = Vec::new();
    let mut ids: HashSet<String> = HashSet::new();
    let Some(items) = raw_list.and_then(Value::as_array) else {
        return list;
    };
    for playlist in items {
        if !playlist.is_object() {
            continue;
        }
        let Some(id) = playlist.get("id") else {
            continue;
        };
        if !js_truthy(id) {
            continue;
        }
        let key = value_set_key(id);
        if ids.contains(&key) {
            continue;
        }
        let Some(item) = filter_playlist(playlist) else {
            continue;
        };
        ids.insert(key);
        list.push(item);
    }
    list
}

pub fn to_playlist_info(playlist: Option<&Value>) -> Value {
    let Some(playlist) = playlist.filter(|v| js_truthy(v)) else {
        return json!({"name": "", "img": null, "desc": "", "author": "", "play_count": "0"});
    };
    let name = truthy_or_empty(playlist.get("playlist_name"));
    let desc = truthy_or_empty(playlist.get("description"));
    let author = match playlist.get("user") {
        Some(user) if js_truthy(user) => truthy_or_empty(user.get("name")),
        _ => Value::String(String::new()),
    };
    let count = value_to_number(playlist.get("total_play_count"));
    let play_count = format_play_count(if count.is_nan() || count == 0.0 { 0.0 } else { count });
    json!({
        "name": name,
        "img": get_artwork(playlist.get("artwork")),
        "desc": desc,
        "author": author,
        "play_count": play_count,
    })
}