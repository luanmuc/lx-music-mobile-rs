//! 对应原 `src/utils/musicSdk/tx/musicSearch.js`、`tx/utils/{index,crypto}.js`：
//! QQ 音乐搜索、`zzcSign` 签名与结果解析。

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::{json, Map, Value};
use sha1::{Digest, Sha1};

use crate::core::music::sdk_utils::format_singer_name;
use crate::utils::music_sdk::{
    all_page_of, format_play_time, size_formate, strict_ne_zero, template_string, truthy,
    SdkHttp, TX_DEFAULT_LIMIT,
};

const PART_1_INDEXES: [usize; 8] = [23, 14, 6, 36, 16, 40, 7, 19];
const PART_2_INDEXES: [usize; 8] = [16, 1, 32, 12, 19, 27, 8, 5];
const SCRAMBLE_VALUES: [u8; 20] = [
    89, 39, 179, 150, 218, 82, 58, 252, 177, 52, 186, 123, 120, 64, 242, 133, 143, 161, 121, 179,
];

fn pick_hash_by_idx(hash: &str, indexes: &[usize]) -> String {
    let bytes = hash.as_bytes();
    let mut out = String::new();
    for &idx in indexes {
        if let Some(&b) = bytes.get(idx) {
            out.push(b as char);
        }
    }
    out
}

/// 原版 `zzcSign(text)`：SHA1 十六进制串按固定下标摘取 + XOR 字节数组 Base64 去特殊字符后拼接。
pub fn zzc_sign(text: &str) -> String {
    let mut hasher = Sha1::new();
    hasher.update(text.as_bytes());
    let hash = hex::encode(hasher.finalize());
    let part1 = pick_hash_by_idx(&hash, &PART_1_INDEXES);
    let part2 = pick_hash_by_idx(&hash, &PART_2_INDEXES);
    let mut part3: Vec<u8> = Vec::with_capacity(SCRAMBLE_VALUES.len());
    for (i, value) in SCRAMBLE_VALUES.iter().enumerate() {
        let start = i * 2;
        let pair = hash.get(start..start + 2).unwrap_or("00");
        let byte = u8::from_str_radix(pair, 16).unwrap_or(0);
        part3.push(*value ^ byte);
    }
    let encoded = STANDARD.encode(&part3);
    let b64_part: String = encoded
        .chars()
        .filter(|c| !matches!(c, '\\' | '/' | '+' | '='))
        .collect();
    format!("zzc{part1}{b64_part}{part2}").to_lowercase()
}

static RANDOM_SEED: AtomicU64 = AtomicU64::new(0);

fn next_random_u64() -> u64 {
    let count = RANDOM_SEED.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let mut x = nanos ^ count.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    x
}

/// PC 客户端版 searchid：32 位大写十六进制 GUID + 5 位补零随机数 = 37 字符。
pub fn get_search_id() -> String {
    let mut guid = String::with_capacity(32);
    let mut state = next_random_u64();
    for i in 0..32 {
        if i % 16 == 0 && i != 0 {
            state = next_random_u64();
        }
        let nibble = (state >> ((i % 16) * 4)) & 0xF;
        guid.push_str(&format!("{:x}", nibble));
    }
    let suffix = next_random_u64() % 100_000;
    format!("{}{:05}", guid.to_uppercase(), suffix)
}

fn loose_eq_zero(value: Option<&Value>) -> bool {
    match value {
        None => false,
        Some(Value::Null) => false,
        Some(Value::Bool(b)) => !*b,
        Some(Value::Number(n)) => n.as_f64().map(|x| x == 0.0).unwrap_or(false),
        Some(Value::String(s)) => {
            let t = s.trim();
            t.is_empty() || t.parse::<f64>().map(|x| x == 0.0).unwrap_or(false)
        }
        Some(Value::Array(items)) => {
            if items.is_empty() {
                true
            } else if items.len() == 1 {
                loose_eq_zero(Some(&items[0]))
            } else {
                false
            }
        }
        Some(Value::Object(_)) => false,
    }
}

fn loose_ne_zero(value: Option<&Value>) -> bool {
    !loose_eq_zero(value)
}

fn build_payload(query: &str, page: u32, limit: u32) -> Value {
    json!({
        "comm": {
            "_channelid": "0",
            "_os_version": "6.2.9200-2",
            "ct": "19",
            "cv": "2151",
            "guid": "1F70E520B2EAA7D25E11760783C53CA9",
            "patch": "118",
            "psrf_access_token_expiresAt": 0,
            "psrf_qqaccess_token": "",
            "psrf_qqopenid": "",
            "psrf_qqunionid": "",
            "tmeAppID": "qqmusic",
            "tmeLoginType": 0,
            "uin": "0",
            "wid": "7223299733393904640",
        },
        "music.search.SearchCgiService": {
            "module": "music.search.SearchCgiService",
            "method": "DoSearchForQQMusicDesktop",
            "param": {
                "grp": 1,
                "num_per_page": limit,
                "page_num": page,
                "query": query,
                "remoteplace": "txt.newclient.top",
                "search_type": 0,
                "searchid": get_search_id(),
            },
        },
    })
}

fn music_search(
    http: &dyn SdkHttp,
    query: &str,
    page: u32,
    limit: u32,
) -> Result<Value, String> {
    let mut retry_num = 0u32;
    loop {
        if retry_num > 5 {
            return Err("搜索失败".to_string());
        }
        let payload = build_payload(query, page, limit);
        let text = serde_json::to_string(&payload).map_err(|err| err.to_string())?;
        let sign = zzc_sign(&text);
        let url = format!("https://u.y.qq.com/cgi-bin/musics.fcg?sign={sign}");
        let options = json!({
            "method": "post",
            "headers": {
                "User-Agent": "QQMusic 14090508(android 12)",
            },
            "body": payload,
        });
        let response = http.fetch(&url, &options)?;
        let body = response.body;
        let req = match body.get("music.search.SearchCgiService") {
            Some(v) if !v.is_null() => Some(v),
            _ => body.get("req").filter(|v| !v.is_null()),
        };
        let valid = match req {
            Some(req) => {
                truthy(Some(req))
                    && loose_eq_zero(body.get("code"))
                    && loose_eq_zero(req.get("code"))
            }
            None => false,
        };
        if !valid {
            retry_num += 1;
            continue;
        }
        let req = req.unwrap();
        return Ok(req.get("data").cloned().unwrap_or(Value::Null));
    }
}

fn handle_result(raw_list: Option<&Value>) -> Vec<Value> {
    let mut list = Vec::new();
    let Some(raw_list) = raw_list.and_then(Value::as_array) else {
        return list;
    };
    for item in raw_list {
        let Some(file) = item.get("file") else {
            continue;
        };
        if !file
            .get("media_mid")
            .map(|v| truthy(Some(v)))
            .unwrap_or(false)
        {
            continue;
        }
        let mut types: Vec<Value> = Vec::new();
        let mut types_map = Map::new();
        let mut push_quality = |quality: &str, size: String| {
            types.push(json!({ "type": quality, "size": size }));
            let mut entry = Map::new();
            entry.insert("size".to_string(), json!(size));
            types_map.insert(quality.to_string(), Value::Object(entry));
        };
        if loose_ne_zero(file.get("size_128mp3")) {
            push_quality("128k", size_formate(file.get("size_128mp3")));
        }
        if strict_ne_zero(file.get("size_320mp3")) {
            push_quality("320k", size_formate(file.get("size_320mp3")));
        }
        if strict_ne_zero(file.get("size_flac")) {
            push_quality("flac", size_formate(file.get("size_flac")));
        }
        if strict_ne_zero(file.get("size_hires")) {
            push_quality("flac24bit", size_formate(file.get("size_hires")));
        }

        let album = item.get("album").filter(|v| truthy(Some(v)));
        let mut album_id = Value::String(String::new());
        let mut album_name = Value::String(String::new());
        if let Some(album) = album {
            if let Some(name) = album.get("name") {
                album_name = name.clone();
            }
            if let Some(mid) = album.get("mid") {
                album_id = mid.clone();
            }
        }
        let album_id_text = album_id.as_str().unwrap_or("");
        let img = if album_id_text.is_empty() || album_id_text == "空" {
            match item.get("singer").and_then(Value::as_array) {
                Some(singers) if !singers.is_empty() => {
                    let singer_mid = singers[0].get("mid");
                    format!(
                        "https://y.gtimg.cn/music/photo_new/T001R500x500M000{}.jpg",
                        template_string(singer_mid)
                    )
                }
                _ => String::new(),
            }
        } else {
            format!(
                "https://y.gtimg.cn/music/photo_new/T002R500x500M000{}.jpg",
                template_string(Some(&album_id))
            )
        };
        let interval = if truthy(item.get("interval")) {
            Value::String(format_play_time(item.get("interval")))
        } else {
            Value::Null
        };
        let album_mid = item
            .get("album")
            .and_then(|a| a.get("mid"))
            .filter(|v| !v.is_null())
            .cloned()
            .unwrap_or_else(|| Value::String(String::new()));
        let singer = format_singer_name(item.get("singer"), "name", "、");
        list.push(json!({
            "singer": singer,
            "name": item.get("title").cloned().unwrap_or(Value::Null),
            "albumName": album_name,
            "albumId": album_id,
            "source": "tx",
            "interval": interval,
            "songId": item.get("id").cloned().unwrap_or(Value::Null),
            "albumMid": album_mid,
            "strMediaMid": file.get("media_mid").cloned().unwrap_or(Value::Null),
            "songmid": item.get("mid").cloned().unwrap_or(Value::Null),
            "img": img,
            "types": types,
            "_types": types_map,
            "typeUrl": {},
        }));
    }
    list
}

pub fn search(
    http: &dyn SdkHttp,
    query: &str,
    page: u32,
    limit: Option<u32>,
) -> Result<Value, String> {
    let limit = limit.unwrap_or(TX_DEFAULT_LIMIT);
    let data = music_search(http, query, page, limit)?;
    let list = handle_result(data.pointer("/body/song/list"));
    let total_value = data.pointer("/meta/sum").cloned().unwrap_or(Value::Null);
    let all_page = all_page_of(data.pointer("/meta/sum"), limit);
    Ok(json!({
        "list": list,
        "allPage": all_page,
        "limit": limit,
        "total": total_value,
        "source": "tx",
    }))
}
