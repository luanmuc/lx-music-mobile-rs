//! 对应原 `src/config/constant.ts` 的业务常量。
#![allow(dead_code)]

use serde_json::{json, Map, Value};

pub const HEADER_HEIGHT: i64 = 42;
pub const LIST_ITEM_HEIGHT: i64 = 54;
pub const LIST_SCROLL_POSITION_KEY: &str = "__LIST_SCROLL_POSITION_KEY__";

pub const SPLIT_CHAR_DISLIKE_NAME: &str = "@";
pub const SPLIT_CHAR_DISLIKE_NAME_ALIAS: &str = "#";

// 试听列表（default）已下线：仅用于识别并丢弃旧本地数据、旧备份与旧同步协议里的历史条目。
pub const LEGACY_DEFAULT_LIST_ID: &str = "default";
pub const LIST_IDS_LOVE: &str = "love";
pub const LIST_IDS_TEMP: &str = "temp";
pub const LIST_IDS_DOWNLOAD: &str = "download";

pub struct StorageDataPrefix {
    pub setting: &'static str,
    pub user_list: &'static str,
    pub view_prev_state: &'static str,
    pub list: &'static str,
    pub list_scroll_position: &'static str,
    pub list_prev_select_id: &'static str,
    pub lyric: &'static str,
    pub music_url: &'static str,
    pub music_source: &'static str,
    pub music_other_source: &'static str,
    pub play_info: &'static str,
    pub open_storage_path: &'static str,
    pub selected_managed_folder: &'static str,
    pub notification_tip_enable: &'static str,
    pub startup_permission_tip: &'static str,
    pub download_list: &'static str,
    pub ignoring_battery_optimization_tip_enable: &'static str,
    pub search_history_list: &'static str,
    pub list_update_info: &'static str,
    pub ignore_version: &'static str,
    pub ignore_version_fail_tip_time: &'static str,
    pub official_version_shown: &'static str,
    pub leaderboard_setting: &'static str,
    pub songlist_setting: &'static str,
    pub search_setting: &'static str,
    pub font_size: &'static str,
    pub theme: &'static str,
    pub cheat_tip: &'static str,
    pub remote_lyric_tip: &'static str,
    pub dislike_list: &'static str,
    pub user_api: &'static str,
}

pub const STORAGE_DATA_PREFIX: StorageDataPrefix = StorageDataPrefix {
    setting: "@setting_v1",
    user_list: "@user_list",
    view_prev_state: "@view_prev_state",
    list: "@list__",
    list_scroll_position: "@list_scroll_position",
    list_prev_select_id: "@list_prev_select_id",
    lyric: "@lyric__",
    music_url: "@music_url_v2__",
    music_source: "@music_source_v2__",
    music_other_source: "@music_other_source__",
    play_info: "@play_info",
    open_storage_path: "@open_storage_path",
    selected_managed_folder: "@selected_managed_folder",
    notification_tip_enable: "@notification_tip_enable",
    startup_permission_tip: "@startup_permission_tip",
    download_list: "@download_list",
    ignoring_battery_optimization_tip_enable: "@ignoring_battery_optimization_tip_enable",
    search_history_list: "@search_history_list",
    list_update_info: "@list_update_info",
    ignore_version: "@ignore_version",
    ignore_version_fail_tip_time: "@ignore_version_fail_tip_time",
    official_version_shown: "@official_version_shown",
    leaderboard_setting: "@leaderboard_setting",
    songlist_setting: "@songist_setting",
    search_setting: "@search_setting",
    font_size: "@font_size",
    theme: "@theme",
    cheat_tip: "@cheat_tip",
    remote_lyric_tip: "@remote_lyric_tip",
    dislike_list: "@dislike_list",
    user_api: "@user_api__",
};

pub struct StorageDataPrefixOld {
    pub setting: &'static str,
    pub list: &'static str,
    pub list_position: &'static str,
    pub list_sort: &'static str,
    pub play_info: &'static str,
    pub notification_tip_enable: &'static str,
}

pub const STORAGE_DATA_PREFIX_OLD: StorageDataPrefixOld = StorageDataPrefixOld {
    setting: "@setting",
    list: "@list__",
    list_position: "@listposition__",
    list_sort: "@listsort__",
    play_info: "@play_info",
    notification_tip_enable: "@notification_tip_enable",
};

pub const APP_PROVIDER_NAME: &str = "com.luanmuc.lxmusic.provider";

pub const NAV_MENUS: &[(&str, &str)] = &[
    ("nav_search", "search-2"),
    ("nav_songlist", "album"),
    ("nav_top", "leaderboard"),
    ("nav_love", "love"),
    ("nav_download", "download-2"),
    ("nav_setting", "setting"),
    ("nav_health", "available_updates"),
    ("nav_source", "list-order"),
];

pub const LXM_FILE_EXT_RXP: &[&str] = &["json", "lxmc", "bin"];
pub const USER_API_SOURCE_FILE_EXT_RXP: &[&str] = &["js"];

pub const MUSIC_TOGGLE_MODE_LIST: &[&str] = &["listLoop", "random", "list", "singleLoop", "none"];

pub fn default_setting_constants() -> Map<String, Value> {
    let mut map = Map::new();
    map.insert(
        "leaderboard".to_string(),
        json!({
            "source": "kw",
            "boardId": "kw__16",
        }),
    );
    map.insert(
        "songList".to_string(),
        json!({
            "source": "kw",
            "sortId": "new",
            "tagName": "",
            "tagId": "",
        }),
    );
    map.insert(
        "search".to_string(),
        json!({
            "temp_source": "kw",
            "source": "all",
            "type": "music",
        }),
    );
    map.insert(
        "viewPrevState".to_string(),
        json!({
            "id": "nav_top",
        }),
    );
    map
}