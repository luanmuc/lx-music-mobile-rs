//! 对应原 `src/utils/common.ts`：非业务工具函数（纯逻辑部分）。
//! 时间格式化按本机本地时区输出，口径与原版 `Date` 一致。

use std::sync::OnceLock;

use base64::Engine as _;
use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Timelike};
use regex::Regex;
use serde_json::{Map, Value};


pub fn date_format_ms(ms: i64, format: &str) -> String {
    let Some(dt) = Local.timestamp_millis_opt(ms).single() else {
        return String::new();
    };
    let num_fix = |n: u32| if n < 10 { format!("0{n}") } else { n.to_string() };
    format
        .replacen('Y', &dt.year().to_string(), 1)
        .replacen('M', &num_fix(dt.month()), 1)
        .replacen('D', &num_fix(dt.day()), 1)
        .replacen('h', &num_fix(dt.hour()), 1)
        .replacen('m', &num_fix(dt.minute()), 1)
        .replacen('s', &num_fix(dt.second()), 1)
}

fn parse_date_string_local(raw: &str) -> Option<DateTime<Local>> {
    if raw.is_empty() {
        return None;
    }
    if raw.contains('T') {
        if let Ok(dt) = DateTime::parse_from_rfc3339(raw) {
            return Some(dt.with_timezone(&Local));
        }
        for fmt in ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S", "%Y-%m-%dT%H:%M"] {
            if let Ok(naive) = NaiveDateTime::parse_from_str(raw, fmt) {
                return Local.from_local_datetime(&naive).single();
            }
        }
        return None;
    }
    let cleaned = raw.split('.').next().unwrap_or("").replace('-', "/");
    for fmt in ["%Y/%m/%d %H:%M:%S", "%Y/%m/%d %H:%M", "%Y/%m/%d"] {
        if fmt.contains("%H") {
            if let Ok(naive) = NaiveDateTime::parse_from_str(&cleaned, fmt) {
                return Local.from_local_datetime(&naive).single();
            }
        } else if let Ok(date) = NaiveDate::parse_from_str(&cleaned, fmt) {
            let naive = NaiveDateTime::new(date, NaiveTime::from_hms_opt(0, 0, 0).unwrap());
            return Local.from_local_datetime(&naive).single();
        }
    }
    None
}

/// 等价于原版 `toDateObj`：支持毫秒时间戳、可解析日期字符串；0/空串/非法返回 None（原版返回 ''）。
pub fn to_date_obj_ms(value: &Value) -> Option<i64> {
    match value {
        Value::Number(n) => {
            let ms = n.as_f64()?;
            if !ms.is_finite() || ms == 0.0 {
                return None;
            }
            if ms.abs() > 8.64e15 {
                return None;
            }
            Some(ms.trunc() as i64)
        }
        Value::String(s) => {
            if s.is_empty() {
                return None;
            }
            let dt = parse_date_string_local(s)?;
            Some(dt.timestamp_millis())
        }
        _ => None,
    }
}

/// 原版 `dateFormat(_date, format='Y-M-D h:m:s')` 的 Value 版本。
pub fn date_format(value: &Value, format: Option<&str>) -> String {
    let Some(ms) = to_date_obj_ms(value) else {
        return String::new();
    };
    date_format_ms(ms, format.unwrap_or("Y-M-D h:m:s"))
}

pub fn format_play_time(time: f64) -> String {
    let m = (time / 60.0).trunc();
    let s = (time % 60.0).trunc();
    if m == 0.0 && s == 0.0 {
        "--/--".to_string()
    } else {
        format!("{}:{}", num_fix(m), num_fix(s))
    }
}

pub fn format_play_time2(time: f64) -> String {
    let m = (time / 60.0).trunc();
    let s = (time % 60.0).trunc();
    format!("{}:{}", num_fix(m), num_fix(s))
}

fn num_fix(n: f64) -> String {
    if n < 10.0 {
        format!("0{}", js_number_text(n))
    } else {
        js_number_text(n)
    }
}

fn js_number_text(n: f64) -> String {
    if n.is_nan() {
        "NaN".to_string()
    } else if n == f64::INFINITY {
        "Infinity".to_string()
    } else if n == f64::NEG_INFINITY {
        "-Infinity".to_string()
    } else if n.fract() == 0.0 && n.abs() < 1e21 {
        format!("{}", n as i64)
    } else {
        let mut s = format!("{n}");
        if let Some(pos) = s.find('.') {
            while s.ends_with('0') {
                s.pop();
            }
            if s.ends_with('.') {
                s.pop();
            }
            let _ = pos;
        }
        s
    }
}

pub fn size_formate(size: f64) -> String {
    // JS `!size` 对 0/NaN 均为真
    if size == 0.0 || size.is_nan() {
        return "0 B".to_string();
    }
    let units = ["B", "KiB", "MiB", "GiB", "TiB"];
    let number = (size.ln() / 1024f64.ln()).floor();
    let idx = number as isize;
    let unit = if idx >= 0 && (idx as usize) < units.len() { units[idx as usize] } else { "undefined" };
    format!("{:.2} {unit}", size / 1024f64.powf(number))
}

pub fn format_play_count(num: f64) -> String {
    if num > 100_000_000.0 {
        format!("{}亿", js_number_text((num / 10_000_000.0).trunc() / 10.0))
    } else if num > 10_000.0 {
        format!("{}万", js_number_text((num / 1000.0).trunc() / 10.0))
    } else {
        js_number_text(num)
    }
}

pub fn is_url(path: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"https?://").unwrap()).is_match(path)
}

pub fn parse_url_params(text: &str) -> Map<String, Value> {
    let mut params = Map::new();
    for param in text.split('&') {
        let mut segs = param.split('=');
        let key = segs.next().unwrap_or("");
        match segs.next() {
            Some(value) => {
                params.insert(key.to_string(), Value::String(value.to_string()));
            }
            None => {
                // 原版 `params[key] = undefined`，JSON 序列化时省略；Map 中直接省略等价于读取为 undefined。
            }
        }
    }
    params
}

pub fn filter_file_name(name: &str) -> String {
    name.chars().filter(|&c| !matches!(c, '\\' | '/' | ':' | '*' | '?' | '#' | '"' | '<' | '>' | '|')).collect()
}

/// 字符串相似度：基于 Levenshtein 距离（按 UTF-16 码元，对齐 JS charAt/length）。
pub fn similar(a: &str, b: &str) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let mut au: Vec<u16> = a.encode_utf16().collect();
    let mut bu: Vec<u16> = b.encode_utf16().collect();
    if au.len() > bu.len() {
        std::mem::swap(&mut au, &mut bu);
    }
    let al = au.len();
    let bl = bu.len();
    let mut mp: Vec<usize> = (0..=bl).collect();
    for i in 1..=al {
        let ai = au[i - 1];
        let mut lt = mp[0];
        mp[0] += 1;
        for j in 1..=bl {
            let tmp = (mp[j] + 1).min(mp[j - 1] + 1).min(lt + if ai == bu[j - 1] { 0 } else { 1 });
            lt = mp[j];
            mp[j] = tmp;
        }
    }
    1.0 - (mp[bl] as f64 / bl as f64)
}

/// 二分插入并按原版规则把同 key 项放到已有同 key 项之前。
pub fn sort_insert<T>(arr: &mut Vec<(f64, T)>, data: (f64, T)) {
    let key = data.0;
    let mut left: isize = 0;
    let mut right: isize = arr.len() as isize - 1;
    while left <= right {
        let middle = ((left + right) / 2) as usize;
        if key == arr[middle].0 {
            left = middle as isize;
            break;
        } else if key < arr[middle].0 {
            right = middle as isize - 1;
        } else {
            left = middle as isize + 1;
        }
    }
    while left > 0 {
        if arr[(left - 1) as usize].0 != key {
            break;
        }
        left -= 1;
    }
    let at = (left.max(0) as usize).min(arr.len());
    arr.insert(at, data);
}

pub fn arr_push<'a, T: Clone>(list: &'a mut Vec<T>, new_list: &[T]) -> &'a mut Vec<T> {
    let mut i = 0usize;
    while i * 1000 < new_list.len() {
        let start = i * 1000;
        let end = ((i + 1) * 1000).min(new_list.len());
        list.extend_from_slice(&new_list[start..end]);
        i += 1;
    }
    list
}

pub fn arr_unshift<'a, T: Clone>(list: &'a mut Vec<T>, new_list: &[T]) -> &'a mut Vec<T> {
    let mut i = 0usize;
    while i * 1000 < new_list.len() {
        let start = i * 1000;
        let end = ((i + 1) * 1000).min(new_list.len());
        let pos = (i * 1000).min(list.len());
        let chunk = new_list[start..end].to_vec();
        list.splice(pos..pos, chunk);
        i += 1;
    }
    list
}

pub fn arr_push_by_position<'a, T: Clone>(list: &'a mut Vec<T>, new_list: &[T], position: usize) -> &'a mut Vec<T> {
    let mut i = 0usize;
    while i * 1000 < new_list.len() {
        let start = i * 1000;
        let end = ((i + 1) * 1000).min(new_list.len());
        let pos = (position + i * 1000).min(list.len());
        let chunk = new_list[start..end].to_vec();
        list.splice(pos..pos, chunk);
        i += 1;
    }
    list
}

pub fn arr_shuffle<T>(array: &mut [T], mut random: impl FnMut() -> f64) {
    let mut current_index = array.len();
    while current_index != 0 {
        let random_index = (random() * current_index as f64).floor() as usize;
        current_index -= 1;
        array.swap(current_index, random_index.min(array.len().saturating_sub(1)));
    }
}

/// 原版 `Buffer.from(str, 'base64').toString()`（UTF-8 解码）。
pub fn b64_decode_unicode(text: &str) -> String {
    let cleaned: String = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            '-' => '+',
            '_' => '/',
            other => other,
        })
        .collect();
    let mut padded = cleaned;
    while padded.len() % 4 != 0 {
        padded.push('=');
    }
    match base64::engine::general_purpose::STANDARD.decode(padded.as_bytes()) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(_) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn time_size_and_play_count() {
        assert_eq!(format_play_time(0.0), "--/--");
        assert_eq!(format_play_time(65.9), "01:05");
        assert_eq!(format_play_time2(3599.0), "59:59");
        assert_eq!(size_formate(0.0), "0 B");
        assert_eq!(size_formate(1024.0), "1.00 KiB");
        assert_eq!(size_formate(1536.0), "1.50 KiB");
        assert_eq!(format_play_count(9999.0), "9999");
        assert_eq!(format_play_count(12345.0), "1.2万");
        assert_eq!(format_play_count(123_456_789.0), "1.2亿");
        assert_eq!(date_format(&json!(0), None), "");
        assert_eq!(date_format(&json!("bad"), None), "");
        let ms = 1_700_000_000_000i64;
        let expected = date_format_ms(ms, "Y-M-D h:m:s");
        assert_eq!(date_format(&json!(ms), None), expected);
    }

    #[test]
    fn strings_arrays_and_base64() {
        assert!(is_url("https://a.b/c"));
        assert!(!is_url("ftp://a"));
        assert_eq!(filter_file_name("a/b\\c:d*e?f#g\"h<i>j|k"), "abcdefghijk");
        assert_eq!(parse_url_params("a=1&b=2&c").get("b"), Some(&json!("2")));
        assert_eq!(similar("kitten", "sitting"), 1.0 - 3.0 / 7.0);
        assert_eq!(similar("", "x"), 0.0);
        let mut list = vec![1, 2];
        arr_push(&mut list, &[3, 4]);
        assert_eq!(list, vec![1, 2, 3, 4]);
        arr_unshift(&mut list, &[0, 9]);
        assert_eq!(list, vec![0, 9, 1, 2, 3, 4]);
        arr_push_by_position(&mut list, &[7, 8], 1);
        assert_eq!(list, vec![0, 7, 8, 9, 1, 2, 3, 4]);
        let mut items = vec![(5.0, "a"), (5.0, "b"), (9.0, "c")];
        sort_insert(&mut items, (5.0, "z"));
        assert_eq!(items.iter().map(|x| x.1).collect::<Vec<_>>(), vec!["z", "a", "b", "c"]);
        let mut arr = [1, 2, 3];
        let mut seq = [0.1f64, 0.2, 0.3].into_iter();
        arr_shuffle(&mut arr, || seq.next().unwrap_or(0.0));
        assert_eq!(arr.len(), 3);
        assert_eq!(b64_decode_unicode("5Lit5paH"), "中文");
        assert!(crate::utils::js::utf16_len("😀") == 2);
    }
}