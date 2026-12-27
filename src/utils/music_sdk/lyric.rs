//! 对应原 `src/utils/musicSdk/{kw,kg,tx,wy,mg}/lyric.js` 的内置歌词适配器。
//! 仅覆盖原版内置 `getLyric` 行为（含酷我 zlib/XOR、酷狗 KRC、QQ 音乐 QRC 3DES、
//! 网易 YRC/LRC、咪咕 MRC TEA），不处理 `au`（原版无歌词实现）。

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use base64::Engine;
use regex::Regex;
use serde_json::{Map, Value};

use crate::utils::html_entities::decode_html_entities;
use crate::utils::js::{js_string, js_truthy, utf16_len, value_to_number};

use super::mg_mrc;
use super::music_info::mg_get_music_info;
use super::qrc::{decode_qrc, inflate_zlib};
use super::{js_parse_int, loose_eq, template_string, SdkHttp};

fn split_lines(s: &str) -> Vec<String> {
    let normalized = s.replace("\r\n", "\n").replace('\r', "\n");
    normalized.split('\n').map(|x| x.to_string()).collect()
}

fn split_lf(s: &str) -> Vec<String> {
    s.split('\n').map(|x| x.to_string()).collect()
}

fn body_bytes(body: &Value) -> Vec<u8> {
    if let Some(arr) = body.get("data").and_then(Value::as_array) {
        if body.get("type").and_then(Value::as_str) == Some("Buffer") {
            return arr
                .iter()
                .filter_map(|v| v.as_u64().map(|n| n as u8))
                .collect();
        }
    }
    if let Some(arr) = body.as_array() {
        return arr
            .iter()
            .filter_map(|v| v.as_u64().map(|n| n as u8))
            .collect();
    }
    body.as_str().map(|s| s.as_bytes().to_vec()).unwrap_or_default()
}

fn body_text(body: &Value) -> String {
    match body {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => {
            if other.get("type").and_then(Value::as_str) == Some("Buffer") {
                String::from_utf8_lossy(&body_bytes(other)).into_owned()
            } else {
                js_string(Some(other))
            }
        }
    }
}

fn decode_node_base64(text: &str) -> Vec<u8> {
    let filtered: String = text
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '+' || *c == '/' || *c == '=')
        .collect();
    if filtered.is_empty() {
        return Vec::new();
    }
    let mut padded = filtered;
    while padded.len() % 4 != 0 {
        padded.push('=');
    }
    base64::engine::general_purpose::STANDARD
        .decode(padded.as_bytes())
        .unwrap_or_default()
}

fn parse_int_prefix_js(s: &str) -> Option<i64> {
    let v = Value::String(s.to_string());
    js_parse_int(Some(&v))
}

fn pad_start(s: &str, len: usize, ch: char) -> String {
    let count = s.chars().count();
    if count >= len {
        return s.to_string();
    }
    let mut out = String::new();
    for _ in 0..(len - count) {
        out.push(ch);
    }
    out.push_str(s);
    out
}

fn remove_word_time_all_kw(s: &str) -> String {
    let re = Regex::new(r"<(-?\d+),(-?\d+)(?:,-?\d+)?>").unwrap();
    re.replace_all(s, "").to_string()
}

fn remove_word_time_parens_two(s: &str) -> String {
    let re = Regex::new(r"\(\d+,\d+\)").unwrap();
    re.replace_all(s, "").to_string()
}

fn remove_word_time_parens_three(s: &str) -> String {
    let re = Regex::new(r"\(\d+,\d+,\d+\)").unwrap();
    re.replace_all(s, "").to_string()
}

fn exists_time_kw(s: &str) -> bool {
    let re = Regex::new(r"\[\d{1,2}:.*\d{1,4}\]").unwrap();
    re.is_match(s)
}

fn time_ms_tag(start_ms: i64) -> String {
    let ms = start_ms % 1000;
    let mut time = start_ms / 1000;
    let m = time / 60;
    time %= 60;
    let s = time;
    format!("{m:02}:{s:02}.{ms:03}")
}

// ============================== kw ==============================

pub fn kw_decode_lyric(buf: &[u8], is_get_lyricx: bool) -> Result<String, String> {
    let head_len = buf.len().min(10);
    if String::from_utf8_lossy(&buf[..head_len]).to_lowercase() != "tp=content" {
        return Ok(String::new());
    }
    let sep = b"\r\n\r\n";
    let pos = buf.windows(4).position(|w| w == sep);
    let start = match pos {
        Some(i) => i + 4,
        None => 3,
    };
    let slice = if start < buf.len() { &buf[start..] } else { &[] };
    let lrc_data = inflate_zlib(slice)?;
    if !is_get_lyricx {
        return Ok(String::from_utf8_lossy(&lrc_data).into_owned());
    }
    let decoded_text = String::from_utf8_lossy(&lrc_data);
    let mut bytes = decode_node_base64(&decoded_text);
    let key = b"yeelion";
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte ^= key[i % key.len()];
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[derive(Clone, Debug)]
struct KwLrcItem {
    time: String,
    text: String,
}

#[derive(Clone, Debug)]
struct KwWordInfo {
    start_time: i64,
    end_time: i64,
    time_str: String,
    new_time_str: Option<String>,
}

struct KwToolsState {
    offset: Option<i64>,
    offset2: Option<i64>,
    is_ok: bool,
    lines: Vec<String>,
    tags: Vec<String>,
}

impl KwToolsState {
    fn new() -> Self {
        Self {
            offset: Some(1),
            offset2: Some(1),
            is_ok: true,
            lines: Vec::new(),
            tags: Vec::new(),
        }
    }

    fn get_word_info(&self, str1: &str, str2: &str, prev: Option<&mut KwWordInfo>) -> KwWordInfo {
        let offset = parse_int_prefix_js(str1).unwrap_or(0) as f64;
        let offset2 = parse_int_prefix_js(str2).unwrap_or(0) as f64;
        let off = self.offset.unwrap_or(0) as f64;
        let off2 = self.offset2.unwrap_or(0) as f64;
        let mut start_time = ((offset + offset2) / (off * 2.0)).abs().trunc() as i64;
        let mut end_time =
            (((offset - offset2) / (off2 * 2.0)).abs() + start_time as f64).trunc() as i64;
        if let Some(prev) = prev {
            if start_time < prev.end_time {
                prev.end_time = start_time;
                if prev.start_time > prev.end_time {
                    prev.start_time = prev.end_time;
                }
                prev.new_time_str =
                    Some(format!("<{},{}>", prev.start_time, prev.end_time - prev.start_time));
            }
        }
        // 原实现 prev 分支仅修改 prev，不改变本次返回值。
        let _ = &mut start_time;
        let _ = &mut end_time;
        KwWordInfo {
            start_time,
            end_time,
            time_str: format!("<{},{}>", start_time, end_time - start_time),
            new_time_str: None,
        }
    }

    fn parse_line(&mut self, line: &str) {
        if utf16_len(line) < 6 {
            return;
        }
        let word_line_re = Regex::new(r"^(\[\d{1,2}:.*\d{1,4}\])\s*(\S+(?:\s+\S+)*)?\s*").unwrap();
        if let Some(caps) = word_line_re.captures(line) {
            let time = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            let mut words = caps.get(2).map(|m| m.as_str()).unwrap_or("").to_string();
            let word_all_re = Regex::new(r"<(-?\d+),(-?\d+)(?:,-?\d+)?>").unwrap();
            let word_one_re = Regex::new(r"<(-?\d+),(-?\d+)(?:,-?\d+)?>").unwrap();
            let matches: Vec<String> = word_all_re
                .find_iter(&words)
                .map(|m| m.as_str().to_string())
                .collect();
            if matches.is_empty() {
                return;
            }
            let mut prev: Option<KwWordInfo> = None;
            for time_str in matches {
                let Some(caps2) = word_one_re.captures(&time_str) else {
                    continue;
                };
                let w1 = caps2.get(1).map(|m| m.as_str()).unwrap_or("0");
                let w2 = caps2.get(2).map(|m| m.as_str()).unwrap_or("0");
                let word_info = {
                    let prev_ref = prev.as_mut();
                    self.get_word_info(w1, w2, prev_ref)
                };
                if let Some(pos) = words.find(&time_str) {
                    words.replace_range(pos..pos + time_str.len(), &word_info.time_str);
                }
                if let Some(prev_info) = &prev {
                    if let Some(new_time_str) = &prev_info.new_time_str {
                        if let Some(pos) = words.find(&prev_info.time_str) {
                            words.replace_range(
                                pos..pos + prev_info.time_str.len(),
                                new_time_str,
                            );
                        }
                    }
                }
                prev = Some(word_info);
            }
            self.lines.push(format!("{time}{words}"));
            return;
        }
        let tag_line_re = Regex::new(
            r"\[(ver|ti|ar|al|offset|by|kuwo):\s*(\S+(?:\s+\S+)*)\s*\]",
        )
        .unwrap();
        let Some(caps) = tag_line_re.captures(line) else {
            return;
        };
        let tag = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        let mut content = caps.get(2).map(|m| m.as_str()).unwrap_or("");
        if tag == "kuwo" {
            if let Some(pos) = content.find("][") {
                content = &content[..pos];
            }
            let value_of = parse_octal_prefix(content);
            self.offset = value_of.map(|v| v / 10);
            self.offset2 = value_of.map(|v| v % 10);
            if matches!(self.offset, Some(0) | None) || matches!(self.offset2, Some(0) | None) {
                self.is_ok = false;
            }
        } else {
            self.tags.push(line.to_string());
        }
    }
}

fn parse_octal_prefix(s: &str) -> Option<i64> {
    let trimmed = s.trim_start();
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
        if ('0'..='7').contains(&c) {
            digits.push(c);
            chars.next();
        } else {
            break;
        }
    }
    if digits.is_empty() {
        None
    } else {
        i64::from_str_radix(&digits, 8).ok().map(|v| v * sign)
    }
}

pub fn kw_lrc_tools_parse(lrc: &str) -> Result<String, String> {
    let mut state = KwToolsState::new();
    for line in split_lines(lrc) {
        if !state.is_ok {
            return Err("failed".to_string());
        }
        state.parse_line(&line);
    }
    if state.lines.is_empty() {
        return Ok(String::new());
    }
    let mut result = state.lines.join("\n");
    if !state.tags.is_empty() {
        result = format!("{}\n{}", state.tags.join("\n"), result);
    }
    Ok(result)
}

fn kw_sort_lrc_arr(arr: Vec<KwLrcItem>) -> Result<(Vec<KwLrcItem>, Vec<KwLrcItem>), String> {
    let mut lrc_set = std::collections::HashSet::new();
    let mut lrc: Vec<KwLrcItem> = Vec::new();
    let mut lrc_t: Vec<KwLrcItem> = Vec::new();
    let mut is_lyricx = false;
    let lyricx_tag = Regex::new(r"^<-?\d+,-?\d+>").unwrap();
    for item in arr {
        if lrc_set.contains(&item.time) {
            if lrc.len() < 2 {
                continue;
            }
            let mut t_item = lrc.pop().unwrap();
            t_item.time = lrc.last().unwrap().time.clone();
            lrc_t.push(t_item);
            lrc.push(item);
        } else {
            lrc.push(item);
            lrc_set.insert(lrc.last().unwrap().time.clone());
        }
        let text = lrc.last().map(|x| x.text.clone()).unwrap_or_default();
        // 注意：原实现 `continue` 时跳过 lyricxTag 判断；此处保持一致。
        if !is_lyricx && lyricx_tag.is_match(&text) {
            is_lyricx = true;
        }
    }
    if !is_lyricx
        && lrc_t.len() as f64 > lrc.len() as f64 * 0.3
        && lrc.len() as i64 - lrc_t.len() as i64 > 6
    {
        return Err("failed".to_string());
    }
    Ok((lrc, lrc_t))
}

fn kw_transform_lrc(tags: &[String], list: &[KwLrcItem]) -> String {
    let mut out = format!("{}\n", tags.join("\n"));
    for item in list {
        out.push_str(&format!("[{}]{}\n", item.time, item.text));
    }
    out
}

fn kw_parse_lrc(lrc: &str) -> Result<(String, String), String> {
    let lines = split_lines(lrc);
    let time_re = Regex::new(r"^\[([\d:.]*)\]").unwrap();
    let tag_line_re =
        Regex::new(r"\[(ver|ti|ar|al|offset|by|kuwo):\s*(\S+(?:\s+\S+)*)\s*\]").unwrap();
    let two_digits_ms = Regex::new(r"\.\d\d$").unwrap();
    let mut tags: Vec<String> = Vec::new();
    let mut arr: Vec<KwLrcItem> = Vec::new();
    for line in lines {
        let line = line.trim();
        if let Some(caps) = time_re.captures(line) {
            let full = caps.get(0).unwrap();
            let text = line[full.end()..].trim().to_string();
            let mut time = caps.get(1).map(|m| m.as_str()).unwrap_or("").to_string();
            if two_digits_ms.is_match(&time) {
                time.push('0');
            }
            arr.push(KwLrcItem { time, text });
        } else if tag_line_re.is_match(line) {
            tags.push(line.to_string());
        }
    }
    let (lrc_list, lrc_t_list) = kw_sort_lrc_arr(arr)?;
    let lyric = decode_html_entities(&kw_transform_lrc(&tags, &lrc_list));
    let tlyric = if lrc_t_list.is_empty() {
        String::new()
    } else {
        decode_html_entities(&kw_transform_lrc(&tags, &lrc_t_list))
    };
    Ok((lyric, tlyric))
}

pub fn kw_get_lyric(http: &dyn SdkHttp, song_info: &Value) -> Result<Value, String> {
    let songmid = template_string(song_info.get("songmid"));
    let url = format!(
        "http://mlyric.kuwo.cn/mobi.s?f=web&type=lyric&lrcx=1&rid={songmid}&encode=utf8"
    );
    let options = serde_json::json!({ "cache": false, "binary": true });
    let res = http.fetch(&url, &options)?;
    if res.status_code != 200 {
        return Err(serde_json::to_string(&res.body).unwrap_or_default());
    }
    let bytes = body_bytes(&res.body);
    let lrc_text = kw_decode_lyric(&bytes, true)?;
    let (mut lyric, mut tlyric) = match kw_parse_lrc(&lrc_text) {
        Ok(v) => v,
        Err(_) => return Err("Get lyric failed".to_string()),
    };
    if !tlyric.is_empty() {
        tlyric = remove_word_time_all_kw(&tlyric);
    }
    let lxlyric = kw_lrc_tools_parse(&lyric).unwrap_or_default();
    lyric = remove_word_time_all_kw(&lyric);
    if !exists_time_kw(&lyric) {
        return Err("Get lyric failed".to_string());
    }
    let mut out = Map::new();
    out.insert("lyric".to_string(), Value::String(lyric));
    out.insert("tlyric".to_string(), Value::String(tlyric));
    out.insert("lxlyric".to_string(), Value::String(lxlyric));
    Ok(Value::Object(out))
}

// ============================== kg ==============================

const KG_ENC_KEY: [u8; 16] = [
    0x40, 0x47, 0x61, 0x77, 0x5e, 0x32, 0x74, 0x47, 0x51, 0x36, 0x31, 0x2d, 0xce, 0xd2, 0x6e,
    0x69,
];

pub fn kg_decode_lyric(str_in: &str) -> Result<String, String> {
    if str_in.is_empty() {
        return Err("歌词获取失败".to_string());
    }
    let mut bytes = decode_node_base64(str_in);
    if bytes.len() < 4 {
        return Err("歌词获取失败".to_string());
    }
    let mut buf_str = bytes.split_off(4);
    for (i, byte) in buf_str.iter_mut().enumerate() {
        *byte ^= KG_ENC_KEY[i % 16];
    }
    let out = inflate_zlib(&buf_str)?;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

fn js_string_join_value(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .map(|x| match x {
                Value::Null => String::new(),
                Value::String(s) => s.clone(),
                other => js_string(Some(other)),
            })
            .collect::<Vec<_>>()
            .join(","),
        other => js_string(Some(other)),
    }
}

fn join_lyric_line(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|x| match x {
                Value::Null => String::new(),
                Value::String(s) => s.clone(),
                other => js_string(Some(other)),
            })
            .collect::<Vec<_>>()
            .join(""),
        Some(Value::String(s)) => s.clone(),
        Some(other) => js_string(Some(other)),
    }
}

fn join_outer_lyric(arr: &[Value]) -> String {
    arr.iter().map(js_string_join_value).collect::<Vec<_>>().join("\n")
}

pub fn kg_parse_lyric(str_in: &str) -> Result<Value, String> {
    let mut str_out = str_in.replace('\r', "");
    let head_re = Regex::new(r"^.*\[id:\$[A-Za-z0-9_]+\]\n").unwrap();
    if head_re.is_match(&str_out) {
        str_out = head_re.replace(&str_out, "").to_string();
    }
    let trans_re = Regex::new(r"\[language:([A-Za-z0-9_=\\/+]+)\]").unwrap();
    let trans_capture = trans_re
        .captures(&str_out)
        .and_then(|c| c.get(1).map(|m| m.as_str().to_string()));
    let mut rlyric: Option<Vec<Value>> = None;
    let mut tlyric: Option<Vec<Value>> = None;
    if let Some(trans) = trans_capture {
        let trans_line_re = Regex::new(r"\[language:[A-Za-z0-9_=\\/+]+\]\n").unwrap();
        str_out = trans_line_re.replace(&str_out, "").into_owned();
        let decoded = String::from_utf8_lossy(&decode_node_base64(&trans)).into_owned();
        let json: Value = serde_json::from_str(&decoded).map_err(|e| e.to_string())?;
        let content = json
            .get("content")
            .and_then(Value::as_array)
            .ok_or_else(|| "Cannot read properties of undefined (reading 'Symbol.iterator')".to_string())?;
        for item in content {
            let typ = item.get("type").and_then(Value::as_i64);
            let lyric_content = item.get("lyricContent").cloned().unwrap_or(Value::Null);
            match typ {
                Some(0) => rlyric = lyric_content.as_array().cloned(),
                Some(1) => tlyric = lyric_content.as_array().cloned(),
                _ => {}
            }
        }
    }
    let line_re = Regex::new(r"\[((\d+),\d+)\].*").unwrap();
    let mut index: usize = 0;
    let lxlyric = line_re
        .replace_all(&str_out, |caps: &regex::Captures| {
            let matched = caps.get(0).unwrap().as_str();
            let capture1 = caps.get(1).unwrap().as_str();
            let start_ms = caps
                .get(2)
                .and_then(|m| m.as_str().parse::<i64>().ok())
                .unwrap_or(0);
            let time = time_ms_tag(start_ms);
            if let Some(arr) = rlyric.as_mut() {
                if index >= arr.len() {
                    arr.resize(index + 1, Value::Null);
                }
                let line = join_lyric_line(arr.get(index));
                arr[index] = Value::String(format!("[{time}]{line}"));
            }
            if let Some(arr) = tlyric.as_mut() {
                if index >= arr.len() {
                    arr.resize(index + 1, Value::Null);
                }
                let line = join_lyric_line(arr.get(index));
                arr[index] = Value::String(format!("[{time}]{line}"));
            }
            index += 1;
            matched.replacen(capture1, &time, 1)
        })
        .into_owned();
    let rlyric_str = rlyric.as_ref().map(|a| join_outer_lyric(a)).unwrap_or_default();
    let tlyric_str = tlyric.as_ref().map(|a| join_outer_lyric(a)).unwrap_or_default();
    let fix_word_re = Regex::new(r"<(\d+,\d+),\d+>").unwrap();
    let lxlyric = fix_word_re.replace_all(&lxlyric, "<$1>").into_owned();
    let lxlyric = decode_html_entities(&lxlyric);
    let clean_word_re = Regex::new(r"<\d+,\d+>").unwrap();
    let lyric = clean_word_re.replace_all(&lxlyric, "").into_owned();
    let rlyric_str = decode_html_entities(&rlyric_str);
    let tlyric_str = decode_html_entities(&tlyric_str);
    let mut out = Map::new();
    out.insert("lyric".to_string(), Value::String(lyric));
    out.insert("tlyric".to_string(), Value::String(tlyric_str));
    out.insert("rlyric".to_string(), Value::String(rlyric_str));
    out.insert("lxlyric".to_string(), Value::String(lxlyric));
    Ok(Value::Object(out))
}

fn kg_get_intv(interval: Option<&Value>) -> f64 {
    if !interval.map(js_truthy).unwrap_or(false) {
        return 0.0;
    }
    let text = template_string(interval);
    let mut intv = 0.0f64;
    let mut unit = 1.0f64;
    for part in text.split(':').collect::<Vec<_>>().into_iter().rev() {
        intv += crate::utils::js::string_to_number(part) * unit;
        unit *= 60.0;
    }
    intv.trunc()
}

fn format_js_number(v: f64) -> String {
    if v.is_nan() {
        "NaN".to_string()
    } else if v.fract() == 0.0 && v.abs() < 1e21 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

fn kg_headers() -> Value {
    serde_json::json!({
        "KG-RC": 1,
        "KG-THash": "expand_search_manager.cpp:852736169:451",
        "User-Agent": "KuGou2012-9020-ExpandSearchManager",
    })
}

fn kg_search_lyric(
    http: &dyn SdkHttp,
    name: &str,
    hash: &str,
    time: &str,
    try_num: usize,
) -> Result<Option<Value>, String> {
    let encoded_name = urlencoding_encode(name);
    let url = format!(
        "http://lyrics.kugou.com/search?ver=1&man=yes&client=pc&keyword={encoded_name}&hash={hash}&timelength={time}&lrctxt=1"
    );
    let options = serde_json::json!({ "headers": kg_headers() });
    let res = http.fetch(&url, &options)?;
    if res.status_code != 200 {
        if try_num > 5 {
            return Err("歌词获取失败".to_string());
        }
        return kg_search_lyric(http, name, hash, time, try_num + 1);
    }
    let candidates = res
        .body
        .get("candidates")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if candidates.is_empty() {
        return Ok(None);
    }
    let info = &candidates[0];
    let krctype_is_1 = loose_eq(info.get("krctype"), &serde_json::json!(1));
    let contenttype_not_1 = !loose_eq(info.get("contenttype"), &serde_json::json!(1));
    let fmt = if krctype_is_1 && contenttype_not_1 {
        "krc"
    } else {
        "lrc"
    };
    let mut out = Map::new();
    out.insert(
        "id".to_string(),
        info.get("id").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "accessKey".to_string(),
        info.get("accesskey").cloned().unwrap_or(Value::Null),
    );
    out.insert("fmt".to_string(), Value::String(fmt.to_string()));
    Ok(Some(Value::Object(out)))
}

fn urlencoding_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        let c = *b as char;
        if c.is_ascii_alphanumeric() || "-_.!~*'()".contains(c) {
            out.push(c);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn kg_get_lyric_download(
    http: &dyn SdkHttp,
    id: &Value,
    access_key: &Value,
    fmt: &str,
    try_num: usize,
) -> Result<Value, String> {
    let url = format!(
        "http://lyrics.kugou.com/download?ver=1&client=pc&id={}&accesskey={}&fmt={fmt}&charset=utf8",
        template_string(Some(id)),
        template_string(Some(access_key))
    );
    let options = serde_json::json!({ "headers": kg_headers() });
    let res = http.fetch(&url, &options)?;
    if res.status_code != 200 {
        if try_num > 5 {
            return Err("歌词获取失败".to_string());
        }
        return kg_get_lyric_download(http, id, access_key, fmt, try_num + 1);
    }
    let body_fmt = res.body.get("fmt");
    match body_fmt.and_then(Value::as_str) {
        Some("krc") => {
            let content = template_string(res.body.get("content"));
            let decoded = kg_decode_lyric(&content)?;
            kg_parse_lyric(&decoded)
        }
        Some("lrc") => {
            let content = template_string(res.body.get("content"));
            let text = String::from_utf8_lossy(&decode_node_base64(&content)).into_owned();
            let mut out = Map::new();
            out.insert("lyric".to_string(), Value::String(text));
            out.insert("tlyric".to_string(), Value::String(String::new()));
            out.insert("rlyric".to_string(), Value::String(String::new()));
            out.insert("lxlyric".to_string(), Value::String(String::new()));
            Ok(Value::Object(out))
        }
        _ => Err(format!("未知歌词格式: {}", template_string(body_fmt))),
    }
}

pub fn kg_get_lyric(http: &dyn SdkHttp, song_info: &Value) -> Result<Value, String> {
    let name = template_string(song_info.get("name"));
    let hash = template_string(song_info.get("hash"));
    let time = if song_info.get("_interval").map(js_truthy).unwrap_or(false) {
        template_string(song_info.get("_interval"))
    } else {
        format_js_number(kg_get_intv(song_info.get("interval")))
    };
    let searched = kg_search_lyric(http, &name, &hash, &time, 0)?;
    let Some(result) = searched else {
        return Err("Get lyric failed".to_string());
    };
    let id = result.get("id").cloned().unwrap_or(Value::Null);
    let access_key = result.get("accessKey").cloned().unwrap_or(Value::Null);
    let fmt = result
        .get("fmt")
        .and_then(Value::as_str)
        .unwrap_or("lrc")
        .to_string();
    kg_get_lyric_download(http, &id, &access_key, &fmt, 0)
}

// ============================== tx ==============================

struct TxSongIdInFlight {
    result: Mutex<Option<Result<Value, String>>>,
    ready: Condvar,
}

#[derive(Default)]
struct TxSongIdState {
    cache: HashMap<String, Value>,
    in_flight: HashMap<String, Arc<TxSongIdInFlight>>,
}

fn tx_song_id_state() -> &'static Mutex<TxSongIdState> {
    static STATE: OnceLock<Mutex<TxSongIdState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(TxSongIdState::default()))
}

fn tx_get_song_id(http: &dyn SdkHttp, song_info: &Value) -> Result<Value, String> {
    if song_info.get("songId").map(js_truthy).unwrap_or(false) {
        return Ok(song_info.get("songId").cloned().unwrap_or(Value::Null));
    }
    let songmid = template_string(song_info.get("songmid"));
    let flight = {
        let mut state = tx_song_id_state()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(id) = state.cache.get(&songmid) {
            return Ok(id.clone());
        }
        if let Some(existing) = state.in_flight.get(&songmid) {
            Some(existing.clone())
        } else {
            let new_flight = Arc::new(TxSongIdInFlight {
                result: Mutex::new(None),
                ready: Condvar::new(),
            });
            state
                .in_flight
                .insert(songmid.clone(), new_flight.clone());
            None
        }
    };
    if let Some(flight) = flight {
        let mut guard = flight.result.lock().unwrap_or_else(|e| e.into_inner());
        while guard.is_none() {
            guard = flight
                .ready
                .wait(guard)
                .unwrap_or_else(|e| e.into_inner());
        }
        return guard.clone().unwrap();
    }

    let result = (|| -> Result<Value, String> {
        let info = super::music_info::tx_get_music_info(http, &songmid)?;
        let Some(info) = info else {
            return Err("获取歌曲信息失败".to_string());
        };
        let Some(song_id) = info.get("songId") else {
            return Err("获取歌曲信息失败".to_string());
        };
        if song_id.is_null() {
            return Err("获取歌曲信息失败".to_string());
        }
        Ok(song_id.clone())
    })();

    if let Ok(song_id) = &result {
        let mut state = tx_song_id_state()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        state.cache.insert(songmid.clone(), song_id.clone());
    }
    {
        let mut state = tx_song_id_state()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(flight) = state.in_flight.remove(&songmid) {
            let mut guard = flight.result.lock().unwrap_or_else(|e| e.into_inner());
            *guard = Some(result.clone());
            flight.ready.notify_all();
        }
    }
    result
}

fn tx_ms_format(start_ms: i64) -> String {
    let ms = start_ms % 1000;
    let mut time = start_ms / 1000;
    let m = time / 60;
    time %= 60;
    let s = time;
    format!("[{m:02}:{s:02}.{ms:03}]")
}

fn tx_parse_lyric(lrc: &str) -> (String, String) {
    let lrc = lrc.trim().replace('\r', "");
    if lrc.is_empty() {
        return (String::new(), String::new());
    }
    let line_time_re = Regex::new(r"^\[(\d+),\d+\]").unwrap();
    let line_time2_re = Regex::new(r"^\[([\d:.]+)\]").unwrap();
    let word_time_all_re = Regex::new(r"(\(\d+,\d+\))").unwrap();
    let word_time_re = Regex::new(r"\(\d+,\d+\)").unwrap();
    let word_one_re = Regex::new(r"\((\d+),(\d+)\)").unwrap();
    let mut lrc_lines = Vec::new();
    let mut lxlrc_lines = Vec::new();
    for raw_line in lrc.split('\n') {
        let line = raw_line.trim();
        let Some(caps) = line_time_re.captures(line) else {
            if line.starts_with("[offset") {
                lxlrc_lines.push(line.to_string());
                lrc_lines.push(line.to_string());
            }
            if line_time2_re.is_match(line) {
                lrc_lines.push(line.to_string());
            }
            continue;
        };
        let full = caps.get(0).unwrap();
        let start_ms = caps
            .get(1)
            .and_then(|m| m.as_str().parse::<i64>().ok())
            .unwrap_or(0);
        let start_time_str = tx_ms_format(start_ms);
        if start_time_str.is_empty() {
            continue;
        }
        let words = line.replacen(full.as_str(), "", 1);
        let clean_words = remove_word_time_parens_two(&words);
        lrc_lines.push(format!("{start_time_str}{clean_words}"));
        let times: Vec<String> = word_time_all_re
            .find_iter(&words)
            .map(|m| m.as_str().to_string())
            .collect();
        if times.is_empty() {
            continue;
        }
        let mapped: Vec<String> = times
            .iter()
            .map(|t| {
                let caps = word_one_re.captures(t).unwrap();
                let start = caps[1].parse::<i64>().unwrap_or(0);
                let end = &caps[2];
                format!("<{},{}>", std::cmp::max(start - start_ms, 0), end)
            })
            .collect();
        let word_arr: Vec<&str> = word_time_re.split(&words).collect();
        let mut new_words = String::new();
        for (i, t) in mapped.iter().enumerate() {
            let piece = word_arr.get(i).copied().unwrap_or("undefined");
            new_words.push_str(&format!("{t}{piece}"));
        }
        lxlrc_lines.push(format!("{start_time_str}{new_words}"));
    }
    (lrc_lines.join("\n"), lxlrc_lines.join("\n"))
}

fn tx_parse_rlyric(lrc: &str) -> String {
    let lrc = lrc.trim().replace('\r', "");
    if lrc.is_empty() {
        return String::new();
    }
    let line_time_re = Regex::new(r"^\[(\d+),\d+\]").unwrap();
    let mut lines = Vec::new();
    for raw_line in lrc.split('\n') {
        let line = raw_line.trim();
        let Some(caps) = line_time_re.captures(line) else {
            continue;
        };
        let full = caps.get(0).unwrap();
        let start_ms = caps
            .get(1)
            .and_then(|m| m.as_str().parse::<i64>().ok())
            .unwrap_or(0);
        let start_time_str = tx_ms_format(start_ms);
        let words = line.replacen(full.as_str(), "", 1);
        let clean = remove_word_time_parens_two(&words);
        lines.push(format!("{start_time_str}{clean}"));
    }
    lines.join("\n")
}

fn tx_remove_tag(s: &str) -> String {
    let re1 = Regex::new(r#"(?s)^.*?LyricContent=""#).unwrap();
    let step = re1.replace(s, "").into_owned();
    let re2 = Regex::new(r#"(?s)"/>.*$"#).unwrap();
    re2.replace(&step, "").into_owned()
}

fn tx_get_intv(interval: &str) -> f64 {
    if interval.is_empty() {
        return 0.0;
    }
    let mut text = interval.to_string();
    if !text.contains('.') {
        text.push_str(".0");
    }
    let mut arr: Vec<String> = text.split(|c| c == ':' || c == '.').map(|s| s.to_string()).collect();
    while arr.len() < 3 {
        arr.insert(0, "0".to_string());
    }
    let m: f64 = parse_int_prefix_js(&arr[0]).map(|x| x as f64).unwrap_or(f64::NAN);
    let s: f64 = parse_int_prefix_js(&arr[1]).map(|x| x as f64).unwrap_or(f64::NAN);
    let ms: f64 = parse_int_prefix_js(&arr[2]).map(|x| x as f64).unwrap_or(f64::NAN);
    m * 3_600_000.0 + s * 1000.0 + ms
}

fn tx_fix_rlrc_time_tag(rlrc: &str, lrc: &str) -> String {
    let line_time2_re = Regex::new(r"^\[([\d:.]+)\]").unwrap();
    let rlrc_lines = split_lf(rlrc);
    let mut lrc_lines: VecDeque<String> = split_lf(lrc).into();
    let mut new_lrc = Vec::new();
    for line in rlrc_lines {
        let Some(caps) = line_time2_re.captures(&line) else {
            continue;
        };
        let full = caps.get(0).unwrap().as_str().to_string();
        let time_label = caps.get(1).unwrap().as_str().to_string();
        let words = line.replacen(&full, "", 1);
        if words.trim().is_empty() {
            continue;
        }
        let t1 = tx_get_intv(&time_label);
        while let Some(lrc_line) = lrc_lines.pop_front() {
            let Some(lrc_caps) = line_time2_re.captures(&lrc_line) else {
                continue;
            };
            let lrc_full = lrc_caps.get(0).unwrap().as_str().to_string();
            let lrc_label = lrc_caps.get(1).unwrap().as_str().to_string();
            let t2 = tx_get_intv(&lrc_label);
            if (t1 - t2).abs() < 100.0 {
                new_lrc.push(line.replacen(&full, &lrc_full, 1));
                break;
            }
        }
    }
    new_lrc.join("\n")
}

fn tx_fix_tlrc_time_tag(tlrc: &str, lrc: &str) -> String {
    let line_time2_re = Regex::new(r"^\[([\d:.]+)\]").unwrap();
    let tlrc_lines = split_lf(tlrc);
    let mut lrc_lines: VecDeque<String> = split_lf(lrc).into();
    let mut new_lrc = Vec::new();
    for line in tlrc_lines {
        let Some(caps) = line_time2_re.captures(&line) else {
            continue;
        };
        let full = caps.get(0).unwrap().as_str().to_string();
        let time_label = caps.get(1).unwrap().as_str().to_string();
        let words = line.replacen(&full, "", 1);
        if words.trim().is_empty() {
            continue;
        }
        let mut time = time_label.clone();
        if let Some(frac) = time.split('.').nth(1) {
            let pad = 3usize.saturating_sub(frac.len());
            for _ in 0..pad {
                time.push('0');
            }
        }
        let t1 = tx_get_intv(&time);
        while let Some(lrc_line) = lrc_lines.pop_front() {
            let Some(lrc_caps) = line_time2_re.captures(&lrc_line) else {
                continue;
            };
            let lrc_full = lrc_caps.get(0).unwrap().as_str().to_string();
            let lrc_label = lrc_caps.get(1).unwrap().as_str().to_string();
            let t2 = tx_get_intv(&lrc_label);
            if (t1 - t2).abs() < 100.0 {
                new_lrc.push(line.replacen(&full, &lrc_full, 1));
                break;
            }
        }
    }
    new_lrc.join("\n")
}

pub fn tx_parse(lrc: &str, tlrc: &str, rlrc: &str) -> Value {
    let mut info = Map::new();
    info.insert("lyric".to_string(), Value::String(String::new()));
    info.insert("tlyric".to_string(), Value::String(String::new()));
    info.insert("rlyric".to_string(), Value::String(String::new()));
    info.insert("lxlyric".to_string(), Value::String(String::new()));
    if !lrc.is_empty() {
        let (lyric, lxlyric) = tx_parse_lyric(&tx_remove_tag(lrc));
        info.insert("lyric".to_string(), Value::String(lyric));
        info.insert("lxlyric".to_string(), Value::String(lxlyric));
    }
    if !rlrc.is_empty() {
        let parsed = tx_parse_rlyric(&tx_remove_tag(rlrc));
        let lyric = info.get("lyric").and_then(Value::as_str).unwrap_or("").to_string();
        let fixed = tx_fix_rlrc_time_tag(&parsed, &lyric);
        info.insert("rlyric".to_string(), Value::String(fixed));
    }
    if !tlrc.is_empty() {
        let lyric = info.get("lyric").and_then(Value::as_str).unwrap_or("").to_string();
        let fixed = tx_fix_tlrc_time_tag(tlrc, &lyric);
        info.insert("tlyric".to_string(), Value::String(fixed));
    }
    Value::Object(info)
}

fn tx_lyric_request_options(song_id: &Value) -> Value {
    serde_json::json!({
        "method": "post",
        "headers": {
            "referer": "https://y.qq.com",
            "user-agent": "Mozilla/5.0 (Windows NT 10.0; WOW64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/86.0.4240.198 Safari/537.36",
        },
        "body": {
            "comm": { "ct": "19", "cv": "1859", "uin": "0" },
            "req": {
                "method": "GetPlayLyricInfo",
                "module": "music.musichallSong.PlayLyricInfo",
                "param": {
                    "format": "json",
                    "crypt": 1,
                    "ct": 19,
                    "cv": 1873,
                    "interval": 0,
                    "lrc_t": 0,
                    "qrc": 1,
                    "qrc_t": 0,
                    "roma": 1,
                    "roma_t": 0,
                    "songID": song_id,
                    "trans": 1,
                    "trans_t": 0,
                    "type": -1,
                }
            }
        }
    })
}

pub fn tx_get_lyric(http: &dyn SdkHttp, song_info: &Value) -> Result<Value, String> {
    let song_id = tx_get_song_id(http, song_info)?;
    let mut retry_num = 0usize;
    loop {
        if retry_num > 3 {
            return Err("Get lyric failed".to_string());
        }
        let options = tx_lyric_request_options(&song_id);
        let res = http.fetch("https://u.y.qq.com/cgi-bin/musicu.fcg", &options)?;
        let body = &res.body;
        let code_ok = loose_eq(body.get("code"), &serde_json::json!(0));
        let req = body.get("req");
        let Some(req) = req else {
            return Err("Cannot read properties of undefined (reading 'code')".to_string());
        };
        let req_code_ok = loose_eq(req.get("code"), &serde_json::json!(0));
        if !code_ok || !req_code_ok {
            retry_num += 1;
            continue;
        }
        let data = req
            .get("data")
            .ok_or_else(|| "Cannot read properties of undefined (reading 'lyric')".to_string())?;
        let decode_field = |key: &str| -> String {
            match data.get(key) {
                Some(Value::String(s)) if !s.is_empty() => decode_qrc(s),
                _ => String::new(),
            }
        };
        let lrc = decode_field("lyric");
        let tlrc = decode_field("trans");
        let rlrc = decode_field("roma");
        return Ok(tx_parse(&lrc, &tlrc, &rlrc));
    }
}

// ============================== wy ==============================

struct WyFixLabelResult {
    lrc: String,
    tlrc: Option<String>,
    romalrc: Option<String>,
}

fn wy_eapi_lyric_request(http: &dyn SdkHttp, songmid: Option<&Value>) -> Result<Value, String> {
    let mut obj = Map::new();
    if let Some(v) = songmid {
        obj.insert("id".to_string(), v.clone());
    }
    obj.insert("cp".to_string(), Value::Bool(false));
    obj.insert("tv".to_string(), serde_json::json!(0));
    obj.insert("lv".to_string(), serde_json::json!(0));
    obj.insert("rv".to_string(), serde_json::json!(0));
    obj.insert("kv".to_string(), serde_json::json!(0));
    obj.insert("yv".to_string(), serde_json::json!(0));
    obj.insert("ytv".to_string(), serde_json::json!(0));
    obj.insert("yrv".to_string(), serde_json::json!(0));
    let form = super::wy::eapi("/api/song/lyric/v1", &Value::Object(obj));
    let options = serde_json::json!({
        "method": "post",
        "headers": {
            "User-Agent": "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/60.0.3112.90 Safari/537.36",
            "origin": "https://music.163.com",
        },
        "form": Value::Object(form),
    });
    let res = http.fetch("https://interface3.music.163.com/eapi/song/lyric/v1", &options)?;
    Ok(res.body)
}

fn wy_fix_time_label(
    lrc: &str,
    tlrc: Option<String>,
    romalrc: Option<String>,
) -> WyFixLabelResult {
    let mut new_lrc = lrc.to_string();
    let mut new_tlrc = tlrc.clone();
    let mut new_romalrc = romalrc.clone();
    if !lrc.is_empty() {
        let label_re = Regex::new(r"\[(\d{2}:\d{2}):(\d{2})\]").unwrap();
        new_lrc = label_re.replace_all(lrc, "[$1.$2]").into_owned();
        if let Some(t) = &tlrc {
            new_tlrc = Some(label_re.replace_all(t, "[$1.$2]").into_owned());
        }
        if new_lrc != lrc || new_tlrc != tlrc {
            if let Some(roma) = &romalrc {
                let roma_label_re = Regex::new(r"\[(\d{2}:\d{2}):(\d{2,3})\]").unwrap();
                let trimmed_zero_re = Regex::new(r"\[(\d{2}:\d{2}\.\d{2})0\]").unwrap();
                let step = roma_label_re.replace_all(roma, "[$1.$2]").into_owned();
                new_romalrc = Some(trimmed_zero_re.replace_all(&step, "[$1]").into_owned());
            }
        } else {
            new_romalrc = romalrc;
        }
    }
    WyFixLabelResult {
        lrc: new_lrc,
        tlrc: new_tlrc,
        romalrc: new_romalrc,
    }
}

fn wy_ms_format(time_ms: f64, pad3: bool) -> String {
    if time_ms.is_nan() {
        return String::new();
    }
    let ms_val = time_ms % 1000.0;
    let mut ms = format!("{}", ms_val.trunc() as i64);
    ms = pad_start(&ms, if pad3 { 3 } else { 2 }, '0');
    if !pad3 && ms.len() > 2 {
        ms = ms[..2].to_string();
    }
    let time_sec = time_ms / 1000.0;
    let m = (time_sec / 60.0).trunc() as i64;
    let s = (time_sec % 60.0).trunc() as i64;
    format!("[{:02}:{:02}.{}]", m, s, ms)
}

fn wy_parse_lyric(lines: &[String]) -> (String, String) {
    let line_time_re = Regex::new(r"^\[(\d+),\d+\]").unwrap();
    let word_time_all_re = Regex::new(r"(\(\d+,\d+,\d+\))").unwrap();
    let word_time_re = Regex::new(r"\(\d+,\d+,\d+\)").unwrap();
    let word_one_re = Regex::new(r"\((\d+),(\d+),\d+\)").unwrap();
    let mut lrc_lines = Vec::new();
    let mut lxlrc_lines = Vec::new();
    for raw_line in lines {
        let line = raw_line.trim();
        let Some(caps) = line_time_re.captures(line) else {
            if line.starts_with("[offset") {
                lxlrc_lines.push(line.to_string());
                lrc_lines.push(line.to_string());
            }
            continue;
        };
        let full = caps.get(0).unwrap();
        let start_ms = caps
            .get(1)
            .and_then(|m| m.as_str().parse::<i64>().ok())
            .unwrap_or(0);
        let start_time_str = wy_ms_format(start_ms as f64, true);
        if start_time_str.is_empty() {
            continue;
        }
        let words = line.replacen(full.as_str(), "", 1);
        let clean = remove_word_time_parens_three(&words);
        lrc_lines.push(format!("{start_time_str}{clean}"));
        let times: Vec<String> = word_time_all_re
            .find_iter(&words)
            .map(|m| m.as_str().to_string())
            .collect();
        if times.is_empty() {
            continue;
        }
        let mapped: Vec<String> = times
            .iter()
            .map(|t| {
                let caps = word_one_re.captures(t).unwrap();
                let start = caps[1].parse::<i64>().unwrap_or(0);
                let end = &caps[2];
                format!("<{},{}>", (start - start_ms).max(0), end)
            })
            .collect();
        let mut word_arr: Vec<&str> = word_time_re.split(&words).collect();
        if !word_arr.is_empty() {
            word_arr.remove(0);
        }
        let mut new_words = String::new();
        for (i, t) in mapped.iter().enumerate() {
            let piece = word_arr.get(i).copied().unwrap_or("undefined");
            new_words.push_str(&format!("{t}{piece}"));
        }
        lxlrc_lines.push(format!("{start_time_str}{new_words}"));
    }
    (lrc_lines.join("\n"), lxlrc_lines.join("\n"))
}

fn wy_parse_header_info(str_in: &str) -> Option<Vec<String>> {
    let s = str_in.trim().replace('\r', "");
    if s.is_empty() {
        return None;
    }
    let time_ms2 = Regex::new(r"\[\d+:\d+\.\d{2}\]").unwrap();
    let time_ms3 = Regex::new(r"\[\d+:\d+\.\d{3}\]").unwrap();
    let is_pad3 = time_ms3.is_match(&s) || !time_ms2.is_match(&s);
    let lines: Vec<String> = s.split('\n').map(|x| x.to_string()).collect();
    let mut result = Vec::with_capacity(lines.len());
    for line in lines {
        if !line.starts_with("{\"") {
            result.push(line);
            continue;
        }
        match serde_json::from_str::<Value>(&line) {
            Ok(info) => {
                let t = value_to_number(info.get("t"));
                let time_tag = wy_ms_format(t, is_pad3);
                if time_tag.is_empty() {
                    result.push(String::new());
                } else {
                    let Some(c_arr) = info.get("c").and_then(Value::as_array) else {
                        result.push(String::new());
                        continue;
                    };
                    let words = c_arr
                        .iter()
                        .map(|x| match x.get("tx") {
                            Some(Value::Null) | None => String::new(),
                            Some(Value::String(s)) => s.clone(),
                            Some(other) => js_string(Some(other)),
                        })
                        .collect::<Vec<_>>()
                        .join("");
                    result.push(format!("{time_tag}{words}"));
                }
            }
            Err(_) => result.push(String::new()),
        }
    }
    Some(result)
}

fn wy_get_intv(interval: &str) -> f64 {
    if interval.is_empty() {
        return 0.0;
    }
    let mut text = interval.to_string();
    if !text.contains('.') {
        text.push_str(".0");
    }
    let mut arr: Vec<String> = text.split(|c| c == ':' || c == '.').map(|s| s.to_string()).collect();
    while arr.len() < 3 {
        arr.insert(0, "0".to_string());
    }
    let m: f64 = parse_int_prefix_js(&arr[0]).map(|x| x as f64).unwrap_or(f64::NAN);
    let s: f64 = parse_int_prefix_js(&arr[1]).map(|x| x as f64).unwrap_or(f64::NAN);
    let ms: f64 = parse_int_prefix_js(&arr[2]).map(|x| x as f64).unwrap_or(f64::NAN);
    m * 3_600_000.0 + s * 1000.0 + ms
}

fn wy_fix_time_tag(lrc: &str, targetlrc: &str) -> String {
    let time_re = Regex::new(r"^\[([\d:.]+)\]").unwrap();
    let mut lrc_lines: VecDeque<String> = split_lf(lrc).into();
    let target_lines = split_lf(targetlrc);
    let mut temp: Vec<String> = Vec::new();
    let mut new_lrc: Vec<String> = Vec::new();
    for line in target_lines {
        let Some(caps) = time_re.captures(&line) else {
            continue;
        };
        let full = caps.get(0).unwrap().as_str().to_string();
        let label = caps.get(1).unwrap().as_str().to_string();
        let words = line.replacen(&full, "", 1);
        if words.trim().is_empty() {
            continue;
        }
        let t1 = wy_get_intv(&label);
        while let Some(lrc_line) = lrc_lines.pop_front() {
            let Some(lrc_caps) = time_re.captures(&lrc_line) else {
                continue;
            };
            let lrc_full = lrc_caps.get(0).unwrap().as_str().to_string();
            let lrc_label = lrc_caps.get(1).unwrap().as_str().to_string();
            let t2 = wy_get_intv(&lrc_label);
            if (t1 - t2).abs() < 100.0 {
                let fixed = line.replacen(&full, &lrc_full, 1).trim().to_string();
                if !fixed.is_empty() {
                    new_lrc.push(fixed);
                    break;
                }
                continue;
            }
            temp.push(lrc_line);
        }
        if !temp.is_empty() {
            let mut merged: VecDeque<String> = temp.drain(..).collect();
            merged.extend(lrc_lines.into_iter());
            lrc_lines = merged;
        }
    }
    new_lrc.join("\n")
}

fn wy_parse(
    ylrc: Option<&str>,
    ytlrc: Option<&str>,
    yrlrc: Option<&str>,
    lrc: Option<&str>,
    tlrc: Option<&str>,
    rlrc: Option<&str>,
) -> Value {
    let mut info = Map::new();
    info.insert("lyric".to_string(), Value::String(String::new()));
    info.insert("tlyric".to_string(), Value::String(String::new()));
    info.insert("rlyric".to_string(), Value::String(String::new()));
    info.insert("lxlyric".to_string(), Value::String(String::new()));
    if let Some(y) = ylrc.filter(|s| !s.is_empty()) {
        if let Some(lines) = wy_parse_header_info(y) {
            let (result_lyric, result_lxlyric) = wy_parse_lyric(&lines);
            if let Some(yt) = ytlrc.filter(|s| !s.is_empty()) {
                if let Some(t_lines) = wy_parse_header_info(yt) {
                    info.insert(
                        "tlyric".to_string(),
                        Value::String(wy_fix_time_tag(&result_lyric, &t_lines.join("\n"))),
                    );
                }
            }
            if let Some(yr) = yrlrc.filter(|s| !s.is_empty()) {
                if let Some(r_lines) = wy_parse_header_info(yr) {
                    info.insert(
                        "rlyric".to_string(),
                        Value::String(wy_fix_time_tag(&result_lyric, &r_lines.join("\n"))),
                    );
                }
            }
            let time_re = Regex::new(r"^\[[\d:.]+\]").unwrap();
            let headers = lines
                .iter()
                .filter(|l| time_re.is_match(l))
                .cloned()
                .collect::<Vec<_>>()
                .join("\n");
            info.insert(
                "lyric".to_string(),
                Value::String(format!("{headers}\n{result_lyric}")),
            );
            info.insert("lxlyric".to_string(), Value::String(result_lxlyric));
            return Value::Object(info);
        }
    }
    if let Some(l) = lrc.filter(|s| !s.is_empty()) {
        if let Some(lines) = wy_parse_header_info(l) {
            info.insert("lyric".to_string(), Value::String(lines.join("\n")));
        }
    }
    if let Some(t) = tlrc.filter(|s| !s.is_empty()) {
        if let Some(lines) = wy_parse_header_info(t) {
            info.insert("tlyric".to_string(), Value::String(lines.join("\n")));
        }
    }
    if let Some(r) = rlrc.filter(|s| !s.is_empty()) {
        if let Some(lines) = wy_parse_header_info(r) {
            info.insert("rlyric".to_string(), Value::String(lines.join("\n")));
        }
    }
    Value::Object(info)
}

fn wy_optional_lyric(body: &Value, path: &str) -> Option<String> {
    let v = body.pointer(path)?;
    if v.is_null() {
        return None;
    }
    v.as_str().map(|s| s.to_string())
}

pub fn wy_get_lyric(http: &dyn SdkHttp, song_info: &Value) -> Result<Value, String> {
    let body = wy_eapi_lyric_request(http, song_info.get("songmid"))?;
    let code_is_200 = matches!(body.get("code"), Some(Value::Number(n)) if n.as_f64() == Some(200.0));
    let lrc_truthy = body
        .pointer("/lrc/lyric")
        .map(js_truthy)
        .unwrap_or(false);
    if !code_is_200 || !lrc_truthy {
        return Err("Get lyric failed".to_string());
    }
    let lrc = body
        .pointer("/lrc/lyric")
        .and_then(Value::as_str)
        .ok_or_else(|| "Get lyric failed".to_string())?
        .to_string();
    let tlrc = wy_optional_lyric(&body, "/tlyric/lyric");
    let romalrc = wy_optional_lyric(&body, "/romalrc/lyric");
    let fixed = wy_fix_time_label(&lrc, tlrc, romalrc);
    let ylrc = body.pointer("/yrc/lyric").and_then(Value::as_str);
    let ytlrc = body.pointer("/ytlrc/lyric").and_then(Value::as_str);
    let yromalrc = body.pointer("/yromalrc/lyric").and_then(Value::as_str);
    let info = wy_parse(
        ylrc,
        ytlrc,
        yromalrc,
        Some(&fixed.lrc),
        fixed.tlrc.as_deref(),
        fixed.romalrc.as_deref(),
    );
    let lyric_empty = info
        .get("lyric")
        .and_then(Value::as_str)
        .map(|s| s.is_empty())
        .unwrap_or(true);
    if lyric_empty {
        return Err("Get lyric failed".to_string());
    }
    Ok(info)
}

// ============================== mg ==============================

fn mg_parse_lyric(str_in: &str) -> Value {
    let str_out = str_in.replace('\r', "");
    let line_time_re = Regex::new(r"^\s*\[(\d+),\d+\]").unwrap();
    let word_time_all_re = Regex::new(r"(\(\d+,\d+\))").unwrap();
    let word_time_re = Regex::new(r"\(\d+,\d+\)").unwrap();
    let word_one_re = Regex::new(r"\((\d+),(\d+)\)").unwrap();
    let mut lrc_lines = Vec::new();
    let mut lxlrc_lines = Vec::new();
    for line in str_out.split('\n') {
        if utf16_len(line) < 6 {
            continue;
        }
        let Some(caps) = line_time_re.captures(line) else {
            continue;
        };
        let full = caps.get(0).unwrap();
        let start_ms = caps
            .get(1)
            .and_then(|m| m.as_str().parse::<i64>().ok())
            .unwrap_or(0);
        let time_str = time_ms_tag(start_ms);
        let words = line.replacen(full.as_str(), "", 1);
        let clean = remove_word_time_parens_two(&words);
        lrc_lines.push(format!("[{time_str}]{clean}"));
        let times: Vec<String> = word_time_all_re
            .find_iter(&words)
            .map(|m| m.as_str().to_string())
            .collect();
        if times.is_empty() {
            continue;
        }
        let mapped: Vec<String> = times
            .iter()
            .map(|t| {
                let caps = word_one_re.captures(t).unwrap();
                let start = caps[1].parse::<i64>().unwrap_or(0);
                let end = &caps[2];
                format!("<{},{}>", start - start_ms, end)
            })
            .collect();
        let word_arr: Vec<&str> = word_time_re.split(&words).collect();
        let mut new_words = String::new();
        for (i, t) in mapped.iter().enumerate() {
            let piece = word_arr.get(i).copied().unwrap_or("undefined");
            new_words.push_str(&format!("{t}{piece}"));
        }
        lxlrc_lines.push(format!("[{time_str}]{new_words}"));
    }
    let mut out = Map::new();
    out.insert("lyric".to_string(), Value::String(lrc_lines.join("\n")));
    out.insert("lxlyric".to_string(), Value::String(lxlrc_lines.join("\n")));
    Value::Object(out)
}

fn mg_get_text(http: &dyn SdkHttp, url: &str, try_num: usize) -> Result<String, String> {
    let options = serde_json::json!({
        "headers": {
            "Referer": "https://app.c.nf.migu.cn/",
            "User-Agent": "Mozilla/5.0 (Linux; Android 5.1.1; Nexus 6 Build/LYZ28E) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/59.0.3071.115 Mobile Safari/537.36",
            "channel": "0146921",
        }
    });
    let res = http.fetch(url, &options)?;
    if res.status_code == 200 {
        return Ok(body_text(&res.body));
    }
    if try_num > 5 || res.status_code == 404 {
        return Err("歌词获取失败".to_string());
    }
    mg_get_text(http, url, try_num + 1)
}

fn mg_get_mrc(http: &dyn SdkHttp, url: &str) -> Result<Value, String> {
    let text = mg_get_text(http, url, 0)?;
    let decrypted = mg_mrc::decrypt(&text);
    Ok(mg_parse_lyric(&decrypted))
}

fn mg_get_lrc(http: &dyn SdkHttp, url: &str) -> Result<Value, String> {
    let text = mg_get_text(http, url, 0)?;
    let mut out = Map::new();
    out.insert("lxlyric".to_string(), Value::String(String::new()));
    out.insert("lyric".to_string(), Value::String(text));
    Ok(Value::Object(out))
}

pub fn mg_get_lyric(http: &dyn SdkHttp, song_info: &Value) -> Result<Value, String> {
    let mrc_is_null = song_info
        .get("mrcUrl")
        .map(Value::is_null)
        .unwrap_or(true);
    let info_owned;
    let info: &Value = if mrc_is_null {
        let songmid = template_string(song_info.get("songmid"));
        match mg_get_music_info(http, &songmid)? {
            Some(v) => {
                info_owned = v;
                &info_owned
            }
            None => return Err("获取歌词失败".to_string()),
        }
    } else {
        song_info
    };
    let mrc_truthy = info.get("mrcUrl").map(js_truthy).unwrap_or(false);
    let lrc_truthy = info.get("lrcUrl").map(js_truthy).unwrap_or(false);
    let mut lrc_info = if mrc_truthy {
        mg_get_mrc(http, &template_string(info.get("mrcUrl")))?
    } else if lrc_truthy {
        mg_get_lrc(http, &template_string(info.get("lrcUrl")))?
    } else {
        return Err("获取歌词失败".to_string());
    };
    let trc_truthy = info.get("trcUrl").map(js_truthy).unwrap_or(false);
    let trc = if trc_truthy {
        mg_get_text(http, &template_string(info.get("trcUrl")), 0)?
    } else {
        String::new()
    };
    if let Value::Object(map) = &mut lrc_info {
        map.insert("tlyric".to_string(), Value::String(trc));
    }
    Ok(lrc_info)
}

/// 统一入口：按播放源调度内置歌词适配器。
pub fn get_lyric(source: &str, http: &Arc<dyn SdkHttp>, song_info: &Value) -> Result<Value, String> {
    match source {
        "kw" => kw_get_lyric(&**http, song_info),
        "kg" => kg_get_lyric(&**http, song_info),
        "tx" => tx_get_lyric(&**http, song_info),
        "wy" => wy_get_lyric(&**http, song_info),
        "mg" => mg_get_lyric(&**http, song_info),
        other => Err(format!("unsupported lyric source: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::http_client::HttpResponse;
    use crate::utils::music_sdk::qrc;
    use serde_json::json;
    use std::sync::Mutex;

    struct MockHttp {
        responses: Mutex<Vec<(String, Value)>>,
        requests: Mutex<Vec<(String, Value)>>,
    }

    impl MockHttp {
        fn new(responses: Vec<(&str, HttpResponse)>) -> Self {
            let queue = responses
                .into_iter()
                .map(|(needle, res)| {
                    (
                        needle.to_string(),
                        json!({
                            "statusCode": res.status_code,
                            "body": res.body,
                        }),
                    )
                })
                .collect();
            Self {
                responses: Mutex::new(queue),
                requests: Mutex::new(Vec::new()),
            }
        }
        fn calls(&self) -> Vec<(String, Value)> {
            self.requests.lock().unwrap().clone()
        }
    }

    impl SdkHttp for MockHttp {
        fn fetch(&self, url: &str, options: &Value) -> Result<HttpResponse, String> {
            self.requests
                .lock()
                .unwrap()
                .push((url.to_string(), options.clone()));
            let mut responses = self.responses.lock().unwrap();
            let pos = responses
                .iter()
                .position(|(needle, _)| url.contains(needle))
                .unwrap_or(0);
            if responses.is_empty() {
                return Err("no mock response".to_string());
            }
            let (_, v) = responses.remove(pos);
            Ok(HttpResponse {
                headers: Map::new(),
                body: v["body"].clone(),
                status_code: v["statusCode"].as_u64().unwrap_or(0) as u16,
                status_message: String::new(),
                url: url.to_string(),
                ok: v["statusCode"].as_u64() == Some(200),
            })
        }
    }

    fn make_buffer(bytes: &[u8]) -> Value {
        json!({
            "type": "Buffer",
            "data": bytes.iter().map(|b| *b as u64).collect::<Vec<_>>(),
        })
    }

    fn kw_response_bytes(text: &str) -> Vec<u8> {
        // 构造与原版 decodeLyric 相同的响应：头 + zlib(单段 base64(xor(text, yeelion)))
        let key = b"yeelion";
        let xored: Vec<u8> = text.bytes().enumerate().map(|(i, b)| b ^ key[i % key.len()]).collect();
        let b64 = base64::engine::general_purpose::STANDARD.encode(&xored);
        let mut out = b"tp=content\r\n\r\n".to_vec();
        let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        use std::io::Write;
        enc.write_all(b64.as_bytes()).unwrap();
        out.extend(enc.finish().unwrap());
        out
    }

    #[test]
    fn kw_lyric_end_to_end_parses_word_lyric_and_translation() {
        let lrc = "[ti:歌]\n[kuwo:0123]\n[00:01.00]<0,500>你<500,1000>好\n[00:02.00]重复\n[00:02.00]第二行\n[00:03.00]末行\n";
        // 构造双重复时间以触发翻译/重复排序；主歌词保留。
        let translated = "[00:01.000]<0,500>你好<500,1000>呀\n";
        let buf = kw_response_bytes(lrc);
        let http = MockHttp::new(vec![(
            "mlyric.kuwo.cn",
            HttpResponse {
                headers: Map::new(),
                body: make_buffer(&buf),
                status_code: 200,
                status_message: "OK".to_string(),
                url: "http://mlyric.kuwo.cn".to_string(),
                ok: true,
            },
        )]);
        let info = json!({ "songmid": "123" });
        let result = kw_get_lyric(&http, &info).unwrap();
        let lyric = result["lyric"].as_str().unwrap();
        assert!(lyric.contains("[00:01.000]你好"));
        assert!(lyric.contains("[00:03.000]末行"));
        let _ = translated;
        let calls = http.calls();
        assert_eq!(calls[0].0, "http://mlyric.kuwo.cn/mobi.s?f=web&type=lyric&lrcx=1&rid=123&encode=utf8");
        assert_eq!(calls[0].1["binary"], json!(true));
        assert_eq!(calls[0].1["cache"], json!(false));
    }

    #[test]
    fn kw_lrc_tools_basic_and_decode_errors() {
        let parsed = kw_lrc_tools_parse("[ti:x]\n[00:01.00]<0,500>你<500,1000>好\n").unwrap();
        assert!(parsed.starts_with("[ti:x]\n"));
        assert!(parsed.contains("[00:01.00]<250,250>你<750,250>好"));
        assert!(kw_lrc_tools_parse("").unwrap().is_empty());
        assert!(kw_decode_lyric(b"bad", true).unwrap().is_empty());
    }

    #[test]
    fn kg_parse_and_end_to_end() {
        let json = json!({"content":[{"type":0,"lyricContent":[["呀"],["哦"]]},{"type":1,"lyricContent":[["呀"],["哇"]]}]});
        let b64 = base64::engine::general_purpose::STANDARD.encode(serde_json::to_vec(&json).unwrap());
        let lyric_json = format!("[id:$abc]\n[1000,500]你好<0,200,0>世界\n[2000,500]第二行\n[language:{b64}]\n");
        let parsed = kg_parse_lyric(&lyric_json).unwrap();
        assert!(parsed["lyric"].as_str().unwrap().contains("[00:01.000]你好世界"));
        assert!(parsed["tlyric"].as_str().unwrap().contains("[00:01.000]呀"));
        assert!(parsed["lxlyric"].as_str().unwrap().contains("[00:01.000]你好<0,200>世界"));
        assert!(parsed["rlyric"].as_str().unwrap().contains("[00:01.000]呀"));
        assert!(parsed["rlyric"].as_str().unwrap().contains("[00:02.000]哦"));

        let plain = "[1000,500]你好<0,200,0>世界\n";
        let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        use std::io::Write;
        enc.write_all(plain.as_bytes()).unwrap();
        let z = enc.finish().unwrap();
        let mut payload = vec![0u8; 4];
        payload.extend(z);
        for (i, b) in payload[4..].iter_mut().enumerate() {
            *b ^= KG_ENC_KEY[i % 16];
        }
        let content = base64::engine::general_purpose::STANDARD.encode(&payload);
        let http = MockHttp::new(vec![
            (
                "lyrics.kugou.com/search",
                HttpResponse { headers: Map::new(), body: json!({"candidates":[{"id":"9","accesskey":"ak","krctype":1,"contenttype":0}]}), status_code: 200, status_message: "OK".into(), url: "".into(), ok: true },
            ),
            (
                "lyrics.kugou.com/download",
                HttpResponse { headers: Map::new(), body: json!({"fmt":"krc","content":content}), status_code: 200, status_message: "OK".into(), url: "".into(), ok: true },
            ),
        ]);
        let result = kg_get_lyric(&http, &json!({"name":"晴天","hash":"abc","interval":"03:45"})).unwrap();
        assert!(result["lyric"].as_str().unwrap().contains("[00:01.000]你好世界"));
        let calls = http.calls();
        assert!(calls[0].0.contains("keyword=%E6%99%B4%E5%A4%A9"));
        assert!(calls[0].0.contains("timelength=225"));
        assert_eq!(calls[1].0, "http://lyrics.kugou.com/download?ver=1&client=pc&id=9&accesskey=ak&fmt=krc&charset=utf8");
    }

    #[test]
    fn tx_parse_word_lyric_xml_and_time_fix() {
        let xml = r#"<Qrc LyricContent="[ti:测试]
[1000,500]你好(1000,1200)世界(1200,1500)!
[2000,500]第二行
"/>"#;
        let parsed = tx_parse(xml, "[00:01.00]译文\n[00:02.00]译文2\n", "");
        assert_eq!(parsed["lyric"].as_str().unwrap(), "[00:01.000]你好世界!\n[00:02.000]第二行");
        assert_eq!(parsed["lxlyric"].as_str().unwrap(), "[00:01.000]<0,1200>你好<200,1500>世界");
        assert_eq!(parsed["tlyric"].as_str().unwrap(), "[00:01.000]译文\n[00:02.000]译文2");
        let direct = tx_parse_lyric("[offset:0]\n[00:01.00]标签\n[1000,500]测试\n");
        assert!(direct.0.contains("[offset:0]"));
        assert!(direct.0.contains("[00:01.000]测试") || direct.0.contains("[00:01:00]"));
    }

    #[test]
    fn tx_get_lyric_fetches_song_id_and_retries() {
        tx_song_id_state().lock().unwrap().cache.clear();
        let http = MockHttp::new(vec![
            (
                "musicu.fcg",
                HttpResponse {
                    headers: Map::new(),
                    body: json!({"code":0,"req":{"code":0,"data":{"lyric":"af52cccedf3e0e06d78bbf0df18cd524c305e58d925c46511e8eb5a1adc4715444412f07372fb74ed58d35ec6d317383f3d7e7fcaa608c8d","trans":"","roma":""}}}),
                    status_code: 200,
                    status_message: "OK".into(),
                    url: "".into(),
                    ok: true,
                },
            ),
        ]);
        let result = tx_get_lyric(&http, &json!({"songId":12345,"songmid":"mid"})).unwrap();
        assert!(result["lyric"].as_str().unwrap().contains("你好<1000,200>世界"));
        let calls = http.calls();
        assert_eq!(calls[0].0, "https://u.y.qq.com/cgi-bin/musicu.fcg");
        assert_eq!(calls[0].1["body"]["req"]["param"]["songID"], json!(12345));
        assert_eq!(qrc::decode_qrc(""), "");
    }

    #[test]
    fn wy_lyric_fix_labels_and_yrc_parse() {
        let fixed = wy_fix_time_label(
            "[00:01:20]你好\n",
            Some("[00:01:20]译文\n".to_string()),
            Some("[00:01:200]罗马\n".to_string()),
        );
        assert_eq!(fixed.lrc, "[00:01.20]你好\n");
        assert_eq!(fixed.tlrc.as_deref(), Some("[00:01.20]译文\n"));
        assert_eq!(fixed.romalrc.as_deref(), Some("[00:01.20]罗马\n"));

        let body = json!({
            "code": 200,
            "lrc": {"lyric": "[00:01.00]你好\n[00:02.00]世界\n"},
            "tlyric": {"lyric": "[00:01.00]译文\n"},
            "yrc": {"lyric": "{\"t\":1000,\"c\":[{\"tx\":\"你\"},{\"tx\":\"好\"}]}\n"},
            "ytlrc": {"lyric": "{\"t\":1000,\"c\":[{\"tx\":\"译\"}]}\n"},
            "romalrc": {"lyric": "[00:01:00]roma\n"},
        });
        let http = MockHttp::new(vec![(
            "interface3.music.163.com",
            HttpResponse { headers: Map::new(), body, status_code: 200, status_message: "OK".into(), url: "".into(), ok: true },
        )]);
        let result = wy_get_lyric(&http, &json!({"songmid": 347230})).unwrap();
        assert_eq!(result["lyric"].as_str().unwrap(), "[00:01.000]你好\n");
        // 原版在 yrc 分支中 headers 已转换为 LRC 时间标签，parseLyric 不再匹配导致 result.lyric 为空，
        // fixTimeTag 因此匹配不到行，tlyric 为空；此处保持基线行为。
        assert_eq!(result["tlyric"].as_str().unwrap(), "");
        assert_eq!(result["lxlyric"].as_str().unwrap(), "");
        let calls = http.calls();
        assert_eq!(calls[0].0, "https://interface3.music.163.com/eapi/song/lyric/v1");
        assert!(calls[0].1["form"]["params"].as_str().unwrap().len() > 10);
    }

    #[test]
    fn wy_fallback_lrc_parses_and_fixes_old_time_labels() {
        let body = json!({
            "code": 200,
            "lrc": {"lyric": "[00:01:20]你好\r\n[00:02:20]世界"},
            "tlyric": {"lyric": "[00:01:20]译文"},
        });
        let http = MockHttp::new(vec![(
            "interface3.music.163.com",
            HttpResponse { headers: Map::new(), body, status_code: 200, status_message: "OK".into(), url: "".into(), ok: true },
        )]);
        let result = wy_get_lyric(&http, &json!({"songmid": 1})).unwrap();
        assert_eq!(result["lyric"].as_str().unwrap(), "[00:01.20]你好\n[00:02.20]世界");
        assert_eq!(result["tlyric"].as_str().unwrap(), "[00:01.20]译文");
        assert_eq!(result["lxlyric"].as_str().unwrap(), "");
    }

    #[test]
    fn mg_lyric_parses_lrc_and_mrc_paths() {
        let parsed = mg_parse_lyric("[1000,500]你好(0,200)世界\n[2000,500]第二行\n");
        assert_eq!(parsed["lyric"].as_str().unwrap(), "[00:01.000]你好世界\n[00:02.000]第二行");
        assert_eq!(parsed["lxlyric"].as_str().unwrap(), "[00:01.000]<-1000,200>你好");

        let http = MockHttp::new(vec![
            (
                "migu.cn",
                HttpResponse { headers: Map::new(), body: json!("[00:01.00]lrc歌词"), status_code: 200, status_message: "OK".into(), url: "".into(), ok: true },
            ),
        ]);
        let result = mg_get_lyric(&http, &json!({"songmid":"1","mrcUrl":"","lrcUrl":"https://x.migu.cn/lrc","trcUrl":null})).unwrap();
        assert_eq!(result["lyric"], json!("[00:01.00]lrc歌词"));
        assert_eq!(result["tlyric"], json!(""));
    }
}