use serde_json::Value;

/// B27 Title.tsx：PlayerBar 标题按 `download.fileName` 模板拼歌手；无 id 时为空串。
pub fn title(template: Option<&str>, music: &Value) -> String {
    let id = music.get("id").and_then(Value::as_str).unwrap_or("");
    if id.is_empty() {
        return String::new();
    }
    let name = music.get("name").and_then(Value::as_str).unwrap_or("");
    let singer = crate::row_artist_raw(music);
    if singer.is_empty() {
        return name.to_string();
    }
    crate::utils::file_name_template::format_file_name_template(template, Some(name), Some(&singer))
}

/// B27 getPlayQualityLabel：空音质返回空串；低码率时追加 " · {low_bitrate}"。
pub fn quality_label(quality: &str, low_bitrate: bool, low_bitrate_label: &str) -> String {
    if quality.is_empty() {
        return String::new();
    }
    let base = match quality {
        "flac24bit" => "FLAC24",
        "flac" => "FLAC",
        "hires" => "Hi-Res",
        "24bit" => "24BIT",
        "wav" => "WAV",
        "ape" => "APE",
        "320k" => "320K",
        "192k" => "192K",
        "128k" => "128K",
        other => {
            let upper = other.to_uppercase();
            return if low_bitrate { format!("{upper} · {low_bitrate_label}") } else { upper };
        }
    };
    if low_bitrate { format!("{base} · {low_bitrate_label}") } else { base.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn title_requires_id_and_uses_template() {
        let m = json!({"id":"a","name":"歌名","singer":"歌手"});
        assert_eq!(title(Some("{title} - {artist}"), &m), "歌名 - 歌手");
        assert_eq!(title(None, &json!({"name":"歌名","singer":"歌手"})), "");
    }

    #[test]
    fn quality_label_maps_known_and_low_bitrate() {
        assert_eq!(quality_label("", false, "低码率"), "");
        assert_eq!(quality_label("flac24bit", false, "低码率"), "FLAC24");
        assert_eq!(quality_label("128k", true, "低码率"), "128K · 低码率");
        assert_eq!(quality_label("unknown", false, "低码率"), "UNKNOWN");
    }
}
