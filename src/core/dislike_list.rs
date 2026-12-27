//! 对应原 `src/core/dislikeList.ts` + `event/dislikeEvent.ts`：
//! 读取/保存不喜欢规则到 DataStore，并同步 `DislikeManager`/`DislikeState`；事件广播由后续事件总线接入。

use serde_json::Value;

use crate::core::data_store::DataStore;
use crate::store::dislike_list::{has_dislike_value, DislikeState};
use crate::utils::dislike_manage::{DislikeInfo, DislikeManager, DislikeMusicInfo};

#[derive(Debug, Clone, Default)]
pub struct DislikeCore {
    pub manager: DislikeManager,
    pub state: DislikeState,
}

impl DislikeCore {
    pub fn new() -> Self {
        Self {
            manager: DislikeManager::new(),
            state: DislikeState::new(),
        }
    }

    fn sync_from_manager(&mut self) -> DislikeInfo {
        let info = self.manager.info().clone();
        self.state.set_dislike_info(&info);
        info
    }

    /// 对应 `utils/dislikeManage.getDislikeInfo()`：从存储读取规则并解析、同步状态。
    pub fn get_dislike_info(&mut self, store: &DataStore) -> DislikeInfo {
        let rules = store.get_dislike_list_rules();
        self.manager.overwrite_dislike_info(&rules);
        self.sync_from_manager()
    }

    /// 对应 `dislike_music_add`：追加规则、保存并同步状态。
    pub fn add_dislike_info(
        &mut self,
        store: &DataStore,
        infos: &[DislikeMusicInfo],
    ) -> Result<DislikeInfo, String> {
        self.manager.add_dislike_info(infos);
        let info = self.manager.info().clone();
        store
            .save_dislike_list_rules(&info.rules)
            .map_err(|err| err.to_string())?;
        self.state.set_dislike_info(&info);
        Ok(info)
    }

    /// 对应 `dislike_data_overwrite`：覆盖规则、保存并同步状态。
    pub fn overwrite_dislike_info(
        &mut self,
        store: &DataStore,
        rules: &str,
    ) -> Result<DislikeInfo, String> {
        self.manager.overwrite_dislike_info(rules);
        let info = self.manager.info().clone();
        store
            .save_dislike_list_rules(&info.rules)
            .map_err(|err| err.to_string())?;
        self.state.set_dislike_info(&info);
        Ok(info)
    }

    /// 对应 `dislike_music_clear`：清空规则、保存空串并同步状态。
    pub fn clear_dislike_info(&mut self, store: &DataStore) -> Result<DislikeInfo, String> {
        self.manager.clear_dislike_info();
        let info = self.manager.info().clone();
        store
            .save_dislike_list_rules(&info.rules)
            .map_err(|err| err.to_string())?;
        self.state.set_dislike_info(&info);
        Ok(info)
    }

    /// 对应 `action.setDislikeInfo(info)`：直接写状态并同步内存规则集。
    pub fn set_dislike_info(&mut self, info: &DislikeInfo) {
        // 原版 action 整体赋值传入集合；manager 规则同步为同一 rules，供后续追加沿用。
        self.manager.overwrite_dislike_info(&info.rules);
        self.state.set_dislike_info(info);
    }

    /// 对应 `hasDislike(info)`：按当前状态集合判定歌曲/下载任务是否命中。
    pub fn has_dislike(&self, info: &Value) -> bool {
        has_dislike_value(&self.state.dislike_info, info)
    }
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
    fn load_add_overwrite_clear_round_trip() {
        let store = store();
        store.save_dislike_list_rules("A@S").unwrap();
        let mut core = DislikeCore::new();
        let info = core.get_dislike_info(&store);
        assert!(info.names.contains("a@s"));
        assert!(core.has_dislike(&json!({"name": "A", "singer": "S"})));

        core.add_dislike_info(
            &store,
            &[DislikeMusicInfo {
                name: Some("Bad Song".to_string()),
                singer: Some("X".to_string()),
            }],
        )
        .unwrap();
        assert_eq!(store.get_dislike_list_rules(), "a@s\nbad song@x");
        assert!(core.has_dislike(&json!({"name": "bad song", "singer": "x"})));

        core.overwrite_dislike_info(&store, "@SingerOnly").unwrap();
        assert_eq!(store.get_dislike_list_rules(), "@singeronly");
        assert!(!core.has_dislike(&json!({"name": "A", "singer": "S"})));
        assert!(core.has_dislike(&json!({"name": "Any", "singer": "SingerOnly"})));

        core.clear_dislike_info(&store).unwrap();
        assert_eq!(store.get_dislike_list_rules(), "");
        assert!(!core.has_dislike(&json!({"name": "bad song", "singer": "x"})));
    }

    #[test]
    fn set_dislike_info_direct_and_download_item_match() {
        let mut core = DislikeCore::new();
        core.set_dislike_info(&DislikeInfo {
            names: ["a@s".to_string()].into_iter().collect(),
            music_names: ["track".to_string()].into_iter().collect(),
            singer_names: Default::default(),
            rules: "A@S\ntrack".to_string(),
        });
        assert!(core.has_dislike(&json!({
            "id": "dl1",
            "progress": 10,
            "metadata": {"musicInfo": {"name": "Track", "singer": "Other"}}
        })));
        assert!(!core.has_dislike(&json!({})));
    }
}