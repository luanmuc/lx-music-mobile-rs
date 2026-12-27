//! 对应原 `src/store/dislikeList/{state,action}.ts`（不含事件订阅钩子）：
//! 不喜欢规则集合状态与 `hasDislike(info)` 判定（兼容下载任务 ListItem）。

use serde_json::{json, Value};

use crate::config::constant::{SPLIT_CHAR_DISLIKE_NAME, SPLIT_CHAR_DISLIKE_NAME_ALIAS};
use crate::utils::dislike_manage::DislikeInfo;

fn normalize_part(part: &str) -> String {
    part.replace(
        SPLIT_CHAR_DISLIKE_NAME,
        SPLIT_CHAR_DISLIKE_NAME_ALIAS,
    )
    .to_lowercase()
    .trim()
    .to_string()
}

/// 对应 `action.hasDislike(info)`：ListItem（含 `progress` 键）先取 `metadata.musicInfo`。
pub fn has_dislike_value(dislike_info: &DislikeInfo, info: &Value) -> bool {
    let Some(obj) = info.as_object() else {
        return false;
    };
    let target = if obj.contains_key("progress") {
        obj.get("metadata")
            .and_then(|m| m.get("musicInfo"))
            .cloned()
            .unwrap_or(Value::Null)
    } else {
        Value::Object(obj.clone())
    };
    let Some(target_obj) = target.as_object() else {
        return false;
    };
    let name = target_obj
        .get("name")
        .and_then(Value::as_str)
        .map(normalize_part)
        .unwrap_or_default();
    let singer = target_obj
        .get("singer")
        .and_then(Value::as_str)
        .map(normalize_part)
        .unwrap_or_default();
    dislike_info.music_names.contains(&name)
        || dislike_info.singer_names.contains(&singer)
        || dislike_info
            .names
            .contains(&format!("{name}{SPLIT_CHAR_DISLIKE_NAME}{singer}"))
}

#[derive(Debug, Clone, Default)]
pub struct DislikeState {
    pub dislike_info: DislikeInfo,
}

impl DislikeState {
    pub fn new() -> Self {
        Self {
            dislike_info: DislikeInfo::default(),
        }
    }

    pub fn set_dislike_info(&mut self, info: &DislikeInfo) {
        DislikeActions::set_dislike_info(self, info);
    }

    pub fn has_dislike(&self, info: &Value) -> bool {
        DislikeActions::has_dislike(self, info)
    }

    pub fn to_json(&self) -> Value {
        let mut music_names: Vec<&String> = self.dislike_info.music_names.iter().collect();
        music_names.sort();
        let mut singer_names: Vec<&String> = self.dislike_info.singer_names.iter().collect();
        singer_names.sort();
        let mut names: Vec<&String> = self.dislike_info.names.iter().collect();
        names.sort();
        json!({
            "rules": self.dislike_info.rules,
            "musicNames": music_names,
            "singerNames": singer_names,
            "names": names,
        })
    }
}

#[derive(Debug, Clone, Default)]
pub struct DislikeActions;

impl DislikeActions {
    pub fn set_dislike_info(state: &mut DislikeState, info: &DislikeInfo) {
        state.dislike_info = info.clone();
    }

    pub fn has_dislike(state: &DislikeState, info: &Value) -> bool {
        has_dislike_value(&state.dislike_info, info)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::dislike_manage::DislikeManager;

    #[test]
    fn has_dislike_handles_music_and_download_items() {
        let mut mgr = DislikeManager::new();
        mgr.update_dislike_info("A@Singer\nTRACK\n@bad");
        let info = mgr.info().clone();
        let mut state = DislikeState::new();
        state.set_dislike_info(&info);

        assert!(state.has_dislike(&json!({"name": "a", "singer": "singer"})));
        assert!(state.has_dislike(&json!({"name": "track", "singer": "x"})));
        assert!(state.has_dislike(&json!({"name": "x", "singer": "bad"})));
        assert!(!state.has_dislike(&json!({"name": "other", "singer": "singer"})));
        assert!(!state.has_dislike(&json!(null)));

        // 下载任务 ListItem（存在 progress 字段）：取下 metadata.musicInfo。
        assert!(state.has_dislike(&json!({
            "id": "task1",
            "progress": 0.5,
            "metadata": {"musicInfo": {"name": "A", "singer": "Singer"}}
        })));
        assert!(!state.has_dislike(&json!({
            "id": "task2",
            "progress": 0,
            "metadata": {"musicInfo": {"name": "Other", "singer": "Singer"}}
        })));
        assert_eq!(state.to_json()["singerNames"], json!(["bad"]));
    }
}