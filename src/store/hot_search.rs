//! 对应原 `src/store/hotSearch/{state,action}.ts`：
//! 热搜来源目录、各源热搜词缓存（截断 20 条）与 `all` 聚合词频排序。

use std::collections::{BTreeMap, HashMap};

use crate::config::source_availability::is_playback_source_enabled;
use crate::utils::music_sdk::ALL_SOURCES;

fn source_has_hot_search(source: &str) -> bool {
    matches!(source, "kw" | "kg" | "tx" | "wy" | "mg" | "au")
}

/// 对应 `hotSearch/action.ts`。
#[derive(Debug, Clone, Default)]
pub struct HotSearchActions;

impl HotSearchActions {
    /// 非 all 源：保存截断后的前 20 条并返回。
    pub fn set_list(
        source_list: &mut BTreeMap<String, Vec<String>>,
        source: &str,
        list: &[String],
    ) -> Vec<String> {
        let sliced: Vec<String> = list.iter().take(20).cloned().collect();
        source_list.insert(source.to_string(), sliced.clone());
        sliced
    }

    /// all 源：缓存空源首 20 条、按去重词累计跨源词频，再按词名升序 + 词频降序稳定排序，
    /// 输出上限 `sources.length * 10`，写入 `sourceList.all`。
    pub fn set_lists(
        sources: &[String],
        source_list: &mut BTreeMap<String, Vec<String>>,
        lists: &[(String, Vec<String>)],
    ) -> Vec<String> {
        let mut words_map: Vec<(String, u32)> = Vec::new();
        let mut index_map: HashMap<String, usize> = HashMap::new();
        for (source, list) in lists {
            let is_empty = source_list
                .get(source)
                .map(|v| v.is_empty())
                .unwrap_or(true);
            if is_empty {
                source_list.insert(
                    source.clone(),
                    list.iter().take(20).cloned().collect::<Vec<String>>(),
                );
            }
            for raw in list {
                let item = raw.trim().to_string();
                if let Some(&idx) = index_map.get(&item) {
                    words_map[idx].1 += 1;
                } else {
                    index_map.insert(item.clone(), words_map.len());
                    words_map.push((item, 1));
                }
            }
        }
        words_map.sort_by(|a, b| a.0.cmp(&b.0));
        words_map.sort_by(|a, b| b.1.cmp(&a.1));
        let max_len = sources.len() * 10;
        let words: Vec<String> = words_map
            .into_iter()
            .take(max_len)
            .map(|(word, _)| word)
            .collect();
        source_list.insert("all".to_string(), words.clone());
        words
    }

    pub fn clear_list(source_list: &mut BTreeMap<String, Vec<String>>, source: &str) {
        source_list.insert(source.to_string(), Vec::new());
    }
}

#[derive(Debug, Clone)]
pub struct HotSearchState {
    pub sources: Vec<String>,
    pub source_list: BTreeMap<String, Vec<String>>,
}

impl Default for HotSearchState {
    fn default() -> Self {
        Self::new()
    }
}

impl HotSearchState {
    pub fn new() -> Self {
        let mut sources = Vec::new();
        let mut source_list = BTreeMap::new();
        for (id, _) in ALL_SOURCES {
            if !is_playback_source_enabled(id) || !source_has_hot_search(id) {
                continue;
            }
            sources.push(id.to_string());
            source_list.insert(id.to_string(), Vec::new());
        }
        sources.push("all".to_string());
        source_list.insert("all".to_string(), Vec::new());
        Self {
            sources,
            source_list,
        }
    }

    pub fn set_list(&mut self, source: &str, list: &[String]) -> Vec<String> {
        HotSearchActions::set_list(&mut self.source_list, source, list)
    }

    pub fn set_lists(&mut self, lists: &[(String, Vec<String>)]) -> Vec<String> {
        HotSearchActions::set_lists(&self.sources, &mut self.source_list, lists)
    }

    pub fn clear_list(&mut self, source: &str) {
        HotSearchActions::clear_list(&mut self.source_list, source);
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "sources": self.sources,
            "sourceList": self.source_list,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initializes_sources_and_slices_twenty() {
        let mut state = HotSearchState::new();
        assert_eq!(state.sources, vec!["kw", "kg", "tx", "wy", "mg", "all"]);
        assert!(state.source_list["all"].is_empty());
        let items: Vec<String> = (0..25).map(|i| format!("w{i}")).collect();
        let saved = state.set_list("kw", &items);
        assert_eq!(saved.len(), 20);
        assert_eq!(state.source_list["kw"], saved);
        state.clear_list("kw");
        assert!(state.source_list["kw"].is_empty());
    }

    #[test]
    fn aggregates_lists_with_word_count_sort_and_cap() {
        let mut state = HotSearchState::new();
        let lists = vec![
            ("kw".to_string(), vec![" 晴天 ".to_string(), "七里香".to_string()]),
            ("kg".to_string(), vec!["晴天".to_string(), "夜曲".to_string(), "七里香".to_string()]),
            ("tx".to_string(), vec!["晴天".to_string()]),
        ];
        let words = state.set_lists(&lists);
        // 词频：晴天 3、七里香 2、夜曲 1；同频按词名升序。
        assert_eq!(words, vec!["晴天", "七里香", "夜曲"]);
        // 原列表 trim 后存储前 20，不改写已有非空缓存。
        assert_eq!(state.source_list["kw"], vec![" 晴天 ", "七里香"]);

        // 上限 sources.len()*10 = 60。
        let lots: Vec<(String, Vec<String>)> = vec![(
            "kw".to_string(),
            (0..100).map(|i| format!("x{i}")).collect(),
        )];
        let words = state.set_lists(&lots);
        assert_eq!(words.len(), 60);
    }

    #[test]
    fn does_not_overwrite_non_empty_source_cache() {
        let mut state = HotSearchState::new();
        state.set_list("kw", &["cached".to_string()]);
        state.set_lists(&[("kw".to_string(), vec!["new".to_string()])]);
        assert_eq!(state.source_list["kw"], vec!["cached"]);
    }
}