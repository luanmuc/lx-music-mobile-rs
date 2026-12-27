//! 对应原 `src/core/music/sourceLabel.ts`：播放页/通知栏音源标签拼装。

use serde_json::Value;

fn platform_name_key(platform: &str) -> Option<&'static str> {
    match platform {
        "all" => Some("source_real_all"),
        "au" => Some("source_real_au"),
        "bd" => Some("source_real_bd"),
        "kg" => Some("source_real_kg"),
        "kw" => Some("source_real_kw"),
        "mg" => Some("source_real_mg"),
        "tx" => Some("source_real_tx"),
        "wy" => Some("source_real_wy"),
        _ => None,
    }
}

/// 已知平台 → i18n key（real/alias 由设置决定）；未知平台返回空串。
pub fn get_source_name_key(source: Option<&str>, source_name_type: Option<&str>) -> String {
    let value = source.unwrap_or("").trim();
    if value.is_empty() || value == "local" || platform_name_key(value).is_none() {
        return String::new();
    }
    let source_type = if source_name_type == Some("alias") { "alias" } else { "real" };
    format!("source_{source_type}_{value}")
}

/// 已知平台 → i18n key；未知平台返回空串。
pub fn get_platform_name_key(platform: Option<&str>) -> String {
    let value = platform.unwrap_or("").trim();
    if value.is_empty() || value == "local" {
        return String::new();
    }
    platform_name_key(value).unwrap_or("").to_string()
}

/// `playSource?.platform` 为 truthy 时取它，否则 `fallbackPlatform ?? ''`。
pub fn resolve_play_platform(play_source: Option<&Value>, fallback_platform: Option<&str>) -> String {
    if let Some(platform) = play_source.and_then(|v| v.get("platform")) {
        let truthy = match platform {
            Value::String(s) => !s.is_empty(),
            Value::Bool(b) => *b,
            Value::Number(n) => n.as_f64().map(|x| x != 0.0).unwrap_or(false),
            _ => false,
        };
        if truthy {
            return match platform {
                Value::String(s) => s.clone(),
                _ => platform.to_string(),
            };
        }
    }
    fallback_platform.unwrap_or("").to_string()
}

pub fn resolve_platform_name(platform: Option<&str>, translated_name: Option<&str>) -> String {
    let value = platform.unwrap_or("").trim();
    if value.is_empty() || value == "local" {
        return String::new();
    }
    match translated_name {
        Some(name) if !name.is_empty() => name.to_string(),
        _ => value.to_string(),
    }
}

pub fn build_source_label(platform_name: Option<&str>, source_name: Option<&str>, fragment: bool) -> String {
    let platform = platform_name.unwrap_or("").trim();
    let source = source_name.unwrap_or("").trim();
    let base = if !source.is_empty() && !platform.is_empty() && source != platform {
        format!("{platform} · {source}")
    } else if !source.is_empty() {
        source.to_string()
    } else {
        platform.to_string()
    };
    if fragment && !base.is_empty() && !base.contains("试听") {
        format!("{base} · 试听")
    } else {
        base
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn builds_labels_like_baseline() {
        assert_eq!(get_source_name_key(Some("kw"), Some("alias")), "source_alias_kw");
        assert_eq!(get_source_name_key(Some("local"), None), "");
        assert_eq!(get_source_name_key(Some("unknown"), None), "");
        assert_eq!(get_platform_name_key(Some("wy")), "source_real_wy");
        assert_eq!(resolve_play_platform(Some(&json!({"platform": "tx"})), Some("kw")), "tx");
        assert_eq!(resolve_play_platform(Some(&json!({})), Some("kw")), "kw");
        assert_eq!(resolve_play_platform(None, None), "");
        assert_eq!(resolve_platform_name(Some("kw"), Some("酷我")), "酷我");
        assert_eq!(resolve_platform_name(Some("custom"), None), "custom");
        assert_eq!(build_source_label(Some("网易云"), Some("suyinWy"), false), "网易云 · suyinWy");
        assert_eq!(build_source_label(Some("网易云"), Some("suyinWy"), true), "网易云 · suyinWy · 试听");
        assert_eq!(build_source_label(Some("同一"), Some("同一"), false), "同一");
        assert_eq!(build_source_label(None, None, true), "");
        assert_eq!(build_source_label(Some("试听源"), None, true), "试听源");
    }
}