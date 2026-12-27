//! 对应原 `src/core/music/utils.ts` 的音质选择/展示与播放错误文案纯逻辑。

use std::sync::OnceLock;

use regex::Regex;
use serde_json::Value;

use crate::utils::js::js_truthy;

pub const TRY_QUALITYS_LIST: [&str; 3] = ["flac24bit", "flac", "320k"];
pub const FULL_QUALITYS_LIST: [&str; 7] = [
    "flac24bit", "flac", "wav", "ape", "320k", "192k", "128k",
];

fn is_custom_source(fallback_owner: Option<&str>, custom_has_get_music_url: bool) -> bool {
    fallback_owner == Some("source") || custom_has_get_music_url
}

/// 当前源 + 当前歌曲可请求的音质（高 → 低）。
/// - 自定义源：只按源声明的 qualityList 裁剪；
/// - 内置源：qualityList + `musicInfo.meta._qualitys` 双裁剪。
pub fn get_available_qualitys(
    music_info: &Value,
    quality_list: Option<&[String]>,
    fallback_owner: Option<&str>,
    custom_has_get_music_url: bool,
) -> Vec<String> {
    let Some(list) = quality_list else {
        return Vec::new();
    };
    if is_custom_source(fallback_owner, custom_has_get_music_url) {
        return FULL_QUALITYS_LIST
            .iter()
            .filter(|q| list.iter().any(|item| item == *q))
            .map(|q| q.to_string())
            .collect();
    }
    let qualitys = music_info.get("meta").and_then(|m| m.get("_qualitys"));
    FULL_QUALITYS_LIST
        .iter()
        .filter(|q| {
            list.iter().any(|item| item == *q)
                && qualitys
                    .and_then(|v| v.get(**q))
                    .map(js_truthy)
                    .unwrap_or(false)
        })
        .map(|q| q.to_string())
        .collect()
}

pub fn select_play_quality(high_quality: &str, available: &[String]) -> String {
    let mut out = "128k".to_string();
    if let Some(start) = TRY_QUALITYS_LIST.iter().position(|q| *q == high_quality) {
        if let Some(found) = TRY_QUALITYS_LIST[start..]
            .iter()
            .find(|q| available.iter().any(|a| a == *q))
        {
            out = (*found).to_string();
        }
    }
    out
}

pub fn get_play_quality(
    high_quality: &str,
    music_info: &Value,
    quality_list: Option<&[String]>,
    fallback_owner: Option<&str>,
    custom_has_get_music_url: bool,
) -> String {
    let available = get_available_qualitys(
        music_info,
        quality_list,
        fallback_owner,
        custom_has_get_music_url,
    );
    select_play_quality(high_quality, &available)
}

pub fn select_download_quality(high_quality: &str, available: &[String]) -> String {
    let mut out = "128k".to_string();
    if let Some(start) = FULL_QUALITYS_LIST.iter().position(|q| *q == high_quality) {
        if let Some(found) = FULL_QUALITYS_LIST[start..]
            .iter()
            .find(|q| available.iter().any(|a| a == *q))
        {
            out = (*found).to_string();
        }
    }
    out
}

pub fn get_download_quality(
    high_quality: &str,
    music_info: &Value,
    quality_list: Option<&[String]>,
    fallback_owner: Option<&str>,
    custom_has_get_music_url: bool,
) -> String {
    let available = get_available_qualitys(
        music_info,
        quality_list,
        fallback_owner,
        custom_has_get_music_url,
    );
    select_download_quality(high_quality, &available)
}

pub fn get_play_quality_label(quality: &str, low_bitrate: bool, low_bitrate_label: &str) -> String {
    if quality.is_empty() {
        return String::new();
    }
    let base = match quality {
        "flac24bit" => "FLAC24".to_string(),
        "flac" => "FLAC".to_string(),
        "hires" => "Hi-Res".to_string(),
        "24bit" => "24BIT".to_string(),
        "wav" => "WAV".to_string(),
        "ape" => "APE".to_string(),
        "320k" => "320K".to_string(),
        "192k" => "192K".to_string(),
        "128k" => "128K".to_string(),
        other => other.to_uppercase(),
    };
    if low_bitrate {
        format!("{base} · {low_bitrate_label}")
    } else {
        base
    }
}

pub fn play_error_i18n_key(code: &str) -> Option<&'static str> {
    Some(match code {
        "NOT_FOUND" => "player_error_not_found",
        "NETWORK_ERROR" => "player_error_network",
        "NETWORK_TIMEOUT" | "TIMEOUT" => "player_error_timeout",
        "PARAM_ERROR" => "player_error_param",
        "CONFIG_ERROR" => "player_error_config",
        "RATE_LIMIT" | "TOO_MANY_REQUESTS" => "player_error_rate_limit",
        "SERVER_ERROR" => "player_error_server",
        "MISMATCH" | "SONG_MISMATCH" => "player_error_song_mismatch",
        "LINK_EXPIRED" => "player_error_link_expired",
        "PREVIEW_FRAGMENT" => "player_error_preview",
        "NOT_AUDIO" => "player_error_not_audio",
        "STREAM_PLAYLIST" => "player_error_stream_playlist",
        "TRUNCATED_MEDIA" => "player_error_truncated",
        "BAD_ENVELOPE" => "player_error_bad_envelope",
        "CONTRACT_ERROR" => "player_error_contract",
        "CANCELED" => "player_error_canceled",
        "BUDGET_EXHAUSTED" => "player_error_budget",
        "SOURCE_DISABLED" => "player_error_source_disabled",
        "UNSUPPORTED_ACTION" => "player_error_unsupported",
        "UNKNOWN" => "player_error_unknown",
        _ => return None,
    })
}

/// `formatPlayError(err)`；`translate` 对应 `global.i18n.t`。
pub fn format_play_error(err: Option<&Value>, translate: impl Fn(&str) -> String) -> String {
    let fallback = || translate("player__error");
    let message = match err {
        Some(Value::Object(obj)) => match obj.get("message") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Null) | None => String::new(),
            Some(other) => other.to_string(),
        },
        _ => String::new(),
    };
    if message.is_empty() {
        return fallback();
    }
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^([A-Z_]+):\s*(.*)$").unwrap());
    let Some(caps) = re.captures(&message) else {
        if message.starts_with("source init failed") {
            return translate("player__source_init_failed");
        }
        return fallback();
    };
    let code = &caps[1];
    match play_error_i18n_key(code) {
        Some(key) => translate(key),
        None => code.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn picks_play_and_download_quality() {
        let music = json!({"meta": {"_qualitys": {"128k": true, "320k": true, "flac": false}}});
        let list = vec!["128k".to_string(), "320k".to_string(), "flac".to_string()];
        let avail = get_available_qualitys(&music, Some(&list), None, false);
        assert_eq!(avail, vec!["320k".to_string(), "128k".to_string()]);
        assert_eq!(select_play_quality("flac", &avail), "320k");
        assert_eq!(select_play_quality("128k", &avail), "128k");
        assert_eq!(select_download_quality("flac", &avail), "320k");
        assert_eq!(select_download_quality("bogus", &avail), "128k");
        assert_eq!(get_play_quality("flac", &music, Some(&list), None, false), "320k");

        // 自定义源不受 _qualitys 裁剪
        let custom_music = json!({"meta": {}});
        let avail = get_available_qualitys(&custom_music, Some(&list), Some("source"), true);
        assert_eq!(avail, vec!["flac".to_string(), "320k".to_string(), "128k".to_string()]);
        assert_eq!(get_download_quality("flac", &custom_music, Some(&list), Some("source"), true), "flac");
        assert!(get_available_qualitys(&custom_music, None, Some("source"), true).is_empty());
    }

    #[test]
    fn labels_and_errors() {
        assert_eq!(get_play_quality_label("flac24bit", false, "低码率"), "FLAC24");
        assert_eq!(get_play_quality_label("custom", true, "低码率"), "CUSTOM · 低码率");
        assert_eq!(get_play_quality_label("", false, "低码率"), "");

        let translate = |key: &str| format!("[{key}]");
        assert_eq!(
            format_play_error(Some(&json!({"message": "RATE_LIMIT: busy"})), translate),
            "[player_error_rate_limit]"
        );
        assert_eq!(
            format_play_error(Some(&json!({"message": "WEIRD_CODE: detail"})), translate),
            "WEIRD_CODE"
        );
        assert_eq!(
            format_play_error(Some(&json!({"message": "source init failed: x"})), translate),
            "[player__source_init_failed]"
        );
        assert_eq!(format_play_error(Some(&json!({"message": "中文错误"})), translate), "[player__error]");
        assert_eq!(format_play_error(None, translate), "[player__error]");
    }
}