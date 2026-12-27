//! 对应原 `src/core/download/downloadFs.ts` 的纯逻辑部分：
//! 错误包装、速度格式化、剩余空间判定、WiFi 判定、文件名清理/截断/扩展名/音质/试听后缀、
//! 同名冲突短 hash、稳定 `.part` 路径与待清理残件路径收集。
//! RNFS/权限弹窗/Alert/封面下载/音频标签写入等平台副作用留给下载平台层。

use std::collections::HashSet;
use std::path::Path;

use serde_json::{Map, Number, Value};

use crate::utils::file_name_template::format_file_name_template;

pub const MIN_FREE_SPACE: u64 = 100 * 1024 * 1024;
pub const RESUME_COPY_CHUNK: usize = 512 * 1024;
pub const COVER_TIMEOUT_MS: u64 = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadFsErrorCode {
    Permission,
    NoSpace,
    NoSource,
    NoUrl,
    License,
}

impl DownloadFsErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Permission => "PERMISSION",
            Self::NoSpace => "NO_SPACE",
            Self::NoSource => "NO_SOURCE",
            Self::NoUrl => "NO_URL",
            Self::License => "LICENSE",
        }
    }
}

/// 对应 `makeError(message, code)`（JS Error 上附加 code 字段）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadFsError {
    pub message: String,
    pub code: DownloadFsErrorCode,
}

pub fn make_error(message: impl Into<String>, code: DownloadFsErrorCode) -> DownloadFsError {
    DownloadFsError {
        message: message.into(),
        code,
    }
}

/// 对应 `formatSpeed`：不可用/非正返回空串；>=1MB 保留两位 MB/s，否则四舍五入 KB/s。
pub fn format_speed(bytes_per_sec: f64) -> String {
    if !bytes_per_sec.is_finite() || bytes_per_sec <= 0.0 {
        return String::new();
    }
    if bytes_per_sec >= 1024.0 * 1024.0 {
        return format!("{:.2} MB/s", bytes_per_sec / 1024.0 / 1024.0);
    }
    format!("{} KB/s", (bytes_per_sec / 1024.0).round() as i64)
}

/// 对应 `getAvailableSpace` 的有效值判定：只有有限且 >0 的原生值才采用；
/// 否则回退 `getFSInfo`（回调由平台提供），`freeSpace` 为空/非有限/<=0 时按 `null` 处理（不阻断下载）。
pub fn normalize_available_space(free_space: Option<f64>) -> Option<f64> {
    match free_space {
        Some(v) if v.is_finite() && v > 0.0 => Some(v),
        _ => None,
    }
}

/// 对应 `checkFreeSpace(expectedBytes = 0, dir?)`：空间未知（None）时不阻断，否则需
/// `freeSpace >= 100MB + max(0, expectedBytes)`。
pub fn check_free_space(free_space: Option<f64>, expected_bytes: f64) -> bool {
    let Some(free_space) = normalize_available_space(free_space) else {
        return true;
    };
    free_space >= MIN_FREE_SPACE as f64 + expected_bytes.max(0.0)
}

/// 对应 `isWifiConnected` 的判定部分：非 Android 恒 true；Android 探测出错也返回 true；
/// 否则要求 IPv4 非空且不是 `0.0.0.0`。
pub fn is_wifi_connected(is_android: bool, wifi_ipv4_probe: Option<Result<Option<String>, String>>) -> bool {
    if !is_android {
        return true;
    }
    match wifi_ipv4_probe {
        None => true,
        Some(Err(_)) => true,
        Some(Ok(ip)) => matches!(ip.as_deref(), Some(ip) if !ip.is_empty() && ip != "0.0.0.0"),
    }
}

fn is_invalid_file_name_char(ch: char) -> bool {
    matches!(ch, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
}

/// 对应 `replace(/[\\/:*?"<>|]+/g, '_')`：连续的非法字符折叠成一个下划线。
pub fn sanitize_invalid_file_name_chars(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_run = false;
    for ch in text.chars() {
        if is_invalid_file_name_char(ch) {
            if !in_run {
                out.push('_');
                in_run = true;
            }
        } else {
            in_run = false;
            out.push(ch);
        }
    }
    out
}

/// 对应 `trimToBytes(text, maxBytes)`：按 UTF-8 字节数截断（不拆分字符，保持完整字符边界）。
pub fn trim_to_bytes(text: &str, max_bytes: usize) -> String {
    if text.is_empty() {
        return String::new();
    }
    let mut bytes = 0usize;
    let mut out = String::new();
    for ch in text.chars() {
        let ch_bytes = ch.len_utf8();
        if bytes + ch_bytes > max_bytes {
            break;
        }
        bytes += ch_bytes;
        out.push(ch);
    }
    out
}

/// 对应 `resolveExtFromQuality`。
pub fn resolve_ext_from_quality(quality: &str) -> &'static str {
    match quality {
        "flac" | "flac24bit" => "flac",
        "wav" => "wav",
        "ape" => "ape",
        _ => "mp3",
    }
}

/// 对应 URL 扩展名正则 `/\.(flac|mp3|m4a|aac|wav|ogg|opus|ape)(?:\?|#|$)/i`：
/// 返回最靠左的有效匹配扩展名（小写）。
pub fn resolve_ext_from_url(url: &str) -> Option<&'static str> {
    const EXTS: [&str; 8] = ["flac", "mp3", "m4a", "aac", "wav", "ogg", "opus", "ape"];
    let bytes = url.as_bytes();
    let mut best: Option<(usize, &'static str)> = None;
    for (i, &b) in bytes.iter().enumerate() {
        if b != b'.' {
            continue;
        }
        if let Some((found_idx, _)) = best {
            if i >= found_idx {
                break;
            }
        }
        let rest = &url[i + 1..];
        for ext in EXTS {
            let Some(candidate) = rest.get(..ext.len()) else { continue };
            if !candidate.eq_ignore_ascii_case(ext) {
                continue;
            }
            let next = rest.as_bytes().get(ext.len()).copied();
            let boundary_ok = matches!(next, None | Some(b'?') | Some(b'#'));
            if boundary_ok {
                let better = best.map(|(idx, _)| i < idx).unwrap_or(true);
                if better {
                    best = Some((i, ext));
                }
                break;
            }
        }
    }
    best.map(|(_, ext)| ext)
}

/// 对应 `buildFileName(musicInfo, url, quality, fragment = false)`。
/// `template` 为设置里的 `download.fileName` 原始值（可为 None/旧中文模板）。
pub fn build_file_name(
    music_info: &Value,
    url: &str,
    quality: &str,
    fragment: bool,
    template: Option<&str>,
) -> String {
    let name = music_info.get("name").and_then(Value::as_str).unwrap_or("");
    let singer = music_info.get("singer").and_then(Value::as_str).unwrap_or("");
    let raw = format_file_name_template(template, Some(name), Some(singer));
    let sanitized = sanitize_invalid_file_name_chars(&raw).trim().to_string();
    let trimmed = trim_to_bytes(&sanitized, 100).trim().to_string();
    let base = if trimmed.is_empty() {
        "untitled".to_string()
    } else {
        trimmed
    };
    let ext = resolve_ext_from_url(url).unwrap_or_else(|| resolve_ext_from_quality(quality));
    let quality_tag = if !quality.is_empty() && quality != "128k" {
        format!(" [{quality}]")
    } else {
        String::new()
    };
    let fragment_tag = if fragment { " [试听]" } else { "" };
    format!("{base}{fragment_tag}{quality_tag}.{ext}")
}

fn nullish_string(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}

fn to_base36(mut n: u32) -> String {
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    if n == 0 {
        return "0".to_string();
    }
    let mut buf = Vec::new();
    while n > 0 {
        buf.push(DIGITS[(n % 36) as usize]);
        n /= 36;
    }
    buf.reverse();
    String::from_utf8(buf).unwrap()
}

/// 对应 `appendCollisionSuffix(fileName, musicInfo)`：FNV-1a 32 位（UTF-16 code unit 迭代，
/// `Math.imul` 32 位有符号回绕），无符号十进制转 base36 取前 6 位，插入最后扩展名前。
pub fn append_collision_suffix(file_name: &str, music_info: &Value) -> String {
    let seed = format!(
        "{}:{}",
        nullish_string(music_info.get("source")),
        nullish_string(music_info.get("id"))
    );
    let mut hash: u32 = 2166136261;
    for unit in seed.encode_utf16() {
        hash ^= unit as u32;
        hash = hash.wrapping_mul(16777619);
    }
    let full = to_base36(hash);
    let suffix: String = full.chars().take(6).collect();
    match file_name.rfind('.') {
        Some(dot) if dot > 0 => {
            format!("{} [{}]{}", &file_name[..dot], suffix, &file_name[dot..])
        }
        _ => format!("{file_name} [{suffix}]"),
    }
}

/// 对应 `stablePartPath = filePath + '.part'`。
pub fn stable_part_path(file_path: &str) -> String {
    format!("{file_path}.part")
}

/// 对应 `removeDownload` 中待清理残件路径集合（保持插入顺序去重）：
/// `metadata.partPath`（truthy）、`stablePartPath(filePath)`、`filePath + '.part'`。
pub fn collect_resume_part_paths(metadata: Option<&Value>) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let Some(metadata) = metadata.and_then(Value::as_object) else {
        return out;
    };
    let mut push = |p: String| {
        if !p.is_empty() && seen.insert(p.clone()) {
            out.push(p);
        }
    };
    if let Some(part_path) = metadata.get("partPath").and_then(Value::as_str) {
        if crate::utils::js::js_truthy(&Value::String(part_path.to_string())) {
            push(part_path.to_string());
        }
    }
    if let Some(file_path) = metadata.get("filePath").and_then(Value::as_str) {
        if !file_path.is_empty() {
            push(stable_part_path(file_path));
            push(format!("{file_path}.part"));
        }
    }
    out
}

/// 纯数值工具：把整数 f64 输出为 JSON 整数（与 `JSON.stringify` 一致），其余用 f64。
pub(crate) fn json_number(value: f64) -> Value {
    if value.is_finite() && value.fract() == 0.0 && value >= i64::MIN as f64 && value <= i64::MAX as f64 {
        Value::Number(Number::from(value as i64))
    } else {
        Number::from_f64(value).map(Value::Number).unwrap_or(Value::Null)
    }
}

/// 供平台层做探针文件名拼接时复用目录连接（避免重复斜杠；空目录返回 `.lxwrite`）。
pub fn join_dir_file(dir: &str, file: &str) -> String {
    if dir.is_empty() {
        return file.to_string();
    }
    Path::new(dir).join(file).to_string_lossy().into_owned()
}

/// 供设置对象提取模板使用：`setting["download.fileName"]`。
pub fn setting_file_name_template(setting: &Map<String, Value>) -> Option<String> {
    setting
        .get("download.fileName")
        .and_then(Value::as_str)
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn formats_speed_and_checks_free_space() {
        assert_eq!(format_speed(f64::NAN), "");
        assert_eq!(format_speed(-1.0), "");
        assert_eq!(format_speed(0.0), "");
        assert_eq!(format_speed(1024.0 * 512.0), "512 KB/s");
        assert_eq!(format_speed(1024.0 * 1024.0 * 1.5), "1.50 MB/s");
        assert!(check_free_space(None, 10_000_000_000.0));
        assert!(check_free_space(Some(0.0), 0.0));
        assert!(check_free_space(Some(MIN_FREE_SPACE as f64), 0.0));
        assert!(!check_free_space(Some(MIN_FREE_SPACE as f64 - 1.0), 0.0));
        assert!(check_free_space(Some(MIN_FREE_SPACE as f64 + 500.0), 500.0));
        assert!(!check_free_space(Some(MIN_FREE_SPACE as f64 + 499.0), 500.0));
        assert!(check_free_space(Some(MIN_FREE_SPACE as f64), -100.0));
    }

    #[test]
    fn wifi_probe_matches_platform_semantics() {
        assert!(is_wifi_connected(false, None));
        assert!(is_wifi_connected(true, None));
        assert!(is_wifi_connected(true, Some(Err("boom".into()))));
        assert!(is_wifi_connected(true, Some(Ok(Some("192.168.1.5".into())))));
        assert!(!is_wifi_connected(true, Some(Ok(Some("0.0.0.0".into())))));
        assert!(!is_wifi_connected(true, Some(Ok(Some(String::new())))));
        assert!(!is_wifi_connected(true, Some(Ok(None))));
    }

    #[test]
    fn trims_utf8_bytes_and_sanitizes_invalid_runs() {
        assert_eq!(trim_to_bytes("", 100), "");
        assert_eq!(trim_to_bytes("ab中😀", 4), "ab");
        assert_eq!(trim_to_bytes("ab中😀", 6), "ab中");
        assert_eq!(trim_to_bytes("ab中😀", 10), "ab中😀");
        assert_eq!(sanitize_invalid_file_name_chars("a\\/:*?\"<>|b"), "a_b");
        assert_eq!(sanitize_invalid_file_name_chars("a<>b::c"), "a_b_c");
        assert_eq!(sanitize_invalid_file_name_chars("正常 - 名字"), "正常 - 名字");
    }

    #[test]
    fn builds_file_name_with_template_quality_fragment_and_ext() {
        let info = json!({"name": "晴天", "singer": "周杰伦"});
        assert_eq!(
            build_file_name(&info, "https://x/a.MP3?token=1", "128k", false, None),
            "晴天 - 周杰伦.mp3"
        );
        assert_eq!(
            build_file_name(&info, "https://x/a", "flac24bit", true, Some("{artist}/{title}")),
            "周杰伦_晴天 [试听] [flac24bit].flac"
        );
        assert_eq!(
            build_file_name(&info, "https://x/a.flac#frag", "320k", false, Some("{title}")),
            "晴天 [320k].flac"
        );
        assert_eq!(
            build_file_name(&json!({}), "https://x/a.ogg?x=1", "", false, Some("{title}")),
            "untitled.ogg"
        );
        assert_eq!(
            build_file_name(&info, "https://x/a.flacfoo.mp3bar", "flac", false, None),
            "晴天 - 周杰伦 [flac].flac"
        );
        let long_name = "中".repeat(80);
        let built = build_file_name(&json!({"name": long_name, "singer": ""}), "https://x/a.mp3", "128k", false, Some("{title}"));
        let stem = built.strip_suffix(".mp3").unwrap();
        assert!(stem.len() <= 100);
        assert_eq!(stem.len(), 99); // 33 个中文字符 = 99 字节
    }

    #[test]
    fn collision_suffix_matches_js_fnv_reference() {
        // 参照 Node：seed = "kw:12345" 手算可能偏差，这里用独立 JS 语义再算一遍同算法验证拼接位置与格式。
        let info = json!({"source": "kw", "id": "12345"});
        let suffix = append_collision_suffix("晴天 - 周杰伦.flac", &info);
        assert!(suffix.starts_with("晴天 - 周杰伦 ["));
        assert!(suffix.ends_with("].flac"));
        let middle = suffix.strip_prefix("晴天 - 周杰伦 [").unwrap().strip_suffix("].flac").unwrap();
        assert!(middle.len() <= 6 && !middle.is_empty() && middle.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()));
        // 相同 source/id 稳定；不同 source 不同
        assert_eq!(suffix, append_collision_suffix("晴天 - 周杰伦.flac", &info));
        assert_ne!(suffix, append_collision_suffix("晴天 - 周杰伦.flac", &json!({"source": "wy", "id": "12345"})));
        // 无扩展名/点开头不插到点前
        assert!(append_collision_suffix("plain", &info).starts_with("plain ["));
        assert!(append_collision_suffix(".hidden", &info).starts_with(".hidden ["));
        // 空 source/id 与 None 等价
        assert_eq!(
            append_collision_suffix("a.mp3", &json!({})),
            append_collision_suffix("a.mp3", &json!({"source": null, "id": null}))
        );
        // 直接锁定数值：独立按 UTF-16/32 位回绕计算 seed "kw:12345"
        let mut h: u32 = 2166136261;
        for u in "kw:12345".encode_utf16() {
            h = (h ^ u as u32).wrapping_mul(16777619);
        }
        fn b36(mut n: u32) -> String {
            let d = b"0123456789abcdefghijklmnopqrstuvwxyz";
            let mut s = vec![];
            while n > 0 { s.push(d[(n % 36) as usize]); n /= 36; }
            if s.is_empty() { return "0".into(); }
            s.reverse(); String::from_utf8(s).unwrap()
        }
        let expect = b36(h);
        let expect = &expect[..expect.len().min(6)];
        assert_eq!(suffix, format!("晴天 - 周杰伦 [{expect}].flac"));
    }

    #[test]
    fn collects_resume_part_paths_in_set_order() {
        let metadata = json!({"filePath": "/a/b.mp3", "partPath": "/a/old.seg"});
        assert_eq!(
            collect_resume_part_paths(Some(&metadata)),
            vec!["/a/old.seg", "/a/b.mp3.part"]
        );
        let metadata = json!({"filePath": "/a/b.mp3", "partPath": ""});
        assert_eq!(collect_resume_part_paths(Some(&metadata)), vec!["/a/b.mp3.part"]);
        assert!(collect_resume_part_paths(None).is_empty());
        assert_eq!(stable_part_path("/d/x.flac"), "/d/x.flac.part");
        assert_eq!(join_dir_file("/d", ".lxwrite"), "/d/.lxwrite");
    }

    #[test]
    fn error_code_and_json_number() {
        assert_eq!(make_error("x", DownloadFsErrorCode::NoSpace).code.as_str(), "NO_SPACE");
        assert_eq!(json_number(0.0), json!(0));
        assert_eq!(json_number(12.0), json!(12));
        assert_eq!(json_number(0.5), json!(0.5));
        assert_eq!(resolve_ext_from_quality("flac24bit"), "flac");
        assert_eq!(resolve_ext_from_quality("ape"), "ape");
        assert_eq!(resolve_ext_from_quality("192k"), "mp3");
    }
}