//! 对应原 `src/core/player/utils.ts` 的 `filterMusicList`（纯函数队列过滤）。
//! 已播放过滤、不喜欢规则、下线音源过滤与当前曲索引修正保持原版行为。

use std::collections::HashSet;

use serde_json::{json, Value};

use crate::config::constant::{SPLIT_CHAR_DISLIKE_NAME, SPLIT_CHAR_DISLIKE_NAME_ALIAS};
use crate::config::source_availability::is_playback_source_enabled;
use crate::utils::js::{js_string, js_truthy};

fn obj<'a>(v: &'a Value) -> Option<&'a serde_json::Map<String, Value>> {
    v.as_object()
}

fn item_id(v: &Value) -> Option<&Value> {
    obj(v)?.get("id")
}

fn loose_id_eq(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a, b) {
        (Some(x), Some(y)) => x == y,
        (None, Some(Value::Null)) | (Some(Value::Null), None) => true,
        (None, None) => true,
        _ => false,
    }
}

fn has_progress(v: &Value) -> bool {
    obj(v).map(|o| o.contains_key("progress")).unwrap_or(false)
}

fn normalize_dislike_field(v: Option<&Value>) -> String {
    let raw = match v {
        None | Some(Value::Null) => String::new(),
        Some(v) => js_string(Some(v)),
    };
    raw.replace(SPLIT_CHAR_DISLIKE_NAME, SPLIT_CHAR_DISLIKE_NAME_ALIAS)
        .to_lowercase()
        .trim()
        .to_string()
}

fn js_splice_remove<T>(list: &mut Vec<T>, index: isize) {
    if list.is_empty() {
        return;
    }
    let mut idx = index;
    if idx < 0 {
        idx = list.len() as isize + idx;
        if idx < 0 {
            idx = 0;
        }
    }
    if (idx as usize) < list.len() {
        list.remove(idx as usize);
    }
}

#[derive(Debug, Clone, Default)]
pub struct DislikeLookup {
    pub names: HashSet<String>,
    pub music_names: HashSet<String>,
    pub singer_names: HashSet<String>,
}

impl DislikeLookup {
    fn has_dislike(&self, info: &Value) -> bool {
        let name = normalize_dislike_field(obj(info).and_then(|o| o.get("name")));
        let singer = normalize_dislike_field(obj(info).and_then(|o| o.get("singer")));
        self.music_names.contains(&name)
            || self.singer_names.contains(&singer)
            || self.names.contains(&format!(
                "{name}{SPLIT_CHAR_DISLIKE_NAME}{singer}"
            ))
    }
}

#[derive(Debug, Clone, Default)]
pub struct FilterMusicListInput {
    pub played_list: Vec<Value>,
    pub list_id: String,
    pub list: Vec<Value>,
    pub player_music_info: Option<Value>,
    pub dislike_info: DislikeLookup,
    pub is_next: bool,
}

#[derive(Debug, Clone, Default)]
pub struct FilterMusicListResult {
    pub filtered_list: Vec<Value>,
    pub can_play_list: Vec<Value>,
    pub player_index: isize,
}

/// 对应原 `filterMusicList`。
pub fn filter_music_list(input: &FilterMusicListInput) -> FilterMusicListResult {
    let mut filtered_played_list: Vec<Value> = input
        .played_list
        .iter()
        .filter(|pm| {
            let Some(o) = obj(pm) else { return false };
            let list_id_match = o
                .get("listId")
                .map(|v| v.as_str() == Some(input.list_id.as_str()))
                .unwrap_or(false);
            let not_temp = !o.get("isTempPlay").map(js_truthy).unwrap_or(false);
            list_id_match && not_temp
        })
        .filter_map(|pm| obj(pm).and_then(|o| o.get("musicInfo")).cloned())
        .collect();

    let player_id = input.player_music_info.as_ref().and_then(item_id);
    let mut can_play_list: Vec<Value> = Vec::new();
    let mut is_dislike = false;
    let filtered_list: Vec<Value> = input
        .list
        .iter()
        .filter(|s| {
            if has_progress(s) {
                if !obj(s)
                    .and_then(|o| o.get("isComplate"))
                    .map(js_truthy)
                    .unwrap_or(false)
                {
                    return false;
                }
            } else {
                let source = obj(s)
                    .and_then(|o| o.get("source"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if !is_playback_source_enabled(source) {
                    return false;
                }
                if input.dislike_info.has_dislike(s) {
                    if !loose_id_eq(item_id(s), player_id) {
                        return false;
                    }
                    is_dislike = true;
                }
            }
            can_play_list.push((*s).clone());
            let pos = filtered_played_list
                .iter()
                .position(|m| loose_id_eq(item_id(m), item_id(s)));
            if let Some(index) = pos {
                filtered_played_list.remove(index);
                return false;
            }
            true
        })
        .cloned()
        .collect();

    let mut filtered_list = filtered_list;
    let mut player_index: isize = -1;
    if let Some(player_info) = input.player_music_info.as_ref() {
        let current_id = item_id(player_info);
        if is_dislike {
            if filtered_list.len() <= 1 {
                if !filtered_list.is_empty() {
                    filtered_list.remove(0);
                }
                if can_play_list.len() > 1 {
                    let current_music_index = can_play_list
                        .iter()
                        .position(|m| loose_id_eq(item_id(m), current_id))
                        .map(|i| i as isize)
                        .unwrap_or(-1);
                    if input.is_next {
                        player_index = current_music_index - 1;
                        if player_index < 0 && can_play_list.len() > 1 {
                            player_index = can_play_list.len() as isize - 2;
                        }
                    } else {
                        player_index = current_music_index;
                        if can_play_list.len() <= 1 {
                            player_index = -1;
                        }
                    }
                    js_splice_remove(&mut can_play_list, current_music_index);
                } else if !can_play_list.is_empty() {
                    can_play_list.remove(0);
                }
            } else {
                let current_music_index = filtered_list
                    .iter()
                    .position(|m| loose_id_eq(item_id(m), current_id))
                    .map(|i| i as isize)
                    .unwrap_or(-1);
                if input.is_next {
                    player_index = current_music_index - 1;
                    if player_index < 0 && filtered_list.len() > 1 {
                        player_index = filtered_list.len() as isize - 2;
                    }
                } else {
                    player_index = current_music_index;
                    if filtered_list.len() <= 1 {
                        player_index = -1;
                    }
                }
                js_splice_remove(&mut filtered_list, current_music_index);
            }
        } else {
            let lookup_list = if filtered_list.is_empty() {
                &can_play_list
            } else {
                &filtered_list
            };
            player_index = lookup_list
                .iter()
                .position(|m| loose_id_eq(item_id(m), current_id))
                .map(|i| i as isize)
                .unwrap_or(-1);
        }
    }
    FilterMusicListResult {
        filtered_list,
        can_play_list,
        player_index,
    }
}

/// 对应原 `filterList`：若过滤后为空且存在已播放记录，应清空已播放记录并返回 canPlayList。
pub struct FilterListOutcome {
    pub filtered_list: Vec<Value>,
    pub player_index: isize,
    pub clear_played_list: bool,
}

pub fn filter_list(input: &FilterMusicListInput) -> FilterListOutcome {
    let FilterMusicListResult {
        filtered_list,
        can_play_list,
        player_index,
    } = filter_music_list(input);
    if filtered_list.is_empty() && !input.played_list.is_empty() {
        FilterListOutcome {
            filtered_list: can_play_list,
            player_index,
            clear_played_list: true,
        }
    } else {
        FilterListOutcome {
            filtered_list,
            player_index,
            clear_played_list: false,
        }
    }
}

#[allow(dead_code)]
fn _keep_json() -> Value {
    json!(null)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_played_disliked_and_disabled_sources() {
        let played = vec![json!({"listId": "default", "isTempPlay": false, "musicInfo": {"id": "p1"}})];
        let list = vec![
            json!({"id": "p1", "name": "Played", "singer": "A", "source": "kw"}),
            json!({"id": "d1", "name": "讨厌@歌手", "singer": "Bad", "source": "kw"}),
            json!({"id": "au1", "name": "Audius", "singer": "X", "source": "au"}),
            json!({"id": "k1", "name": "Keep", "singer": "B", "source": "kw"}),
        ];
        let mut names = HashSet::new();
        names.insert("讨厌#歌手@bad".to_string());
        let input = FilterMusicListInput {
            played_list: played,
            list_id: "default".to_string(),
            list,
            player_music_info: Some(json!({"id": "k1"})),
            dislike_info: DislikeLookup { names, music_names: HashSet::new(), singer_names: HashSet::new() },
            is_next: true,
        };
        let res = filter_music_list(&input);
        assert_eq!(res.filtered_list.iter().map(|v| v["id"].as_str().unwrap()).collect::<Vec<_>>(), vec!["k1"]);
        assert_eq!(res.can_play_list.len(), 2); // d1? no: d1 rejected, au rejected -> p1 + k1
        assert_eq!(res.player_index, 0);
    }

    #[test]
    fn keeps_current_disliked_track_and_moves_index() {
        let list = vec![
            json!({"id": "a", "name": "A", "singer": "s", "source": "kw"}),
            json!({"id": "cur", "name": "讨厌", "singer": "s", "source": "kw"}),
            json!({"id": "c", "name": "C", "singer": "s", "source": "kw"}),
        ];
        let mut music_names = HashSet::new();
        music_names.insert("讨厌".to_string());
        let input = FilterMusicListInput {
            played_list: vec![],
            list_id: "default".to_string(),
            list,
            player_music_info: Some(json!({"id": "cur"})),
            dislike_info: DislikeLookup { names: HashSet::new(), music_names, singer_names: HashSet::new() },
            is_next: true,
        };
        let res = filter_music_list(&input);
        assert_eq!(res.filtered_list.len(), 2);
        assert_eq!(res.player_index, 0);
        let outcome = filter_list(&input);
        assert!(!outcome.clear_played_list);
    }

    #[test]
    fn clearing_played_when_all_filtered_out() {
        let input = FilterMusicListInput {
            played_list: vec![json!({"listId": "default", "isTempPlay": false, "musicInfo": {"id": "x"}})],
            list_id: "default".to_string(),
            list: vec![json!({"id": "x", "name": "X", "singer": "S", "source": "kw"})],
            player_music_info: None,
            dislike_info: DislikeLookup::default(),
            is_next: false,
        };
        let outcome = filter_list(&input);
        assert!(outcome.clear_played_list);
        assert_eq!(outcome.filtered_list.len(), 1);
    }
}