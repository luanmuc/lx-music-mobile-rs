//! 对应原 `src/store/common/{state,action}.ts`：
//! 字号、状态栏高度、组件 ID、导航激活项、背景图与源名称展示状态。

use std::collections::BTreeMap;

use serde_json::{json, Value};

fn default_font_size() -> f64 {
    1.0
}

#[derive(Debug, Clone)]
pub struct CommonState {
    pub font_size: f64,
    pub statusbar_height: f64,
    pub component_ids: BTreeMap<String, String>,
    pub nav_active_id: String,
    pub last_nav_active_id: String,
    pub source_names: BTreeMap<String, String>,
    pub bg_pic: Option<String>,
}

impl Default for CommonState {
    fn default() -> Self {
        Self::new()
    }
}

impl CommonState {
    pub fn new() -> Self {
        Self {
            font_size: default_font_size(),
            statusbar_height: 0.0,
            component_ids: BTreeMap::new(),
            nav_active_id: "nav_top".to_string(),
            last_nav_active_id: "nav_top".to_string(),
            source_names: BTreeMap::new(),
            bg_pic: None,
        }
    }

    pub fn set_font_size(&mut self, size: f64) {
        CommonActions::set_font_size(self, size);
    }

    pub fn set_statusbar_height(&mut self, size: f64) -> bool {
        CommonActions::set_statusbar_height(self, size)
    }

    pub fn set_component_id(&mut self, name: &str, id: &str) {
        CommonActions::set_component_id(self, name, id);
    }

    pub fn remove_component_id(&mut self, id: &str) -> bool {
        CommonActions::remove_component_id(self, id)
    }

    pub fn set_nav_active_id(&mut self, id: &str) {
        CommonActions::set_nav_active_id(self, id);
    }

    pub fn set_last_nav_active_id(&mut self, id: &str) {
        CommonActions::set_last_nav_active_id(self, id);
    }

    pub fn set_bg_pic(&mut self, pic: Option<String>) {
        CommonActions::set_bg_pic(self, pic);
    }

    pub fn set_source_names(&mut self, names: BTreeMap<String, String>) {
        CommonActions::set_source_names(self, names);
    }

    pub fn to_json(&self) -> Value {
        let component_ids: serde_json::Map<String, Value> = self
            .component_ids
            .iter()
            .map(|(k, v)| (k.clone(), Value::String(v.clone())))
            .collect();
        let source_names: serde_json::Map<String, Value> = self
            .source_names
            .iter()
            .map(|(k, v)| (k.clone(), Value::String(v.clone())))
            .collect();
        json!({
            "fontSize": self.font_size,
            "statusbarHeight": self.statusbar_height,
            "componentIds": Value::Object(component_ids),
            "navActiveId": self.nav_active_id,
            "lastNavActiveId": self.last_nav_active_id,
            "sourceNames": Value::Object(source_names),
            "bgPic": self.bg_pic,
        })
    }
}

#[derive(Debug, Clone, Default)]
pub struct CommonActions;

impl CommonActions {
    pub fn set_font_size(state: &mut CommonState, size: f64) {
        state.font_size = size;
    }

    /// 与原版一致：高度相同则不更新（返回 false）。
    pub fn set_statusbar_height(state: &mut CommonState, size: f64) -> bool {
        if state.statusbar_height == size {
            return false;
        }
        state.statusbar_height = size;
        true
    }

    pub fn set_component_id(state: &mut CommonState, name: &str, id: &str) {
        state.component_ids.insert(name.to_string(), id.to_string());
    }

    pub fn remove_component_id(state: &mut CommonState, id: &str) -> bool {
        let name = state
            .component_ids
            .iter()
            .find(|(_, value)| value.as_str() == id)
            .map(|(key, _)| key.clone());
        if let Some(name) = name {
            state.component_ids.remove(&name);
            true
        } else {
            false
        }
    }

    pub fn set_nav_active_id(state: &mut CommonState, id: &str) {
        state.nav_active_id = id.to_string();
        if id != "nav_setting" {
            state.last_nav_active_id = id.to_string();
        }
    }

    pub fn set_last_nav_active_id(state: &mut CommonState, id: &str) {
        state.last_nav_active_id = id.to_string();
    }

    pub fn set_bg_pic(state: &mut CommonState, pic: Option<String>) {
        state.bg_pic = pic;
    }

    pub fn set_source_names(state: &mut CommonState, names: BTreeMap<String, String>) {
        state.source_names = names;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_component_actions() {
        let mut state = CommonState::new();
        assert_eq!(state.font_size, 1.0);
        assert_eq!(state.statusbar_height, 0.0);
        assert_eq!(state.nav_active_id, "nav_top");
        assert_eq!(state.last_nav_active_id, "nav_top");
        assert_eq!(state.to_json()["bgPic"], Value::Null);

        state.set_font_size(1.2);
        assert_eq!(state.font_size, 1.2);
        assert!(!state.set_statusbar_height(0.0));
        assert!(state.set_statusbar_height(24.0));
        assert_eq!(state.statusbar_height, 24.0);

        state.set_component_id("search", "search-box");
        assert_eq!(state.component_ids["search"], "search-box");
        assert!(!state.remove_component_id("missing"));
        assert!(state.remove_component_id("search-box"));
        assert!(state.component_ids.is_empty());

        state.set_nav_active_id("nav_setting");
        assert_eq!(state.nav_active_id, "nav_setting");
        assert_eq!(state.last_nav_active_id, "nav_top");
        state.set_nav_active_id("nav_love");
        assert_eq!(state.last_nav_active_id, "nav_love");
        state.set_last_nav_active_id("nav_top");
        assert_eq!(state.last_nav_active_id, "nav_top");

        state.set_bg_pic(Some("file:///a.jpg".to_string()));
        assert_eq!(state.bg_pic.as_deref(), Some("file:///a.jpg"));
        let mut names = BTreeMap::new();
        names.insert("all".to_string(), "全部".to_string());
        state.set_source_names(names);
        assert_eq!(state.source_names["all"], "全部");
    }
}