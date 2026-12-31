//! 对应原 `src/utils/version.js`、`src/utils/officialVersion.ts`、`src/core/version.ts`
//! 与 `src/core/officialVersion.ts` 的纯版本比较/解析/地址常量（网络请求由请求层注入）。

use serde_json::Value;

use crate::config::build_number::APP_VERSION;

pub const AUTHOR_NAME: &str = "luanmuc";
pub const APP_NAME: &str = "mobile-app";
pub const VERSION_CHECK_TIMEOUT_MS: u64 = 30_000;
pub const VERSION_SOURCE_TIMEOUT_MS: u64 = 5_000;
pub const OFFICIAL_VERSION_TIMEOUT_MS: u64 = 5_000;

pub const OFFICIAL_VERSION_ADDRESSES: [&str; 4] = [
    "https://api.github.com/repos/lyswhut/lx-music-mobile/releases/latest",
    "https://cdn.jsdelivr.net/gh/lyswhut/lx-music-mobile@master/package.json",
    "https://fastly.jsdelivr.net/gh/lyswhut/lx-music-mobile@master/package.json",
    "https://gcore.jsdelivr.net/gh/lyswhut/lx-music-mobile@master/package.json",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VersionSourceKind {
    Direct,
    Npm,
}

pub fn version_info_sources() -> Vec<(String, VersionSourceKind)> {
    vec![
        (
            format!("https://raw.githubusercontent.com/{AUTHOR_NAME}/{APP_NAME}/master/publish/version.json"),
            VersionSourceKind::Direct,
        ),
        (
            "https://registry.npmmirror.com/luanmuc-lx-music-version-info/latest".to_string(),
            VersionSourceKind::Npm,
        ),
        (
            "https://registry.npmjs.org/luanmuc-lx-music-version-info/latest".to_string(),
            VersionSourceKind::Npm,
        ),
        (
            format!("https://cdn.jsdelivr.net/gh/{AUTHOR_NAME}/{APP_NAME}@master/publish/version.json"),
            VersionSourceKind::Direct,
        ),
        (
            format!("https://fastly.jsdelivr.net/gh/{AUTHOR_NAME}/{APP_NAME}@master/publish/version.json"),
            VersionSourceKind::Direct,
        ),
        (
            format!("https://gcore.jsdelivr.net/gh/{AUTHOR_NAME}/{APP_NAME}@master/publish/version.json"),
            VersionSourceKind::Direct,
        ),
    ]
}

pub fn apk_url_list(version: &str, abi: &str) -> Vec<String> {
    let base = format!(
        "https://github.com/{AUTHOR_NAME}/{APP_NAME}/releases/download/v{version}/{APP_NAME}-v{version}-{abi}.apk"
    );
    vec![
        base.clone(),
        format!("https://gh-proxy.com/{base}"),
        format!("https://ghfast.top/{base}"),
    ]
}

pub const SUPPORTED_ABIS: [&str; 5] = ["arm64-v8a", "armeabi-v7a", "x86_64", "x86", "universal"];

/// JS `Number.parseInt(text, 10) || 0`。
fn parse_int_or_zero(text: &str) -> f64 {
    let trimmed = text.trim_start();
    let bytes = trimmed.as_bytes();
    let mut i = 0usize;
    let mut sign = 1.0;
    if bytes.get(i) == Some(&b'+') {
        i += 1;
    } else if bytes.get(i) == Some(&b'-') {
        sign = -1.0;
        i += 1;
    }
    let start = i;
    while bytes.get(i).map(|b| b.is_ascii_digit()).unwrap_or(false) {
        i += 1;
    }
    if i == start {
        return 0.0;
    }
    trimmed[start..i].parse::<f64>().map(|n| n * sign).unwrap_or(0.0)
}

/// 对应 `utils/version.js` 的 `compareVersion(a, b)`（支持 `bN` 构建序号）。
pub fn compare_version(a: &str, b: &str) -> f64 {
    compare_ver_with_build(a, b) as f64
}

/// 对应 `core/version.ts` 的 `compareVerWithBuild`：返回 -1 / 0 / 1。
pub fn compare_ver_with_build(current_ver: &str, target_ver: &str) -> i8 {
    fn parse(s: &str) -> (Vec<f64>, f64) {
        let mut parts = s.split('-');
        let main = parts.next().unwrap_or("");
        let build = parts.next();
        let nums: Vec<f64> = main.split('.').map(parse_int_or_zero).collect();
        let build_num = match build {
            Some(b) if !b.is_empty() => {
                let digits: String = b.chars().filter(|c| c.is_ascii_digit()).collect();
                parse_int_or_zero(&digits)
            }
            _ => 0.0,
        };
        (nums, build_num)
    }
    let (c_nums, c_build) = parse(current_ver);
    let (t_nums, t_build) = parse(target_ver);
    let len = c_nums.len().max(t_nums.len());
    for i in 0..len {
        let cn = *c_nums.get(i).unwrap_or(&0.0);
        let tn = *t_nums.get(i).unwrap_or(&0.0);
        if cn > tn {
            return 1;
        }
        if cn < tn {
            return -1;
        }
    }
    if c_build > t_build {
        1
    } else if c_build < t_build {
        -1
    } else {
        0
    }
}

/// 官方版本（无构建序号）语义化比较。
pub fn compare_official_version(a: &str, b: &str) -> i8 {
    let pa: Vec<f64> = a.split('.').map(parse_int_or_zero).collect();
    let pb: Vec<f64> = b.split('.').map(parse_int_or_zero).collect();
    let len = pa.len().max(pb.len());
    for i in 0..len {
        let na = *pa.get(i).unwrap_or(&0.0);
        let nb = *pb.get(i).unwrap_or(&0.0);
        if na > nb {
            return 1;
        }
        if na < nb {
            return -1;
        }
    }
    0
}

/// 解析 GitHub release / jsdelivr package.json 的官方版本号，失败返回 None。
pub fn parse_official_version(body: &str) -> Option<String> {
    let parsed: Value = serde_json::from_str(body).ok()?;
    let raw = match parsed.get("tag_name") {
        Some(v) if !v.is_null() => Some(v),
        _ => parsed.get("version"),
    }?;
    let text = raw.as_str()?;
    if text.is_empty() {
        return None;
    }
    let trimmed = text.trim();
    let stripped = trimmed.strip_prefix('v').or_else(|| trimmed.strip_prefix('V')).unwrap_or(trimmed);
    Some(stripped.to_string())
}

/// 解析 version.json 直连源返回对象（要求 version != null）。
pub fn parse_direct_version_info(body: &str) -> Option<Value> {
    let parsed: Value = serde_json::from_str(body).ok()?;
    if parsed.get("version").map(Value::is_null).unwrap_or(true) {
        return None;
    }
    Some(parsed)
}

/// 解析 npm 源返回对象：versionInfo 为字符串化 JSON，要求内部 version != null。
pub fn parse_npm_version_info(body: &str) -> Option<Value> {
    let envelope: Value = serde_json::from_str(body).ok()?;
    let version_info_str = envelope.get("versionInfo")?.as_str()?;
    let info: Value = serde_json::from_str(version_info_str).ok()?;
    if info.get("version").map(Value::is_null).unwrap_or(true) {
        return None;
    }
    Some(info)
}

/// 从多个源结果中挑版本最高的（保留先出现者，严格大于才替换，对齐 reduce）。
pub fn pick_best_version_info(results: Vec<Value>) -> Option<Value> {
    let mut best: Option<Value> = None;
    for cur in results {
        match &best {
            None => best = Some(cur),
            Some(b) => {
                let cur_ver = cur.get("version").and_then(Value::as_str).unwrap_or("");
                let best_ver = b.get("version").and_then(Value::as_str).unwrap_or("");
                if compare_version(cur_ver, best_ver) > 0.0 {
                    best = Some(cur);
                }
            }
        }
    }
    best
}

pub fn pick_best_official_version(results: Vec<String>) -> Option<String> {
    let mut best: Option<String> = None;
    for cur in results {
        match &best {
            None => best = Some(cur),
            Some(b) => {
                if compare_official_version(&cur, b) > 0 {
                    best = Some(cur);
                }
            }
        }
    }
    best
}



/// 版本更新弹窗展示模型（对应原版 `navigation/components/VersionModal.tsx`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionHistoryItem {
    pub version: String,
    pub desc: String,
}

pub struct VersionModalView {
    pub title: String,
    pub latest: String,
    pub current: String,
    pub desc: String,
    pub history: Vec<VersionHistoryItem>,
    pub tip: String,
    pub ignore_visible: bool,
    pub ignore_label: String,
    pub close_label: String,
    pub confirm_visible: bool,
    pub confirm_label: String,
    pub confirm_enabled: bool,
}

/// 版本弹窗底部确认按钮动作：重试检查 / 开始下载 / 安装已下载包 / 无操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VersionConfirmAction {
    Recheck,
    Download,
    Install,
    None,
}

fn size_text(size: u64) -> String {
    crate::utils::common::size_formate(size as f64)
}

/// 按原版 VersionModal 的 useEffect 状态映射生成展示与按钮。
pub fn build_version_modal_view(
    is_latest: bool,
    is_unknown: bool,
    status: &str,
    new_version: Option<&Value>,
    current_version: &str,
    ignored_version: Option<&str>,
    progress_current: u64,
    progress_total: u64,
) -> (VersionModalView, VersionConfirmAction) {
    let version = new_version
        .and_then(|v| v.get("version"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let desc = new_version
        .and_then(|v| v.get("desc"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let history: Vec<VersionHistoryItem> = new_version
        .and_then(|v| v.get("history"))
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter(|item| {
                    let ver = item.get("version").and_then(Value::as_str).unwrap_or("");
                    compare_ver_with_build(current_version, ver) < 0
                })
                .map(|item| VersionHistoryItem {
                    version: item.get("version").and_then(Value::as_str).unwrap_or("").to_string(),
                    desc: item.get("desc").and_then(Value::as_str).unwrap_or("").to_string(),
                })
                .collect()
        })
        .unwrap_or_default();

    let mut title = "🌟 发现新版本 🌟";
    let mut tip = String::new();
    let mut ignore_visible = true;
    let mut close_label = "关闭";
    let mut confirm_visible = true;
    let mut confirm_label = "更新";
    let mut confirm_enabled = true;
    let mut action = VersionConfirmAction::Download;

    if is_latest {
        title = "🎉 当前版本已是最新 🎊";
        ignore_visible = false;
        confirm_visible = false;
        confirm_enabled = false;
        confirm_label = "更新";
        action = VersionConfirmAction::Recheck;
    } else if is_unknown {
        title = "❓ 获取最新版本信息失败 ❓";
        tip = "获取最新版本信息失败，建议手动去项目地址检查是否有新版本".to_string();
        ignore_visible = false;
        confirm_label = "重试";
        action = VersionConfirmAction::Recheck;
    } else if status == "downloading" {
        title = "🌟 发现新版本 🌟";
        let progress = if progress_total > 0 {
            progress_current as f64 / progress_total as f64 * 100.0
        } else {
            0.0
        };
        tip = format!(
            "正在努力下载中... {}/{} ({:.2}%)",
            size_text(progress_current),
            size_text(progress_total),
            progress
        );
        ignore_visible = false;
        confirm_enabled = false;
        confirm_label = "更新";
        close_label = "后台下载";
        action = VersionConfirmAction::None;
    } else if status == "downloaded" {
        title = "🚀 软件更新 🚀";
        ignore_visible = false;
        confirm_label = "安装";
        action = VersionConfirmAction::Install;
    } else if status == "checking" {
        title = "⏳ 检查更新中 ⏳";
        ignore_visible = false;
        confirm_visible = false;
        confirm_enabled = false;
        confirm_label = "更新";
        action = VersionConfirmAction::None;
    } else if status == "error" {
        title = "❌ 下载失败 ❌";
        tip = "安装包下载失败，你可以重试或者去项目地址手动下载新版更新。\n💡提示：一般多点几次重试即可正常更新！".to_string();
        confirm_label = "重试";
        action = VersionConfirmAction::Download;
    } else {
        // idle（有新版本待下载）：沿用默认标题/确认按钮/动作。
    }

    let ignore_label = if !version.is_empty() && ignored_version == Some(version) {
        "取消忽略"
    } else {
        "忽略"
    };
    (
        VersionModalView {
            title: title.to_string(),
            latest: version.to_string(),
            current: current_version.to_string(),
            desc,
            history,
            tip,
            ignore_visible,
            ignore_label: ignore_label.to_string(),
            close_label: close_label.to_string(),
            confirm_visible,
            confirm_label: confirm_label.to_string(),
            confirm_enabled,
        },
        action,
    )
}

/// 官方上游版本检测结果（对应定制版 `core/officialVersion.ts` 对 store.official 的更新）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfficialVersionUpdate {
    pub latest: Option<String>,
    pub is_error: bool,
    pub is_latest: bool,
    pub should_show_modal: bool,
}

/// 评估官方上游版本检测结果：成功取最高版本，失败记错误；
/// 仅当 `show_modal_if_new` 为真、官方最新 > 底座版本且该版本尚未提示过时弹窗。
pub fn evaluate_official_version(
    base: &str,
    result: Result<String, String>,
    shown_version: Option<&str>,
    show_modal_if_new: bool,
) -> OfficialVersionUpdate {
    match result {
        Ok(latest) => {
            let is_latest = compare_official_version(&latest, base) <= 0;
            let should_show_modal = show_modal_if_new
                && !is_latest
                && shown_version != Some(latest.as_str());
            OfficialVersionUpdate {
                latest: Some(latest),
                is_error: false,
                is_latest,
                should_show_modal,
            }
        }
        Err(_) => OfficialVersionUpdate {
            latest: None,
            is_error: true,
            is_latest: true,
            should_show_modal: false,
        },
    }
}

/// 允许提取的官方版本来源结果：忽略失败源，取最高版本，全部失败返回 Err。
pub fn pick_official_from_sources(results: Vec<Option<String>>) -> Result<String, String> {
    let vals: Vec<String> = results.into_iter().flatten().collect();
    pick_best_official_version(vals).ok_or_else(|| "getOfficialVersionInfo failed".to_string())
}

pub fn get_base_version() -> &'static str {
    APP_VERSION
}

pub fn version_check_should_show_modal(current_app_version: &str, new_version: &str) -> bool {
    // 原版：compareVerWithBuild(process.versions.app, newVersion.version) != -1 -> isLatest = true
    compare_ver_with_build(current_app_version, new_version) == -1
}

pub fn ignore_fail_tip_window_remaining(now_ms: i64, last_tip_ms: i64) -> bool {
    now_ms - last_tip_ms < 7 * 86_400_000
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn compares_versions_with_build_number() {
        assert_eq!(compare_ver_with_build("1.9.1", "1.9.1-b8"), -1);
        assert_eq!(compare_ver_with_build("1.9.4-b24", "1.9.4-b24"), 0);
        assert_eq!(compare_ver_with_build("1.9.4-b25", "1.9.4-b24"), 1);
        assert_eq!(compare_ver_with_build("1.9.4", "1.9.4-b1"), -1);
        assert_eq!(compare_ver_with_build("1.10.0", "1.9.9"), 1);
        assert_eq!(compare_ver_with_build("x.y", "0.0"), 0);
        assert_eq!(compare_official_version("1.9.10", "1.9.9"), 1);
        assert_eq!(compare_official_version("1.9.2", "1.9.2"), 0);
        assert!(version_check_should_show_modal("1.9.4", "1.9.4-b24"));
        assert!(!version_check_should_show_modal("1.9.4", "1.9.4"));
    }

    #[test]
    fn parses_version_payloads() {
        assert_eq!(parse_official_version(r#"{"tag_name":"v1.9.2"}"#), Some("1.9.2".to_string()));
        assert_eq!(parse_official_version(r#"{"version":"1.9.3"}"#), Some("1.9.3".to_string()));
        assert_eq!(parse_official_version(r#"{"version":null}"#), None);
        assert_eq!(parse_official_version("bad"), None);
        let direct = parse_direct_version_info(r#"{"version":"1.9.4","desc":"x"}"#).unwrap();
        assert_eq!(direct["desc"], json!("x"));
        assert!(parse_direct_version_info(r#"{"version":null}"#).is_none());
        let npm = parse_npm_version_info(r#"{"versionInfo":"{\"version\":\"1.9.5\",\"desc\":\"d\"}"}"#).unwrap();
        assert_eq!(npm["version"], json!("1.9.5"));
        assert!(parse_npm_version_info(r#"{"versionInfo":"{}"}"#).is_none());
        let best = pick_best_version_info(vec![
            json!({"version": "1.9.4"}),
            json!({"version": "1.9.5"}),
            json!({"version": "1.9.5"}),
        ])
        .unwrap();
        assert_eq!(best["version"], json!("1.9.5"));
        assert_eq!(pick_best_official_version(vec!["1.9.2".into(), "1.9.10".into(), "1.9.9".into()]), Some("1.9.10".into()));
        assert_eq!(apk_url_list("1.9.4", "arm64-v8a").len(), 3);
        assert_eq!(get_base_version(), "1.9.4");
        assert!(ignore_fail_tip_window_remaining(1000, 1000));
    }

    #[test]
    fn official_version_evaluation_and_modal_once_semantics() {
        let up = evaluate_official_version("1.9.4", Ok("1.9.10".into()), None, true);
        assert_eq!(up.latest.as_deref(), Some("1.9.10"));
        assert!(!up.is_error && !up.is_latest && up.should_show_modal);
        let again = evaluate_official_version("1.9.4", Ok("1.9.10".into()), Some("1.9.10"), true);
        assert!(!again.should_show_modal);
        let silent = evaluate_official_version("1.9.4", Ok("1.9.10".into()), None, false);
        assert!(!silent.should_show_modal);
        let same = evaluate_official_version("1.9.4", Ok("1.9.4".into()), None, true);
        assert!(same.is_latest && !same.should_show_modal);
        let err = evaluate_official_version("1.9.4", Err("net".into()), None, true);
        assert!(err.latest.is_none() && err.is_error && err.is_latest && !err.should_show_modal);
        assert_eq!(
            pick_official_from_sources(vec![None, Some("1.9.9".into()), Some("1.9.10".into()), Some("1.9.2".into())]),
            Ok("1.9.10".into())
        );
        assert!(pick_official_from_sources(vec![None, None]).is_err());
    }

    #[test]
    fn version_modal_view_states_and_history_filter() {
        let info = json!({
            "version": "1.9.4-b28",
            "desc": "- 新增更新弹窗",
            "history": [
                {"version": "1.9.4-b27", "desc": "old"},
                {"version": "1.9.4-b28", "desc": "same"},
                {"version": "1.9.4-b29", "desc": "newer"}
            ]
        });
        let (v, act) = build_version_modal_view(false, false, "idle", Some(&info), "1.9.4-b27", None, 0, 0);
        assert_eq!(v.title, "🌟 发现新版本 🌟");
        assert!(v.ignore_visible && v.confirm_visible && v.confirm_enabled);
        assert_eq!(v.confirm_label, "更新");
        assert_eq!(v.close_label, "关闭");
        assert_eq!(v.ignore_label, "忽略");
        assert_eq!(act, VersionConfirmAction::Download);
        assert_eq!(v.latest, "1.9.4-b28");
        assert_eq!(v.current, "1.9.4-b27");
        assert_eq!(v.desc, "- 新增更新弹窗");
        assert_eq!(
            v.history,
            vec![
                VersionHistoryItem { version: "1.9.4-b28".into(), desc: "same".into() },
                VersionHistoryItem { version: "1.9.4-b29".into(), desc: "newer".into() },
            ]
        );
        let (v, _) = build_version_modal_view(false, false, "idle", Some(&info), "1.9.4-b27", Some("1.9.4-b28"), 0, 0);
        assert_eq!(v.ignore_label, "取消忽略");
        let (v, act) = build_version_modal_view(false, false, "downloading", Some(&info), "1.9.4-b27", None, 512, 1024);
        assert!(!v.ignore_visible && !v.confirm_enabled);
        assert_eq!(v.close_label, "后台下载");
        assert_eq!(act, VersionConfirmAction::None);
        assert!(v.tip.contains("50.00%"));
        let (v, act) = build_version_modal_view(false, false, "downloaded", Some(&info), "1.9.4-b27", None, 0, 0);
        assert_eq!(v.confirm_label, "安装");
        assert_eq!(v.close_label, "关闭");
        assert_eq!(act, VersionConfirmAction::Install);
        let (v, act) = build_version_modal_view(false, false, "error", Some(&info), "1.9.4-b27", None, 0, 0);
        assert_eq!(v.title, "❌ 下载失败 ❌");
        assert_eq!(v.confirm_label, "重试");
        assert_eq!(act, VersionConfirmAction::Download);
        let (v, act) = build_version_modal_view(false, true, "error", Some(&json!({"version":"0.0.0"})), "1.9.4-b27", None, 0, 0);
        assert_eq!(v.title, "❓ 获取最新版本信息失败 ❓");
        assert_eq!(v.confirm_label, "重试");
        assert_eq!(act, VersionConfirmAction::Recheck);
        let (v, act) = build_version_modal_view(true, false, "idle", Some(&info), "1.9.4-b27", None, 0, 0);
        assert_eq!(v.title, "🎉 当前版本已是最新 🎊");
        assert!(!v.confirm_visible && !v.ignore_visible);
        assert_eq!(act, VersionConfirmAction::Recheck);
        let (v, _) = build_version_modal_view(false, false, "checking", None, "1.9.4-b27", None, 0, 0);
        assert_eq!(v.title, "⏳ 检查更新中 ⏳");
        assert!(!v.confirm_visible && !v.ignore_visible);
    }
}
