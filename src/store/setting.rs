//! 对应原 `src/store/setting/{state,action}.ts`：
//! 全局设置状态（默认设置副本）与初始化/局部更新动作（复用 `config/setting.rs` 的合并语义）。

use serde_json::{Map, Value};

use crate::config::default_setting::default_setting;
use crate::config::setting::{update_setting, MergeResult};

#[derive(Debug, Clone)]
pub struct SettingState {
    pub setting: Map<String, Value>,
}

impl Default for SettingState {
    fn default() -> Self {
        Self::new()
    }
}

impl SettingState {
    pub fn new() -> Self {
        Self {
            setting: default_setting(),
        }
    }

    pub fn init_setting(&mut self, setting: Map<String, Value>) {
        SettingActions::init_setting(self, setting);
    }

    pub fn update_setting(&mut self, new_setting: &Map<String, Value>) -> MergeResult {
        SettingActions::update_setting(self, Some(new_setting))
    }

    pub fn setting_value(&self, key: &str) -> Value {
        self.setting.get(key).cloned().unwrap_or(Value::Null)
    }

    pub fn to_json(&self) -> Value {
        Value::Object(self.setting.clone())
    }
}

#[derive(Debug, Clone, Default)]
pub struct SettingActions;

impl SettingActions {
    pub fn init_setting(state: &mut SettingState, setting: Map<String, Value>) {
        state.setting = setting;
    }

    /// 对应 `updateSetting(newSetting)`：以当前设置合并局部更新、覆盖为默认 version，
    /// 并返回本次变更键和变更值（供 configUpdated 事件使用）。
    pub fn update_setting(
        state: &mut SettingState,
        new_setting: Option<&Map<String, Value>>,
    ) -> MergeResult {
        let default = default_setting();
        let result = update_setting(new_setting, false, &state.setting, &default);
        state.setting = result.setting.clone();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn initializes_defaults_and_merges_partial_updates() {
        let mut state = SettingState::new();
        assert_eq!(state.setting["version"], "2.4");
        assert_eq!(state.setting["common.isAgreePact"], false);

        let incoming: Map<String, Value> = json!({
            "common.isAgreePact": true,
            "search.isShowHistorySearch": true,
            "unknown.key": "ignored"
        })
        .as_object()
        .unwrap()
        .clone();
        let result = state.update_setting(&incoming);
        assert_eq!(state.setting_value("common.isAgreePact"), true);
        assert_eq!(state.setting_value("search.isShowHistorySearch"), true);
        assert_eq!(state.setting.get("unknown.key"), None);
        assert!(result
            .updated_setting_keys
            .contains(&"common.isAgreePact".to_string()));
        assert!(result
            .updated_setting_keys
            .contains(&"search.isShowHistorySearch".to_string()));
        assert!(!result
            .updated_setting_keys
            .contains(&"unknown.key".to_string()));
        assert_eq!(result.updated_setting["search.isShowHistorySearch"], true);
    }

    #[test]
    fn init_setting_replaces_state_verbatim() {
        let mut state = SettingState::new();
        let mut next = default_setting();
        next.insert("player.playQuality".to_string(), json!("320k"));
        state.init_setting(next);
        assert_eq!(state.setting_value("player.playQuality"), "320k");
    }
}