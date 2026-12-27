//! 对应原 `src/utils/musicSdk` 的内置平台适配器框架（Phase 2 搜索层）：
//! - `searchMusic`：并发搜索除当前源外的已启用播放源，单源失败返回 null 后过滤；
//! - 六平台 `musicSearch.js`：kw / kg / tx / wy / mg / au 搜索、解析与签名；
//! - `findMusic` 接线：由 `searchMusic` 取各平台候选后复用已移植的纯后处理 `find_music`。

pub mod au;
pub mod au_songlist;
pub mod au_utils;
pub mod hot_search;
pub mod kw_songlist;
pub mod leaderboard;
pub mod mg_mrc;
pub mod mg_songlist;
pub mod http;
pub mod kg;
pub mod kg_songlist;
pub mod kw;
pub mod lyric;
pub mod mg;
pub mod music_info;
pub mod pic;
pub mod platform;
pub mod qrc;
pub mod songlist;
pub mod songlist_utils;
pub mod tip_search;
pub mod tx;
pub mod tx_songlist;
pub mod wy;
pub mod wy_music_detail;
pub mod wy_songlist;

use std::sync::Arc;

use serde_json::{json, Map, Value};

use crate::config::source_availability::is_playback_source_enabled;
use crate::core::music::find_music::find_music;
use crate::utils::js::{js_string, js_truthy, value_to_number};

pub use http::{HttpSdkClient, SdkHttp};

pub const ALL_SOURCES: [(&str, &str); 6] = [
    ("kw", "酷我音乐"),
    ("kg", "酷狗音乐"),
    ("tx", "QQ音乐"),
    ("wy", "网易音乐"),
    ("mg", "咪咕音乐"),
    ("au", "Audius"),
];

pub const KW_DEFAULT_LIMIT: u32 = 30;
pub const KG_DEFAULT_LIMIT: u32 = 30;
pub const TX_DEFAULT_LIMIT: u32 = 50;
pub const WY_DEFAULT_LIMIT: u32 = 30;
pub const MG_DEFAULT_LIMIT: u32 = 20;
pub const AU_DEFAULT_LIMIT: u32 = 20;

/// 调度到单个内置平台搜索；未知或已关闭源返回错误（调用方在 search_music 中会过滤单源失败）。
pub fn search_platform(
    http: &dyn SdkHttp,
    source: &str,
    query: &str,
    page: u32,
    limit: Option<u32>,
) -> Result<Value, String> {
    match source {
        "kw" => kw::search(http, query, page, limit),
        "kg" => kg::search(http, query, page, limit),
        "tx" => tx::search(http, query, page, limit),
        "wy" => wy::search(http, query, page, limit),
        "mg" => mg::search(http, query, page, limit),
        "au" => au::search(http, query, page, limit),
        other => Err(format!("unsupported search source: {other}")),
    }
}

/// 对应原版 `searchMusic({ name, singer, source, limit = 25 })`。
/// 并发请求播放源目录（按原顺序收集），单源错误静默为 null 并过滤，只保留成功结果。
pub fn search_music(
    http: &Arc<dyn SdkHttp>,
    name: &str,
    singer: Option<&str>,
    source: Option<&str>,
    limit: Option<u32>,
) -> Vec<Value> {
    let limit = limit.unwrap_or(25);
    let query = format!("{} {}", name, singer.unwrap_or("")).trim().to_string();
    let mut handles = Vec::new();
    for (id, _) in ALL_SOURCES.iter() {
        if !is_playback_source_enabled(id) {
            continue;
        }
        if *id == "xm" || source == Some(*id) {
            continue;
        }
        let http_for_task = http.clone();
        let query_for_task = query.clone();
        let id_for_task = *id;
        handles.push(std::thread::spawn(move || {
            search_platform(&*http_for_task, id_for_task, &query_for_task, 1, Some(limit)).ok()
        }));
    }
    handles
        .into_iter()
        .filter_map(|handle| handle.join().ok().flatten())
        .collect()
}

pub fn template_string(value: Option<&Value>) -> String {
    match value {
        None => "undefined".to_string(),
        Some(Value::Null) => "null".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => js_string(Some(other)),
    }
}

/// 对应原版 `findMusic(musicInfo)` 的完整在线路径：先 `searchMusic` 跨源搜索，再复用 `findMusic` 筛选排序。
pub fn find_music_for_info(http: &Arc<dyn SdkHttp>, music_info: &Value) -> Vec<Value> {
    let name = template_string(music_info.get("name"));
    let singer_value = music_info.get("singer");
    let singer = match singer_value {
        Some(v) if js_truthy(v) => template_string(Some(v)),
        _ => String::new(),
    };
    let source = music_info.get("source").and_then(Value::as_str);
    let lists = search_music(http, &name, Some(&singer), source, Some(25));
    find_music(music_info, &lists)
}

/// 对应原 `utils/musicSdk/utils.js` 的 `toMD5`（UTF-8 小写 hex）。
pub fn to_md5(input: &str) -> String {
    use md5::{Digest, Md5};
    let mut hasher = Md5::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

/// JS `parseInt(value)`（按十进制前缀解析）；非数字返回 None（JSON 序列化等价于 NaN -> null）。
pub fn js_parse_int(value: Option<&Value>) -> Option<i64> {
    match value {
        None | Some(Value::Null) => None,
        Some(Value::Number(n)) => n.as_f64().and_then(|x| {
            if x.is_finite() {
                Some(x.trunc() as i64)
            } else {
                None
            }
        }),
        Some(Value::Bool(_)) => None,
        Some(Value::String(s)) => parse_int_prefix(s),
        Some(Value::Array(_)) | Some(Value::Object(_)) => None,
    }
}

fn parse_int_prefix(input: &str) -> Option<i64> {
    let trimmed = input.trim_start();
    let mut chars = trimmed.chars().peekable();
    let mut sign = 1i64;
    if let Some(&c) = chars.peek() {
        if c == '-' || c == '+' {
            if c == '-' {
                sign = -1;
            }
            chars.next();
        }
    }
    let mut digits = String::new();
    while let Some(&c) = chars.peek() {
        if c.is_ascii_digit() {
            digits.push(c);
            chars.next();
        } else {
            break;
        }
    }
    if digits.is_empty() {
        None
    } else {
        digits.parse::<i64>().ok().map(|n| n * sign)
    }
}

/// JS `Math.ceil(total / limit)` 的 JSON 值（NaN/Infinity 序列化为 null）。
pub fn all_page_value(total: Option<i64>, limit: u32) -> Value {
    let Some(total) = total else {
        return Value::Null;
    };
    if limit == 0 {
        if total > 0 {
            return Value::Null;
        }
        return Value::Null;
    }
    let pages = (total as f64 / limit as f64).ceil();
    if pages.is_finite() {
        json!(pages as i64)
    } else {
        Value::Null
    }
}

/// 由原始 `total` 字段计算 `Math.ceil(total / limit)`（JS 对 total 做隐式 Number 转换）。
pub fn all_page_of(total: Option<&Value>, limit: u32) -> Value {
    if limit == 0 {
        return Value::Null;
    }
    let number = value_to_number(total);
    let pages = (number / limit as f64).ceil();
    if pages.is_finite() {
        json!(pages as i64)
    } else {
        Value::Null
    }
}

/// 多数平台 `total` 可能是数字或数字字符串：保持 JS 赋值结果，格式化时按数值输出或 null。
pub fn total_json_value(value: Option<&Value>) -> Value {
    match value {
        None | Some(Value::Null) => Value::Null,
        Some(Value::Number(n)) => Value::Number(n.clone()),
        Some(Value::String(s)) => {
            if let Some(n) = parse_int_prefix(s) {
                json!(n)
            } else {
                // 非整数原样保留字符串（JS 直接赋值 total 时保留原值；分页除法再隐式转数字）。
                Value::String(s.clone())
            }
        }
        Some(other) => other.clone(),
    }
}

/// JS 真值判断包装，供各适配器字段解析统一使用。
pub fn truthy(value: Option<&Value>) -> bool {
    value.map(js_truthy).unwrap_or(false)
}

/// JS 数字转换（`Number(v)`），供 sizeFormate/formatPlayTime 参数使用。
pub fn number(value: Option<&Value>) -> f64 {
    value_to_number(value)
}

/// JS 严格不等于 0（`v !== 0`）：数字 0 为 false，其余（含 undefined/NaN）为 true。
pub fn strict_ne_zero(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Number(n)) => n.as_f64().map(|x| x != 0.0).unwrap_or(true),
        _ => true,
    }
}

/// 原版 `formatPlayTime(value)`：调用点把值交给 JS 除法隐式转 Number。
pub fn format_play_time(value: Option<&Value>) -> String {
    crate::utils::common::format_play_time(number(value))
}

/// 原版 `sizeFormate(value)`：调用点把值交给 JS 除法隐式转 Number。
pub fn size_formate(value: Option<&Value>) -> String {
    crate::utils::common::size_formate(number(value))
}

/// 原版 `getSinger` 之外的通用数字/字段读取。
pub fn object_field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.get(key)
}

/// 空 `typeUrl` 对象。
pub fn empty_object() -> Value {
    Value::Object(Map::new())
}

/// JS 宽松相等 `a == b`（覆盖平台接口中 `code != 0`、`resourceType == 'song'` 等判断）。
pub fn loose_eq(a: Option<&Value>, b: &Value) -> bool {
    let Some(a) = a else {
        return matches!(b, Value::Null);
    };
    if a.is_null() || b.is_null() {
        return a.is_null() && b.is_null();
    }
    match (a, b) {
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(_), _) | (_, Value::Array(_)) | (Value::Bool(_), _) | (_, Value::Bool(_))
        | (Value::Number(_), Value::String(_))
        | (Value::String(_), Value::Number(_)) => {
            value_to_number(Some(a)) == value_to_number(Some(b))
        }
        _ => false,
    }
}

/// JS 宽松不等于 0 的补集：`v == 0`。
pub fn loose_eq_zero(value: Option<&Value>) -> bool {
    loose_eq(value, &Value::Number(0.into()))
}

fn nullish_field<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    for key in keys {
        if let Some(v) = value.get(key) {
            if !v.is_null() {
                return Some(v);
            }
        }
    }
    None
}

/// 原 `kg/util.js#createHttpFetch`：最多 3 次尝试；成功返回 `body.data` / 整个 body（info 为数组）/ `body.info`。
pub(crate) fn create_http_fetch_kg(
    http: &dyn SdkHttp,
    url: &str,
    options: &Value,
) -> Result<Value, String> {
    let mut opts = options.clone();
    if let Value::Object(map) = &mut opts {
        map.insert("cache".to_string(), Value::String("default".to_string()));
    }
    let mut retry_num = 0u32;
    loop {
        if retry_num > 2 {
            return Err("try max num".to_string());
        }
        let success = match http.fetch(url, &opts) {
            Ok(response) if response.status_code == 200 => {
                let code = nullish_field(&response.body, &["error_code", "errcode", "err_code"]);
                if loose_eq_zero(code) {
                    Some(response.body)
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some(body) = success {
            if truthy(body.get("data")) {
                return Ok(body.get("data").cloned().unwrap_or(Value::Null));
            }
            if body.get("info").map(Value::is_array).unwrap_or(false) {
                return Ok(body);
            }
            return Ok(body.get("info").cloned().unwrap_or(Value::Null));
        }
        retry_num += 1;
    }
}

/// 原 `mg/utils/index.js#createHttpFetch`：最多 3 次尝试；成功优先返回 `body.data`，否则整个 body。
pub(crate) fn create_http_fetch_mg(
    http: &dyn SdkHttp,
    url: &str,
    options: &Value,
) -> Result<Value, String> {
    let mut opts = options.clone();
    if let Value::Object(map) = &mut opts {
        map.insert("cache".to_string(), Value::String("default".to_string()));
    }
    let mut retry_num = 0u32;
    loop {
        if retry_num > 2 {
            return Err("try max num".to_string());
        }
        let success = match http.fetch(url, &opts) {
            Ok(response) if response.status_code == 200 => {
                let code = if response.body.get("code").is_some() {
                    response.body.get("code")
                } else if response.body.get("returnCode").is_some() {
                    response.body.get("returnCode")
                } else {
                    response.body.get("code")
                };
                if matches!(code, Some(Value::String(s)) if s == "000000") {
                    Some(response.body)
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some(body) = success {
            if truthy(body.get("data")) {
                return Ok(body.get("data").cloned().unwrap_or(Value::Null));
            }
            return Ok(body);
        }
        retry_num += 1;
    }
}

#[cfg(test)]
pub(crate) mod tests;
