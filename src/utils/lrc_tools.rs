//! 对应原 `src/utils/lrcTools.ts`：扩展歌词时间标签过滤与 AW 内嵌歌词拼装。

use std::collections::HashSet;
use std::sync::OnceLock;

use base64::Engine as _;
use regex::Regex;

fn time_field_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(?:\[[\d:.]+\])+").unwrap())
}

fn time_exp_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\d{1,3}(?::\d{1,3}){0,2}\.\d{1,3}").unwrap())
}

fn split_lines(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\r' {
            lines.push(&text[start..i]);
            if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                i += 2;
            } else {
                i += 1;
            }
            start = i;
        } else if bytes[i] == b'\n' {
            lines.push(&text[start..i]);
            i += 1;
            start = i;
        } else {
            i += 1;
        }
    }
    lines.push(&text[start..]);
    lines
}

fn strip_time_fields(line: &str) -> &str {
    match time_field_re().find(line) {
        Some(m) => &line[m.end()..],
        None => line,
    }
}

fn format_time_label(label: &str) -> String {
    // 对照原版：三重正则按顺序替换（首段前导零、全局 `:0+`、首个 `.0+`）
    static RE_1: OnceLock<Regex> = OnceLock::new();
    static RE_2: OnceLock<Regex> = OnceLock::new();
    static RE_3: OnceLock<Regex> = OnceLock::new();
    let re1 = RE_1.get_or_init(|| Regex::new(r"^0+(\d+)").unwrap());
    let re2 = RE_2.get_or_init(|| Regex::new(r":0+(\d+)").unwrap());
    let re3 = RE_3.get_or_init(|| Regex::new(r"\.0+(\d+)").unwrap());
    let step1 = re1.replacen(label, 1, "${1}");
    let step2 = re2.replace_all(&step1, ":${1}");
    re3.replacen(&step2, 1, ".${1}").into_owned()
}

fn filter_extended_lyric_label(lrc_time_labels: &HashSet<String>, extended_lyric: &str) -> String {
    let extended_lines = split_lines(extended_lyric);
    let mut lines: Vec<String> = Vec::new();
    for raw_line in extended_lines {
        let mut line = raw_line.trim().to_string();
        let Some(result) = time_field_re().find(&line) else { continue };
        let time_field = result.as_str().to_string();
        let text = strip_time_fields(&line).trim().to_string();
        if text.is_empty() {
            continue;
        }
        let times: Vec<String> = time_exp_re().find_iter(&time_field).map(|m| m.as_str().to_string()).collect();
        if times.is_empty() {
            continue;
        }
        let new_times: Vec<String> = times
            .iter()
            .filter(|time| lrc_time_labels.contains(&format_time_label(time)))
            .cloned()
            .collect();
        if new_times.len() != times.len() {
            if new_times.is_empty() {
                continue;
            }
            line = format!("[{}]{}", new_times.join("]["), text);
        }
        lines.push(line);
    }
    lines.join("\n")
}

fn parse_lrc_time_label(lrc: &str) -> HashSet<String> {
    let mut set = HashSet::new();
    for raw_line in split_lines(lrc) {
        let line = raw_line.trim();
        let Some(result) = time_field_re().find(line) else { continue };
        let time_field = result.as_str();
        let text = strip_time_fields(line).trim();
        if text.is_empty() {
            continue;
        }
        let times: Vec<&str> = time_exp_re().find_iter(time_field).map(|m| m.as_str()).collect();
        if times.is_empty() {
            continue;
        }
        for time in times {
            set.insert(format_time_label(time));
        }
    }
    set
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LyricInfo {
    pub lyric: String,
    pub tlyric: Option<String>,
    pub rlyric: Option<String>,
    pub lxlyric: Option<String>,
}

fn build_awlyric(lrc_data: &LyricInfo) -> String {
    let engine = base64::engine::general_purpose::STANDARD;
    let mut lrc: Vec<String> = Vec::new();
    if !lrc_data.lyric.is_empty() {
        lrc.push(format!("lrc:{}", engine.encode(lrc_data.lyric.trim().as_bytes())));
    }
    if let Some(tlyric) = lrc_data.tlyric.as_deref().filter(|s| !s.is_empty()) {
        lrc.push(format!("tlrc:{}", engine.encode(tlyric.trim().as_bytes())));
    }
    if let Some(rlyric) = lrc_data.rlyric.as_deref().filter(|s| !s.is_empty()) {
        lrc.push(format!("rlrc:{}", engine.encode(rlyric.trim().as_bytes())));
    }
    if let Some(lxlyric) = lrc_data.lxlyric.as_deref().filter(|s| !s.is_empty()) {
        lrc.push(format!("awlrc:{}", engine.encode(lxlyric.trim().as_bytes())));
    }
    if lrc.is_empty() {
        String::new()
    } else {
        format!("[awlrc:{}]", lrc.join(","))
    }
}

pub fn build_lyrics(
    lrc_data: &LyricInfo,
    download_awlrc: bool,
    download_tlrc: bool,
    download_rlrc: bool,
) -> String {
    let tlyric = lrc_data.tlyric.as_deref().filter(|s| !s.is_empty());
    let rlyric = lrc_data.rlyric.as_deref().filter(|s| !s.is_empty());
    let lxlyric = lrc_data.lxlyric.as_deref().filter(|s| !s.is_empty());
    if tlyric.is_none() && rlyric.is_none() && lxlyric.is_none() {
        return lrc_data.lyric.clone();
    }

    let lrc_time_labels = parse_lrc_time_label(&lrc_data.lyric);
    let mut lrc = lrc_data.lyric.clone();
    if download_tlrc {
        if let Some(t) = tlyric {
            lrc = format!(
                "{}\n\n{}\n",
                lrc.trim(),
                filter_extended_lyric_label(&lrc_time_labels, t)
            );
        }
    }
    if download_rlrc {
        if let Some(r) = rlyric {
            lrc = format!(
                "{}\n\n{}\n",
                lrc.trim(),
                filter_extended_lyric_label(&lrc_time_labels, r)
            );
        }
    }
    if download_awlrc {
        let awlrc = build_awlyric(lrc_data);
        if !awlrc.is_empty() {
            lrc = format!("{}\n\n{}\n", lrc.trim(), awlrc);
        }
    }
    lrc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_time_labels() {
        assert_eq!(format_time_label("00:00.05"), "0:0.5");
        assert_eq!(format_time_label("001:02.030"), "1:2.30");
        assert_eq!(format_time_label("00:00.00"), "0:0.0");
    }

    #[test]
    fn filters_extended_lines_to_matching_times() {
        let info = LyricInfo {
            lyric: "[00:01.20]Hello\n[00:02.00]World".to_string(),
            tlyric: Some("[00:01.20]你好\n[00:03.00]多余\n[00:02.00]世界\n无时间".to_string()),
            rlyric: None,
            lxlyric: None,
        };
        let out = build_lyrics(&info, false, true, false);
        assert_eq!(out, "[00:01.20]Hello\n[00:02.00]World\n\n[00:01.20]你好\n[00:02.00]世界\n");
    }

    #[test]
    fn builds_awlyric_payload() {
        let info = LyricInfo {
            lyric: "lrc".to_string(),
            tlyric: Some("tl".to_string()),
            rlyric: None,
            lxlyric: Some("al".to_string()),
        };
        assert_eq!(build_awlyric(&info), "[awlrc:lrc:bHJj,tlrc:dGw=,awlrc:YWw=]");
        let out = build_lyrics(&info, true, false, false);
        assert_eq!(out, "lrc\n\n[awlrc:lrc:bHJj,tlrc:dGw=,awlrc:YWw=]\n");
    }
}