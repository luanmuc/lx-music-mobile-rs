//! 对应原 `src/utils/musicSdk/index.js` 的 `findMusic` 纯后处理：
//! 把各平台搜索候选按歌名/歌手/专辑/时长/版本标记做等价匹配并排序。

use serde_json::Value;

use crate::utils::js::js_string;

const SINGER_SEPARATORS: [char; 8] = ['、', '&', ';', '；', '/', ',', '，', '|'];

const VERSION_CHARS: &[&str] = &[
    "instrumental", "inst", "karaoke", "backing track", "minus one", "minus vocal",
    "no vocal", "off vocal", "vocal removed", "伴奏", "伴唱", "卡拉ok", "纯音乐",
    "无人声", "去人声", "消音", "オフボーカル", "インスト", "반주", "노래방",
    "live", "concert", "tour", "festival", "stage", "session", "现场", "演唱会",
    "巡演", "音乐会", "ライブ", "공연", "라이브",
    "cover", "tribute", "rendition", "remake", "翻唱", "致敬", "改编", "カバー", "커버",
    "remix", "mix", "club", "dance", "extended", "house", "edm", "dj", "dub", "trap",
    "混音", "重混", "电音", "リミックス", "리믹스",
    "acoustic", "unplugged", "stripped", "原声", "不插电", "アコースティック", "어쿠스틱",
    "demo", "小样", "试听", "デモ", "데모",
    "slowed", "slowed reverb", "sped up", "speed up", "nightcore", "慢速", "加速", "变速", "ナイトコア",
    "piano", "guitar", "orchestra", "symphony", "violin", "钢琴", "吉他", "管弦乐", "小提琴",
    "ピアノ", "ギター", "피아노", "기타",
];

fn trim_str_value(value: Option<&Value>) -> Option<Value> {
    match value {
        None => None,
        Some(Value::String(s)) => Some(Value::String(s.trim().to_string())),
        Some(other) => Some(other.clone()),
    }
}

fn sort_single(singer: &str) -> String {
    if singer.chars().any(|c| SINGER_SEPARATORS.contains(&c)) {
        let mut parts: Vec<&str> = singer
            .split(|c: char| SINGER_SEPARATORS.contains(&c))
            .collect();
        parts.sort();
        parts.join("、")
    } else {
        singer.to_string()
    }
}

fn filter_str(value: Option<&Value>) -> String {
    let raw = match value {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(true)) => "true".to_string(),
        Some(Value::Bool(false)) => "".to_string(),
        Some(Value::Array(_)) => String::new(),
        Some(Value::Object(_)) => "[object Object]".to_string(),
        Some(Value::Null) | None => String::new(),
    };
    raw.chars()
        .filter(|c| {
            !(c.is_whitespace()
                || *c == '\u{FEFF}'
                || matches!(
                    c,
                    '\'' | '.'
                        | ','
                        | '，'
                        | '&'
                        | '"'
                        | '、'
                        | '('
                        | ')'
                        | '（'
                        | '）'
                        | '`'
                        | '~'
                        | '-'
                        | '<'
                        | '>'
                        | '|'
                        | '/'
                        | ']'
                        | '['
                        | '!'
                        | '！'
                ))
        })
        .collect()
}

fn js_parse_int_prefix(input: &str) -> i64 {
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
        0
    } else {
        digits.parse::<i64>().unwrap_or(0) * sign
    }
}

fn get_intv(interval: Option<&Value>) -> i64 {
    let Some(Value::String(s)) = interval else {
        return 0;
    };
    if s.is_empty() {
        return 0;
    }
    let mut intv = 0i64;
    let mut unit = 1i64;
    for part in s.split(':').rev() {
        intv += js_parse_int_prefix(part) * unit;
        unit *= 60;
    }
    intv
}

fn str_field(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => js_string(Some(other)),
    }
}

fn is_null_name(item: &Value) -> bool {
    item.get("name").map(|v| v.is_null()).unwrap_or(true)
}

fn strip_f_fields(item: &mut Value) {
    if let Some(obj) = item.as_object_mut() {
        obj.remove("fSinger");
        obj.remove("fMusicName");
        obj.remove("fAlbumName");
        obj.remove("fInterval");
    }
}

fn sort_music(
    arr: &mut Vec<Value>,
    predicate: impl Fn(&Value) -> bool,
) -> Vec<Value> {
    let mut picked: Vec<Value> = Vec::new();
    let mut keep: Vec<Value> = Vec::with_capacity(arr.len());
    for mut item in arr.drain(..) {
        if predicate(&item) {
            strip_f_fields(&mut item);
            picked.push(item);
        } else {
            keep.push(item);
        }
    }
    *arr = keep;
    picked
}

/// 输入与原版 `findMusic(musicInfo)` 的 `musicInfo`（需 name/singer/albumName/interval/source），
/// `source_lists` 为各其他平台搜索接口返回的 `{ list: [...] }`。
pub fn find_music(music_info: &Value, source_lists: &[Value]) -> Vec<Value> {
    let name_str = match music_info.get("name") {
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    };
    let singer_raw = str_field(music_info, "singer");
    let album_raw = match music_info.get("albumName") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => js_string(Some(other)),
    };
    let interval_raw = music_info.get("interval").cloned().unwrap_or(Value::Null);

    let f_music_name = filter_str(Some(&Value::String(name_str.clone()))).to_lowercase();
    let f_singer = filter_str(Some(&Value::String(sort_single(&singer_raw)))).to_lowercase();
    let f_album_name = filter_str(Some(&Value::String(album_raw.clone()))).to_lowercase();
    let f_interval = get_intv(Some(&interval_raw));

    let is_equals_interval = |intv: i64| -> bool {
        if f_interval == 0 || intv == 0 {
            true
        } else {
            (f_interval - intv).abs() <= 5
        }
    };
    let is_equals_version_char = |name: &str| -> bool {
        for ch in VERSION_CHARS {
            if name.contains(ch) != f_music_name.contains(ch) {
                return false;
            }
        }
        true
    };
    let is_includes_name = |name: &str| -> bool {
        (f_music_name.contains(name) || name.contains(&f_music_name))
            && is_equals_version_char(name)
    };
    let is_includes_singer = |singer: &str| -> bool {
        if f_singer.is_empty() {
            true
        } else {
            f_singer.contains(singer) || singer.contains(&f_singer)
        }
    };
    let is_equals_album = |album: &str| -> bool {
        if f_album_name.is_empty() {
            true
        } else {
            f_album_name == album
        }
    };

    let mut result: Vec<Value> = Vec::new();
    for source in source_lists {
        let Some(list) = source.get("list").and_then(Value::as_array) else {
            continue;
        };
        let mut items: Vec<Value> = list.clone();
        let mut chosen: Option<usize> = None;

        // 第一轮：补齐匹配字段、筛掉时长不符的项，并找完全同名同歌手。
        for (i, item) in items.iter_mut().enumerate() {
            let Some(obj) = item.as_object_mut() else { continue };
            let trimmed_name = trim_str_value(obj.get("name"));
            if let Some(v) = trimmed_name {
                obj.insert("name".to_string(), v);
            } else {
                obj.remove("name");
            }
            if let Some(v) = trim_str_value(obj.get("singer")) {
                obj.insert("singer".to_string(), v);
            }
            let item_singer_raw = obj
                .get("singer")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let f_singer_item = filter_str(Some(&Value::String(
                sort_single(&item_singer_raw).to_lowercase(),
            )));
            let item_name = obj
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let item_album = obj
                .get("albumName")
                .map(|v| match v {
                    Value::String(s) => s.clone(),
                    Value::Null => String::new(),
                    other => js_string(Some(other)),
                })
                .unwrap_or_default();
            let f_music_name_item =
                filter_str(Some(&Value::String(item_name.to_lowercase())));
            let f_album_name_item =
                filter_str(Some(&Value::String(item_album.to_lowercase())));
            let item_interval_value = obj.get("interval").cloned().unwrap_or(Value::Null);
            let f_interval_item = get_intv(Some(&item_interval_value));

            obj.insert("fSinger".to_string(), Value::String(f_singer_item.clone()));
            obj.insert(
                "fMusicName".to_string(),
                Value::String(f_music_name_item.clone()),
            );
            obj.insert(
                "fAlbumName".to_string(),
                Value::String(f_album_name_item),
            );
            obj.insert("fInterval".to_string(), Value::from(f_interval_item));

            if !is_equals_interval(f_interval_item) {
                obj.insert("name".to_string(), Value::Null);
                continue;
            }
            if f_music_name_item == f_music_name && is_includes_singer(&f_singer_item) {
                chosen = Some(i);
                break;
            }
        }

        // 第二轮：歌手完全相同 + 歌名互相包含（且版本字符一致）。
        if chosen.is_none() {
            for (i, item) in items.iter().enumerate() {
                if is_null_name(item) {
                    continue;
                }
                let item_singer = item.get("fSinger").and_then(Value::as_str).unwrap_or("");
                let item_name = item.get("fMusicName").and_then(Value::as_str).unwrap_or("");
                if item_singer == f_singer && is_includes_name(item_name) {
                    chosen = Some(i);
                    break;
                }
            }
        }

        // 第三轮：专辑相同 + 歌手/歌名互相包含。
        if chosen.is_none() {
            for (i, item) in items.iter().enumerate() {
                if is_null_name(item) {
                    continue;
                }
                let item_album = item.get("fAlbumName").and_then(Value::as_str).unwrap_or("");
                let item_singer = item.get("fSinger").and_then(Value::as_str).unwrap_or("");
                let item_name = item.get("fMusicName").and_then(Value::as_str).unwrap_or("");
                if is_equals_album(item_album)
                    && is_includes_singer(item_singer)
                    && is_includes_name(item_name)
                {
                    chosen = Some(i);
                    break;
                }
            }
        }

        if let Some(i) = chosen {
            if let Some(item) = items.get(i) {
                result.push(item.clone());
            }
        }
    }

    let mut new_result: Vec<Value> = Vec::new();
    if !result.is_empty() {
        new_result.extend(sort_music(&mut result, |item| {
            let fs = item.get("fSinger").and_then(Value::as_str).unwrap_or("");
            let fnm = item.get("fMusicName").and_then(Value::as_str).unwrap_or("");
            let intv = item.get("interval").cloned().unwrap_or(Value::Null);
            fs == f_singer
                && fnm == f_music_name
                && intv == interval_raw
        }));
        new_result.extend(sort_music(&mut result, |item| {
            let fs = item.get("fSinger").and_then(Value::as_str).unwrap_or("");
            let fnm = item.get("fMusicName").and_then(Value::as_str).unwrap_or("");
            let fa = item.get("fAlbumName").and_then(Value::as_str).unwrap_or("");
            fnm == f_music_name && fs == f_singer && fa == f_album_name
        }));
        new_result.extend(sort_music(&mut result, |item| {
            let fs = item.get("fSinger").and_then(Value::as_str).unwrap_or("");
            let fnm = item.get("fMusicName").and_then(Value::as_str).unwrap_or("");
            fs == f_singer && fnm == f_music_name
        }));
        new_result.extend(sort_music(&mut result, |item| {
            let fnm = item.get("fMusicName").and_then(Value::as_str).unwrap_or("");
            let intv = item.get("interval").cloned().unwrap_or(Value::Null);
            fnm == f_music_name && intv == interval_raw
        }));
        new_result.extend(sort_music(&mut result, |item| {
            let fs = item.get("fSinger").and_then(Value::as_str).unwrap_or("");
            let intv = item.get("interval").cloned().unwrap_or(Value::Null);
            fs == f_singer && intv == interval_raw
        }));
        new_result.extend(sort_music(&mut result, |item| {
            let intv = item.get("interval").cloned().unwrap_or(Value::Null);
            intv == interval_raw
        }));
        new_result.extend(sort_music(&mut result, |item| {
            item.get("fMusicName").and_then(Value::as_str).unwrap_or("") == f_music_name
        }));
        new_result.extend(sort_music(&mut result, |item| {
            item.get("fSinger").and_then(Value::as_str).unwrap_or("") == f_singer
        }));
        new_result.extend(sort_music(&mut result, |item| {
            item.get("fAlbumName").and_then(Value::as_str).unwrap_or("") == f_album_name
        }));
        for item in &mut result {
            strip_f_fields(item);
        }
        new_result.extend(result);
    }
    new_result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn matches_and_sorts_candidates() {
        let info = json!({
            "name": "晴天",
            "singer": "周杰伦",
            "albumName": "叶惠美",
            "interval": "04:29",
            "source": "kw"
        });
        let lists = vec![
            json!({"list": [
                {"source": "wy", "name": "晴天", "singer": "周杰伦", "albumName": "叶惠美", "interval": "04:29"},
                {"source": "wy", "name": "晴天 (Live)", "singer": "周杰伦", "albumName": "演唱会", "interval": "04:29"}
            ]}),
            json!({"list": [
                {"source": "tx", "name": "晴天", "singer": "周杰伦 / 某", "albumName": "其他", "interval": "04:31"},
                {"source": "tx", "name": "晴天", "singer": "其他歌手", "albumName": "其他", "interval": "04:30"}
            ]}),
        ];
        let found = find_music(&info, &lists);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0]["source"], json!("wy"));
        assert_eq!(found[0]["name"], json!("晴天"));
        assert!(found[0].get("fSinger").is_none());
        assert_eq!(found[1]["source"], json!("tx"));
        assert_eq!(found[1]["singer"], json!("周杰伦 / 某"));
    }

    #[test]
    fn interval_out_of_range_is_skipped() {
        let info = json!({"name": "歌", "singer": "A", "albumName": "", "interval": "03:00"});
        let lists = vec![json!({"list": [
            {"source": "wy", "name": "歌", "singer": "A", "albumName": "", "interval": "05:00"},
            {"source": "wy", "name": "歌", "singer": "A", "albumName": "", "interval": "03:05"}
        ]})];
        let found = find_music(&info, &lists);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0]["interval"], json!("03:05"));
    }

    #[test]
    fn version_tag_mismatch_rejected() {
        let info = json!({"name": "歌", "singer": "A", "albumName": "", "interval": "03:00"});
        let lists = vec![json!({"list": [
            {"source": "wy", "name": "歌 (伴奏)", "singer": "A", "albumName": "", "interval": "03:00"},
            {"source": "wy", "name": "歌", "singer": "A", "albumName": "", "interval": "03:00"}
        ]})];
        let found = find_music(&info, &lists);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0]["name"], json!("歌"));
    }
}