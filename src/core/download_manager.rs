//! 对应原 `src/core/downloadManager.ts` 的启动恢复阶段：`initDownloadList` 的列表清洗、
//! 旧 attempt 临时文件清理、稳定 `.part` 续传字节/进度恢复、`run`/`waiting` 状态按
//! `download.autoStartOnLaunch` 转换。活跃下载队列（并发/暂停/重试/Range/目录迁移）由
//! `AppController` + `app_worker` 承担，旧的未接线 `DownloadManager` 原型已移除。
use serde_json::{Map, Value};

use crate::core::download::clear_part_path;
use crate::core::download_fs::{json_number, stable_part_path};
use crate::lang::I18n;
use crate::utils::js::js_truthy;

#[derive(Debug, Clone, Default)]
pub struct RestoreDownloadOutcome {
    /// 输入存在（`list` 为数组）时为清洗后的列表（对应 `downloadActions.setList(restored)`）；
    /// 输入缺失（None，对应 `getData` 返回 undefined）时为 None，表示不改动状态列表。
    pub list: Option<Vec<Value>>,
    /// 是否需要 `save()`（存储时会剥离 statusText）。
    pub changed: bool,
    /// 按 `download.autoStartOnLaunch` 计算的自动开始标志（缺省或非布尔为 true）。
    pub auto_start: bool,
}

fn is_complete(item: &Value) -> bool {
    item.get("isComplate").map(js_truthy).unwrap_or(false)
}

fn set_string(obj: &mut Map<String, Value>, key: &str, value: &str) {
    obj.insert(key.to_string(), Value::String(value.to_string()));
}

fn remove_key(obj: &mut Map<String, Value>, key: &str) {
    obj.remove(key);
}

fn ensure_metadata(item: &mut Map<String, Value>) -> &mut Map<String, Value> {
    let needs_new = !matches!(item.get("metadata"), Some(Value::Object(_)));
    if needs_new {
        item.insert("metadata".to_string(), Value::Object(Map::new()));
    }
    item.get_mut("metadata").unwrap().as_object_mut().unwrap()
}

/// 对应 `initDownloadList` 的恢复阶段。
///
/// * `list`：存储里的 `@download_list`（None 表示存储无数据）。
/// * `auto_start_setting`：设置 `download.autoStartOnLaunch` 原始值。
/// * `i18n`：用于写入 `statusText`（`dl_status_waiting` / `dl_status_paused`）。
/// * `stat_size`：读取文件大小，失败返回 None（对应 RNFS.stat 失败/缺失）。
/// * `unlink`：删除旧 attempt 临时 `.seg` 文件（失败由实现忽略；本函数不关心返回值）。
pub fn restore_download_list(
    list: Option<Vec<Value>>,
    auto_start_setting: Option<&Value>,
    i18n: &I18n,
    mut stat_size: impl FnMut(&str) -> Option<u64>,
    mut unlink: impl FnMut(&str),
) -> RestoreDownloadOutcome {
    let auto_start = match auto_start_setting {
        Some(Value::Bool(b)) => *b,
        _ => true,
    };
    let Some(list) = list else {
        return RestoreDownloadOutcome {
            list: None,
            changed: false,
            auto_start,
        };
    };

    let mut changed = false;
    let mut restored: Vec<Value> = Vec::with_capacity(list.len());
    for original in list {
        let mut item = original.clone();
        let metadata_snapshot = item.get("metadata").cloned();
        let target_file_path = metadata_snapshot
            .as_ref()
            .and_then(|m| m.get("filePath"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let stable_part = if target_file_path.is_empty() {
            String::new()
        } else {
            stable_part_path(&target_file_path)
        };

        // 旧版 attemptId 临时文件不可复用：删掉；稳定 .part 前缀保留供断点续传。
        let recorded_part_path = metadata_snapshot
            .as_ref()
            .and_then(|m| m.get("partPath"))
            .and_then(Value::as_str)
            .filter(|p| !p.is_empty())
            .map(str::to_string);
        if let Some(part_path) = recorded_part_path {
            if part_path != stable_part {
                unlink(&part_path);
                changed = true;
                let cleared = clear_part_path(metadata_snapshot.as_ref().unwrap_or(&Value::Null));
                item["metadata"] = cleared;
            }
        }

        let mut retained_bytes: u64 = 0;
        if !is_complete(&item) && !stable_part.is_empty() {
            retained_bytes = stat_size(&stable_part).unwrap_or(0);
        }
        if retained_bytes > 0 {
            let metadata_obj = metadata_snapshot_now(&item);
            let current_part = metadata_obj
                .as_ref()
                .and_then(|m| m.get("partPath"))
                .and_then(Value::as_str);
            if current_part != Some(stable_part.as_str()) {
                changed = true;
                let obj = ensure_metadata(item.as_object_mut().unwrap());
                obj.insert("partPath".to_string(), Value::String(stable_part.clone()));
            }
            let total = item
                .get("total")
                .and_then(Value::as_f64)
                .filter(|t| *t > 0.0)
                .unwrap_or(0.0);
            let progress = if total > 0.0 {
                (retained_bytes as f64 / total).min(0.99)
            } else {
                0.0
            };
            let same_downloaded = item.get("downloaded").and_then(Value::as_f64) == Some(retained_bytes as f64);
            let same_progress = item
                .get("progress")
                .and_then(Value::as_f64)
                .map(|p| p == progress)
                .unwrap_or(false);
            if !same_downloaded || !same_progress {
                changed = true;
                let obj = item.as_object_mut().unwrap();
                obj.insert("downloaded".to_string(), json_number(retained_bytes as f64));
                obj.insert("progress".to_string(), json_number(progress));
            }
        }

        let status = item
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let complete = is_complete(&item);
        if !complete && status == "run" {
            changed = true;
            let total = item.get("total").and_then(Value::as_f64).unwrap_or(0.0);
            let progress = if retained_bytes > 0 && total > 0.0 {
                (retained_bytes as f64 / total).min(0.99)
            } else {
                0.0
            };
            let (status_key, status_text) = if auto_start {
                ("waiting", i18n.t("dl_status_waiting"))
            } else {
                ("pause", i18n.t("dl_status_paused"))
            };
            let obj = item.as_object_mut().unwrap();
            set_string(obj, "status", status_key);
            set_string(obj, "statusText", &status_text);
            set_string(obj, "statusKey", if auto_start { "dl_status_waiting" } else { "dl_status_paused" });
            remove_key(obj, "statusParams");
            set_string(obj, "speed", "");
            set_string(obj, "error", "");
            remove_key(obj, "errorCode");
            obj.insert("progress".to_string(), json_number(progress));
            obj.insert("downloaded".to_string(), json_number(retained_bytes as f64));
        } else if !auto_start && !complete && status == "waiting" {
            changed = true;
            let obj = item.as_object_mut().unwrap();
            set_string(obj, "status", "pause");
            set_string(obj, "statusText", &i18n.t("dl_status_paused"));
            set_string(obj, "statusKey", "dl_status_paused");
            remove_key(obj, "statusParams");
            set_string(obj, "speed", "");
        }
        restored.push(item);
    }

    RestoreDownloadOutcome {
        list: Some(restored),
        changed,
        auto_start,
    }
}

fn metadata_snapshot_now(item: &Value) -> Option<Map<String, Value>> {
    item.get("metadata").and_then(Value::as_object).cloned()
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::create_i18n;
    use serde_json::json;
    use std::cell::RefCell;

    #[test]
    fn restores_run_task_with_retained_part_and_cleans_old_segment() {
        let i18n = create_i18n("zh_cn");
        let list = vec![json!({
            "id": "t1",
            "isComplate": false,
            "status": "run",
            "statusKey": "dl_status_fetching",
            "statusParams": {"x": 1},
            "downloaded": 1,
            "total": 1000,
            "progress": 0.001,
            "speed": "1 KB/s",
            "error": "old",
            "errorCode": "network",
            "metadata": {
                "filePath": "/d/a.mp3",
                "partPath": "/d/a.mp3.7.seg",
                "fileName": "a.mp3"
            }
        })];
        let unlinked = RefCell::new(Vec::new());
        let outcome = restore_download_list(
            Some(list),
            Some(&json!(true)),
            &i18n,
            |path| {
                assert_eq!(path, "/d/a.mp3.part");
                Some(500)
            },
            |p| unlinked.borrow_mut().push(p.to_string()),
        );
        assert!(outcome.changed);
        assert!(outcome.auto_start);
        assert_eq!(*unlinked.borrow(), vec!["/d/a.mp3.7.seg"]);
        let item = &outcome.list.unwrap()[0];
        assert_eq!(item["status"], "waiting");
        assert_eq!(item["statusKey"], "dl_status_waiting");
        assert_eq!(item["statusText"], i18n.t("dl_status_waiting"));
        assert!(item.get("statusParams").is_none());
        assert!(item.get("errorCode").is_none());
        assert_eq!(item["speed"], "");
        assert_eq!(item["error"], "");
        assert_eq!(item["downloaded"], json!(500));
        assert_eq!(item["progress"], json!(0.5));
        assert_eq!(item["metadata"]["partPath"], "/d/a.mp3.part");
        assert_eq!(item["metadata"]["fileName"], "a.mp3");
    }

    #[test]
    fn auto_start_off_pauses_run_and_waiting_but_skips_completed_and_error() {
        let i18n = create_i18n("en_us");
        let list = vec![
            json!({"id": "wait", "status": "waiting", "isComplate": false, "statusParams": {"a": 1}, "speed": "x", "downloaded": 7, "progress": 0.7}),
            json!({"id": "run", "status": "run", "isComplate": false, "total": 100, "metadata": {"filePath": "/d/r.mp3"}, "downloaded": 99, "progress": 0.99}),
            json!({"id": "done", "status": "run", "isComplate": true, "metadata": {"filePath": "/d/done.mp3", "partPath": "/d/old.seg"}}),
            json!({"id": "err", "status": "error", "isComplate": false, "errorCode": "network", "speed": ""}),
        ];
        let unlinked = RefCell::new(Vec::new());
        let outcome = restore_download_list(
            Some(list),
            Some(&json!(false)),
            &i18n,
            |_| None,
            |p| unlinked.borrow_mut().push(p.to_string()),
        );
        assert!(!outcome.auto_start);
        assert!(outcome.changed);
        assert_eq!(*unlinked.borrow(), vec!["/d/old.seg"]);
        let r = outcome.list.unwrap();
        assert_eq!(r[0]["status"], "pause");
        assert_eq!(r[0]["statusKey"], "dl_status_paused");
        assert_eq!(r[0]["statusText"], i18n.t("dl_status_paused"));
        assert!(r[0].get("statusParams").is_none());
        assert_eq!(r[0]["speed"], "");
        assert_eq!(r[0]["downloaded"], json!(7));
        assert_eq!(r[0]["progress"], json!(0.7));
        // run 无续传前缀：下载字节/进度归零
        assert_eq!(r[1]["status"], "pause");
        assert_eq!(r[1]["downloaded"], json!(0));
        assert_eq!(r[1]["progress"], json!(0));
        assert!(r[1]["metadata"].get("partPath").is_none());
        assert_eq!(r[2]["status"], "run");
        assert_eq!(r[2]["isComplate"], json!(true));
        assert_eq!(r[3]["status"], "error");
        assert_eq!(r[3]["errorCode"], "network");
    }

    #[test]
    fn missing_list_is_untouched_and_retained_progress_capped_at_099() {
        let i18n = create_i18n("zh_cn");
        let outcome = restore_download_list(None, None, &i18n, |_| None, |_| {});
        assert!(outcome.list.is_none());
        assert!(!outcome.changed);
        assert!(outcome.auto_start);

        let list = vec![json!({
            "id": "t",
            "status": "run",
            "isComplate": false,
            "total": 100,
            "metadata": {"filePath": "/a/b.flac"},
            "downloaded": 0,
            "progress": 0
        })];
        let outcome = restore_download_list(Some(list), Some(&json!("not-bool")), &i18n, |_| Some(150), |_| {});
        assert!(outcome.auto_start);
        let item = &outcome.list.unwrap()[0];
        assert_eq!(item["downloaded"], json!(150));
        assert_eq!(item["progress"], json!(0.99));
        assert_eq!(item["metadata"]["partPath"], "/a/b.flac.part");
    }

    #[test]
    fn unchanged_list_reports_not_changed() {
        let i18n = create_i18n("zh_cn");
        let list = vec![json!({
            "id": "done",
            "status": "done",
            "isComplate": true,
            "metadata": {"filePath": "/a/b.mp3", "partPath": "/a/b.mp3.part"},
            "downloaded": 10,
            "progress": 1
        })];
        let outcome = restore_download_list(
            Some(list),
            Some(&json!(true)),
            &i18n,
            |_| Some(10),
            |_| panic!("completed task must not unlink stable part"),
        );
        assert!(!outcome.changed);
        assert_eq!(outcome.list.unwrap()[0]["metadata"]["partPath"], "/a/b.mp3.part");
    }
}
