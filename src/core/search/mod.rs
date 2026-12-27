pub mod music;
pub mod songlist;

use crate::core::data_store::DataStore;
use crate::plugins::storage::StorageError;
use crate::store::search::SearchState;

/// 对应原 `src/core/search/search.ts`：
/// 搜索类型/关键词/联想词动作与搜索历史读取、写入持久化。
#[derive(Debug, Clone)]
pub struct SearchCore {
    pub state: SearchState,
    /// 对应 `settingState.setting['search.isShowHistorySearch']`；默认设置值为 false。
    pub show_history_search: bool,
}

impl Default for SearchCore {
    fn default() -> Self {
        Self::new()
    }
}

impl SearchCore {
    pub fn new() -> Self {
        Self {
            state: SearchState::new(),
            show_history_search: false,
        }
    }

    pub fn with_history_setting(show_history_search: bool) -> Self {
        Self {
            state: SearchState::new(),
            show_history_search,
        }
    }

    pub fn set_search_type(&mut self, search_type: &str) {
        self.state.set_search_type(search_type);
    }

    pub fn set_search_text(&mut self, text: &str) {
        self.state.set_search_text(text);
    }

    pub fn set_tip_list_info(&mut self, text: &str, source: &str) {
        self.state.set_tip_list_info(text, source);
    }

    pub fn set_tip_list(&mut self, list: Vec<String>) {
        self.state.set_tip_list(list);
    }

    /// 对应 `getSearchHistory()`：列表为空时先从存储读取，再返回当前列表。
    pub fn get_search_history(&mut self, store: &DataStore) -> Vec<String> {
        if self.state.history_list.is_empty() {
            let history = store.get_search_history();
            self.state.set_history_word(history);
        }
        self.state.history_list.clone()
    }

    /// 对应 `addHistoryWord(word)`：未显示搜索历史或空词直接忽略；
    /// 已在首位时不写库；否则更新状态并保存。
    pub fn add_history_word(
        &mut self,
        store: &DataStore,
        word: &str,
    ) -> Result<Option<Vec<String>>, StorageError> {
        if !self.show_history_search || word.is_empty() {
            return Ok(None);
        }
        if self.state.history_list.is_empty() {
            let history = store.get_search_history();
            self.state.set_history_word(history);
        }
        let list = self.state.add_history_word(word);
        if let Some(ref updated) = list {
            store.save_search_history(updated)?;
        }
        Ok(list)
    }

    pub fn remove_history_word(
        &mut self,
        store: &DataStore,
        index: usize,
    ) -> Result<Vec<String>, StorageError> {
        let list = self.state.remove_history_word(index);
        store.save_search_history(&list)?;
        Ok(list)
    }

    pub fn clear_history_list(&mut self, store: &DataStore) -> Result<Vec<String>, StorageError> {
        let list = self.state.clear_history_list();
        store.save_search_history(&list)?;
        Ok(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::storage::{MemoryStorage, Storage};

    fn store() -> DataStore {
        DataStore::new(Storage::new(MemoryStorage::new()))
    }

    #[test]
    fn history_requires_setting_and_persists() {
        let store = store();
        let mut core = SearchCore::new();
        assert_eq!(core.add_history_word(&store, "晴天").unwrap(), None);
        assert!(core.get_search_history(&store).is_empty());

        let mut core = SearchCore::with_history_setting(true);
        assert_eq!(
            core.add_history_word(&store, "晴天").unwrap(),
            Some(vec!["晴天".to_string()])
        );
        assert_eq!(store.get_search_history(), vec!["晴天".to_string()]);
        // 已在首位不重复写。
        assert_eq!(core.add_history_word(&store, "晴天").unwrap(), None);
        core.add_history_word(&store, "七里香").unwrap();
        assert_eq!(store.get_search_history(), vec!["七里香", "晴天"]);

        let list = core.remove_history_word(&store, 0).unwrap();
        assert_eq!(list, vec!["晴天"]);
        assert_eq!(store.get_search_history(), vec!["晴天"]);
        core.clear_history_list(&store).unwrap();
        assert!(store.get_search_history().is_empty());
    }

    #[test]
    fn loads_history_lazily_from_store() {
        let store = store();
        store.save_search_history(&["已存".to_string()]).unwrap();
        let mut core = SearchCore::new();
        assert_eq!(core.get_search_history(&store), vec!["已存".to_string()]);
    }
}