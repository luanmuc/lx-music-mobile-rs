//! 对应原 `src/core/download/downloadErrors.ts` / `downloadStorage.ts` / `downloadUiActions.ts`
//! 的纯逻辑部分（列表操作、失败原因分类、落盘前字段清理）。文件操作与 toast 由运行时注入。

use serde_json::{Map, Value};

use crate::utils::js::js_truthy;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadErrorReason {
    Network,
    Cellular,
    NoSource,
    NoWrite,
    NoSpace,
    License,
    Unknown,
}

impl DownloadErrorReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Network => "network",
            Self::Cellular => "cellular",
            Self::NoSource => "noSource",
            Self::NoWrite => "noWrite",
            Self::NoSpace => "noSpace",
            Self::License => "license",
            Self::Unknown => "unknown",
        }
    }

    pub fn i18n_key(self) -> &'static str {
        match self {
            Self::Network => "dl_fail_network",
            Self::Cellular => "dl_fail_cellular",
            Self::NoSource => "dl_fail_noSource",
            Self::NoWrite => "dl_fail_noWrite",
            Self::NoSpace => "dl_fail_noSpace",
            Self::License => "dl_fail_license",
            Self::Unknown => "dl_fail_unknown",
        }
    }
}

fn contains_i(haystack: &str, needle: &str) -> bool {
    haystack.to_lowercase().contains(&needle.to_lowercase())
}

fn regex_like_match_err(pattern_kind: &str, combined: &str) -> bool {
    match pattern_kind {
        "permission" => {
            contains_i(combined, "EACCES")
                || contains_i(combined, "EPERM")
                || contains_i(combined, "EROFS")
                || contains_i(combined, "Permission denied")
                || contains_i(combined, "Operation not permitted")
        }
        "noSpace" => contains_i(combined, "No space left on device"),
        "http4xx" => {
            // /HTTP 4\d\d/
            let bytes = combined.as_bytes();
            for i in 0..bytes.len().saturating_sub(6) {
                if &bytes[i..i + 4] == b"HTTP" && combined.as_bytes().get(i + 4) == Some(&b' ') {
                    let d1 = bytes.get(i + 5).copied().unwrap_or(0);
                    let d2 = bytes.get(i + 6).copied().unwrap_or(0);
                    if d1 == b'4' && d2.is_ascii_digit() {
                        return true;
                    }
                }
            }
            false
        }
        "httpAny" => {
            let bytes = combined.as_bytes();
            for i in 0..bytes.len().saturating_sub(6) {
                if &bytes[i..i + 4] == b"HTTP" && bytes.get(i + 4) == Some(&b' ') {
                    let d1 = bytes.get(i + 5).copied().unwrap_or(0);
                    let d2 = bytes.get(i + 6).copied().unwrap_or(0);
                    if d1.is_ascii_digit() && d2.is_ascii_digit() {
                        return true;
                    }
                }
            }
            false
        }
        _ => false,
    }
}

const NETWORK_CODES: [&str; 9] = [
    "NETWORK",
    "ENOTFOUND",
    "ETIMEDOUT",
    "EAI_AGAIN",
    "ECONNREFUSED",
    "ECONNRESET",
    "ENETUNREACH",
    "EHOSTUNREACH",
    "EPIPE",
];

/// 对应 `classifyDownloadFailure(errorMsg, errCode)`，按原版优先级判定原因。
pub fn classify_download_failure(error_msg: &str, err_code: &str) -> DownloadErrorReason {
    if err_code == "LICENSE" {
        return DownloadErrorReason::License;
    }
    let combined = format!("{err_code} {error_msg}");
    let is_permission = err_code == "PERMISSION" || regex_like_match_err("permission", &combined);
    if is_permission || err_code == "SAVE_FAILED" {
        return DownloadErrorReason::NoWrite;
    }
    let is_no_space = err_code == "NO_SPACE"
        || err_code == "ENOSPC"
        || regex_like_match_err("noSpace", error_msg);
    if is_no_space {
        return DownloadErrorReason::NoSpace;
    }
    if err_code == "NO_SOURCE"
        || err_code == "NO_URL"
        || regex_like_match_err("http4xx", error_msg)
    {
        return DownloadErrorReason::NoSource;
    }
    if NETWORK_CODES.contains(&err_code)
        || contains_i(&combined, "ERR_NETWORK")
        || contains_i(&combined, "Network request failed")
        || regex_like_match_err("httpAny", error_msg)
        || error_msg.contains("URL获取超时")
    {
        return DownloadErrorReason::Network;
    }
    DownloadErrorReason::Unknown
}

/// 落盘前剥离旧版 `statusText`，避免切换语言后旧中文残留。
pub fn strip_status_text(item: &Value) -> Value {
    let mut copy = item.clone();
    if let Some(obj) = copy.as_object_mut() {
        obj.remove("statusText");
    }
    copy
}

/// 清除下载续传临时路径（`metadata.partPath` 为空/缺失时原样返回）。
pub fn clear_part_path(metadata: &Value) -> Value {
    let has_part_path = metadata
        .as_object()
        .and_then(|o| o.get("partPath"))
        .map(js_truthy)
        .unwrap_or(false);
    if !has_part_path {
        return metadata.clone();
    }
    let mut copy = metadata.clone();
    if let Some(obj) = copy.as_object_mut() {
        obj.remove("partPath");
    }
    copy
}

fn is_complete(task: &Value) -> bool {
    task.as_object()
        .and_then(|o| o.get("isComplate"))
        .map(js_truthy)
        .unwrap_or(false)
}

/// 清空所有已完成任务（只清列表、不删文件）。
pub fn clear_completed(list: &[Value]) -> Vec<Value> {
    list.iter().filter(|t| !is_complete(t)).cloned().collect()
}

/// 在未完成活跃任务段内交换相邻任务，已完成任务位置不变。
/// 返回 None 表示任务不存在或已到边界（调用方保持原列表）。
pub fn move_task(list: &[Value], task_id: &str, direction: &str) -> Option<Vec<Value>> {
    let mut active: Vec<Value> = list.iter().filter(|t| !is_complete(t)).cloned().collect();
    let active_index = active
        .iter()
        .position(|t| t.as_object().and_then(|o| o.get("id")).and_then(Value::as_str) == Some(task_id))?;
    let target_index = if direction == "up" {
        active_index.checked_sub(1)?
    } else {
        active_index + 1
    };
    if target_index >= active.len() {
        return None;
    }
    active.swap(active_index, target_index);
    let mut cursor = 0usize;
    let reordered: Vec<Value> = list
        .iter()
        .map(|t| {
            if is_complete(t) {
                t.clone()
            } else {
                let item = active[cursor].clone();
                cursor += 1;
                item
            }
        })
        .collect();
    Some(reordered)
}

/// 对应 `failTask` 的纯数据变更：返回更新后的任务对象（errorCode 存 reason 字符串）。
pub fn apply_fail_task(
    task: &Value,
    current: &Value,
    err_msg: &str,
    fail_reason: DownloadErrorReason,
    status_error_text: &str,
) -> Value {
    let mut base = current
        .as_object()
        .cloned()
        .or_else(|| task.as_object().cloned())
        .unwrap_or_default();
    base.insert("status".to_string(), Value::String("error".to_string()));
    base.insert("statusText".to_string(), Value::String(status_error_text.to_string()));
    base.insert("statusKey".to_string(), Value::String("dl_status_error".to_string()));
    base.remove("statusParams");
    base.insert("error".to_string(), Value::String(err_msg.to_string()));
    base.insert(
        "errorCode".to_string(),
        Value::String(fail_reason.as_str().to_string()),
    );
    base.insert("speed".to_string(), Value::String(String::new()));
    let metadata = base.get("metadata").cloned().unwrap_or(Value::Object(Map::new()));
    base.insert("metadata".to_string(), clear_part_path(&metadata));
    Value::Object(base)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn classifies_download_failures_in_priority_order() {
        assert_eq!(classify_download_failure("", "LICENSE"), DownloadErrorReason::License);
        assert_eq!(classify_download_failure("EACCES denied", "X"), DownloadErrorReason::NoWrite);
        assert_eq!(classify_download_failure("", "SAVE_FAILED"), DownloadErrorReason::NoWrite);
        assert_eq!(classify_download_failure("No space left on device", ""), DownloadErrorReason::NoSpace);
        assert_eq!(classify_download_failure("HTTP 404 not found", ""), DownloadErrorReason::NoSource);
        assert_eq!(classify_download_failure("", "NO_URL"), DownloadErrorReason::NoSource);
        assert_eq!(classify_download_failure("HTTP 500", "X"), DownloadErrorReason::Network);
        assert_eq!(classify_download_failure("URL获取超时", ""), DownloadErrorReason::Network);
        assert_eq!(classify_download_failure("ERR_NETWORK down", "X"), DownloadErrorReason::Network);
        assert_eq!(classify_download_failure("weird", "WHAT"), DownloadErrorReason::Unknown);
        assert_eq!(DownloadErrorReason::NoSpace.i18n_key(), "dl_fail_noSpace");
    }

    #[test]
    fn storage_helpers_and_task_mutations() {
        let stripped = strip_status_text(&json!({"id": "1", "statusText": "失败"}));
        assert!(stripped.get("statusText").is_none());
        let meta = json!({"partPath": "/tmp/a.part", "filePath": "/a"});
        assert!(clear_part_path(&meta).get("partPath").is_none());
        assert_eq!(clear_part_path(&json!({"partPath": "", "x": 1})), json!({"partPath": "", "x": 1}));

        let list = vec![
            json!({"id": "done", "isComplate": true}),
            json!({"id": "a"}),
            json!({"id": "b"}),
            json!({"id": "c"}),
        ];
        assert_eq!(clear_completed(&list).len(), 3);
        assert!(move_task(&list, "a", "up").is_none());
        assert!(move_task(&list, "c", "down").is_none());
        let moved = move_task(&list, "b", "up").unwrap();
        let ids: Vec<&str> = moved.iter().map(|t| t["id"].as_str().unwrap()).collect();
        assert_eq!(ids, vec!["done", "b", "a", "c"]);

        let updated = apply_fail_task(
            &json!({"id": "a"}),
            &json!({"id": "a", "status": "downloading", "metadata": {"partPath": "/x.part"}}),
            "HTTP 403",
            DownloadErrorReason::NoSource,
            "失败",
        );
        assert_eq!(updated["status"], json!("error"));
        assert_eq!(updated["errorCode"], json!("noSource"));
        assert_eq!(updated["statusKey"], json!("dl_status_error"));
        assert!(updated["metadata"].get("partPath").is_none());
        assert!(updated.get("statusParams").is_none());
    }
}