//! 对应原 `src/utils/musicSdk/utils.js`：音质降级选择与歌手名格式化。

use serde_json::Value;

use crate::utils::html_entities::decode_html_entities;
use crate::utils::js::js_truthy;

pub const QUALITYS: [&str; 7] = ["flac24bit", "flac", "wav", "ape", "320k", "192k", "128k"];

/// 原版依赖 `global.lx.qualityList[info.source]`：给定该源支持音质表后返回实际可用音质。
pub fn get_music_type(info: &Value, quality_list: Option<&[String]>, requested_type: &str) -> String {
    let Some(list) = quality_list else {
        return "128k".to_string();
    };
    let chosen = if list.iter().any(|q| q == requested_type) {
        requested_type.to_string()
    } else {
        list.last().cloned().unwrap_or_default()
    };
    let start = QUALITYS
        .iter()
        .position(|q| *q == chosen)
        .unwrap_or(QUALITYS.len() - 1);
    let types = info.get("_types");
    for t in &QUALITYS[start..] {
        let has = types
            .and_then(|v| v.get(*t))
            .map(js_truthy)
            .unwrap_or(false);
        if has {
            return (*t).to_string();
        }
    }
    "128k".to_string()
}

fn join_value_string(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(true)) => "true".to_string(),
        Some(Value::Bool(false)) => "false".to_string(),
        Some(Value::Null) | None => String::new(),
        Some(Value::Array(arr)) => arr
            .iter()
            .map(|x| join_value_string(Some(x)))
            .collect::<Vec<_>>()
            .join(","),
        Some(Value::Object(_)) => "[object Object]".to_string(),
    }
}

pub fn decode_name(s: Option<&str>) -> String {
    match s {
        None => String::new(),
        Some("") => String::new(),
        Some(text) => decode_html_entities(text),
    }
}

/// `formatSingerName(singers, nameKey = 'name', join = '、')`。
pub fn format_singer_name(singers: Option<&Value>, name_key: &str, join: &str) -> String {
    match singers {
        Some(Value::Array(arr)) => {
            let mut names: Vec<String> = Vec::new();
            for item in arr {
                let name = item.get(name_key);
                if !name.map(js_truthy).unwrap_or(false) {
                    continue;
                }
                names.push(join_value_string(name));
            }
            decode_html_entities(&names.join(join))
        }
        Some(Value::Null) | None => String::new(),
        Some(other) => decode_html_entities(&join_value_string(Some(other))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn picks_quality_by_supported_list_and_availability() {
        let info = json!({"_types": {"128k": true, "320k": true, "flac": false}});
        let list = vec!["128k".to_string(), "320k".to_string(), "flac".to_string()];
        assert_eq!(get_music_type(&info, Some(&list), "flac"), "320k");
        assert_eq!(get_music_type(&info, Some(&list), "320k"), "320k");
        assert_eq!(get_music_type(&info, Some(&list), "128k"), "128k");
        assert_eq!(get_music_type(&info, Some(&list), "unknown"), "320k");
        assert_eq!(get_music_type(&info, None, "flac"), "128k");
        assert_eq!(get_music_type(&json!({}), Some(&list), "flac"), "128k");
    }

    #[test]
    fn formats_singers_and_decodes_entities() {
        let singers = json!([
            {"name": "周杰伦"},
            {"name": ""},
            {"name": "A &amp; B"},
            {}
        ]);
        assert_eq!(format_singer_name(Some(&singers), "name", "、"), "周杰伦、A & B");
        assert_eq!(format_singer_name(Some(&json!("A&#39;B")), "name", "、"), "A'B");
        assert_eq!(format_singer_name(None, "name", "、"), "");
        assert_eq!(decode_name(None), "");
    }
}