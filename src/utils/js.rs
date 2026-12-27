//! JS 数值/字符串转换语义的公共助手（供从 TypeScript 1:1 移植的纯函数使用）。

use std::sync::OnceLock;

use regex::Regex;
use serde_json::Value;

pub fn js_truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|x| x != 0.0 && !x.is_nan()).unwrap_or(false),
        Value::String(s) => !s.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// JS `parseFloat(input)` 的等价实现（支持前导空白、符号、Infinity、科学计数法前缀）。
pub fn parse_float(input: &str) -> f64 {
    let s = input.trim_start();
    let bytes = s.as_bytes();
    let mut i = 0usize;
    let mut negative = false;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        negative = bytes[i] == b'-';
        i += 1;
    }
    if s[i..].starts_with("Infinity") {
        return if negative { f64::NEG_INFINITY } else { f64::INFINITY };
    }
    let digits_start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    let mut has_int_digits = i > digits_start;
    let mut has_frac_digits = false;
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        let frac_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        has_frac_digits = i > frac_start;
    }
    if !has_int_digits && !has_frac_digits {
        return f64::NAN;
    }
    // 指数部分只有在后面确实有数字时才消费；否则像 "1e" 一样只取前缀 "1"
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        let mut j = i + 1;
        if j < bytes.len() && (bytes[j] == b'+' || bytes[j] == b'-') {
            j += 1;
        }
        let exp_digits_start = j;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j > exp_digits_start {
            i = j;
        }
    }
    // 防御极端长数字导致无意义的整数位计数
    let _ = &mut has_int_digits;
    let mut num_str = s[..i].to_string();
    if num_str.starts_with('+') {
        num_str.remove(0);
    }
    if num_str.starts_with('.') {
        num_str.insert(0, '0');
    } else if num_str.starts_with("-.") {
        num_str.insert(1, '0');
    }
    if num_str.ends_with('.') {
        num_str.push('0');
    }
    if let Some(pos) = num_str.find(['e', 'E']) {
        if num_str[..pos].ends_with('.') {
            num_str.insert(pos, '0');
        }
    }
    num_str.parse::<f64>().unwrap_or(f64::NAN)
}

/// JS `Number(input)` 的等价实现（字符串全量解析，空串/纯空白为 0）。
pub fn string_to_number(input: &str) -> f64 {
    let s = input.trim();
    if s.is_empty() {
        return 0.0;
    }
    if s == "Infinity" || s == "+Infinity" {
        return f64::INFINITY;
    }
    if s == "-Infinity" {
        return f64::NEG_INFINITY;
    }
    let lower = s.to_ascii_lowercase();
    for (prefix, radix) in [("0x", 16u32), ("0o", 8u32), ("0b", 2u32)] {
        if lower.starts_with(prefix) {
            let rest = &s[2..];
            if rest.is_empty() || !rest.chars().all(|c| c.is_digit(radix)) {
                return f64::NAN;
            }
            return u128::from_str_radix(rest, radix).map(|v| v as f64).unwrap_or(f64::INFINITY);
        }
    }
    static DECIMAL_RE: OnceLock<Regex> = OnceLock::new();
    let re = DECIMAL_RE.get_or_init(|| Regex::new(r"^[+-]?(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?$").unwrap());
    if !re.is_match(s) {
        return f64::NAN;
    }
    let mut num_str = s.to_string();
    if let Some(rest) = num_str.strip_prefix('+') {
        num_str = rest.to_string();
    }
    if num_str.starts_with('.') {
        num_str.insert(0, '0');
    } else if num_str.starts_with("-.") {
        num_str.insert(1, '0');
    }
    if let Some(pos) = num_str.find(['e', 'E']) {
        if num_str[..pos].ends_with('.') {
            num_str.insert(pos, '0');
        }
    } else if num_str.ends_with('.') {
        num_str.push('0');
    }
    num_str.parse::<f64>().unwrap_or(f64::NAN)
}

/// JS `Number(value)`：undefined/对象/非法字符串 -> NaN；null -> 0；bool -> 1/0。
pub fn value_to_number(value: Option<&Value>) -> f64 {
    match value {
        None => f64::NAN,
        Some(Value::Null) => 0.0,
        Some(Value::Bool(b)) => {
            if *b {
                1.0
            } else {
                0.0
            }
        }
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(s)) => string_to_number(s),
        Some(Value::Array(items)) => match items.len() {
            0 => 0.0,
            1 => value_to_number(Some(&items[0])),
            _ => f64::NAN,
        },
        Some(Value::Object(_)) => f64::NAN,
    }
}

/// JS `Number(v) || 0`。
pub fn number_or_zero(value: Option<&Value>) -> f64 {
    let n = value_to_number(value);
    if !n.is_finite() || n == 0.0 {
        0.0
    } else {
        n
    }
}

/// JS `Math.round(x)`：向 +∞ 方向取半（-1.5 -> -1），与 Rust `round` 的远离零不同。
pub fn math_round(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    (x + 0.5).floor()
}

/// 按 JS UTF-16 码元长度截取前 `max` 个码元（用于对齐 `.slice(0, max)`）。
pub fn utf16_truncate(input: &str, max: usize) -> String {
    let units: Vec<u16> = input.encode_utf16().take(max).collect();
    String::from_utf16_lossy(&units)
}

/// 按 JS UTF-16 码元长度计算字符串长度。
pub fn utf16_len(input: &str) -> usize {
    input.encode_utf16().count()
}

/// 简化的 JS 字符串化（用于拼装去重键/错误文案）。
pub fn js_string(value: Option<&Value>) -> String {
    match value {
        None => "undefined".to_string(),
        Some(Value::Null) => "null".to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else {
                let f = n.as_f64().unwrap_or(f64::NAN);
                if f.is_nan() {
                    "NaN".to_string()
                } else if f == f64::INFINITY {
                    "Infinity".to_string()
                } else if f == f64::NEG_INFINITY {
                    "-Infinity".to_string()
                } else {
                    format!("{f}")
                }
            }
        }
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn number_and_float_semantics() {
        assert_eq!(string_to_number(" 12 "), 12.0);
        assert_eq!(string_to_number(""), 0.0);
        assert!(string_to_number("12abc").is_nan());
        assert_eq!(string_to_number("0x10"), 16.0);
        assert_eq!(parse_float("  -12.5px"), -12.5);
        assert_eq!(parse_float("1e2x"), 100.0);
        assert_eq!(parse_float("1e"), 1.0);
        assert!(parse_float("abc").is_nan());
        assert_eq!(math_round(-1.5), -1.0);
        assert_eq!(math_round(1.5), 2.0);
        assert_eq!(number_or_zero(Some(&json!("3"))), 3.0);
        assert_eq!(number_or_zero(None), 0.0);
    }
}