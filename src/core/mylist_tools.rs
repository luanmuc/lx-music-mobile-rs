//! 我的列表抽屉列表级管理工具（对应原版 `Mylist/MyList/utils.ts` 与 `listAction.ts` 纯逻辑部分）。
//!
//! 覆盖排序（`sortListMusicInfo`）、重复歌曲过滤（`filterDuplicateMusic`）与
//! 重复列表分组移除（`DuplicateMusic.tsx handleRemoveList`）。

use std::cmp::Ordering;

use serde_json::Value;

use crate::utils::common::arr_shuffle;
use crate::utils::js::{js_string, js_truthy};

#[derive(Clone, Debug, PartialEq)]
pub struct DuplicateMusicItem {
    pub id: String,
    pub index: usize,
    pub group: String,
    pub music_info: Value,
}

impl DuplicateMusicItem {
    pub fn key(&self) -> (String, usize) {
        (self.id.clone(), self.index)
    }
}

/// 原版 `getIntv`：按 `:` 分段，最低位为秒、逐段乘 60 累加。
pub fn get_intv(music_info: &Value) -> i64 {
    let Some(interval) = music_info.get("interval").filter(|v| js_truthy(v)) else {
        return 0;
    };
    let text = js_string(Some(interval));
    let mut total = 0i64;
    let mut unit = 1i64;
    for part in text.split(':').rev() {
        total += js_parse_int(part) * unit;
        unit *= 60;
    }
    total
}

/// JS `parseInt(str)` 的整数部分解析：忽略前导空白，可带正负号，遇到非数字截断。
fn js_parse_int(text: &str) -> i64 {
    let trimmed = text.trim_start();
    let mut chars = trimmed.chars().peekable();
    let mut sign = 1i64;
    if let Some(&c) = chars.peek() {
        if c == '-' {
            sign = -1;
            chars.next();
        } else if c == '+' {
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
    digits.parse::<i64>().unwrap_or(0) * sign
}

/// 对应 JS `String.prototype.localeCompare(b, localeId)` 的稳定排序比较。
///
/// 当前工程未引入 ICU/拼音排序数据，这里采用「小写折叠后码点序，再回退原串码点序」的
/// 确定性实现；中文拼音序与 ICU 仍存在已知差距（见 PROGRESS.md 的待收敛项）。
pub fn locale_compare(a: &str, b: &str, _locale_id: &str) -> Ordering {
    let la = a.to_lowercase();
    let lb = b.to_lowercase();
    match la.cmp(&lb) {
        Ordering::Equal => a.cmp(b),
        other => other,
    }
}

fn text_field<'a>(music: &'a Value, field_name: &str) -> Option<&'a str> {
    let value = match field_name {
        "album" => music.get("meta").and_then(|meta| meta.get("albumName")),
        other => music.get(other),
    };
    match value {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.as_str()),
        Some(_) => None,
    }
}

fn cmp_text_order(a: Option<&str>, b: Option<&str>, locale_id: &str, up: bool) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => {
            if up {
                Ordering::Less
            } else {
                Ordering::Greater
            }
        }
        (Some(_), None) => {
            if up {
                Ordering::Greater
            } else {
                Ordering::Less
            }
        }
        (Some(a), Some(b)) => {
            let ord = locale_compare(a, b, locale_id);
            if up {
                ord
            } else {
                ord.reverse()
            }
        }
    }
}

/// 对应原版 `MyList/utils.ts sortListMusicInfo`：
/// - `random` 调 `arrShuffle`；
/// - `up/down` 支持 name/singer/album/time/source；
/// - 缺失值（null/undefined）在 `up` 恒排最前、在 `down` 恒排最后（与原版固定边界一致）；
/// - 时间按 `getIntv` 秒数比较。
pub fn sort_list_music_info(
    list: &mut Vec<Value>,
    sort_type: &str,
    field_name: &str,
    locale_id: &str,
) {
    match sort_type {
        "random" => {
            let mut random = || {
                let mut bytes = [0u8; 8];
                if getrandom::getrandom(&mut bytes).is_err() {
                    return 0.0;
                }
                let value = u64::from_le_bytes(bytes);
                (value as f64) / (u64::MAX as f64 + 1.0)
            };
            arr_shuffle(list.as_mut_slice(), &mut random);
        }
        "up" | "down" => {
            let up = sort_type == "up";
            match field_name {
                "time" => {
                    list.sort_by(|a, b| {
                        let a_has = a.get("interval").map(js_truthy).unwrap_or(false);
                        let b_has = b.get("interval").map(js_truthy).unwrap_or(false);
                        match (a_has, b_has) {
                            (false, false) => Ordering::Equal,
                            (false, true) => {
                                if up {
                                    Ordering::Less
                                } else {
                                    Ordering::Greater
                                }
                            }
                            (true, false) => {
                                if up {
                                    Ordering::Greater
                                } else {
                                    Ordering::Less
                                }
                            }
                            (true, true) => {
                                let ord = get_intv(a).cmp(&get_intv(b));
                                if up {
                                    ord
                                } else {
                                    ord.reverse()
                                }
                            }
                        }
                    });
                }
                "name" | "singer" | "source" | "album" => {
                    list.sort_by(|a, b| {
                        cmp_text_order(
                            text_field(a, field_name),
                            text_field(b, field_name),
                            locale_id,
                            up,
                        )
                    });
                }
                _ => {}
            }
        }
        _ => {}
    }
}

fn is_punct_filter_char(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '\'' | '.' | ',' | '，' | '&' | '"' | '、' | '(' | ')' | '（' | '）' | '`' | '~' | '-'
                | '<' | '>' | '|' | '/' | ']' | '['
        )
}

fn normalize_duplicate_name(name: &str, is_filter_variant: bool) -> String {
    let lower = name.to_lowercase();
    if !is_filter_variant {
        return lower.trim().to_string();
    }
    // 原版：replace(/(\(|（).+(\)|）)/g, '') 再删标点空白；结果为空时回退只删空白。
    static BRACKET_RXP: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let bracket_rxp = BRACKET_RXP
        .get_or_init(|| regex::Regex::new(r"[(（].*[)）]").expect("valid duplicate bracket regex"));
    let no_variant = bracket_rxp.replace_all(&lower, "");
    let filtered: String = no_variant
        .chars()
        .filter(|c| !is_punct_filter_char(*c))
        .collect();
    if !filtered.is_empty() {
        filtered
    } else {
        lower.chars().filter(|c| !c.is_whitespace()).collect()
    }
}

/// 对应原版 `MyList/utils.ts filterDuplicateMusic`：
/// - 默认过滤括号版本后缀与标点空白后按小写分组；
/// - 仅输出重复组（组内保持原列表顺序）；
/// - 组名按 `localeCompare` 升序后展开每一组；
/// - 每项记录 `{ id, index, group, musicInfo }`。
pub fn filter_duplicate_music(
    list: &[Value],
    is_filter_variant: bool,
    locale_id: &str,
) -> Vec<DuplicateMusicItem> {
    let mut groups: std::collections::HashMap<String, Vec<DuplicateMusicItem>> =
        std::collections::HashMap::new();
    let mut duplicate_names: Vec<String> = Vec::new();
    let mut duplicate_seen: std::collections::HashSet<String> = std::collections::HashSet::new();

    for (index, music_info) in list.iter().enumerate() {
        let name = music_info
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("");
        let group = normalize_duplicate_name(name, is_filter_variant);
        let item = DuplicateMusicItem {
            id: js_string(music_info.get("id")),
            index,
            group: group.clone(),
            music_info: music_info.clone(),
        };
        if groups.contains_key(&group) {
            groups.get_mut(&group).expect("group exists").push(item);
            if duplicate_seen.insert(group.clone()) {
                duplicate_names.push(group);
            }
        } else {
            groups.insert(group, vec![item]);
        }
    }
    duplicate_names.sort_by(|a, b| locale_compare(a, b, locale_id));
    let mut result = Vec::new();
    for name in duplicate_names {
        if let Some(items) = groups.get(&name) {
            result.extend(items.iter().cloned());
        }
    }
    result
}

/// 对应原版 `DuplicateMusic.tsx handleRemoveList`：
/// 未选中单条删除时按「同组前/后成对」计算一次最多移除 2 条；从 `list` 中移除并返回被移除项。
pub fn remove_duplicate_group(list: &mut Vec<DuplicateMusicItem>, index: usize) -> Vec<DuplicateMusicItem> {
    if index >= list.len() {
        return Vec::new();
    }
    let cur_group = list[index].group.clone();
    let mut idx = index;
    let mut count = 1usize;
    let prev_same = index > 0 && list[index - 1].group == cur_group;
    let next_same = index + 1 < list.len() && list[index + 1].group == cur_group;
    if !prev_same {
        if next_same && (index + 2 >= list.len() || list[index + 2].group != cur_group) {
            count = 2;
        }
    } else if !next_same {
        let prev_prev_diff = index < 2 || list[index - 2].group != cur_group;
        if prev_same && prev_prev_diff {
            idx -= 1;
            count = 2;
        }
    }
    let end = (idx + count).min(list.len());
    list.drain(idx..end).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn music(id: &str, name: &str, singer: &str, album: &str, interval: Value) -> Value {
        json!({
            "id": id,
            "name": name,
            "singer": singer,
            "source": "kw",
            "interval": interval,
            "meta": {"albumName": album},
        })
    }

    fn music_null_album(id: &str, name: &str, singer: &str, interval: Value) -> Value {
        let mut value = music(id, name, singer, "", interval);
        value["meta"]["albumName"] = Value::Null;
        value
    }

    #[test]
    fn sort_handles_time_text_null_boundaries_and_random() {
        let mut list = vec![
            music("a", "beta", "B", "Alb2", json!("03:20")),
            music_null_album("b", "Alpha", "A", Value::Null),
            music("c", "gamma", "C", "Alb1", json!("01:05:00")),
        ];
        sort_list_music_info(&mut list, "up", "time", "zh_cn");
        let ids: Vec<&str> = list.iter().map(|m| m["id"].as_str().unwrap()).collect();
        assert_eq!(ids, vec!["b", "a", "c"]);

        sort_list_music_info(&mut list, "down", "time", "zh_cn");
        let ids: Vec<&str> = list.iter().map(|m| m["id"].as_str().unwrap()).collect();
        assert_eq!(ids, vec!["c", "a", "b"]);

        sort_list_music_info(&mut list, "up", "name", "zh_cn");
        let ids: Vec<&str> = list.iter().map(|m| m["id"].as_str().unwrap()).collect();
        assert_eq!(ids, vec!["b", "a", "c"]);

        sort_list_music_info(&mut list, "down", "name", "zh_cn");
        let ids: Vec<&str> = list.iter().map(|m| m["id"].as_str().unwrap()).collect();
        assert_eq!(ids, vec!["c", "a", "b"]);

        let mut album_list = vec![
            music("x", "x", "", "", json!("01:00")),
            music("y", "y", "", "Beta", json!("01:00")),
            music("z", "z", "", "alpha", json!("01:00")),
        ];
        sort_list_music_info(&mut album_list, "up", "album", "zh_cn");
        let ids: Vec<&str> = album_list.iter().map(|m| m["id"].as_str().unwrap()).collect();
        // 空专辑名不是 null，按字符串排序排在 "alpha" 前。
        assert_eq!(ids, vec!["x", "z", "y"]);

        let mut random_list = (0..20)
            .map(|i| music(&format!("s{i}"), &format!("n{i}"), "s", "a", json!("01:00")))
            .collect::<Vec<_>>();
        let before: std::collections::HashSet<String> = random_list
            .iter()
            .map(|m| m["id"].as_str().unwrap().to_string())
            .collect();
        sort_list_music_info(&mut random_list, "random", "", "zh_cn");
        assert_eq!(random_list.len(), 20);
        let after: std::collections::HashSet<String> = random_list
            .iter()
            .map(|m| m["id"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(before, after);
    }

    #[test]
    fn filter_duplicate_groups_variant_names_and_order() {
        let list = vec![
            music("1", "晴天", "周杰伦", "", json!("04:29")),
            music("2", "七里香", "周杰伦", "", json!("04:59")),
            music("3", "晴天 (Live)", "周杰伦", "", json!("05:00")),
            music("4", "七里香", "周杰伦", "", json!("04:59")),
            music("5", "晴天（伴奏）", "周杰伦", "", json!("04:29")),
            music("6", "（Live）", "x", "", json!("01:00")),
            music("7", " (（Live）) ", "x", "", json!("01:00")),
        ];
        let items = filter_duplicate_music(&list, true, "zh_cn");
        let ids: Vec<&str> = items.iter().map(|item| item.id.as_str()).collect();
        // 组名按 localeCompare 升序展开：七里香(qi...) 在 晴天(qing...) 前，组内保持原顺序。
        assert_eq!(ids, vec!["2", "4", "1", "3", "5"]);
        let groups: Vec<&str> = items.iter().map(|item| item.group.as_str()).collect();
        assert_eq!(groups[0], "七里香");
        assert_eq!(groups[2], "晴天");

        let exact = filter_duplicate_music(&list, false, "zh_cn");
        let ids: Vec<&str> = exact.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids, vec!["2", "4"]);
    }

    #[test]
    fn duplicate_group_removal_matches_original_pair_rules() {
        let make = |id: &str, group: &str, index: usize| DuplicateMusicItem {
            id: id.to_string(),
            index,
            group: group.to_string(),
            music_info: music(id, group, "", "", json!("01:00")),
        };
        // 两组各 2 首：删首条会同时删掉同组第 2 条。
        let mut list = vec![
            make("a1", "a", 0),
            make("a2", "a", 1),
            make("b1", "b", 2),
            make("b2", "b", 3),
        ];
        let removed = remove_duplicate_group(&mut list, 0);
        let removed_ids: Vec<&str> = removed.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(removed_ids, vec!["a1", "a2"]);
        assert_eq!(list.len(), 2);
        // 删组尾条会向前吞掉同组首条。
        let removed = remove_duplicate_group(&mut list, 1);
        let removed_ids: Vec<&str> = removed.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(removed_ids, vec!["b1", "b2"]);
        assert!(list.is_empty());

        // 三首同组：删中间一条只删 1 条；删第一条删 2 条；删第三条向前删 2 条。
        let mut trio = vec![make("1", "x", 0), make("2", "x", 1), make("3", "x", 2)];
        let removed = remove_duplicate_group(&mut trio, 1);
        assert_eq!(removed.len(), 1);
        assert_eq!(removed[0].id, "2");
        assert_eq!(trio.len(), 2);
        let removed = remove_duplicate_group(&mut trio, 0);
        assert_eq!(removed.len(), 2);
        assert!(trio.is_empty());
    }
}