//! 对应 B27 `src/core/init/deeplink/**` 的 `lxmusic://` 深链解析与数据校验。
//! 这里只做纯 Rust 解析/校验；播放、歌单、搜索播放由主循环与 worker 落地。

use serde_json::{Map, Value};

use crate::core::music::sdk_utils::decode_name;
use crate::utils::js::js_string;
use crate::utils::music_info::to_new_music_info;

#[derive(Debug, Clone, PartialEq)]
pub enum DeepLinkAction {
    /// `lxmusic://player/<action>`；未知 action 按原版静默忽略返回 Noop。
    Noop,
    Player(String),
    /// `music/play` 已校验并转换为新 musicInfo。
    MusicPlay(Value),
    /// `music/searchPlay`：播放前跨源搜索。
    MusicSearchPlay {
        name: String,
        singer: String,
        album_name: String,
        interval: Option<String>,
        play_later: bool,
    },
    /// `songlist/play`。
    SonglistPlay {
        source: String,
        link: String,
        index: Option<i64>,
    },
    /// `ACTION_VIEW` 文件链接（file:// 或 content://），由 Android 薄层解析为本地路径后处理。
    File(String),
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(hi), Some(lo)) = (hi, lo) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn decode_uri_component(input: &str) -> String {
    percent_decode(input)
}

/// 供桌面桩解析 `file://` 路径（Android 由 Java 侧复制 content://）。
pub fn percent_decode_public(input: &str) -> String {
    percent_decode(input)
}

fn value_length_ok(value: &Value, max: usize) -> bool {
    js_string(Some(value)).encode_utf16().count() <= max
}

/// 对应原版 `dataVerify`：required / types / max / min 校验，并只保留规则中的键。
fn data_verify(rules: &[(&str, &[&str], bool, Option<usize>)], data: &Value) -> Result<Map<String, Value>, String> {
    let Some(obj) = data.as_object() else {
        return Err("data type no match".to_string());
    };
    let mut out = Map::new();
    for (key, types, required, max) in rules {
        let val = obj.get(*key);
        if *required && val.map(|v| v.is_null()).unwrap_or(true) {
            return Err(format!("{key} missing"));
        }
        if let Some(val) = val.filter(|v| !v.is_null()) {
            let type_ok = if types.is_empty() {
                true
            } else {
                types.iter().any(|t| match *t {
                    "string" => val.is_string(),
                    "number" => val.is_number(),
                    "boolean" => val.is_boolean(),
                    "object" => val.is_object() || val.is_array(),
                    _ => false,
                })
            };
            if !type_ok {
                return Err(format!("{key} type no match"));
            }
            if let Some(max) = max {
                if !value_length_ok(val, *max) {
                    return Err(format!("{key} max length no match"));
                }
            }
        }
        out.insert((*key).to_string(), val.cloned().unwrap_or(Value::Null));
    }
    Ok(out)
}

fn get_str<'a>(map: &'a Map<String, Value>, key: &str) -> &'a str {
    map.get(key).and_then(Value::as_str).unwrap_or("")
}

fn filter_info_by_play_music(data: &Value) -> Result<Value, String> {
    let Some(obj) = data.as_object() else {
        return Err("data type no match".to_string());
    };
    let source = obj.get("source").and_then(Value::as_str).unwrap_or("");
    let mut rules: Vec<(&str, &[&str], bool, Option<usize>)> = vec![
        ("name", &["string"], true, Some(200)),
        ("singer", &["string"], true, Some(200)),
        ("source", &["string"], true, None),
        ("songmid", &["string", "number"], true, Some(64)),
        ("img", &["string"], false, Some(1024)),
        ("albumId", &["string", "number"], false, Some(64)),
        ("interval", &["string"], false, Some(64)),
        ("albumName", &["string"], false, Some(64)),
        ("types", &["object"], true, None),
    ];
    match source {
        "kw" => {}
        "kg" => {
            rules.push(("_interval", &["number"], false, Some(64)));
            rules.push(("hash", &["string"], true, Some(64)));
        }
        "tx" => {
            rules.push(("strMediaMid", &["string"], true, Some(64)));
            rules.push(("albumMid", &["string"], false, Some(64)));
        }
        "wy" => {}
        "mg" => {
            rules.push(("copyrightId", &["string", "number"], true, Some(64)));
            rules.push(("lrcUrl", &["string"], false, Some(1024)));
            rules.push(("trcUrl", &["string"], false, Some(1024)));
            rules.push(("mrcUrl", &["string"], false, Some(1024)));
        }
        other => return Err(format!("Unknown source: {other}")),
    }
    let mut verified = Value::Object(data_verify(&rules, data)?);
    let types = verified
        .get("types")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if types.is_empty() {
        return Err("types type no match".to_string());
    }
    let qualities = ["128k", "320k", "flac", "flac24bit"];
    let mut filtered = Vec::new();
    for item in &types {
        let Some(type_name) = item.get("type").and_then(Value::as_str) else {
            return Err("type no match".to_string());
        };
        if !qualities.contains(&type_name) {
            continue;
        }
        let size = item.get("size").filter(|v| !v.is_null());
        if let Some(size) = size {
            if !size.is_string() {
                return Err(format!("{type_name} size type no match"));
            }
        }
        let hash = item.get("hash").filter(|v| !v.is_null());
        if source == "kg" && hash.map(|v| !v.is_string()).unwrap_or(true) {
            return Err(format!("{type_name} hash type no match"));
        }
        let mut entry = Map::new();
        entry.insert("type".to_string(), Value::String(type_name.to_string()));
        if let Some(size) = size {
            entry.insert("size".to_string(), size.clone());
        }
        if let Some(hash) = hash {
            entry.insert("hash".to_string(), hash.clone());
        }
        filtered.push(Value::Object(entry));
    }
    if filtered.is_empty() {
        return Err("quality no match".to_string());
    }
    if let Some(obj) = verified.as_object_mut() {
        obj.insert("types".to_string(), Value::Array(filtered));
    }

    // 原版 `handlePlayMusic`：decodeName 三个字段、otherSource=null、_types={type:{size}}、typeUrl={}，
    // 再 `toNewMusicInfo`。
    let mut info = verified.as_object().cloned().unwrap_or_default();
    info.insert(
        "singer".to_string(),
        Value::String(decode_name(Some(get_str(&verified.as_object().unwrap(), "singer")))),
    );
    info.insert(
        "name".to_string(),
        Value::String(decode_name(Some(get_str(&verified.as_object().unwrap(), "name")))),
    );
    info.insert(
        "albumName".to_string(),
        Value::String(decode_name(Some(get_str(&verified.as_object().unwrap(), "albumName")))),
    );
    info.insert("otherSource".to_string(), Value::Null);
    let mut types_map = Map::new();
    for item in info.get("types").and_then(Value::as_array).cloned().unwrap_or_default() {
        if let Some(type_name) = item.get("type").and_then(Value::as_str) {
            let mut size_obj = Map::new();
            if let Some(size) = item.get("size") {
                size_obj.insert("size".to_string(), size.clone());
            }
            types_map.insert(type_name.to_string(), Value::Object(size_obj));
        }
    }
    info.insert("_types".to_string(), Value::Object(types_map));
    info.insert("typeUrl".to_string(), Value::Object(Map::new()));
    Ok(to_new_music_info(&Value::Object(info)))
}

fn verify_search_play_info(info: &Value) -> Result<(String, String, String, Option<String>, bool), String> {
    let verified = data_verify(
        &[
            ("name", &["string"], true, Some(200)),
            ("singer", &["string"], false, Some(200)),
            ("albumName", &["string"], false, Some(64)),
            ("interval", &["string"], false, Some(64)),
            ("playLater", &["boolean"], false, None),
        ],
        info,
    )?;
    if !verified.get("name").map(|v| v.is_string()).unwrap_or(false)
        || get_str(&verified, "name").is_empty()
    {
        return Ok((String::new(), String::new(), String::new(), None, false));
    }
    let interval = verified
        .get("interval")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    Ok((
        get_str(&verified, "name").to_string(),
        get_str(&verified, "singer").to_string(),
        get_str(&verified, "albumName").to_string(),
        interval,
        verified.get("playLater").and_then(Value::as_bool).unwrap_or(false),
    ))
}

fn verify_songlist_info(data: &Value) -> Result<(String, String, Option<i64>), String> {
    let verified = data_verify(
        &[
            ("source", &["string"], false, None),
            ("id", &["string", "number"], false, Some(64)),
            ("url", &["string"], false, Some(500)),
            ("index", &["number"], false, Some(1_000_000)),
        ],
        data,
    )?;
    let source = get_str(&verified, "source").to_string();
    if !matches!(source.as_str(), "kw" | "kg" | "tx" | "wy" | "mg") {
        return Err("Source no match".to_string());
    }
    let id = verified
        .get("id")
        .filter(|v| !v.is_null())
        .map(|v| js_string(Some(v)))
        .filter(|s| !s.is_empty());
    let url = verified
        .get("url")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let Some(link) = id.or(url) else {
        return Err("id or url missing".to_string());
    };
    let index = verified
        .get("index")
        .and_then(Value::as_f64)
        .map(|v| v as i64);
    Ok((source, decode_uri_component(&link), index))
}

pub fn parse_link(link: &str) -> Result<DeepLinkAction, String> {
    if link.starts_with("file://") || link.starts_with("content://") {
        return Ok(DeepLinkAction::File(link.to_string()));
    }
    if !link.starts_with("lxmusic://") {
        return Ok(DeepLinkAction::Noop);
    }
    let mut qparts = link.split('?');
    let url = qparts.next().unwrap_or(link);
    let search = qparts.next();
    let rest = url.strip_prefix("lxmusic://").unwrap_or("");
    let mut segments = rest.split('/');
    let link_type = segments.next().unwrap_or("");
    let action = segments.next().unwrap_or("");
    let paths: Vec<String> = segments.map(decode_uri_component).collect();
    let mut params: Map<String, Value> = Map::new();
    if let Some(search) = search {
        for part in search.split('&') {
            let (key, value) = part.split_once('=').unwrap_or((part, ""));
            params.insert(key.to_string(), Value::String(value.to_string()));
        }
        if let Some(data_raw) = params.get("data").and_then(Value::as_str).map(str::to_string) {
            let decoded = decode_uri_component(&data_raw);
            match serde_json::from_str::<Value>(&decoded) {
                Ok(value) => {
                    params.insert("data".to_string(), value);
                }
                Err(_) => {
                    params.insert("data".to_string(), Value::Null);
                }
            }
        }
    }
    let data = params.get("data").cloned().filter(|v| !v.is_null());
    match (link_type, action) {
        ("player", action) => {
            if matches!(
                action,
                "play" | "pause" | "skipNext" | "skipPrev" | "togglePlay" | "collect" | "uncollect" | "dislike"
            ) {
                Ok(DeepLinkAction::Player(action.to_string()))
            } else {
                Ok(DeepLinkAction::Noop)
            }
        }
        ("music", "play") => {
            let Some(data) = data else {
                return Err("data missing".to_string());
            };
            Ok(DeepLinkAction::MusicPlay(filter_info_by_play_music(&data)?))
        }
        ("music", "searchPlay") => {
            let info = if !paths.is_empty() {
                let name = paths[0].trim().to_string();
                let (name, singer) = if name.contains('-') {
                    let parts: Vec<&str> = name.split('-').map(str::trim).collect();
                    (
                        parts.first().copied().unwrap_or("").to_string(),
                        parts.get(1).copied().unwrap_or("").to_string(),
                    )
                } else {
                    (name, String::new())
                };
                serde_json::json!({"name": name, "singer": singer})
            } else {
                data.unwrap_or(Value::Null)
            };
            let (name, singer, album, interval, play_later) = verify_search_play_info(&info)?;
            if name.is_empty() {
                return Ok(DeepLinkAction::Noop);
            }
            Ok(DeepLinkAction::MusicSearchPlay {
                name,
                singer,
                album_name: album,
                interval,
                play_later,
            })
        }
        ("songlist", "play") => {
            let info = if let Some(data) = data {
                data
            } else {
                let mut obj = Map::new();
                obj.insert(
                    "source".to_string(),
                    paths.first().cloned().map(Value::String).unwrap_or(Value::Null),
                );
                obj.insert(
                    "url".to_string(),
                    paths.get(1).cloned().map(Value::String).unwrap_or(Value::Null),
                );
                if let Some(index_raw) = paths.get(2) {
                    if let Some(value) = crate::utils::music_sdk::js_parse_int(Some(&Value::String(index_raw.clone()))) {
                        obj.insert("index".to_string(), serde_json::json!(value));
                    }
                }
                Value::Object(obj)
            };
            let (source, link, index) = verify_songlist_info(&info)?;
            Ok(DeepLinkAction::SonglistPlay {
                source,
                link,
                index,
            })
        }
        _ => Ok(DeepLinkAction::Noop),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_player_and_rejects_unknown_without_error() {
        assert_eq!(parse_link("lxmusic://player/togglePlay").unwrap(), DeepLinkAction::Player("togglePlay".into()));
        assert_eq!(parse_link("lxmusic://player/unknown").unwrap(), DeepLinkAction::Noop);
        assert_eq!(parse_link("https://example.com").unwrap(), DeepLinkAction::Noop);
        assert_eq!(parse_link("content://media/1").unwrap(), DeepLinkAction::File("content://media/1".into()));
    }

    #[test]
    fn music_play_filters_qualities_and_builds_new_music_info() {
        let data = json!({
            "name": "晴天 &amp; 测试",
            "singer": "周杰伦",
            "source": "kw",
            "songmid": "123",
            "types": [
                {"type": "128k", "size": "1M"},
                {"type": "flac", "size": "30M"},
                {"type": "ape", "size": "50M"}
            ]
        });
        let encoded = urlencoding_encode(&data.to_string());
        let link = format!("lxmusic://music/play?data={encoded}");
        let action = parse_link(&link).unwrap();
        let DeepLinkAction::MusicPlay(music) = action else { panic!("expected music play"); };
        assert_eq!(music["name"], json!("晴天 & 测试"));
        assert_eq!(music["id"], json!("kw_123"));
        assert_eq!(music["meta"]["qualitys"].as_array().unwrap().len(), 2);
        assert_eq!(music["meta"]["_qualitys"]["128k"]["size"], json!("1M"));
    }

    fn urlencoding_encode(text: &str) -> String {
        let mut out = String::new();
        for b in text.bytes() {
            if b.is_ascii_alphanumeric() || "-_ .!~*'()".replace(' ', "").contains(b as char) {
                out.push(b as char);
            } else {
                out.push_str(&format!("%{:02X}", b));
            }
        }
        out
    }

    #[test]
    fn songlist_play_paths_and_data_validation() {
        let action = parse_link("lxmusic://songlist/play/kw/https%3A%2F%2Fexample.com%2Fp%3Fid%3D1/2").unwrap();
        assert_eq!(action, DeepLinkAction::SonglistPlay {
            source: "kw".into(),
            link: "https://example.com/p?id=1".into(),
            index: Some(2),
        });
        assert!(parse_link("lxmusic://songlist/play/wy/").is_err());
        assert!(parse_link("lxmusic://songlist/play/xx/123").is_err());
    }

    #[test]
    fn search_play_verifies_and_splits_name_singer() {
        let action = parse_link("lxmusic://music/searchPlay/%E5%91%A8%E6%9D%B0%E4%BC%A6%20-%20%E6%99%B4%E5%A4%A9").unwrap();
        assert_eq!(action, DeepLinkAction::MusicSearchPlay {
            name: "周杰伦".into(),
            singer: "晴天".into(),
            album_name: String::new(),
            interval: None,
            play_later: false,
        });
    }
}
