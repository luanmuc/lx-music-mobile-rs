//! 对应原 `src/utils/musicSdk/wy/musicSearch.js`、`wy/utils/{index,crypto}.js`：
//! 网易云搜索、eapi 参数 AES-ECB 加密与结果解析。

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::{json, Map, Value};

use crate::plugins::user_api_crypto::{native_aes_encrypt, native_rsa_encrypt};
use crate::utils::js::{js_string, js_truthy, value_to_number};
use crate::utils::music_sdk::{
    all_page_of, format_play_time, size_formate, to_md5, truthy, SdkHttp, WY_DEFAULT_LIMIT,
};

/// 对应原版 `eapi(url, object)`：返回 `{ params: 大写HEX(密文) }`。
pub fn eapi(url: &str, object: &Value) -> Map<String, Value> {
    let text = match object {
        Value::String(s) => s.clone(),
        Value::Object(_) | Value::Array(_) | Value::Null | Value::Bool(_) | Value::Number(_) => {
            serde_json::to_string(object).unwrap_or_default()
        }
    };
    let message = format!("nobody{url}use{text}md5forencrypt");
    let digest = to_md5(&message);
    let data = format!("{url}-36cd479b6b5-{text}-36cd479b6b5-{digest}");
    let key_b64 = STANDARD.encode("e82ckenh8dichen8");
    let data_b64 = STANDARD.encode(data.as_bytes());
    // 原版 AES_MODE.ECB_128_NoPadding 枚举实际值为 'AES'（Java 解析为 AES/ECB/PKCS5Padding）。
    let encrypted_b64 = native_aes_encrypt(&data_b64, &key_b64, "", "AES");
    let encrypted = STANDARD.decode(encrypted_b64.as_bytes()).unwrap_or_default();
    let mut params = Map::new();
    params.insert(
        "params".to_string(),
        Value::String(hex::encode_upper(encrypted)),
    );
    params
}

const WY_IV: &str = "0102030405060708";
const WY_PRESET_KEY: &str = "0CoJUm6Qyw8W8jud";
const WY_PUBLIC_KEY_B64: &str = "MIGfMA0GCSqGSIb3DQEBAQUAA4GNADCBiQKBgQDgtQn2JZ34ZC28NWYpAUd98iZ37BUrX/aKzmFbt7clFSs6sXqHauqKWqdtLkF2KexO40H1YTX8z2lSgBBOAxLsvaklV8k4cBFK9snQXE9/DDaFt6Rr7iVZMldczhC0JNgTz+SHXT6CBHuX3e9SdB1Ua44oncaTWz7OBGLbCiK45wIDAQAB";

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

/// 对应 `String(Math.random()).substring(2, 18)`：16 位十进制随机密钥。
pub fn generate_secret_key() -> String {
    format!("{:016}", next_random_u64() % 10_000_000_000_000_000u64)
}

/// 对应原版 `weapi(object)`；允许固定 secretKey 做黄金向量测试。
pub fn weapi_with_secret(object: &Value, secret_key: &str) -> Map<String, Value> {
    let text = serde_json::to_string(object).unwrap_or_default();
    let iv_b64 = STANDARD.encode(WY_IV.as_bytes());
    let preset_key_b64 = STANDARD.encode(WY_PRESET_KEY.as_bytes());
    let text_b64 = STANDARD.encode(text.as_bytes());
    let inner_b64 = native_aes_encrypt(
        &text_b64,
        &preset_key_b64,
        &iv_b64,
        "AES/CBC/PKCS7Padding",
    );
    let outer_data = STANDARD.encode(inner_b64.as_bytes());
    let secret_key_b64 = STANDARD.encode(secret_key.as_bytes());
    let params = native_aes_encrypt(
        &outer_data,
        &secret_key_b64,
        &iv_b64,
        "AES/CBC/PKCS7Padding",
    );

    let reversed: Vec<u8> = secret_key.as_bytes().iter().rev().copied().collect();
    let mut padded = vec![0u8; 128];
    let copy_len = reversed.len().min(128);
    if copy_len > 0 {
        let start = 128 - copy_len;
        padded[start..].copy_from_slice(&reversed[..copy_len]);
    }
    let data_b64 = STANDARD.encode(&padded);
    let cipher_b64 = native_rsa_encrypt(&data_b64, WY_PUBLIC_KEY_B64, "RSA/ECB/NoPadding");
    let cipher = STANDARD.decode(cipher_b64.as_bytes()).unwrap_or_default();
    let enc_sec_key = hex::encode(cipher);

    let mut out = Map::new();
    out.insert("params".to_string(), Value::String(params));
    out.insert("encSecKey".to_string(), Value::String(enc_sec_key));
    out
}

/// 对应原版 `weapi(object)`。
pub fn weapi(object: &Value) -> Map<String, Value> {
    weapi_with_secret(object, &generate_secret_key())
}

pub(crate) fn eapi_request(http: &dyn SdkHttp, url: &str, object: &Value) -> Result<Value, String> {
    eapi_request_with_cookie(http, url, object, None)
}

/// 对应 `wy/utils/index.js#eapiRequest(url, data, cookie)`：cookie 为空/缺失时不下发 Cookie 头。
pub(crate) fn eapi_request_with_cookie(
    http: &dyn SdkHttp,
    url: &str,
    object: &Value,
    cookie: Option<&str>,
) -> Result<Value, String> {
    let mut headers = Map::new();
    headers.insert(
        "User-Agent".to_string(),
        json!("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/60.0.3112.90 Safari/537.36"),
    );
    headers.insert("origin".to_string(), json!("https://music.163.com"));
    if let Some(cookie) = cookie {
        if !cookie.is_empty() {
            headers.insert("cookie".to_string(), json!(cookie));
        }
    }
    let options = json!({
        "method": "post",
        "headers": Value::Object(headers),
        "credentials": "omit",
        "cache": "default",
        "form": Value::Object(eapi(url, object)),
    });
    let response = http.fetch("http://interface.music.163.com/eapi/batch", &options)?;
    Ok(response.body)
}

pub(crate) fn wy_get_singer(singers: Option<&Value>) -> String {
    let Some(items) = singers.and_then(Value::as_array) else {
        return String::new();
    };
    let mut arr: Vec<String> = Vec::new();
    for singer in items {
        let part = match singer.get("name") {
            None | Some(Value::Null) => String::new(),
            Some(Value::String(s)) => s.clone(),
            Some(other) => js_string(Some(other)),
        };
        arr.push(part);
    }
    arr.join("、")
}

fn optional_size(item: &Value, key: &str) -> Value {
    let Some(container) = item.get(key) else {
        return Value::Null;
    };
    if !js_truthy(container) {
        return Value::Null;
    }
    Value::String(size_formate(container.get("size")))
}

fn push_quality(types: &mut Vec<Value>, types_map: &mut Map<String, Value>, quality: &str, size: Value) {
    types.push(json!({ "type": quality, "size": size }));
    let mut entry = Map::new();
    entry.insert("size".to_string(), size);
    types_map.insert(quality.to_string(), Value::Object(entry));
}

fn handle_result(raw_list: Option<&Value>) -> Vec<Value> {
    let Some(raw_list) = raw_list else {
        return Vec::new();
    };
    if !js_truthy(raw_list) {
        return Vec::new();
    }
    let Some(items) = raw_list.as_array() else {
        return Vec::new();
    };
    let mut list = Vec::new();
    for wrapper in items {
        let Some(item) = wrapper.pointer("/baseInfo/simpleSongData") else {
            continue;
        };
        let mut types: Vec<Value> = Vec::new();
        let mut types_map = Map::new();
        let privilege = item.get("privilege");
        let max_br_level = privilege.and_then(|p| p.get("maxBrLevel"));
        if max_br_level.and_then(Value::as_str) == Some("hires") {
            let size = optional_size(item, "hr");
            push_quality(&mut types, &mut types_map, "flac24bit", size);
        }
        let maxbr = privilege
            .and_then(|p| p.get("maxbr"))
            .and_then(Value::as_f64);
        if maxbr == Some(999000.0) {
            let size = optional_size(item, "sq");
            push_quality(&mut types, &mut types_map, "flac", size);
        }
        if maxbr == Some(999000.0) || maxbr == Some(320000.0) {
            let size = optional_size(item, "h");
            push_quality(&mut types, &mut types_map, "320k", size);
        }
        if matches!(
            maxbr,
            Some(999000.0) | Some(320000.0) | Some(192000.0) | Some(128000.0)
        ) {
            let size = optional_size(item, "l");
            push_quality(&mut types, &mut types_map, "128k", size);
        }
        types.reverse();

        let interval = format_play_time(Some(&json!(
            value_to_number(item.get("dt")) / 1000.0
        )));
        let al = item.get("al");
        let album_name = al.and_then(|a| a.get("name")).cloned().unwrap_or(Value::Null);
        let album_id = al.and_then(|a| a.get("id")).cloned().unwrap_or(Value::Null);
        let img = al.and_then(|a| a.get("picUrl")).cloned().unwrap_or(Value::Null);
        list.push(json!({
            "singer": wy_get_singer(item.get("ar")),
            "name": item.get("name").cloned().unwrap_or(Value::Null),
            "albumName": album_name,
            "albumId": album_id,
            "source": "wy",
            "interval": interval,
            "songmid": item.get("id").cloned().unwrap_or(Value::Null),
            "img": img,
            "lrc": null,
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
    let limit = limit.unwrap_or(WY_DEFAULT_LIMIT);
    let mut retry_num = 0u32;
    loop {
        retry_num += 1;
        if retry_num > 3 {
            return Err("try max num".to_string());
        }
        let mut params = Map::new();
        params.insert("keyword".to_string(), Value::String(query.to_string()));
        params.insert("needCorrect".to_string(), Value::String("1".to_string()));
        params.insert("channel".to_string(), Value::String("typing".to_string()));
        params.insert(
            "offset".to_string(),
            json!(limit as i64 * (page as i64 - 1)),
        );
        params.insert("scene".to_string(), Value::String("normal".to_string()));
        params.insert("total".to_string(), json!(page == 1));
        params.insert("limit".to_string(), json!(limit));
        let body = eapi_request(
            http,
            "/api/search/song/list/page",
            &Value::Object(params),
        )?;
        if !truthy(Some(&body)) {
            continue;
        }
        let code_is_200 = matches!(
            body.get("code"),
            Some(Value::Number(n)) if n.as_f64() == Some(200.0)
        );
        if !code_is_200 {
            continue;
        }
        let resources = body
            .pointer("/data/resources")
            .cloned()
            .unwrap_or_else(|| json!([]));
        let list = handle_result(Some(&resources));
        let total_value = match body.pointer("/data/totalCount") {
            Some(v) if js_truthy(v) => v.clone(),
            _ => json!(0),
        };
        let all_page = all_page_of(Some(&total_value), limit);
        return Ok(json!({
            "list": list,
            "allPage": all_page,
            "limit": limit,
            "total": total_value,
            "source": "wy",
        }));
    }
}
