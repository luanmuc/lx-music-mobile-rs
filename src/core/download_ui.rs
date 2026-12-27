//! 对应原 `src/core/download/downloadUiActions.ts` 与 `downloadStorage.ts` 的可测部分：
//! 列表持久化（落盘剥离 statusText）、清空已完成、活跃任务排序、失败任务写回；平台 toast/播放/文件操作由调用层注入。

use serde_json::Value;

use crate::config::constant::LIST_IDS_DOWNLOAD;
use crate::core::data_store::DataStore;
use crate::core::download::{
    apply_fail_task, clear_completed as clear_completed_list, clear_part_path, move_task as move_task_list,
    strip_status_text, DownloadErrorReason,
};
use crate::lang::I18n;
use crate::store::download::DownloadState;
use crate::utils::js::js_truthy;

fn storage_err(err: crate::plugins::storage::StorageError) -> String {
    err.to_string()
}

/// 对应 `downloadStorage.save()`：剥离 `statusText` 后写入 `@download_list`。
pub fn save_download_list(state: &DownloadState, store: &DataStore) -> Result<(), String> {
    let stripped: Vec<Value> = state.list.iter().map(strip_status_text).collect();
    store.save_download_list(&stripped).map_err(storage_err)
}

/// 对应 `updateItem(item)`：更新状态列表并返回是否命中已有任务（未命中静默忽略）。
pub fn update_item(state: &mut DownloadState, item: Value) {
    state.update_item(item);
}

/// 下载 UI 动作的平台副作用抽象（toast、文件存在性、文件管理器/链接/分享、播放器）。
pub trait DownloadUiPlatform {
    fn toast(&self, message: &str);
    fn is_android(&self) -> bool;
    fn exists_file(&self, path: &str) -> Result<bool, String>;
    fn open_file_in_file_manager(&self, path: &str) -> Result<(), String>;
    fn open_url(&self, url: &str) -> Result<(), String>;
    /// Android 对应 `nativeShareFile(path, title, name)`；其余平台对应 `Share.share({ url: file://path, title })`。
    fn share_file(&self, path: &str, title: &str, name: &str) -> Result<(), String>;
    /// 对应 `playList(LIST_IDS.DOWNLOAD, index)`。
    fn play_list(&self, list_id: &str, index: usize) -> Result<(), String>;
}

fn is_completed_task(task: &Value) -> bool {
    task.get("isComplate").map(js_truthy).unwrap_or(false)
}

fn task_file_path(task: &Value) -> Option<&str> {
    task.get("metadata")
        .and_then(|m| m.get("filePath"))
        .and_then(Value::as_str)
        .filter(|p| !p.is_empty())
}

fn task_music_name(task: &Value) -> String {
    task.get("metadata")
        .and_then(|m| m.get("musicInfo"))
        .and_then(|m| m.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn find_task<'a>(state: &'a DownloadState, task_id: &str) -> Option<&'a Value> {
    state.list.iter().find(|t| t.get("id").and_then(Value::as_str) == Some(task_id))
}

/// 对应 `downloadUiActions.clearCompleted()` 完整动作：清空已完成并落盘后提示。
/// 即使落盘失败仍按原版（未 await save）先给出提示，并返回落盘错误。
pub fn clear_completed_action(
    state: &mut DownloadState,
    store: &DataStore,
    platform: &dyn DownloadUiPlatform,
    i18n: &I18n,
) -> Result<Vec<Value>, String> {
    let result = clear_completed(state, store);
    platform.toast(&i18n.t("toast_cleared_finished"));
    result
}

/// 对应 `downloadUiActions.playDownload(index)`：按已完成任务下标调用播放器播放 `download` 列表。
/// 缺任务或 `metadata.filePath` 为空时静默返回；播放失败 toast `toast_play_failed`。
pub fn play_download(
    state: &DownloadState,
    index: usize,
    platform: &dyn DownloadUiPlatform,
    i18n: &I18n,
) -> bool {
    let completed: Vec<&Value> = state.list.iter().filter(|t| is_completed_task(t)).collect();
    let Some(task) = completed.get(index) else {
        return false;
    };
    if task_file_path(task).is_none() {
        return false;
    }
    match platform.play_list(LIST_IDS_DOWNLOAD, index) {
        Ok(()) => true,
        Err(_) => {
            platform.toast(&i18n.t("toast_play_failed"));
            false
        }
    }
}

fn check_downloaded_file(
    state: &DownloadState,
    task_id: &str,
    platform: &dyn DownloadUiPlatform,
    i18n: &I18n,
    error_key: &str,
) -> Result<String, ()> {
    let Some(task) = find_task(state, task_id) else {
        platform.toast(&i18n.t("toast_file_not_exist"));
        return Err(());
    };
    if !is_completed_task(task) {
        platform.toast(&i18n.t("toast_file_not_exist"));
        return Err(());
    }
    let Some(path) = task_file_path(task) else {
        platform.toast(&i18n.t("toast_file_not_exist"));
        return Err(());
    };
    match platform.exists_file(path) {
        Err(_) => {
            platform.toast(&i18n.t(error_key));
            Err(())
        }
        Ok(false) => {
            platform.toast(&i18n.t("toast_file_deleted"));
            Err(())
        }
        Ok(true) => Ok(path.to_string()),
    }
}

/// 对应 `downloadUiActions.openDownloadedFile(taskId)`。
/// Android 走原生文件管理器定位；其他平台走 `Linking.openURL('file://...')`。
pub fn open_downloaded_file(
    state: &DownloadState,
    task_id: &str,
    platform: &dyn DownloadUiPlatform,
    i18n: &I18n,
) -> bool {
    let path = match check_downloaded_file(state, task_id, platform, i18n, "toast_cannot_open_file") {
        Ok(path) => path,
        Err(()) => return false,
    };
    let result = if platform.is_android() {
        platform.open_file_in_file_manager(&path)
    } else {
        platform.open_url(&format!("file://{path}"))
    };
    match result {
        Ok(()) => true,
        Err(_) => {
            platform.toast(&i18n.t("toast_cannot_open_file"));
            false
        }
    }
}

/// 对应 `downloadUiActions.shareDownloadedFile(taskId)`。
/// Android 传 `dl_share_title` 调原生 FileProvider 分享；其他平台分享 `file://` 链接且标题为歌曲名。
pub fn share_downloaded_file(
    state: &DownloadState,
    task_id: &str,
    platform: &dyn DownloadUiPlatform,
    i18n: &I18n,
) -> bool {
    let path = match check_downloaded_file(state, task_id, platform, i18n, "toast_share_failed") {
        Ok(path) => path,
        Err(()) => return false,
    };
    let name = find_task(state, task_id).map(task_music_name).unwrap_or_default();
    let title = if platform.is_android() {
        i18n.t("dl_share_title")
    } else {
        name.clone()
    };
    match platform.share_file(&path, &title, &name) {
        Ok(()) => true,
        Err(_) => {
            platform.toast(&i18n.t("toast_share_failed"));
            false
        }
    }
}

/// 对应 `downloadUiActions.clearCompleted()`：只清已完成任务、不删除文件，随后落盘。
/// 原版同时 toast `toast_cleared_finished`，由调用方负责提示。
pub fn clear_completed(
    state: &mut DownloadState,
    store: &DataStore,
) -> Result<Vec<Value>, String> {
    let new_list = clear_completed_list(&state.list);
    state.set_list(new_list.clone());
    save_download_list(state, store)?;
    Ok(new_list)
}

/// 对应 `downloadUiActions.moveTask(taskId, direction)`：只在未完成任务段内交换。
/// 返回 `None` 表示任务不存在或已到边界（列表不改变）。
pub fn move_task(
    state: &mut DownloadState,
    store: &DataStore,
    task_id: &str,
    direction: &str,
) -> Result<Option<Vec<Value>>, String> {
    let Some(reordered) = move_task_list(&state.list, task_id, direction) else {
        return Ok(None);
    };
    state.set_list(reordered.clone());
    save_download_list(state, store)?;
    Ok(Some(reordered))
}

/// 对应 `downloadStorage.failTask(task, err, reason)`：
/// 更新为 error 状态、清理 partPath、记录原始错误与原因码并落盘。
/// `status_text` 为当前语言的 `dl_status_error` 文本（i18n 层注入）；返回更新后的任务对象。
pub fn fail_task(
    state: &mut DownloadState,
    store: &DataStore,
    task: &Value,
    err_msg: &str,
    fail_reason: DownloadErrorReason,
    status_text: &str,
) -> Result<Value, String> {
    let task_id = task.get("id").cloned().unwrap_or(Value::Null);
    let current = state
        .list
        .iter()
        .find(|t| t.get("id").cloned().unwrap_or(Value::Null) == task_id)
        .cloned()
        .unwrap_or_else(|| task.clone());
    let updated = apply_fail_task(task, &current, err_msg, fail_reason, status_text);
    state.update_item(updated.clone());
    save_download_list(state, store)?;
    Ok(updated)
}

/// 提取失败提示所需的信息（原版 `failTask` 末尾 toast 的 `{status, reason, detail}` 参数）。
pub fn fail_task_toast_params(
    err_msg: &str,
    fail_reason: DownloadErrorReason,
) -> (String, serde_json::Value) {
    if err_msg.is_empty() {
        (
            "dl_error_status".to_string(),
            serde_json::json!({
                "status": "dl_status_error",
                "reason": fail_reason.i18n_key(),
            }),
        )
    } else {
        (
            "dl_error_status_detail".to_string(),
            serde_json::json!({
                "status": "dl_status_error",
                "reason": fail_reason.i18n_key(),
                "detail": err_msg,
            }),
        )
    }
}

/// 保存任务前清除 `metadata.partPath` 的辅助（供运行时复用）。
pub fn metadata_without_part_path(metadata: &Value) -> Value {
    clear_part_path(metadata)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::storage::{MemoryStorage, Storage};
    use serde_json::json;

    fn store() -> DataStore {
        DataStore::new(Storage::new(MemoryStorage::new()))
    }

    #[test]
    fn clear_completed_and_move_task_persist_without_status_text() {
        let store = store();
        let mut state = DownloadState::new();
        state.set_list(vec![
            json!({"id": "done1", "isComplate": true, "statusText": "已完成"}),
            json!({"id": "a", "isComplate": false, "statusText": "等待中"}),
            json!({"id": "b", "isComplate": false}),
            json!({"id": "done2", "isComplate": true}),
        ]);
        let moved = move_task(&mut state, &store, "b", "up").unwrap().unwrap();
        let ids: Vec<&str> = moved.iter().map(|t| t["id"].as_str().unwrap()).collect();
        assert_eq!(ids, vec!["done1", "b", "a", "done2"]);
        assert!(move_task(&mut state, &store, "b", "up").unwrap().is_none());
        // 落盘剥离 statusText。
        let saved = store.get_download_list();
        assert_eq!(saved.len(), 4);
        assert!(saved[0].get("statusText").is_none());
        assert!(saved[2].get("statusText").is_none());

        let remaining = clear_completed(&mut state, &store).unwrap();
        assert_eq!(remaining.len(), 2);
        let saved = store.get_download_list();
        assert_eq!(saved.len(), 2);
        assert!(saved.iter().all(|t| t["isComplate"] == false));
    }

    #[test]
    fn fail_task_updates_matching_item_clears_part_path_and_returns_toast_params() {
        let store = store();
        let mut state = DownloadState::new();
        state.set_list(vec![
            json!({
                "id": "a",
                "status": "run",
                "progress": 0.5,
                "metadata": {"partPath": "/tmp/a.part", "filePath": "/a.mp3"},
            }),
            json!({"id": "b", "status": "waiting"}),
        ]);
        let task = json!({"id": "a"});
        let updated = fail_task(
            &mut state,
            &store,
            &task,
            "HTTP 404 not found",
            DownloadErrorReason::NoSource,
            "下载失败",
        )
        .unwrap();
        assert_eq!(updated["status"], "error");
        assert_eq!(updated["statusKey"], "dl_status_error");
        assert_eq!(updated["error"], "HTTP 404 not found");
        assert_eq!(updated["errorCode"], "noSource");
        assert_eq!(updated["speed"], "");
        assert!(updated["metadata"].get("partPath").is_none());
        assert_eq!(updated["metadata"]["filePath"], "/a.mp3");
        assert_eq!(state.list[0]["status"], "error");
        assert_eq!(state.list[1]["status"], "waiting");

        let saved = store.get_download_list();
        assert_eq!(saved[0]["status"], "error");
        assert!(saved[0].get("statusText").is_none());
        assert!(saved[0]["metadata"].get("partPath").is_none());

        let (key, params) = fail_task_toast_params("", DownloadErrorReason::NoSpace);
        assert_eq!(key, "dl_error_status");
        assert_eq!(params["reason"], "dl_fail_noSpace");
        let (key, params) = fail_task_toast_params("HTTP 404", DownloadErrorReason::NoSource);
        assert_eq!(key, "dl_error_status_detail");
        assert_eq!(params["detail"], "HTTP 404");
    }

    use crate::lang::create_i18n;
    use std::cell::RefCell;

    struct FakeUiPlatform {
        android: bool,
        exists: RefCell<Result<bool, String>>,
        play_result: RefCell<Result<(), String>>,
        open_result: RefCell<Result<(), String>>,
        share_result: RefCell<Result<(), String>>,
        toasts: RefCell<Vec<String>>,
        play_calls: RefCell<Vec<(String, usize)>>,
        open_calls: RefCell<Vec<String>>,
        url_calls: RefCell<Vec<String>>,
        share_calls: RefCell<Vec<(String, String, String)>>,
    }

    impl FakeUiPlatform {
        fn new(android: bool) -> Self {
            Self {
                android,
                exists: RefCell::new(Ok(true)),
                play_result: RefCell::new(Ok(())),
                open_result: RefCell::new(Ok(())),
                share_result: RefCell::new(Ok(())),
                toasts: RefCell::new(Vec::new()),
                play_calls: RefCell::new(Vec::new()),
                open_calls: RefCell::new(Vec::new()),
                url_calls: RefCell::new(Vec::new()),
                share_calls: RefCell::new(Vec::new()),
            }
        }
    }

    impl DownloadUiPlatform for FakeUiPlatform {
        fn toast(&self, message: &str) {
            self.toasts.borrow_mut().push(message.to_string());
        }
        fn is_android(&self) -> bool {
            self.android
        }
        fn exists_file(&self, _path: &str) -> Result<bool, String> {
            self.exists.borrow().clone()
        }
        fn open_file_in_file_manager(&self, path: &str) -> Result<(), String> {
            self.open_calls.borrow_mut().push(path.to_string());
            self.open_result.borrow().clone()
        }
        fn open_url(&self, url: &str) -> Result<(), String> {
            self.url_calls.borrow_mut().push(url.to_string());
            self.open_result.borrow().clone()
        }
        fn share_file(&self, path: &str, title: &str, name: &str) -> Result<(), String> {
            self.share_calls.borrow_mut().push((
                path.to_string(),
                title.to_string(),
                name.to_string(),
            ));
            self.share_result.borrow().clone()
        }
        fn play_list(&self, list_id: &str, index: usize) -> Result<(), String> {
            self.play_calls.borrow_mut().push((list_id.to_string(), index));
            self.play_result.borrow().clone()
        }
    }

    fn ui_state() -> DownloadState {
        let mut state = DownloadState::new();
        state.set_list(vec![
            json!({
                "id": "done1",
                "isComplate": true,
                "statusText": "已完成",
                "metadata": {"filePath": "/music/a.mp3", "musicInfo": {"name": "晴天"}}
            }),
            json!({"id": "waiting", "isComplate": false}),
            json!({
                "id": "done-nopath",
                "isComplate": true,
                "metadata": {"filePath": "", "musicInfo": {"name": "无路径"}}
            }),
            json!({
                "id": "done2",
                "isComplate": true,
                "metadata": {"filePath": "/music/b.flac", "musicInfo": {"name": "七里香"}}
            }),
        ]);
        state
    }

    #[test]
    fn clear_completed_action_persists_and_toasts() {
        let store = store();
        let mut state = ui_state();
        let platform = FakeUiPlatform::new(true);
        let zh = create_i18n("zh_cn");
        let remaining = clear_completed_action(&mut state, &store, &platform, &zh).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0]["id"], json!("waiting"));
        assert_eq!(store.get_download_list().len(), 1);
        assert!(store.get_download_list().iter().all(|t| t.get("statusText").is_none()));
        assert_eq!(*platform.toasts.borrow(), vec![zh.t("toast_cleared_finished")]);
    }

    #[test]
    fn play_download_indexes_completed_tasks_and_handles_missing_path_or_failure() {
        let state = ui_state();
        let platform = FakeUiPlatform::new(true);
        let zh = create_i18n("zh_cn");
        assert!(play_download(&state, 0, &platform, &zh));
        assert_eq!(*platform.play_calls.borrow(), vec![("download".to_string(), 0)]);
        // 已完成下标 1 是空 filePath，不应调用 playList 也不 toast
        assert!(!play_download(&state, 1, &platform, &zh));
        assert_eq!(platform.play_calls.borrow().len(), 1);
        assert!(platform.toasts.borrow().is_empty());
        // 下标越界静默返回
        assert!(!play_download(&state, 9, &platform, &zh));
        // 已完成下标 2 对应 done2
        assert!(play_download(&state, 2, &platform, &zh));
        assert_eq!(platform.play_calls.borrow()[1], ("download".to_string(), 2));
        // 播放失败 toast
        *platform.play_result.borrow_mut() = Err("boom".into());
        assert!(!play_download(&state, 0, &platform, &zh));
        assert_eq!(*platform.toasts.borrow(), vec![zh.t("toast_play_failed")]);
    }

    #[test]
    fn open_downloaded_file_checks_task_path_exists_and_platform_branch() {
        let state = ui_state();
        let zh = create_i18n("zh_cn");
        let android = FakeUiPlatform::new(true);
        assert!(!open_downloaded_file(&state, "missing", &android, &zh));
        assert!(!open_downloaded_file(&state, "waiting", &android, &zh));
        assert!(!open_downloaded_file(&state, "done-nopath", &android, &zh));
        assert_eq!(android.toasts.borrow().len(), 3);
        assert!(android.toasts.borrow().iter().all(|m| *m == zh.t("toast_file_not_exist")));

        *android.exists.borrow_mut() = Ok(false);
        assert!(!open_downloaded_file(&state, "done1", &android, &zh));
        assert_eq!(android.toasts.borrow().last().unwrap(), &zh.t("toast_file_deleted"));
        assert!(android.open_calls.borrow().is_empty());

        *android.exists.borrow_mut() = Err("EIO".into());
        assert!(!open_downloaded_file(&state, "done1", &android, &zh));
        assert_eq!(android.toasts.borrow().last().unwrap(), &zh.t("toast_cannot_open_file"));

        *android.exists.borrow_mut() = Ok(true);
        assert!(open_downloaded_file(&state, "done1", &android, &zh));
        assert_eq!(*android.open_calls.borrow(), vec!["/music/a.mp3".to_string()]);
        assert!(android.url_calls.borrow().is_empty());

        *android.open_result.borrow_mut() = Err("no activity".into());
        assert!(!open_downloaded_file(&state, "done1", &android, &zh));
        assert_eq!(android.toasts.borrow().last().unwrap(), &zh.t("toast_cannot_open_file"));

        let ios = FakeUiPlatform::new(false);
        assert!(open_downloaded_file(&state, "done2", &ios, &zh));
        assert_eq!(*ios.url_calls.borrow(), vec!["file:///music/b.flac".to_string()]);
        assert!(ios.open_calls.borrow().is_empty());
    }

    #[test]
    fn share_downloaded_file_uses_platform_title_and_handles_failures() {
        let state = ui_state();
        let zh = create_i18n("zh_cn");
        let android = FakeUiPlatform::new(true);
        assert!(share_downloaded_file(&state, "done1", &android, &zh));
        assert_eq!(
            *android.share_calls.borrow(),
            vec![(
                "/music/a.mp3".to_string(),
                zh.t("dl_share_title"),
                "晴天".to_string()
            )]
        );

        let ios = FakeUiPlatform::new(false);
        assert!(share_downloaded_file(&state, "done2", &ios, &zh));
        assert_eq!(
            *ios.share_calls.borrow(),
            vec![(
                "/music/b.flac".to_string(),
                "七里香".to_string(),
                "七里香".to_string()
            )]
        );

        *ios.exists.borrow_mut() = Ok(false);
        assert!(!share_downloaded_file(&state, "done2", &ios, &zh));
        assert_eq!(ios.toasts.borrow().last().unwrap(), &zh.t("toast_file_deleted"));
        *ios.exists.borrow_mut() = Err("EIO".into());
        assert!(!share_downloaded_file(&state, "done2", &ios, &zh));
        assert_eq!(ios.toasts.borrow().last().unwrap(), &zh.t("toast_share_failed"));
        *ios.exists.borrow_mut() = Ok(true);
        *ios.share_result.borrow_mut() = Err("cancel".into());
        assert!(!share_downloaded_file(&state, "done2", &ios, &zh));
        assert_eq!(ios.toasts.borrow().last().unwrap(), &zh.t("toast_share_failed"));
        assert!(!share_downloaded_file(&state, "waiting", &ios, &zh));
        assert_eq!(ios.toasts.borrow().last().unwrap(), &zh.t("toast_file_not_exist"));
    }
}
