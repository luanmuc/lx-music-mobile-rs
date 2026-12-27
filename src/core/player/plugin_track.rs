//! 对应原 `src/plugins/player/playList.ts` 的纯数据构造单元：
//! 下载项/普通歌曲信息归一化、通知栏歌词/封面/音质/子源标签、`buildTracks` 双轨构造（URL 轨 + default 占位轨）、
//! 临时轨判定，以及 `updateMetaInfo` 的 NowPlaying 元数据构造（含 prevArtwork 记忆与 lastLyric 标题规则）。

use std::sync::OnceLock;

use regex::Regex;
use serde_json::{Map, Value};

use crate::core::music::source_label::build_source_label;

pub const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (Linux; Android 10; Pixel 3) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/79.0.3945.79 Mobile Safari/537.36";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FormattedMusicInfo {
    pub id: String,
    pub name: Option<String>,
    pub singer: Option<String>,
    pub album: Option<String>,
    pub pic: Option<String>,
}

fn value_string(v: Option<&Value>) -> Option<String> {
    match v {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        Some(Value::Bool(b)) => Some(b.to_string()),
        _ => None,
    }
}

fn nested<'a>(v: &'a Value, path: &[&str]) -> Option<&'a Value> {
    let mut cur = v;
    for key in path {
        cur = cur.get(*key)?;
    }
    Some(cur)
}

/// `formatMusicInfo`：含 `progress` 键（下载项）取 `metadata.musicInfo.*`，否则取普通歌曲 `meta.*`。
pub fn format_music_info(music_info: &Value) -> FormattedMusicInfo {
    let is_download = music_info.as_object().map(|o| o.contains_key("progress")).unwrap_or(false);
    let id = value_string(music_info.get("id")).unwrap_or_default();
    if is_download {
        FormattedMusicInfo {
            id,
            name: value_string(nested(music_info, &["metadata", "musicInfo", "name"])),
            singer: value_string(nested(music_info, &["metadata", "musicInfo", "singer"])),
            album: value_string(nested(music_info, &["metadata", "musicInfo", "meta", "albumName"]))
                .filter(|s| !s.is_empty()),
            pic: value_string(nested(music_info, &["metadata", "musicInfo", "meta", "picUrl"]))
                .filter(|s| !s.is_empty()),
        }
    } else {
        FormattedMusicInfo {
            id,
            name: value_string(music_info.get("name")),
            singer: value_string(music_info.get("singer")),
            album: value_string(nested(music_info, &["meta", "albumName"])).filter(|s| !s.is_empty()),
            pic: value_string(nested(music_info, &["meta", "picUrl"])).filter(|s| !s.is_empty()),
        }
    }
}

/// 通知栏艺术家行音质标签：基础映射 + 低码率后缀（空后缀回落 `低码率`）。
pub fn get_notification_quality_tag(play_quality: Option<&str>, play_low_bitrate: bool, low_bitrate_label: &str) -> Option<String> {
    let q = play_quality?;
    if q.is_empty() {
        return None;
    }
    let mut label = match q {
        "flac" => "FLAC".to_string(),
        "flac24bit" => "FLAC24".to_string(),
        "hires" => "Hi-Res".to_string(),
        "24bit" => "24BIT".to_string(),
        other => other.to_string(),
    };
    if play_low_bitrate {
        let suffix = if low_bitrate_label.is_empty() { "低码率" } else { low_bitrate_label };
        label = format!("{label} · {suffix}");
    }
    Some(label)
}

/// 通知栏艺术家行音源标签：平台名传空串（不再显示平台），保留音源名与试听标记。
pub fn get_notification_sub_source(source: Option<(&str, bool)>) -> Option<String> {
    let (name, fragment) = source?;
    let label = build_source_label(Some(""), Some(name), fragment);
    if label.is_empty() { None } else { Some(label) }
}

pub fn get_current_full_lyric(
    show_bluetooth_full_lyric: bool,
    target_id: Option<&str>,
    current_music_id: &str,
    current_music_lrc: Option<&str>,
) -> Option<String> {
    let target_id = target_id?;
    if show_bluetooth_full_lyric
        && !target_id.is_empty()
        && current_music_id == target_id
        && current_music_lrc.map(|s| !s.is_empty()).unwrap_or(false)
    {
        current_music_lrc.map(str::to_string)
    } else {
        None
    }
}

pub fn is_temp_track(track_id: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"//default$").unwrap()).is_match(track_id)
}

fn is_http_or_path(url: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(https?://.+|/.+)").unwrap()).is_match(url)
}

#[derive(Debug, Clone)]
pub struct TrackBuildContext {
    pub show_notification_image: bool,
    pub show_bluetooth_full_lyric: bool,
    pub current_music_id: String,
    pub current_music_lrc: Option<String>,
    pub play_quality: Option<String>,
    pub play_low_bitrate: bool,
    pub low_bitrate_label: String,
    pub play_source: Option<(String, bool)>,
    pub default_url: String,
}

/// `buildTracks(musicInfo, url?, duration?)`；`url_track_token` / `default_track_token` 由宿主提供
/// 对应两次 `Math.random()` 字符串（可含小数点，id 格式 `{id}__//{token}__//{url|default}`）。
pub fn build_tracks(
    ctx: &TrackBuildContext,
    music_info: &Value,
    url: Option<&str>,
    duration: Option<f64>,
    url_track_token: &str,
    default_track_token: &str,
) -> Vec<Value> {
    let info = format_music_info(music_info);
    let title = info.name.as_deref().filter(|s| !s.is_empty()).unwrap_or("Unknow").to_string();
    let artist = info.singer.as_deref().filter(|s| !s.is_empty()).unwrap_or("Unknow").to_string();
    let album = info.album.clone();
    let artwork = if ctx.show_notification_image {
        info.pic.as_deref().filter(|p| is_http_or_path(p)).map(str::to_string)
    } else {
        None
    };
    let lyric = get_current_full_lyric(
        ctx.show_bluetooth_full_lyric,
        Some(info.id.as_str()),
        &ctx.current_music_id,
        ctx.current_music_lrc.as_deref(),
    );
    let quality = get_notification_quality_tag(
        ctx.play_quality.as_deref(),
        ctx.play_low_bitrate,
        &ctx.low_bitrate_label,
    );
    let sub_source = get_notification_sub_source(
        ctx.play_source.as_ref().map(|(name, frag)| (name.as_str(), *frag)),
    );
    let mut tracks = Vec::new();
    let mut push_track = |id: String, track_url: String, track_duration: Option<f64>, include_user_agent: bool| {
        let mut obj = Map::new();
        obj.insert("id".into(), Value::String(id));
        obj.insert("url".into(), Value::String(track_url));
        obj.insert("title".into(), Value::String(title.clone()));
        obj.insert("artist".into(), Value::String(artist.clone()));
        if let Some(album) = &album { obj.insert("album".into(), Value::String(album.clone())); }
        if let Some(artwork) = &artwork { obj.insert("artwork".into(), Value::String(artwork.clone())); }
        if include_user_agent {
            obj.insert("userAgent".into(), Value::String(DEFAULT_USER_AGENT.into()));
        }
        obj.insert("musicId".into(), Value::String(info.id.clone()));
        if let Some(lyric) = &lyric { obj.insert("lyric".into(), Value::String(lyric.clone())); }
        if let Some(quality) = &quality { obj.insert("quality".into(), Value::String(quality.clone())); }
        if let Some(sub_source) = &sub_source { obj.insert("subSource".into(), Value::String(sub_source.clone())); }
        if let Some(d) = track_duration {
            obj.insert("duration".into(), Value::from(d));
        }
        tracks.push(Value::Object(obj));
    };
    if let Some(url) = url.filter(|u| !u.is_empty()) {
        push_track(
            format!("{}__//{}__//{}", info.id, url_track_token, url),
            url.to_string(),
            duration,
            true,
        );
    }
    push_track(
        format!("{}__//{}__//default", info.id, default_track_token),
        ctx.default_url.clone(),
        Some(0.0),
        false,
    );
    tracks
}

#[derive(Debug, Clone, PartialEq)]
pub struct NowPlayingMetadata {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub artwork: Option<String>,
    pub duration: f64,
    pub lyric: Option<String>,
    pub quality: Option<String>,
    pub sub_source: Option<String>,
}

/// `updateMetaInfo` 的纯数据部分：封面记忆、lastLyric 标题/歌手格式与时长 `state.prevDuration || 0`。
pub fn build_now_playing_metadata(
    ctx: &TrackBuildContext,
    info: &FormattedMusicInfo,
    last_lyric: Option<&str>,
    prev_artwork: &mut Option<String>,
    prev_duration: f64,
) -> NowPlayingMetadata {
    let artwork = if ctx.show_notification_image {
        info.pic.clone().filter(|s| !s.is_empty()).or_else(|| prev_artwork.clone())
    } else {
        None
    };
    if let Some(pic) = info.pic.as_deref().filter(|s| !s.is_empty()) {
        *prev_artwork = Some(pic.to_string());
    }
    let (title, artist) = if last_lyric.is_none() {
        (
            info.name.clone().unwrap_or_else(|| "Unknow".to_string()),
            info.singer.clone().unwrap_or_else(|| "Unknow".to_string()),
        )
    } else {
        let name = info.name.clone().unwrap_or_else(|| "Unknow".to_string());
        let artist = match info.singer.as_deref().filter(|s| !s.is_empty()) {
            Some(singer) => format!("{name} - {singer}"),
            None => name,
        };
        (last_lyric.unwrap_or_default().to_string(), artist)
    };
    // `state.prevDuration || 0`：0 与 NaN 都回落 0。
    let duration = if prev_duration != 0.0 && !prev_duration.is_nan() { prev_duration } else { 0.0 };
    NowPlayingMetadata {
        title,
        artist,
        album: info.album.clone(),
        artwork,
        duration,
        lyric: get_current_full_lyric(
            ctx.show_bluetooth_full_lyric,
            Some(info.id.as_str()),
            &ctx.current_music_id,
            ctx.current_music_lrc.as_deref(),
        ),
        quality: get_notification_quality_tag(
            ctx.play_quality.as_deref(),
            ctx.play_low_bitrate,
            &ctx.low_bitrate_label,
        ),
        sub_source: get_notification_sub_source(
            ctx.play_source.as_ref().map(|(name, frag)| (name.as_str(), *frag)),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ctx() -> TrackBuildContext {
        TrackBuildContext {
            show_notification_image: true,
            show_bluetooth_full_lyric: true,
            current_music_id: "m1".into(),
            current_music_lrc: Some("完整歌词".into()),
            play_quality: Some("flac".into()),
            play_low_bitrate: false,
            low_bitrate_label: "低码率".into(),
            play_source: Some(("树音".into(), false)),
            default_url: "asset://silence.mp3".into(),
        }
    }

    #[test]
    fn format_music_info_normal_and_download_forms() {
        let normal = json!({"id":"m1","name":"晴天","singer":"周杰伦","meta":{"albumName":"叶惠美","picUrl":"https://a/p.jpg"}});
        assert_eq!(format_music_info(&normal), FormattedMusicInfo { id:"m1".into(), name:Some("晴天".into()), singer:Some("周杰伦".into()), album:Some("叶惠美".into()), pic:Some("https://a/p.jpg".into()) });
        let download = json!({"id":"d1","progress":0.5,"metadata":{"musicInfo":{"name":"稻香","singer":"周杰伦","meta":{"albumName":"","picUrl":"/p.jpg"}}}});
        assert_eq!(format_music_info(&download), FormattedMusicInfo { id:"d1".into(), name:Some("稻香".into()), singer:Some("周杰伦".into()), album:None, pic:Some("/p.jpg".into()) });
        let missing = json!({"id": 123});
        assert_eq!(format_music_info(&missing).id, "123");
        assert_eq!(format_music_info(&missing).name, None);
    }

    #[test]
    fn quality_and_subsourcelabels() {
        assert_eq!(get_notification_quality_tag(None, false, "低码率"), None);
        assert_eq!(get_notification_quality_tag(Some(""), true, "低码率"), None);
        assert_eq!(get_notification_quality_tag(Some("flac"), false, "低码率"), Some("FLAC".into()));
        assert_eq!(get_notification_quality_tag(Some("flac24bit"), false, "低码率"), Some("FLAC24".into()));
        assert_eq!(get_notification_quality_tag(Some("hires"), false, "低码率"), Some("Hi-Res".into()));
        assert_eq!(get_notification_quality_tag(Some("24bit"), false, "低码率"), Some("24BIT".into()));
        assert_eq!(get_notification_quality_tag(Some("320k"), false, "低码率"), Some("320k".into()));
        assert_eq!(get_notification_quality_tag(Some("flac"), true, ""), Some("FLAC · 低码率".into()));
        assert_eq!(get_notification_quality_tag(Some("flac"), true, "Low"), Some("FLAC · Low".into()));
        assert_eq!(get_notification_sub_source(None), None);
        assert_eq!(get_notification_sub_source(Some(("", false))), None);
        assert_eq!(get_notification_sub_source(Some(("树音", false))), Some("树音".into()));
        assert_eq!(get_notification_sub_source(Some(("树音", true))), Some("树音 · 试听".into()));
    }

    #[test]
    fn full_lyric_guard_checks_switch_id_and_truthy_lrc() {
        assert_eq!(get_current_full_lyric(true, Some("m1"), "m1", Some("lrc")), Some("lrc".into()));
        assert_eq!(get_current_full_lyric(false, Some("m1"), "m1", Some("lrc")), None);
        assert_eq!(get_current_full_lyric(true, None, "m1", Some("lrc")), None);
        assert_eq!(get_current_full_lyric(true, Some(""), "m1", Some("lrc")), None);
        assert_eq!(get_current_full_lyric(true, Some("m2"), "m1", Some("lrc")), None);
        assert_eq!(get_current_full_lyric(true, Some("m1"), "m1", Some("")), None);
        assert_eq!(get_current_full_lyric(true, Some("m1"), "m1", None), None);
    }

    #[test]
    fn build_tracks_url_plus_default_and_fallbacks() {
        let c = ctx();
        let music = json!({"id":"m1","name":"晴天","singer":"周杰伦","meta":{"albumName":"叶惠美","picUrl":"https://a/p.jpg"}});
        let tracks = build_tracks(&c, &music, Some("https://u/a.mp3"), Some(240.0), "0.11", "0.22");
        assert_eq!(tracks.len(), 2);
        let url_track = &tracks[0];
        assert_eq!(url_track["id"], "m1__//0.11__//https://u/a.mp3");
        assert_eq!(url_track["url"], "https://u/a.mp3");
        assert_eq!(url_track["duration"], 240.0);
        assert_eq!(url_track["userAgent"], DEFAULT_USER_AGENT);
        assert_eq!(url_track["lyric"], "完整歌词");
        assert_eq!(url_track["quality"], "FLAC");
        assert_eq!(url_track["subSource"], "树音");
        assert_eq!(url_track["artwork"], "https://a/p.jpg");
        let default_track = &tracks[1];
        assert_eq!(default_track["id"], "m1__//0.22__//default");
        assert_eq!(default_track["url"], "asset://silence.mp3");
        assert_eq!(default_track["duration"], 0.0);
        assert!(default_track.get("userAgent").is_none());
        assert_eq!(default_track["musicId"], "m1");
        assert!(is_temp_track(default_track["id"].as_str().unwrap()));
        assert!(!is_temp_track(url_track["id"].as_str().unwrap()));

        // 无 url 仅 default；空歌名/歌手回落 Unknow；非 http/路径封面不传
        let mut c2 = c.clone();
        c2.show_notification_image = true;
        let odd = json!({"id":"m2","name":"","singer":null,"meta":{"picUrl":"data:image/png;base64,xx"}});
        let ts = build_tracks(&c2, &odd, None, None, "x", "y");
        assert_eq!(ts.len(), 1);
        assert_eq!(ts[0]["title"], "Unknow");
        assert_eq!(ts[0]["artist"], "Unknow");
        assert!(ts[0].get("artwork").is_none());
        assert!(ts[0].get("album").is_none());
    }

    #[test]
    fn now_playing_metadata_follows_last_lyric_artwork_memory_and_duration_rules() {
        let c = ctx();
        let info = FormattedMusicInfo {
            id: "m1".into(), name: Some("晴天".into()), singer: Some("周杰伦".into()),
            album: Some("叶惠美".into()), pic: Some("https://a/new.jpg".into()),
        };
        let mut prev_art: Option<String> = None;
        let meta = build_now_playing_metadata(&c, &info, None, &mut prev_art, 0.0);
        assert_eq!(meta.title, "晴天");
        assert_eq!(meta.artist, "周杰伦");
        assert_eq!(meta.artwork.as_deref(), Some("https://a/new.jpg"));
        assert_eq!(meta.duration, 0.0);
        assert_eq!(meta.lyric.as_deref(), Some("完整歌词"));
        assert_eq!(meta.quality.as_deref(), Some("FLAC"));
        assert_eq!(meta.sub_source.as_deref(), Some("树音"));

        // 无新 pic 时沿用 prevArtwork；lastLyric 存在时标题=歌词、artist=歌名 - 歌手
        let info2 = FormattedMusicInfo { pic: None, singer: Some("".into()), ..info.clone() };
        let meta2 = build_now_playing_metadata(&c, &info2, Some("歌词行"), &mut prev_art, 123.0);
        assert_eq!(meta2.title, "歌词行");
        assert_eq!(meta2.artist, "晴天");
        assert_eq!(meta2.artwork.as_deref(), Some("https://a/new.jpg"));
        assert_eq!(meta2.duration, 123.0);
        assert_eq!(prev_art.as_deref(), Some("https://a/new.jpg"));

        // 关闭通知栏图片不读取也不更新 prevArtwork；空 lastLyric Some("") 仍走歌词分支
        let mut c2 = c.clone();
        c2.show_notification_image = false;
        let mut prev_art2 = Some("old".into());
        let info3 = FormattedMusicInfo { pic: Some("https://new".into()), name: None, singer: None, album: None, id: "m1".into() };
        let meta3 = build_now_playing_metadata(&c2, &info3, Some(""), &mut prev_art2, 0.0);
        assert_eq!(meta3.artwork, None);
        // 原版 `if (mInfo.pic) prevArtwork = mInfo.pic` 不受通知栏图片开关影响
        assert_eq!(prev_art2.as_deref(), Some("https://new"));
        assert_eq!(meta3.title, "");
        assert_eq!(meta3.artist, "Unknow");

        // 无 lastLyric 且 name/singer 为 None -> Unknow
        let meta4 = build_now_playing_metadata(&c2, &info3, None, &mut prev_art2, 0.0);
        assert_eq!(meta4.title, "Unknow");
        assert_eq!(meta4.artist, "Unknow");
    }
}
