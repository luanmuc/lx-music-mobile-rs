//! 对应原 `src/core/init/userApi/builtinSource.ts` 的纯逻辑：
//! 内置音源定位、版本解析/比较、更新基线、待切换对账、导入决策、就地覆盖元信息合并。

use std::sync::OnceLock;

use regex::Regex;
use serde_json::{Map, Value};

pub const BUILTIN_SOURCE_NAME: &str = "豆包定制[聚合音源]";

pub struct BuiltinSourceStorageKeys {
    pub has_imported: &'static str,
    pub imported_version: &'static str,
    pub source_id: &'static str,
    pub pending_source_id: &'static str,
    pub app_version: &'static str,
}

/// 对应原版 `BUILTIN_SOURCE_STORAGE_KEYS`。
pub const BUILTIN_SOURCE_STORAGE_KEYS: BuiltinSourceStorageKeys = BuiltinSourceStorageKeys {
    has_imported: "has_imported_builtin_source",
    imported_version: "imported_builtin_source_version",
    source_id: "builtin_source_id",
    pending_source_id: "pending_builtin_source_id",
    app_version: "builtin_source_app_version",
};


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceUpdateBaselineSource {
    TargetScript,
    BuiltinScript,
    ImportedVersion,
    ActiveBuiltin,
    None,
}

impl SourceUpdateBaselineSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TargetScript => "target-script",
            Self::BuiltinScript => "builtin-script",
            Self::ImportedVersion => "imported-version",
            Self::ActiveBuiltin => "active-builtin",
            Self::None => "none",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceUpdateBaselineInput {
    pub builtin_script: String,
    pub imported_version: String,
    pub active_source_name: String,
    pub active_script: String,
    pub target_script: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceUpdateBaselineResult {
    pub version: String,
    pub source: SourceUpdateBaselineSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingBuiltinSwitchAction {
    None,
    PromoteActive,
    BlockImport,
    ClearStale,
}

impl PendingBuiltinSwitchAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::PromoteActive => "promote-active",
            Self::BlockImport => "block-import",
            Self::ClearStale => "clear-stale",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingBuiltinSwitchDecision {
    pub action: PendingBuiltinSwitchAction,
    pub promote_version: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuiltinSourceImportReason {
    FirstInstall,
    AppVersionSync,
    VersionUpgrade,
    Current,
    NoTarget,
}

impl BuiltinSourceImportReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FirstInstall => "first-install",
            Self::AppVersionSync => "app-version-sync",
            Self::VersionUpgrade => "version-upgrade",
            Self::Current => "current",
            Self::NoTarget => "no-target",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltinSourceImportDecision {
    pub should_import: bool,
    pub reason: BuiltinSourceImportReason,
    pub builtin_version: String,
    pub imported_version: String,
}

fn numeric_version_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\d+(?:\.\d+)*$").unwrap())
}

pub fn normalize_source_version(version: &str) -> String {
    let trimmed = version.trim();
    trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed)
        .to_string()
}

/// 文件头注释块里的 `@version` 第一个 token；无文件头才回退行首 `@version` / `// @version`。
pub fn parse_source_version(script: &str) -> String {
    static HEADER: OnceLock<Regex> = OnceLock::new();
    static HEADER_VERSION: OnceLock<Regex> = OnceLock::new();
    static BARE_VERSION: OnceLock<Regex> = OnceLock::new();
    let header_re = HEADER.get_or_init(|| Regex::new(r"(?s)/\*[!*].*?\*/").unwrap());
    if let Some(header) = header_re.find(script).map(|m| m.as_str()) {
        let version_re = HEADER_VERSION.get_or_init(|| {
            Regex::new(r"(?:^|\n)\s*(?:/\*[!*]?\s*)?\*?\s*@version\s+(\S+)").unwrap()
        });
        return version_re
            .captures(header)
            .and_then(|c| c.get(1))
            .map(|m| normalize_source_version(m.as_str()))
            .unwrap_or_default();
    }
    let bare_re = BARE_VERSION.get_or_init(|| {
        Regex::new(r"(?:^|\n)\s*(?://\s*)?@version\s+(\S+)").unwrap()
    });
    bare_re
        .captures(script)
        .and_then(|c| c.get(1))
        .map(|m| normalize_source_version(m.as_str()))
        .unwrap_or_default()
}

/// 版本不合法返回 None；`8.15.0 > 8.14.1`，`8.15 == 8.15.0`。
pub fn compare_source_versions(left: &str, right: &str) -> Option<i8> {
    let a = normalize_source_version(left);
    let b = normalize_source_version(right);
    if !numeric_version_re().is_match(&a) || !numeric_version_re().is_match(&b) {
        return None;
    }
    let a_parts: Vec<f64> = a.split('.').map(|p| p.parse::<f64>().unwrap_or(0.0)).collect();
    let b_parts: Vec<f64> = b.split('.').map(|p| p.parse::<f64>().unwrap_or(0.0)).collect();
    let len = a_parts.len().max(b_parts.len());
    for i in 0..len {
        let ai = *a_parts.get(i).unwrap_or(&0.0);
        let bi = *b_parts.get(i).unwrap_or(&0.0);
        if ai != bi {
            return Some(if ai > bi { 1 } else { -1 });
        }
    }
    Some(0)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltinTargetSource {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuiltinTargetReason {
    StoredId,
    ActiveNamed,
    NamedUnique,
    None,
    Ambiguous,
}

impl BuiltinTargetReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::StoredId => "stored-id",
            Self::ActiveNamed => "active-named",
            Self::NamedUnique => "named-unique",
            Self::None => "none",
            Self::Ambiguous => "ambiguous",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltinTargetResult {
    pub target_id: String,
    pub reason: BuiltinTargetReason,
}

pub fn resolve_builtin_target(
    stored_id: &str,
    active_id: &str,
    list: &[BuiltinTargetSource],
    builtin_name: &str,
) -> BuiltinTargetResult {
    let named: Vec<&BuiltinTargetSource> = list.iter().filter(|api| api.name == builtin_name).collect();
    if let Some(active_named) = named.iter().find(|api| api.id == active_id) {
        return BuiltinTargetResult {
            target_id: active_named.id.clone(),
            reason: if named.len() > 1 {
                BuiltinTargetReason::ActiveNamed
            } else {
                BuiltinTargetReason::NamedUnique
            },
        };
    }
    if !stored_id.is_empty() && list.iter().any(|api| api.id == stored_id) {
        return BuiltinTargetResult {
            target_id: stored_id.to_string(),
            reason: BuiltinTargetReason::StoredId,
        };
    }
    match named.len() {
        0 => BuiltinTargetResult {
            target_id: String::new(),
            reason: BuiltinTargetReason::None,
        },
        1 => BuiltinTargetResult {
            target_id: named[0].id.clone(),
            reason: BuiltinTargetReason::NamedUnique,
        },
        _ => BuiltinTargetResult {
            target_id: String::new(),
            reason: BuiltinTargetReason::Ambiguous,
        },
    }
}

const OVERWRITABLE_INFO_KEYS: [&str; 5] = ["name", "version", "description", "author", "homepage"];

/// 就地覆盖元信息合并：id 与 allowShowUpdateAlert 沿用原值。
pub fn build_overwritten_api_info(prev: &Value, parsed: &Value) -> Value {
    let mut next: Map<String, Value> = prev.as_object().cloned().unwrap_or_default();
    if let Some(parsed_obj) = parsed.as_object() {
        for key in OVERWRITABLE_INFO_KEYS {
            if let Some(value) = parsed_obj.get(key) {
                if !value.is_null() && !(value.as_str() == Some("")) {
                    next.insert(key.to_string(), value.clone());
                }
            }
        }
    }
    if let Some(prev_obj) = prev.as_object() {
        if let Some(id) = prev_obj.get("id") {
            next.insert("id".to_string(), id.clone());
        }
        if let Some(alert) = prev_obj.get("allowShowUpdateAlert") {
            next.insert("allowShowUpdateAlert".to_string(), alert.clone());
        } else {
            next.remove("allowShowUpdateAlert");
        }
    }
    Value::Object(next)
}

pub fn resolve_source_update_baseline(input: &SourceUpdateBaselineInput) -> SourceUpdateBaselineResult {
    let target_version = parse_source_version(&input.target_script);
    if numeric_version_re().is_match(&target_version) {
        return SourceUpdateBaselineResult {
            version: target_version,
            source: SourceUpdateBaselineSource::TargetScript,
        };
    }
    let builtin_version = parse_source_version(&input.builtin_script);
    if numeric_version_re().is_match(&builtin_version) {
        return SourceUpdateBaselineResult {
            version: builtin_version,
            source: SourceUpdateBaselineSource::BuiltinScript,
        };
    }
    let imported = normalize_source_version(&input.imported_version);
    if numeric_version_re().is_match(&imported) {
        return SourceUpdateBaselineResult {
            version: imported,
            source: SourceUpdateBaselineSource::ImportedVersion,
        };
    }
    if input.active_source_name == BUILTIN_SOURCE_NAME {
        let active_version = parse_source_version(&input.active_script);
        if numeric_version_re().is_match(&active_version) {
            return SourceUpdateBaselineResult {
                version: active_version,
                source: SourceUpdateBaselineSource::ActiveBuiltin,
            };
        }
    }
    SourceUpdateBaselineResult {
        version: String::new(),
        source: SourceUpdateBaselineSource::None,
    }
}

pub fn decide_pending_builtin_switch(
    pending_source_id: &str,
    source_ids: &[String],
    active_source_id: &str,
    pending_version: &str,
) -> PendingBuiltinSwitchDecision {
    let id = pending_source_id.trim();
    if id.is_empty() {
        return PendingBuiltinSwitchDecision {
            action: PendingBuiltinSwitchAction::None,
            promote_version: String::new(),
        };
    }
    if !source_ids.iter().any(|s| s == id) {
        return PendingBuiltinSwitchDecision {
            action: PendingBuiltinSwitchAction::ClearStale,
            promote_version: String::new(),
        };
    }
    let version = normalize_source_version(pending_version);
    if active_source_id == id && numeric_version_re().is_match(&version) {
        return PendingBuiltinSwitchDecision {
            action: PendingBuiltinSwitchAction::PromoteActive,
            promote_version: version,
        };
    }
    PendingBuiltinSwitchDecision {
        action: PendingBuiltinSwitchAction::BlockImport,
        promote_version: String::new(),
    }
}

pub fn decide_builtin_source_import(
    has_builtin_source: bool,
    has_imported: bool,
    builtin_version: &str,
    imported_version: &str,
    app_version: &str,
    imported_app_version: &str,
) -> BuiltinSourceImportDecision {
    let current_builtin = normalize_source_version(builtin_version);
    let current_imported = normalize_source_version(imported_version);
    if !has_builtin_source {
        return BuiltinSourceImportDecision {
            should_import: !has_imported,
            reason: if has_imported {
                BuiltinSourceImportReason::NoTarget
            } else {
                BuiltinSourceImportReason::FirstInstall
            },
            builtin_version: current_builtin,
            imported_version: current_imported,
        };
    }
    if !app_version.is_empty() && app_version != imported_app_version {
        return BuiltinSourceImportDecision {
            should_import: true,
            reason: BuiltinSourceImportReason::AppVersionSync,
            builtin_version: current_builtin,
            imported_version: current_imported,
        };
    }
    if let Some(cmp) = compare_source_versions(&current_builtin, &current_imported) {
        if cmp > 0 {
            return BuiltinSourceImportDecision {
                should_import: true,
                reason: BuiltinSourceImportReason::VersionUpgrade,
                builtin_version: current_builtin,
                imported_version: current_imported,
            };
        }
    }
    BuiltinSourceImportDecision {
        should_import: false,
        reason: BuiltinSourceImportReason::Current,
        builtin_version: current_builtin,
        imported_version: current_imported,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_versions_and_compares() {
        assert_eq!(normalize_source_version("  v8.15.0 "), "8.15.0");
        assert_eq!(parse_source_version("/*!\n * @version 8.16.0\n */\ncode"), "8.16.0");
        assert_eq!(parse_source_version("/* @description x */\n// @version 2.0.1\n"), "2.0.1");
        assert_eq!(parse_source_version("code with @version 9.9"), "");
        assert_eq!(compare_source_versions("8.15.0", "8.14.1"), Some(1));
        assert_eq!(compare_source_versions("8.15", "8.15.0"), Some(0));
        assert_eq!(compare_source_versions("x", "1"), None);
    }

    #[test]
    fn resolves_target_and_decisions() {
        let list = vec![
            BuiltinTargetSource { id: "a".into(), name: BUILTIN_SOURCE_NAME.into() },
            BuiltinTargetSource { id: "b".into(), name: BUILTIN_SOURCE_NAME.into() },
        ];
        let res = resolve_builtin_target("b", "b", &list, BUILTIN_SOURCE_NAME);
        assert_eq!(res.target_id, "b");
        assert_eq!(res.reason, BuiltinTargetReason::ActiveNamed);
        let res = resolve_builtin_target("b", "x", &list, BUILTIN_SOURCE_NAME);
        assert_eq!(res.reason, BuiltinTargetReason::StoredId);
        let res = resolve_builtin_target("", "x", &list, BUILTIN_SOURCE_NAME);
        assert_eq!(res.reason, BuiltinTargetReason::Ambiguous);
        assert_eq!(res.target_id, "");

        let base = resolve_source_update_baseline(&SourceUpdateBaselineInput {
            builtin_script: "/* @version 8.0.0 */".into(),
            imported_version: "7.0".into(),
            active_source_name: String::new(),
            active_script: String::new(),
            target_script: "/** @version 8.1.0 */".into(),
        });
        assert_eq!(base.version, "8.1.0");
        assert_eq!(base.source, SourceUpdateBaselineSource::TargetScript);

        let pending = decide_pending_builtin_switch(" id ", &["id".into()], "id", "v2.0");
        assert_eq!(pending.action, PendingBuiltinSwitchAction::PromoteActive);
        assert_eq!(pending.promote_version, "2.0");
        assert_eq!(
            decide_pending_builtin_switch("gone", &["id".into()], "id", "2").action,
            PendingBuiltinSwitchAction::ClearStale
        );

        let first = decide_builtin_source_import(false, false, "1.0", "", "", "");
        assert!(first.should_import);
        assert_eq!(first.reason, BuiltinSourceImportReason::FirstInstall);
        let sync = decide_builtin_source_import(true, true, "1.0", "9.0", "1.9.4", "1.9.3");
        assert!(sync.should_import);
        assert_eq!(sync.reason, BuiltinSourceImportReason::AppVersionSync);
        let no_up = decide_builtin_source_import(true, true, "1.0", "1.0", "1.9.4", "1.9.4");
        assert!(!no_up.should_import);
        assert_eq!(no_up.reason, BuiltinSourceImportReason::Current);

        let prev = json!({"id": "u1", "name": "old", "allowShowUpdateAlert": false, "extra": 1});
        let merged = build_overwritten_api_info(&prev, &json!({"name": "new", "version": "2", "description": ""}));
        assert_eq!(merged["id"], json!("u1"));
        assert_eq!(merged["name"], json!("new"));
        assert_eq!(merged["allowShowUpdateAlert"], json!(false));
        assert_eq!(merged["extra"], json!(1));
        assert!(merged.get("description").is_none());
    }
}