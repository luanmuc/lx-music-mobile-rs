//! 对应原 `src/core/init/userApi/index.ts` 的启动阶段自动导入/覆盖/清理/授权门禁编排。
//! 运行时桥接（事件、脚本 HTTP 请求、健康恢复、UI 弹窗）在独立的运行时服务中处理。

use serde_json::{json, Value};

use crate::config::constant::STORAGE_DATA_PREFIX;
use crate::config::default_setting::default_setting;
use crate::core::builtin_source::{
    decide_builtin_source_import, decide_pending_builtin_switch, parse_source_version,
    resolve_builtin_target, BuiltinSourceImportDecision, BuiltinTargetSource,
    PendingBuiltinSwitchAction, BUILTIN_SOURCE_NAME, BUILTIN_SOURCE_STORAGE_KEYS,
};
use crate::core::data_store::DataStore;
use crate::core::user_api::{
    import_user_api, overwrite_user_api, remove_user_api, UserApiStore,
};

#[derive(Debug, Clone, PartialEq)]
pub struct UserApiInitOutcome {
    pub skipped_unauthorized: bool,
    pub pending_action: PendingBuiltinSwitchAction,
    pub import_decision: Option<BuiltinSourceImportDecision>,
    pub imported: bool,
    pub warning: Option<String>,
}

fn js_truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|x| x != 0.0 && !x.is_nan()).unwrap_or(false),
        Value::String(s) => !s.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

fn get_bool(data: &DataStore, key: &str) -> bool {
    data.storage
        .get_data_raw(key)
        .map(|v| js_truthy(&v))
        .unwrap_or(false)
}

fn get_string(data: &DataStore, key: &str) -> String {
    data.storage
        .get_data_raw(key)
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

fn active_source_id(setting: &Value) -> String {
    setting
        .as_object()
        .and_then(|o| o.get("common.apiSource"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn persist_active_source(data: &DataStore, api_id: &str, warning: &mut Option<String>) {
    let Some(mut stored) = data.storage.get_data_raw(STORAGE_DATA_PREFIX.setting) else {
        return;
    };
    if !js_truthy(&stored) {
        return;
    }
    if let Some(obj) = stored.as_object_mut() {
        obj.insert("common.apiSource".to_string(), Value::String(api_id.to_string()));
        if let Err(err) = data.storage.save_data(STORAGE_DATA_PREFIX.setting, &stored) {
            *warning = Some(format!("持久化 apiSource 失败: {err}"));
        }
    }
}

fn default_setting_with_source(api_source: &str) -> Value {
    let mut obj = default_setting();
    obj.insert("common.apiSource".to_string(), Value::String(api_source.to_string()));
    Value::Object(obj)
}

/// 执行原 `core/init/userApi/index.ts` 启动编排（不含脚本运行时加载）。
///
/// - `setting` 为扁平键的 AppSetting（读写 `common.apiSource`）。
/// - `builtin_script` 对应 Android asset `builtin_source.js`；`None` 代表读取失败/不存在。
/// - `is_unlocked` 对应离线授权门禁 `isUnlocked()`。
pub fn init_user_apis(
    data: &DataStore,
    store: &mut UserApiStore,
    setting: &mut Value,
    builtin_script: Option<&str>,
    current_app_version: &str,
    is_unlocked: bool,
    now_ms: i64,
    locale_string: &str,
    random_3: &str,
) -> UserApiInitOutcome {
    let mut outcome = UserApiInitOutcome {
        skipped_unauthorized: false,
        pending_action: PendingBuiltinSwitchAction::None,
        import_decision: None,
        imported: false,
        warning: None,
    };

    if !is_unlocked {
        store.set_list(Vec::new());
        outcome.skipped_unauthorized = true;
        return outcome;
    }

    let mut user_api_list = data.get_user_api_list();
    let mut has_imported_builtin = get_bool(data, BUILTIN_SOURCE_STORAGE_KEYS.has_imported);
    let mut imported_version = get_string(data, BUILTIN_SOURCE_STORAGE_KEYS.imported_version);
    let mut stored_builtin_id = get_string(data, BUILTIN_SOURCE_STORAGE_KEYS.source_id);
    let stored_app_version = get_string(data, BUILTIN_SOURCE_STORAGE_KEYS.app_version);

    let pending_source_id = get_string(data, BUILTIN_SOURCE_STORAGE_KEYS.pending_source_id);
    if !pending_source_id.is_empty() {
        let active_id = active_source_id(setting);
        let mut pending_version = String::new();
        if active_id == pending_source_id {
            pending_version = parse_source_version(&data.get_user_api_script(&pending_source_id));
        }
        let source_ids: Vec<String> = user_api_list
            .iter()
            .filter_map(|api| api.get("id").and_then(Value::as_str).map(str::to_string))
            .collect();
        let decision = decide_pending_builtin_switch(
            &pending_source_id,
            &source_ids,
            &active_id,
            &pending_version,
        );
        outcome.pending_action = decision.action;
        match decision.action {
            PendingBuiltinSwitchAction::PromoteActive => {
                let previous_builtin_id = stored_builtin_id.clone();
                stored_builtin_id = pending_source_id.clone();
                imported_version = decision.promote_version.clone();
                has_imported_builtin = true;
                let _ = data.storage.save_data(
                    BUILTIN_SOURCE_STORAGE_KEYS.source_id,
                    &json!(pending_source_id),
                );
                let _ = data
                    .storage
                    .save_data(BUILTIN_SOURCE_STORAGE_KEYS.has_imported, &json!(true));
                let _ = data.storage.save_data(
                    BUILTIN_SOURCE_STORAGE_KEYS.imported_version,
                    &json!(decision.promote_version),
                );
                let _ = data
                    .storage
                    .remove_data(BUILTIN_SOURCE_STORAGE_KEYS.pending_source_id);
                if !previous_builtin_id.is_empty() && previous_builtin_id != pending_source_id {
                    if let Some(idx) = user_api_list.iter().position(|api| {
                        api.get("id").and_then(Value::as_str) == Some(previous_builtin_id.as_str())
                    }) {
                        remove_user_api(data, store, std::slice::from_ref(&previous_builtin_id));
                        user_api_list.remove(idx);
                    }
                }
            }
            PendingBuiltinSwitchAction::ClearStale => {
                let _ = data
                    .storage
                    .remove_data(BUILTIN_SOURCE_STORAGE_KEYS.pending_source_id);
            }
            PendingBuiltinSwitchAction::BlockImport | PendingBuiltinSwitchAction::None => {}
        }
    }

    let active_id = active_source_id(setting);
    let target_sources: Vec<BuiltinTargetSource> = user_api_list
        .iter()
        .map(|api| BuiltinTargetSource {
            id: api.get("id").and_then(Value::as_str).unwrap_or("").to_string(),
            name: api.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
        })
        .collect();
    let builtin_target =
        resolve_builtin_target(&stored_builtin_id, &active_id, &target_sources, BUILTIN_SOURCE_NAME);
    let builtin_api = if builtin_target.target_id.is_empty() {
        None
    } else {
        user_api_list
            .iter()
            .find(|api| api.get("id").and_then(Value::as_str) == Some(builtin_target.target_id.as_str()))
            .cloned()
    };
    let builtin_ver = builtin_script.map(parse_source_version).unwrap_or_default();

    let import_decision = decide_builtin_source_import(
        builtin_api.is_some(),
        has_imported_builtin,
        &builtin_ver,
        &imported_version,
        current_app_version,
        &stored_app_version,
    );
    outcome.import_decision = Some(import_decision.clone());

    if import_decision.should_import {
        if let Some(script) = builtin_script {
            // 原版判断 `script.length > 1000` 为 JS UTF-16 长度
            if !script.is_empty() && script.encode_utf16().count() > 1000 {
                let result: Result<(), String> = (|| {
                    let new_api = if let Some(builtin_api) = builtin_api.as_ref() {
                        let id = builtin_api.get("id").and_then(Value::as_str).unwrap_or("");
                        let new_api = overwrite_user_api(data, store, id, script)
                            .map_err(|e| e.to_string())?;
                        if let Some(idx) = user_api_list.iter().position(|api| {
                            api.get("id").and_then(Value::as_str) == Some(id)
                        }) {
                            user_api_list[idx] = new_api.clone();
                        }
                        new_api
                    } else {
                        import_user_api(
                            data,
                            store,
                            script,
                            now_ms,
                            locale_string,
                            random_3,
                        )
                        .map_err(|e| e.to_string())?
                    };
                    let new_id = new_api.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                    if !user_api_list
                        .iter()
                        .any(|api| api.get("id").and_then(Value::as_str) == Some(new_id.as_str()))
                    {
                        user_api_list.push(new_api.clone());
                        let cur_source = active_source_id(setting);
                        let using_old_builtin = cur_source.is_empty()
                            || builtin_api
                                .as_ref()
                                .and_then(|api| api.get("id"))
                                .and_then(Value::as_str)
                                == Some(cur_source.as_str());
                        if using_old_builtin {
                            if let Some(obj) = setting.as_object_mut() {
                                obj.insert(
                                    "common.apiSource".to_string(),
                                    Value::String(new_id.clone()),
                                );
                            }
                            let mut warning = None;
                            persist_active_source(data, &new_id, &mut warning);
                            if warning.is_some() {
                                return Err(warning.unwrap());
                            }
                        }
                    }
                    let verified_builtin_version = if !builtin_ver.is_empty() {
                        builtin_ver.clone()
                    } else {
                        parse_source_version(script)
                    };
                    let _ = data.storage.save_data(
                        BUILTIN_SOURCE_STORAGE_KEYS.source_id,
                        &json!(new_id),
                    );
                    let _ = data
                        .storage
                        .save_data(BUILTIN_SOURCE_STORAGE_KEYS.has_imported, &json!(true));
                    if !verified_builtin_version.is_empty() {
                        let _ = data.storage.save_data(
                            BUILTIN_SOURCE_STORAGE_KEYS.imported_version,
                            &json!(verified_builtin_version),
                        );
                    }
                    if !current_app_version.is_empty() {
                        let _ = data.storage.save_data(
                            BUILTIN_SOURCE_STORAGE_KEYS.app_version,
                            &json!(current_app_version),
                        );
                    }
                    Ok(())
                })();
                match result {
                    Ok(()) => outcome.imported = true,
                    Err(err) => outcome.warning = Some(format!("加载内置源失败: {err}")),
                }
            }
        }
    }

    store.set_list(user_api_list);
    outcome
}

/// 便于调用方在首次启动前构造一份带默认值的扁平设置对象。
pub fn new_flat_setting(api_source: &str) -> Value {
    default_setting_with_source(api_source)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::storage::{MemoryStorage, Storage};
    use serde_json::json;

    fn builtin_script(version: &str) -> String {
        let header = format!(
            "/**\n * @name 豆包定制[聚合音源]\n * @description 测试源\n * @author luanmuc\n * @homepage https://example.com\n * @version {version}\n */\n"
        );
        let padding = "// padding\n".repeat(120);
        format!("{header}const x = 1;\n{padding}const y = 2;")
    }

    fn data_with_storage() -> DataStore {
        DataStore::new(Storage::new(MemoryStorage::new()))
    }

    #[test]
    fn unauthorized_skips_all_sources() {
        let data = data_with_storage();
        let mut store = UserApiStore::new();
        store.set_list(data.get_user_api_list());
        let mut setting = new_flat_setting("");
        let outcome = init_user_apis(
            &data,
            &mut store,
            &mut setting,
            Some(&builtin_script("8.0.0")),
            "1.9.4-b24",
            false,
            1000,
            "loc",
            "123",
        );
        assert!(outcome.skipped_unauthorized);
        assert!(store.list.is_empty());
        assert!(data.get_user_api_list().is_empty());
    }

    #[test]
    fn first_install_imports_builtin_and_switches_empty_source() {
        let data = data_with_storage();
        let mut store = UserApiStore::new();
        let mut setting = new_flat_setting("");
        let script = builtin_script("9.0.0");
        let outcome = init_user_apis(
            &data,
            &mut store,
            &mut setting,
            Some(&script),
            "1.9.4-b24",
            true,
            5000,
            "2026/12/27 10:00:00",
            "777",
        );
        assert!(!outcome.skipped_unauthorized);
        assert!(outcome.imported);
        assert_eq!(store.list.len(), 1);
        assert_eq!(store.list[0]["name"], json!("豆包定制[聚合音源]"));
        let new_id = store.list[0]["id"].as_str().unwrap().to_string();
        assert_eq!(setting["common.apiSource"], json!(new_id));
        assert_eq!(
            data.storage.get_data_raw(BUILTIN_SOURCE_STORAGE_KEYS.source_id),
            Some(json!(new_id))
        );
        assert_eq!(
            data.storage.get_data_raw(BUILTIN_SOURCE_STORAGE_KEYS.imported_version),
            Some(json!("9.0.0"))
        );
        assert_eq!(
            data.storage.get_data_raw(BUILTIN_SOURCE_STORAGE_KEYS.app_version),
            Some(json!("1.9.4-b24"))
        );
        assert_eq!(
            data.storage.get_data_raw(BUILTIN_SOURCE_STORAGE_KEYS.has_imported),
            Some(json!(true))
        );
        // 第二次同版本同包启动不重复导入
        let mut store2 = UserApiStore::new();
        let outcome2 = init_user_apis(
            &data,
            &mut store2,
            &mut setting,
            Some(&script),
            "1.9.4-b24",
            true,
            6000,
            "loc",
            "888",
        );
        assert!(!outcome2.imported);
        assert_eq!(store2.list.len(), 1);
        assert_eq!(store2.list[0]["id"], json!(new_id));
    }

    #[test]
    fn first_install_keeps_user_selected_other_source() {
        let data = data_with_storage();
        let mut store = UserApiStore::new();
        let mut setting = new_flat_setting("user_selected");
        let script = builtin_script("9.0.0");
        let outcome = init_user_apis(
            &data,
            &mut store,
            &mut setting,
            Some(&script),
            "1.9.4-b24",
            true,
            5000,
            "loc",
            "777",
        );
        assert!(outcome.imported);
        assert_eq!(store.list.len(), 1);
        assert_eq!(setting["common.apiSource"], json!("user_selected"));
    }

    #[test]
    fn upgrade_overwrites_same_id_and_preserves_alert_flag() {
        let data = data_with_storage();
        let mut store = UserApiStore::new();
        let mut setting = new_flat_setting("");
        init_user_apis(
            &data,
            &mut store,
            &mut setting,
            Some(&builtin_script("9.0.0")),
            "1.9.4-b24",
            true,
            5000,
            "loc",
            "777",
        );
        let id = store.list[0]["id"].as_str().unwrap().to_string();
        // 用户关闭更新提醒，模拟在线更新等使本地源版本看起来一致但 app 版本变化触发同步
        data.set_user_api_allow_show_update_alert(&id, false);
        let mut store2 = UserApiStore::new();
        let outcome = init_user_apis(
            &data,
            &mut store2,
            &mut setting,
            Some(&builtin_script("9.1.0")),
            "1.9.4-b25",
            true,
            7000,
            "loc",
            "999",
        );
        assert!(outcome.imported);
        assert_eq!(store2.list.len(), 1);
        assert_eq!(store2.list[0]["id"], json!(id));
        assert_eq!(store2.list[0]["version"], json!("9.1.0"));
        assert_eq!(store2.list[0]["allowShowUpdateAlert"], json!(false));
        assert_eq!(
            data.storage.get_data_raw(BUILTIN_SOURCE_STORAGE_KEYS.imported_version),
            Some(json!("9.1.0"))
        );
    }

    #[test]
    fn pending_promote_removes_previous_builtin() {
        let data = data_with_storage();
        let mut store = UserApiStore::new();
        let mut setting = new_flat_setting("");
        // 先正常导入一份内置源作为 previous
        init_user_apis(
            &data,
            &mut store,
            &mut setting,
            Some(&builtin_script("9.0.0")),
            "1.9.4-b24",
            true,
            1000,
            "loc",
            "111",
        );
        let previous_id = store.list[0]["id"].as_str().unwrap().to_string();
        // 手动构造待切换的新源（在线升级导入）
        let pending_script = "/**\n * @name 豆包定制[聚合音源]\n * @description new\n * @author l\n * @homepage https://e\n * @version 10.0.0\n */\ncode";
        let pending = data.add_user_api(pending_script, 2000, "loc", "222").unwrap();
        let pending_id = pending["id"].as_str().unwrap().to_string();
        data.storage
            .save_data(BUILTIN_SOURCE_STORAGE_KEYS.pending_source_id, &json!(pending_id))
            .unwrap();
        setting["common.apiSource"] = json!(pending_id);

        let mut store2 = UserApiStore::new();
        let outcome = init_user_apis(
            &data,
            &mut store2,
            &mut setting,
            Some(&builtin_script("10.0.0")),
            "1.9.4-b24",
            true,
            3000,
            "loc",
            "333",
        );
        assert_eq!(outcome.pending_action, PendingBuiltinSwitchAction::PromoteActive);
        let ids: Vec<String> = store2
            .list
            .iter()
            .map(|api| api["id"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(ids, vec![pending_id.clone()]);
        assert_eq!(
            data.storage.get_data_raw(BUILTIN_SOURCE_STORAGE_KEYS.source_id),
            Some(json!(pending_id))
        );
        assert_eq!(
            data.storage.get_data_raw(BUILTIN_SOURCE_STORAGE_KEYS.pending_source_id),
            None
        );
        assert_eq!(
            data.storage.get_data_raw(BUILTIN_SOURCE_STORAGE_KEYS.imported_version),
            Some(json!("10.0.0"))
        );
        assert!(!data
            .get_user_api_list()
            .iter()
            .any(|api| api["id"] == json!(previous_id)));
    }

    #[test]
    fn pending_stale_is_cleared_without_touching_list() {
        let data = data_with_storage();
        let mut store = UserApiStore::new();
        let mut setting = new_flat_setting("missing_id");
        data.storage
            .save_data(BUILTIN_SOURCE_STORAGE_KEYS.pending_source_id, &json!("deleted_id"))
            .unwrap();
        let outcome = init_user_apis(
            &data,
            &mut store,
            &mut setting,
            Some(&builtin_script("9.0.0")),
            "1.9.4-b24",
            true,
            3000,
            "loc",
            "333",
        );
        assert_eq!(outcome.pending_action, PendingBuiltinSwitchAction::ClearStale);
        assert_eq!(
            data.storage.get_data_raw(BUILTIN_SOURCE_STORAGE_KEYS.pending_source_id),
            None
        );
    }
}