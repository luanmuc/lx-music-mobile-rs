//! 对应原版 `Source.tsx` 的「更新音源」纯逻辑：
//! - 4 个脚本镜像 / 4 个同目录 manifest 镜像与上限常量
//! - manifest 解析（宽松 size 转换、sha256 小写化与 64 位十六进制校验）
//! - 多镜像候选按版本择优（高版本胜出，同版本保留先到者）
//! - 完整性判定：拿到同版本 manifest 必须逐字节一致（fail-closed），
//!   拿不到同版本 manifest 则跳过校验放行（fail-open）。

use std::sync::OnceLock;

use regex::Regex;
use serde_json::Value;

use crate::core::builtin_source::{compare_source_versions, parse_source_version};

pub const SOURCE_UPDATE_TIMEOUT_MS: u64 = 15_000;
pub const SOURCE_SWITCH_INIT_TIMEOUT_MS: u64 = 8000;
pub const SOURCE_UPDATE_MAX_SIZE: usize = 9_000_000;
pub const SOURCE_UPDATE_MIN_SIZE: usize = 50_000;

pub const SOURCE_UPDATE_URLS: [&str; 4] = [
    "https://cdn.jsdelivr.net/gh/luanmuc/backend-api@master/lx-source.js",
    "https://fastly.jsdelivr.net/gh/luanmuc/backend-api@master/lx-source.js",
    "https://gcore.jsdelivr.net/gh/luanmuc/backend-api@master/lx-source.js",
    "https://raw.githubusercontent.com/luanmuc/backend-api/master/lx-source.js",
];

pub fn source_update_manifest_urls() -> [String; 4] {
    [
        format!("{}.manifest.json", SOURCE_UPDATE_URLS[0]),
        format!("{}.manifest.json", SOURCE_UPDATE_URLS[1]),
        format!("{}.manifest.json", SOURCE_UPDATE_URLS[2]),
        format!("{}.manifest.json", SOURCE_UPDATE_URLS[3]),
    ]
}

/// 对应原版 `httpFetch`：响应文本只要能被 `JSON.parse` 解析成非字符串值，
/// `response.body` 就不再是 string，主脚本拉取会按 `SOURCE_UPDATE_NOT_MANIFEST` 拒绝。
pub fn body_parses_to_non_string_json(body: &str) -> bool {
    match serde_json::from_str::<Value>(body) {
        Ok(Value::String(_)) => false,
        Ok(_) => true,
        Err(_) => false,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SourceManifest {
    pub version: String,
    pub size: f64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceUpdateFetchError {
    Http(u16),
    NotManifest,
    TooLarge,
    BadScript,
    Timeout,
    Other(String),
}

fn hex_sha256_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[0-9a-f]{64}$").unwrap())
}

/// 对应原版 `parseSourceManifest`：只接受对象 JSON（字符串入参先 `JSON.parse`）；
/// `size` 支持 number 或可转有限数字的字符串（JS `Number()` 语义），
/// `sha256` 去空白转小写后必须为 64 位十六进制；任何一项不合法返回 `None`。
pub fn parse_source_manifest(body: &str) -> Option<SourceManifest> {
    let value: Value = serde_json::from_str(body).ok()?;
    let record = value.as_object()?;
    let version = record
        .get("version")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let size = match record.get("size") {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                Some(0.0)
            } else {
                trimmed.parse::<f64>().ok()
            }
        }
        Some(Value::Bool(b)) => Some(if *b { 1.0 } else { 0.0 }),
        Some(Value::Null) => Some(0.0),
        _ => None,
    }
    .filter(|n| n.is_finite())?;
    let sha256 = record
        .get("sha256")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_lowercase())
        .unwrap_or_default();
    if version.is_empty() || !hex_sha256_re().is_match(&sha256) {
        return None;
    }
    Some(SourceManifest { version, size, sha256 })
}

/// 并发镜像结果择优：逐个调用 `parse_source_version`，无效版本跳过；
/// 与当前最佳比较，只有严格更高才替换（同版本保留先到者）。
pub fn select_latest_candidate(candidates: &[String]) -> Option<(String, String)> {
    let mut best_script: Option<String> = None;
    let mut best_version = String::new();
    for script in candidates {
        let version = parse_source_version(script);
        if version.is_empty() {
            continue;
        }
        let replace = match &best_script {
            None => true,
            Some(_) => (compare_source_versions(&version, &best_version).unwrap_or(0)) > 0,
        };
        if replace {
            best_script = Some(script.clone());
            best_version = version;
        }
    }
    best_script.map(|s| (s, best_version))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceIntegrityOutcome {
    /// 没有任何 manifest 的 version 与远端脚本一致：fail-open 放行。
    Skipped,
    /// 同版本 manifest 存在且 size 与 sha256 全部一致。
    Passed,
    /// 同版本 manifest 存在但 size 或 sha256 不符（或校验串无法解析）：fail-closed。
    Failed,
}

/// 对应原版 `verifySourceIntegrity` 的判定段：manifest 列表由调用方并发拉取并解析。
pub fn evaluate_source_integrity(
    script: &str,
    remote_version: &str,
    manifests: &[SourceManifest],
) -> SourceIntegrityOutcome {
    let Some(matched) = manifests.iter().find(|m| m.version == remote_version) else {
        return SourceIntegrityOutcome::Skipped;
    };
    let actual_size = crate::utils::sha256::utf8_byte_length(script) as f64;
    let actual_sha = crate::utils::sha256::sha256_hex(script);
    if actual_size != matched.size || actual_sha != matched.sha256 {
        return SourceIntegrityOutcome::Failed;
    }
    SourceIntegrityOutcome::Passed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_manifest_rules_like_source_tsx() {
        let sha = "A".repeat(64);
        let m = parse_source_manifest(&format!(
            r#"{{"version":" 8.16.0 ","size":"12345","sha256":" {sha} "}}"#
        ))
        .expect("valid manifest");
        assert_eq!(m.version, "8.16.0");
        assert_eq!(m.size, 12345.0);
        assert_eq!(m.sha256, "a".repeat(64));

        assert!(parse_source_manifest("not json").is_none());
        assert!(parse_source_manifest("[]").is_none());
        assert!(parse_source_manifest(r#"{"version":"","size":1,"sha256":"aa"}"#).is_none());
        assert!(parse_source_manifest(&format!(r#"{{"version":"1","size":"x","sha256":"{}"}}"#, "a".repeat(64))).is_none());
        assert!(parse_source_manifest(&format!(r#"{{"version":"1","size":1,"sha256":"{}"}}"#, "a".repeat(63))).is_none());
        // 大小写/空白 sha256 归一化；空字符串 size 按 JS Number('')=0 处理。
        let m = parse_source_manifest(&format!(
            r#"{{"version":"1","size":"  ","sha256":"{}"}}"#,
            "b".repeat(64)
        ))
        .expect("empty size string is 0");
        assert_eq!(m.size, 0.0);
        assert!(body_parses_to_non_string_json(r#"{"error":"gateway"}"#));
        assert!(body_parses_to_non_string_json("[1,2]"));
        assert!(!body_parses_to_non_string_json(r#""just a string""#));
        assert!(!body_parses_to_non_string_json("/*!\n * @version 1\n */\ncode"));
    }

    #[test]
    fn picks_highest_version_from_mirrors() {
        let mk = |v: &str| format!("/*!\n * @version {v}\n */\ncode");
        let candidates = vec![mk("8.14.1"), mk("8.16.0"), mk("8.15.9")];
        let (_, version) = select_latest_candidate(&candidates).expect("candidate");
        assert_eq!(version, "8.16.0");
        assert!(select_latest_candidate(&[]).is_none());
        assert!(select_latest_candidate(&["no version".into()]).is_none());
    }

    #[test]
    fn integrity_is_fail_open_without_matching_manifest_and_closed_on_mismatch() {
        let script = "/*!\n * @version 8.16.0\n */\n中文😀";
        let size = crate::utils::sha256::utf8_byte_length(script) as f64;
        let sha = crate::utils::sha256::sha256_hex(script);
        let other = SourceManifest { version: "8.15.0".into(), size: 1.0, sha256: "0".repeat(64) };
        assert_eq!(
            evaluate_source_integrity(script, "8.16.0", &[]),
            SourceIntegrityOutcome::Skipped
        );
        assert_eq!(
            evaluate_source_integrity(script, "8.16.0", &[other.clone()]),
            SourceIntegrityOutcome::Skipped
        );
        let good = SourceManifest { version: "8.16.0".into(), size, sha256: sha.clone() };
        assert_eq!(
            evaluate_source_integrity(script, "8.16.0", &[other.clone(), good.clone()]),
            SourceIntegrityOutcome::Passed
        );
        let bad_size = SourceManifest { size: size + 1.0, ..good.clone() };
        assert_eq!(
            evaluate_source_integrity(script, "8.16.0", &[bad_size]),
            SourceIntegrityOutcome::Failed
        );
        let bad_sha = SourceManifest { sha256: "1".repeat(64), ..good };
        assert_eq!(
            evaluate_source_integrity(script, "8.16.0", &[bad_sha]),
            SourceIntegrityOutcome::Failed
        );
        // size 是 UTF-8 字节数（不是 UTF-16 长度）。
        assert_eq!(size, script.len() as f64);
    }
}