//! 音源歌单适配器共用的 JS 语义辅助：播放量格式化、严格比较、数字 JSON 值等。

use serde_json::{json, Value};

use crate::core::music::sdk_utils::decode_name;
use crate::utils::common::format_play_count;
use crate::utils::js::{js_string, js_truthy, value_to_number};
use crate::utils::music_sdk::js_parse_int;

/// 原版来自 `../../index` 的 `formatPlayCount(num)`（返回字符串，含 undefined/null 的 JS 字符串化）。
pub fn format_play_count_value(value: Option<&Value>) -> String {
    match value {
        None => "undefined".to_string(),
        Some(Value::Null) => "null".to_string(),
        Some(value) => {
            let number = value_to_number(Some(value));
            if number > 100_000_000.0 || number > 10_000.0 {
                format_play_count(number)
            } else {
                js_string(Some(value))
            }
        }
    }
}

/// `parseInt(value)` 结果的 JSON 值：NaN 在 JSON 序列化中为 null。
pub fn parse_int_value(value: Option<&Value>) -> Value {
    match js_parse_int(value) {
        Some(number) => json!(number),
        None => Value::Null,
    }
}

/// JS 数字转 JSON 值：NaN/Infinity 为 null，整数值输出整数（对齐 `JSON.stringify`）。
pub fn js_number_value(number: f64) -> Value {
    if !number.is_finite() {
        return Value::Null;
    }
    if number.fract() == 0.0 && number.abs() < 9_007_199_254_740_992.0 {
        json!(number as i64)
    } else {
        json!(number)
    }
}

/// JS 严格相等 `a === b`（对象/数组按引用比较，来自独立 JSON 值时为 false）。
pub fn strict_eq(a: Option<&Value>, b: &Value) -> bool {
    let Some(a) = a else {
        return false;
    };
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        _ => false,
    }
}

/// `decodeName(value)`：缺失/falsy 返回空串。
pub fn decode_name_value(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(_)) => decode_name(value.and_then(Value::as_str)),
        Some(other) if js_truthy(other) => decode_name(Some(&js_string(Some(other)))),
        _ => String::new(),
    }
}

/// 对齐原版 `decodeName(str).replace(/<br>/g, '\n')`。
pub fn decode_name_br(value: Option<&Value>) -> String {
    decode_name_value(value).replace("<br>", "\n")
}

/// JS `value_A || value_B`（返回首个 truthy 值；都 falsy 返回 fallback）。
pub fn first_truthy<'a>(a: Option<&'a Value>, b: Option<&'a Value>) -> Value {
    if let Some(value) = a {
        if js_truthy(value) {
            return value.clone();
        }
    }
    if let Some(value) = b {
        if js_truthy(value) {
            return value.clone();
        }
    }
    Value::Null
}

/// 可选链读取对象字段（缺失得到 null）。
pub fn field_or_null(value: &Value, key: &str) -> Value {
    value.get(key).cloned().unwrap_or(Value::Null)
}

/// 与 JS Map/Set 的 SameValueZero 近似：数字与字符串类型不会互相碰撞。
pub fn value_key(value: &Value) -> String {
    match value {
        Value::String(s) => format!("s:{s}"),
        Value::Number(n) => format!("n:{}", n.as_f64().unwrap_or(f64::NAN)),
        Value::Bool(b) => format!("b:{b}"),
        Value::Null => "null".to_string(),
        other => format!("o:{other}"),
    }
}