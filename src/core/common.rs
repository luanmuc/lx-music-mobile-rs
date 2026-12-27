//! 对应原 `src/core/common.ts`：
//! 设置初始化/更新持久化、语言切换、退出清理钩子、字号/状态栏/组件 ID/导航/背景图/存储权限辅助。
//! 原版依赖的 native/导航/播放器副作用通过 `CommonPlatform` 注入，保证核心逻辑可单测。

use serde_json::{json, Map, Value};

use crate::config::constant::STORAGE_DATA_PREFIX;
use crate::core::data_store::DataStore;
use crate::plugins::storage::StorageError;
use crate::store::common::CommonState;
use crate::store::setting::SettingState;
use crate::store::setting::SettingActions;
use crate::config::setting::MergeResult;

pub struct SelectedFolder {
    pub path: String,
    pub is_directory: bool,
}

/// 原版通过 `global.state_event` / native 模块 / navigation 触发的平台副作用。
pub trait CommonPlatform {
    fn hide_desktop_lyric(&mut self) {}
    fn destroy_player(&mut self) {}
    fn hide_desktop_lyric_view(&mut self) {}
    fn exit_app(&mut self) {}
    fn apply_language(&mut self, _locale: &str) {}
    fn show_pact_modal(&mut self) {}
    fn get_persisted_uri_list(&mut self) -> Vec<String> {
        Vec::new()
    }
    fn select_managed_folder(&mut self) -> Option<SelectedFolder> {
        None
    }
    fn get_device_language(&mut self) -> Option<String> {
        None
    }
}

#[derive(Debug, Clone, Default)]
pub struct CommonCore {
    pub setting: SettingState,
    pub state: CommonState,
    pub is_destroying: bool,
}

impl CommonCore {
    pub fn new() -> Self {
        Self {
            setting: SettingState::new(),
            state: CommonState::new(),
            is_destroying: false,
        }
    }

    /// 对应 `initSetting()`：调用 `config/setting.ts initSetting`，将合并后的设置写回设置状态。
    pub fn init_setting(&mut self, store: &DataStore) -> Result<Map<String, Value>, String> {
        let outcome = crate::config::setting::init_setting(&store.storage, || Ok(()))
            .map_err(|err| err.to_string())?;
        let setting = outcome.result.setting;
        // 原版此处调用 settingActions.updateSetting(setting)，经 mergeSetting 与当前默认基底合并。
        let result = SettingActions::update_setting(&mut self.setting, Some(&setting));
        self.setting.setting = result.setting.clone();
        Ok(self.setting.setting.clone())
    }

    /// 对应 `updateSetting(setting)`：合并更新、写入设置状态并持久化 `@setting_v1`。
    pub fn update_setting(
        &mut self,
        store: &DataStore,
        new_setting: &Map<String, Value>,
    ) -> Result<MergeResult, String> {
        let result = SettingActions::update_setting(&mut self.setting, Some(new_setting));
        store
            .storage
            .save_data(
                STORAGE_DATA_PREFIX.setting,
                &Value::Object(self.setting.setting.clone()),
            )
            .map_err(|err| err.to_string())?;
        Ok(result)
    }

    /// 对应 `setLanguage(locale)`：写 `common.langId` 并通知平台应用语言。
    pub fn set_language(
        &mut self,
        store: &DataStore,
        locale: &str,
        platform: &mut dyn CommonPlatform,
    ) -> Result<MergeResult, String> {
        let mut patch = Map::new();
        patch.insert(
            "common.langId".to_string(),
            Value::String(locale.to_string()),
        );
        let result = self.update_setting(store, &patch)?;
        platform.apply_language(locale);
        Ok(result)
    }

    /// 对应 `exitApp(reason)`：重入保护 + 清理桌面歌词/播放器后退出。
    pub fn exit_app(&mut self, reason: &str, platform: &mut dyn CommonPlatform) -> bool {
        log::info!("App: Handle Exit App, Reason: {}", reason);
        if self.is_destroying {
            return false;
        }
        self.is_destroying = true;
        platform.hide_desktop_lyric();
        platform.destroy_player();
        platform.hide_desktop_lyric_view();
        platform.exit_app();
        self.is_destroying = false;
        true
    }

    pub fn set_font_size(&mut self, store: &DataStore, size: f64) -> Result<(), StorageError> {
        self.state.set_font_size(size);
        store.save_font_size(size)
    }

    pub fn set_statusbar_height(&mut self, size: f64) -> bool {
        self.state.set_statusbar_height(size)
    }

    pub fn set_component_id(&mut self, name: &str, id: &str) {
        self.state.set_component_id(name, id);
    }

    pub fn remove_component_id(&mut self, id: &str) -> bool {
        self.state.remove_component_id(id)
    }

    /// 对应 `setNavActiveId(id)`：相同直接返回；除 `nav_setting` 外同步 lastNavActiveId 与 viewPrevState。
    pub fn set_nav_active_id(&mut self, store: &DataStore, id: &str) -> Result<(), String> {
        if self.state.nav_active_id == id {
            return Ok(());
        }
        self.state.set_nav_active_id(id);
        if id != "nav_setting" {
            self.state.set_last_nav_active_id(id);
            store
                .save_view_prev_state(&json!({"id": id}))
                .map_err(|err| err.to_string())?;
        }
        Ok(())
    }

    pub fn show_pact_modal(&mut self, platform: &mut dyn CommonPlatform) {
        platform.show_pact_modal();
    }

    pub fn check_storage_permissions(
        &mut self,
        store: &DataStore,
        platform: &mut dyn CommonPlatform,
    ) -> bool {
        let Some(selected) = store
            .get_selected_managed_folder()
            .filter(|path| !path.is_empty())
        else {
            return false;
        };
        platform
            .get_persisted_uri_list()
            .iter()
            .any(|uri| selected.starts_with(uri))
    }

    /// 对应 `requestStoragePermission()`：已授权直接 true；否则选托管目录并持久化其路径。
    pub fn request_storage_permission(
        &mut self,
        store: &DataStore,
        platform: &mut dyn CommonPlatform,
    ) -> Result<bool, String> {
        if self.check_storage_permissions(store, platform) {
            return Ok(true);
        }
        let Some(folder) = platform.select_managed_folder() else {
            return Ok(false);
        };
        if !folder.is_directory {
            return Ok(false);
        }
        store
            .set_selected_managed_folder(&folder.path)
            .map_err(|err| err.to_string())?;
        Ok(true)
    }

    pub fn set_bg_pic(&mut self, pic: Option<String>) {
        self.state.set_bg_pic(pic);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::storage::{MemoryStorage, Storage};

    #[derive(Default)]
    struct FakePlatform {
        calls: Vec<String>,
        uris: Vec<String>,
        folder: Option<SelectedFolder>,
        applied_locale: Option<String>,
    }

    impl CommonPlatform for FakePlatform {
        fn hide_desktop_lyric(&mut self) {
            self.calls.push("hideDesktopLyric".to_string());
        }
        fn destroy_player(&mut self) {
            self.calls.push("destroyPlayer".to_string());
        }
        fn hide_desktop_lyric_view(&mut self) {
            self.calls.push("hideDesktopLyricView".to_string());
        }
        fn exit_app(&mut self) {
            self.calls.push("exitApp".to_string());
        }
        fn apply_language(&mut self, locale: &str) {
            self.applied_locale = Some(locale.to_string());
        }
        fn show_pact_modal(&mut self) {
            self.calls.push("showPactModal".to_string());
        }
        fn get_persisted_uri_list(&mut self) -> Vec<String> {
            self.uris.clone()
        }
        fn select_managed_folder(&mut self) -> Option<SelectedFolder> {
            self.folder.take()
        }
    }

    fn store() -> DataStore {
        DataStore::new(Storage::new(MemoryStorage::new()))
    }

    #[test]
    fn init_setting_loads_migrated_and_persisted_values() {
        let store = store();
        store
            .storage
            .save_data(
                STORAGE_DATA_PREFIX.setting,
                &json!({"version": "2.0", "player.playQuality": "320k"}),
            )
            .unwrap();
        let mut core = CommonCore::new();
        let setting = core.init_setting(&store).unwrap();
        assert_eq!(setting["player.playQuality"], "320k");
        assert_eq!(setting["version"], "2.4");
        assert_eq!(core.setting.setting["player.playQuality"], "320k");
        // 2.2 迁移默认值生效。
        assert_eq!(setting["common.sourceNameType"], "real");
    }

    #[test]
    fn update_setting_persists_and_language_hook_runs() {
        let store = store();
        let mut core = CommonCore::new();
        core.init_setting(&store).unwrap();
        let mut patch = Map::new();
        patch.insert("search.isShowHistorySearch".to_string(), json!(true));
        let result = core.update_setting(&store, &patch).unwrap();
        assert!(result
            .updated_setting_keys
            .contains(&"search.isShowHistorySearch".to_string()));
        let saved = store
            .storage
            .get_data_raw(STORAGE_DATA_PREFIX.setting)
            .unwrap();
        assert_eq!(saved["search.isShowHistorySearch"], true);

        let mut platform = FakePlatform::default();
        core.set_language(&store, "zh_cn", &mut platform).unwrap();
        assert_eq!(platform.applied_locale.as_deref(), Some("zh_cn"));
        assert_eq!(core.setting.setting["common.langId"], "zh_cn");
        let saved = store
            .storage
            .get_data_raw(STORAGE_DATA_PREFIX.setting)
            .unwrap();
        assert_eq!(saved["common.langId"], "zh_cn");
    }

    #[test]
    fn exit_app_hooks_and_reentrancy_flag() {
        let mut core = CommonCore::new();
        let mut platform = FakePlatform::default();
        assert!(core.exit_app("user", &mut platform));
        assert_eq!(
            platform.calls,
            vec![
                "hideDesktopLyric".to_string(),
                "destroyPlayer".to_string(),
                "hideDesktopLyricView".to_string(),
                "exitApp".to_string()
            ]
        );
        assert!(!core.is_destroying);
        core.is_destroying = true;
        assert!(!core.exit_app("again", &mut platform));
    }

    #[test]
    fn font_size_nav_state_and_bg_pic_persist_or_update() {
        let store = store();
        let mut core = CommonCore::new();
        core.set_font_size(&store, 1.3).unwrap();
        assert_eq!(core.state.font_size, 1.3);
        assert_eq!(store.get_font_size(), 1.3);
        assert!(core.set_statusbar_height(20.0));
        assert!(!core.set_statusbar_height(20.0));
        core.set_component_id("main", "main-id");
        assert!(core.remove_component_id("main-id"));

        core.set_nav_active_id(&store, "nav_top").unwrap();
        core.set_nav_active_id(&store, "nav_setting").unwrap();
        assert_eq!(core.state.nav_active_id, "nav_setting");
        assert_eq!(core.state.last_nav_active_id, "nav_top");
        core.set_nav_active_id(&store, "nav_love").unwrap();
        assert_eq!(core.state.last_nav_active_id, "nav_love");
        assert_eq!(store.get_view_prev_state()["id"], "nav_love");

        core.set_bg_pic(Some("file:///bg.jpg".to_string()));
        assert_eq!(core.state.bg_pic.as_deref(), Some("file:///bg.jpg"));
        let mut platform = FakePlatform::default();
        core.show_pact_modal(&mut platform);
        assert_eq!(platform.calls, vec!["showPactModal".to_string()]);
    }

    #[test]
    fn storage_permission_flow_and_managed_folder() {
        let store = store();
        let mut core = CommonCore::new();
        let mut platform = FakePlatform::default();
        assert!(!core.check_storage_permissions(&store, &mut platform));
        // 用户取消选择 -> false。
        assert!(!core
            .request_storage_permission(&store, &mut platform)
            .unwrap());
        // 选中非目录 -> false。
        platform.folder = Some(SelectedFolder {
            path: "content://tree/x".to_string(),
            is_directory: false,
        });
        assert!(!core
            .request_storage_permission(&store, &mut platform)
            .unwrap());
        // 选中目录 -> 持久化并返回 true。
        platform.folder = Some(SelectedFolder {
            path: "content://tree/primary/document/music".to_string(),
            is_directory: true,
        });
        assert!(core
            .request_storage_permission(&store, &mut platform)
            .unwrap());
        assert_eq!(
            store.get_selected_managed_folder().as_deref(),
            Some("content://tree/primary/document/music")
        );
        // 已保存路径不以任何 persisted URI 前缀开头 -> 再次需要授权。
        platform.uris = vec!["content://tree/other".to_string()];
        assert!(!core.check_storage_permissions(&store, &mut platform));
        platform.uris = vec!["content://tree/primary".to_string()];
        assert!(core.check_storage_permissions(&store, &mut platform));
        assert!(core
            .request_storage_permission(&store, &mut platform)
            .unwrap());
    }
}