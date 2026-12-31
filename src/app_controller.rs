//! App 级集成控制器：把已移植的设置/列表/音源服务/在线取链/搜索/榜单/歌单/播放状态
//! 接到同一份运行状态上，供 Slint UI 与后台工作线程调用。
//!
//! 所有 UI 可变状态只在主线程持有；网络/QuickJS/取链等耗时动作由 `app_worker` 执行后
//! 通过通道回传主线程应用（对应原版异步事件到 store 的更新）。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Map, Value};

use crate::config::constant::{LIST_IDS_LOVE, LIST_IDS_TEMP};
use crate::core::player::permission_prompt::{self, PermissionPromptKind, PermissionPromptTexts};
use crate::core::api_source::{ApiInitPromiseWaiter, UserApiController, UserApiControllerEvent};
use crate::core::builtin_source::{
    compare_source_versions, decide_pending_builtin_switch, parse_source_version,
    resolve_builtin_target, resolve_source_update_baseline, BuiltinTargetReason,
    BuiltinTargetSource, PendingBuiltinSwitchAction, SourceUpdateBaselineInput,
    BUILTIN_SOURCE_NAME, BUILTIN_SOURCE_STORAGE_KEYS,
};
use crate::core::source_update::SourceUpdateFetchError;
use crate::core::mylist_tools::{
    filter_duplicate_music, remove_duplicate_group, sort_list_music_info, DuplicateMusicItem,
};
use crate::core::common::CommonCore;
use crate::core::data_store::DataStore;
use crate::core::dislike_list::DislikeCore;
use crate::core::health_log_runtime::HealthLogRuntime;
use crate::core::list::ListCore;
use crate::core::local_media::build_local_music_info_by_file_path;
use crate::core::lxmc::{build_export_list_payload, export_list_file_path, read_list_part, write_lxmc_file, ListPartRead};
use crate::core::path_browser::{
    browse_dir, create_folder, external_storage_roots, is_readable_path, validate_new_folder_name,
    validate_storage_path_input, PathItem,
};
use crate::core::music::online::{MusicUrlOutcome, OnlineMusicService};
use crate::core::music::play_quality::get_available_qualitys;
use crate::core::music::user_api_sdk::UserApiMusicSdk;
use crate::core::player::init_events::{PreloadBegin, PreloadNextController};
use crate::core::player::play_count::PlayCountTracker;
use crate::core::player::play_transitions::{get_fade_target_volume, get_track_change_fade_ms};
use crate::core::player::repeat_mode::mode_to_native;
use crate::core::player::timeout_exit::{TimeoutExitController, TimeoutExitPlatform};
use crate::core::player::volume_fade::{
    FadeStartOutcome, FadeTickOutcome, VolumeFadeController, VolumeFadePlatform,
};
use crate::core::theme::{self, ThemePalette};
use crate::core::runtime_log::{LogCategory, RuntimeLog};
use crate::core::user_api::UserApiStore;
use crate::core::user_api_service::UserApiClient;
use crate::core::user_api_service::{UserApiServiceEvent, UserApiServiceOptions};
use crate::plugins::android_player as bridge;
use crate::plugins::storage::Storage;
use crate::utils::common::{similar, sort_insert};
use crate::utils::dislike_manage::DislikeMusicInfo;
use crate::utils::js::{js_string, js_truthy};
use crate::utils::music_sdk::{HttpSdkClient, SdkHttp};

pub const APP_VERSION: &str = "1.9.4-b27";
/// 原版 `MaxCache.tsx` 的输入上限（MB）。
pub const CACHE_SIZE_MAX_MB: i64 = 1024 * 1024 * 1024;

/// 对应原版 `player.ts playerInitial`：`setting['player.cacheSize'] ? parseInt(...) : 0`。
/// 返回 MB 值（负数按 0 处理），供 Android Media3 初始化缓存上限使用。
pub fn cache_size_mb_from_value(value: Option<&Value>) -> i64 {
    let Some(value) = value else { return 0 };
    let text = match value {
        Value::String(s) if !s.is_empty() => s.clone(),
        Value::Number(n) => {
            let v = n.as_f64().unwrap_or(0.0);
            if v == 0.0 {
                return 0;
            }
            n.to_string()
        }
        _ => return 0,
    };
    let trimmed = text.trim_start();
    let (neg, rest) = if let Some(r) = trimmed.strip_prefix('-') {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix('+') {
        (false, r)
    } else {
        (false, trimmed)
    };
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return 0;
    }
    let mut n = 0i64;
    for ch in digits.bytes() {
        n = n.saturating_mul(10).saturating_add((ch - b'0') as i64);
    }
    if neg {
        return 0;
    }
    n.clamp(0, CACHE_SIZE_MAX_MB)
}

/// 构建期内置的音源文件（B27 对应定制聚合音源快照）。
pub fn builtin_source_script() -> &'static str {
    include_str!("../assets/builtin_source.js")
}

#[derive(Debug, Clone)]
pub struct LyricLine {
    pub time_ms: f64,
    pub text: String,
    pub translation: String,
    pub roma: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadStartOutcome {
    Added,
    AlreadyDone,
    InQueue,
}

#[derive(Debug, Clone)]
pub struct PlayRequest {
    pub seq: u64,
    pub music_info: Value,
}

/// 主链路派发给后台 worker 的下一首预加载请求（对应 B27 preloadNextMusic.ts）。
#[derive(Debug, Clone)]
pub struct PreloadNextRequest {
    pub seq: u64,
    pub music_info: Value,
}

/// 切歌淡入淡出完成后要执行的切歌动作（对应原版 `playNext`/`playPrev`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingTrackAction {
    Next { manual: bool },
    Prev { manual: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackFadePhase {
    FadingOut,
    /// 淡出结束，等待宿主切歌并在新曲起播后淡入。
    SwitchPending,
    FadingIn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackFadeStart {
    /// 未开启淡入淡出或播放器未就绪：调用方按原方式立即切歌。
    Immediate,
    /// 已开始淡出（或单帧淡出完成待切歌），由主循环推进并在就绪时执行切歌。
    Started,
    /// 已有切歌正在等待/取链，忽略重复触发。
    Ignored,
}

#[derive(Debug, Clone, PartialEq)]
struct TrackFadeState {
    phase: TrackFadePhase,
    action: Option<PendingTrackAction>,
    target_volume: f64,
    fade_ms: f64,
}

/// 对应 Source.tsx「更新音源」在完整性校验前算好的目标与版本基线。
#[derive(Debug, Clone)]
pub struct SourceUpdatePlan {
    pub script: String,
    pub version: String,
    pub local_version: String,
    pub target_id: String,
    pub target_reason: BuiltinTargetReason,
    pub stored_builtin_id: String,
}

/// 确认更新后等待 8 秒 init 的结果回收所需的上下文。
#[derive(Debug, Clone)]
pub enum SourceUpdateReloadKind {
    Existing {
        target_id: String,
        version: String,
    },
    New {
        new_id: String,
        old_builtin_id: String,
        version: String,
    },
}

/// 检查结果回传 UI 后的下一步：需要完整性校验或结束。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceUpdateNextStep {
    None,
    Verify { script: String, version: String },
}

/// 我的列表行菜单触发的通用确认弹窗动作（对应 confirmDialog 回调）。
#[derive(Debug, Clone)]
pub enum MylistConfirmAction {
    Remove {
        list_id: String,
        ids: Vec<String>,
        exit_multi: bool,
    },
    Dislike {
        music: Value,
    },
    /// 列表菜单「移除」：确认后 `removeUserList([id])`。
    RemoveList {
        list_id: String,
    },
    /// 重复歌曲弹窗多选删除确认：确认后落库 `ids` 并清理弹窗本地分组列表。
    DuplicateRemove {
        list_id: String,
        ids: Vec<String>,
    },
    /// 列表菜单「更新」确认：确认后走在线歌单/榜单全量抓取并覆盖当前列表。
    SyncList {
        list_id: String,
        list_name: String,
        source: String,
        source_list_id: String,
    },
    /// 单列表导入冲突：确认「覆盖掉」→ 覆盖本地列表；取消「不要啊」→ 改 ID 后缀新建。
    ImportConflict {
        payload: Value,
        position: usize,
    },
    /// 换源命中重复歌曲二次确认：确认后按已选候选覆盖旧歌曲。
    ToggleSourceDuplicate,
    /// UserApiEditModal 删除自定义源确认。
    RemoveSource {
        id: String,
        name: String,
    },
    /// 深链文件导入列表确认（json/lxmc）。
    DeepLinkImportList {
        path: String,
    },
    /// 深链文件导入自定义源确认（js）。
    DeepLinkImportSource {
        path: String,
    },
}

/// 列表菜单可用态（ListMenu.tsx handleSetMenu）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MylistListMenuState {
    pub rename_enabled: bool,
    pub sync_enabled: bool,
    pub local_file_enabled: bool,
    pub remove_enabled: bool,
}

/// 内置文件选择器确认后的去向（ListImportExport.tsx action）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChoosePathPurpose {
    Import { position: usize },
    Export { list_id: String, list_name: String },
    SelectLocalFile { list_id: String, list_name: String },
    SelectMetadataPic,
    DownloadDir,
    ImportSource,
}

/// MetadataEditModal/MetadataForm 的表单数据（对应原版 Metadata 接口）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MetadataFormData {
    pub name: String,
    pub singer: String,
    pub album_name: String,
    pub pic: String,
    pub lyric: String,
    pub interval: String,
}

/// MusicToggleModal 确认结果（对应原版 handleToggleSource 返回值/副作用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToggleSourceOutcome {
    /// 已换源完成，无需切歌。
    Done,
    /// 目标歌曲已在列表中存在，需二次确认（原版 music_toggle__duplicate_tip）。
    NeedDuplicateConfirm,
    /// 当前播放的正是被替换歌曲，需按 listId/newId 重新起播。
    NeedPlay { list_id: String, music_id: String },
    /// 目标列表不存在或写入失败。
    Error(String),
}

/// 版本检查结果处理分支（对应原版 `core/version.ts checkUpdate`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VersionCheckOutcome {
    Latest,
    New { show_modal: bool },
    Unknown { show_tip: bool },
}

/// 单列表导入首次处理结果。
#[derive(Debug, Clone)]
pub enum ImportListOutcome {
    Created { list_id: String },
    Conflict {
        payload: Value,
        position: usize,
        import_name: String,
        local_name: String,
    },
    UnsupportedType(String),
    Failed(String),
}

/// OnlineList 交互状态（行菜单 / 多选 / 音质选择 / 添加到列表弹窗）。
/// 原版三个使用 OnlineList 的页面（排行榜、搜索、歌单详情）各自持有独立的列表组件状态，
/// 因此这里按 scope 分开保存，共享同一套 `core/OnlineList` 行为。
#[derive(Clone, Debug)]
pub struct OnlineListUiState {
    pub selected: Vec<usize>,
    pub prev_select_index: Option<usize>,
    pub select_mode: String,
    pub select_all: bool,
    pub multi_mode: bool,
    pub menu_index: Option<usize>,
    pub quality_index: Option<usize>,
    pub quality_selected: String,
    pub add_single_index: Option<usize>,
    pub add_multi: bool,
}

impl Default for OnlineListUiState {
    fn default() -> Self {
        Self {
            selected: Vec::new(),
            prev_select_index: None,
            select_mode: "single".to_string(),
            select_all: false,
            multi_mode: false,
            menu_index: None,
            quality_index: None,
            quality_selected: String::new(),
            add_single_index: None,
            add_multi: false,
        }
    }
}

/// 对应原版 `timeoutExit.ts` 的计时器/退出/音量副作用平台适配：
/// 只记录到期时刻与待执行副作用，由主线程 tick 统一落地，避免持锁回调自身。
#[derive(Default)]
struct TimeoutPlatformAdapter {
    now_ms: f64,
    bg_due_ms: Option<f64>,
    fade_due_ms: Option<f64>,
    interval_active: bool,
    effects: Vec<TimeoutPlatformEffect>,
}

#[derive(Debug, Clone)]
enum TimeoutPlatformEffect {
    ExitApp(String),
    SetVolume(f64),
    CancelVolumeFade,
    FadeOutForSleep { fade_ms: f64, from: f64 },
}

impl TimeoutExitPlatform for TimeoutPlatformAdapter {
    fn exit_app(&mut self, reason: &str) {
        self.effects.push(TimeoutPlatformEffect::ExitApp(reason.to_string()));
    }
    fn set_volume(&mut self, volume: f64) {
        self.effects.push(TimeoutPlatformEffect::SetVolume(volume));
    }
    fn cancel_volume_fade(&mut self) {
        self.effects.push(TimeoutPlatformEffect::CancelVolumeFade);
    }
    fn fade_out_for_sleep(&mut self, fade_ms: f64, from: f64) {
        self.effects.push(TimeoutPlatformEffect::FadeOutForSleep { fade_ms, from });
    }
    fn now_ms(&self) -> f64 {
        self.now_ms
    }
    fn set_bg_timeout(&mut self, delay_ms: f64) {
        self.bg_due_ms = Some(self.now_ms + delay_ms);
    }
    fn clear_bg_timeout(&mut self) {
        self.bg_due_ms = None;
    }
    fn set_fade_timeout(&mut self, delay_ms: f64) {
        self.fade_due_ms = Some(self.now_ms + delay_ms);
    }
    fn clear_fade_timeout(&mut self) {
        self.fade_due_ms = None;
    }
    fn start_interval(&mut self) {
        self.interval_active = true;
    }
    fn clear_interval(&mut self) {
        self.interval_active = false;
    }
}

struct BridgeVolumeFadePlatform;

impl VolumeFadePlatform for BridgeVolumeFadePlatform {
    fn is_ready(&self) -> bool {
        bridge::is_connected()
    }
    fn set_volume(&mut self, volume: f64) {
        bridge::set_volume(volume as f32);
    }
}

pub struct AppController {
    pub data: DataStore,
    pub common: CommonCore,
    pub list: ListCore,
    pub user_api: UserApiController,
    pub service_client: UserApiClient,
    pub sdk_http: Arc<dyn SdkHttp>,
    pub online: Arc<OnlineMusicService>,
    pub app_dir: PathBuf,
    pub setting: Map<String, Value>,
    pub active_theme: ThemePalette,
    pub show_all_themes: bool,
    pub is_enable_user_api_log: bool,
    pub log_text: String,
    pub log_modal_open: bool,
    /// 当前日志弹窗查看的分类；空表示全部。
    pub log_modal_category: String,
    /// 最近一次健康诊断报告 JSON（用于复制/上报摘要）。
    pub health_report_json: String,
    pub health_digest_token: String,
    pub health_digest_status: String,
    /// 音源健康页状态（对应原版 Setting/settings/Health.tsx + health/**）。
    pub health_snapshot: Value,
    pub health_sources: Vec<Value>,
    pub health_page_error: String,
    pub health_probe_info: String,
    pub health_summary: crate::core::health_status::HealthSummary,
    pub health_expanded_id: Option<String>,
    pub health_banners: String,
    pub health_banner_risk: String,
    pub health_banner_decline: String,
    pub health_diag_has: bool,
    pub health_diag_open: bool,
    pub health_diag_collapsed: String,
    pub health_diag_coverage: String,
    pub health_diag_coverage_full: bool,
    pub health_diag_detail: String,
    pub health_config_open: bool,
    pub health_config_data: Option<Value>,
    pub health_config_inputs: BTreeMap<String, String>,
    pub health_config_bools: Map<String, Value>,
    pub health_config_secrets: BTreeMap<String, String>,
    pub health_config_secret_dirty: HashSet<String>,
    pub health_config_errors: Map<String, Value>,
    pub health_config_error: String,
    /// 单源探测结果确认待应用（probeOne 的二次确认）与全局探测确认。
    pub pending_health_probe_id: Option<String>,
    pub pending_health_probe_outcome: String,
    pub pending_health_probe_all: bool,
    pub license_camera_denied: bool,
    pub license_busy: bool,
    pub license_error: String,
    pub license_message: String,
    /// 自定义源在线导入弹窗状态（对应 ScriptImportOnline）。
    pub source_online_open: bool,
    pub source_online_url: String,
    pub source_online_loading: bool,
    pub source_online_pending_url: String,
    /// Source.tsx「更新音源」状态机。
    pub source_update_doing: bool,
    pub source_update_plan: Option<SourceUpdatePlan>,
    pub source_update_reload: Option<SourceUpdateReloadKind>,
    pub source_update_confirm_open: bool,
    pub source_update_confirm_title: String,
    pub source_update_confirm_message: String,
    pub log_modal_title: String,
    pub log_modal_has_text: bool,
    pub runtime_log: RuntimeLog,
    pub pending_cache_action: Option<String>,
    user_api_events: Option<Receiver<UserApiControllerEvent>>,

    // 搜索/页面状态
    pub search_source: String,
    pub search_type: String,
    pub search_query: String,
    pub search_songs: Vec<Value>,
    pub search_songlists: Vec<Value>,
    pub search_history: Vec<String>,
    pub hot_search: Vec<String>,
    pub search_page: u32,
    pub search_has_more: bool,
    pub search_status: String,
    pub search_tips_allowed: bool,
    pub search_seq: u64,
    // 排行榜（对应原版 store/leaderboard/state.ts、core/leaderboard.ts 与 Leaderboard/Vertical）
    pub leaderboard_source: String,
    pub leaderboard_board_id: String,
    pub leaderboard_active_board_id: String,
    pub leaderboard_board_name: String,
    pub leaderboard_boards: Vec<Value>,
    pub leaderboard_boards_seq: u64,
    pub leaderboard_detail_info: Value,
    pub leaderboard_songs: Vec<Value>,
    pub leaderboard_detail_status: String,
    pub leaderboard_detail_seq: u64,
    pub leaderboard_collect_pending: bool,
    // OnlineList 交互状态按 scope（leaderboard / search / songlist_detail）分开；
    // online_scope 指向当前共享弹窗（音质选择 / 添加列表）所属的列表。
    pub leaderboard_ui: OnlineListUiState,
    pub search_ui: OnlineListUiState,
    pub songlist_detail_ui: OnlineListUiState,
    pub online_scope: String,
    pub pending_new_list_name: Option<String>,
    /// 抽屉菜单「新建列表」的同名确认场景需要记录插入位置；为 None 表示普通添加到列表弹窗的新建。
    pub pending_new_list_position: Option<usize>,
    pub songlist_detail_source: String,
    pub songlist_detail_id: String,
    pub songlist_detail_route: Value,
    pub songlist_detail_info: Value,
    pub songlist_detail_songs: Vec<Value>,
    pub songlist_detail_page: u32,
    pub songlist_detail_max_page: u32,
    pub songlist_detail_status: String,
    pub songlist_detail_seq: u64,
    pub songlist_collect_pending: bool,
    pub pending_collect_update: Option<Value>,
    // 歌单广场（对应原版 store/songlist + SongList/Content.tsx 的 songlistInfo）
    pub songlist_source: String,
    pub songlist_sort_id: String,
    pub songlist_tag_id: String,
    pub songlist_tag_name: String,
    pub songlist_list: Vec<Value>,
    /// 歌单封面本地缓存：远程 `img` URL -> 已下载的本地路径（对应原版 <Image uri> 的图片缓存）。
    pub songlist_covers: HashMap<String, String>,
    /// 正在请求中的封面对应 URL，避免同一列表重复派发下载。
    pub songlist_covers_requesting: HashSet<String>,
    pub songlist_page: u32,
    pub songlist_has_more: bool,
    pub songlist_status: String,
    pub songlist_seq: u64,
    pub songlist_tags_seq: u64,
    pub songlist_tags_loading: bool,
    pub songlist_tags_source: String,
    pub songlist_store_source: String,
    pub songlist_store_sort_id: String,
    pub songlist_store_tag_id: String,
    pub mylist_id: String,
    pub mylist_songs: Vec<Value>,
    pub mylist_ui: OnlineListUiState,
    pub mylist_search_active: bool,
    pub mylist_search_keyword: String,
    pub mylist_search_indices: Vec<usize>,
    pub mylist_add_is_move: bool,
    pub mylist_position_target: Option<usize>,
    pub pending_mylist_confirm: Option<MylistConfirmAction>,
    pub dislike: DislikeCore,
    pub temp_play_list: Vec<Value>,
    // 我的列表抽屉列表管理（MyList/List、ListMenu、ListNameEdit、ListMusicSort、DuplicateMusic）
    pub mylist_drawer_menu_index: Option<usize>,
    pub mylist_name_edit_position: usize,
    pub mylist_name_edit_rename: Option<Value>,
    pub mylist_sort_target_id: Option<String>,
    pub duplicate_list_id: String,
    pub duplicate_list_name: String,
    pub duplicate_items: Vec<DuplicateMusicItem>,
    pub duplicate_selected: Vec<(String, usize)>,
    // MyList 文件选择/导入导出/本地扫描（ListImportExport、ChoosePath、listAction）
    pub choose_path_title: String,
    pub choose_path_cwd: String,
    pub choose_path_dir_only: bool,
    pub choose_path_filter: Vec<String>,
    pub choose_path_items: Vec<PathItem>,
    pub choose_path_parent_stack: Vec<String>,
    pub choose_path_purpose: Option<ChoosePathPurpose>,
    pub pending_storage_resume: Option<String>,
    /// 系统 SAF 文件选择器等待结果 / 失败回退内置选择器确认框。
    pub pending_system_pick: bool,
    pub pending_system_picker_fallback: bool,
    /// 首次启动存储权限说明弹窗 / 永久拒绝「去设置」弹窗。
    pub pending_startup_permission_prompt: bool,
    pub pending_permission_settings_dialog: bool,
    pub permission_wait_ticks: u32,
    // 本地歌曲标签编辑（MetadataEditModal/MetadataForm）
    pub metadata_edit_open: bool,
    pub metadata_edit_processing: bool,
    pub metadata_edit_seq: u64,
    pub metadata_edit_list_id: String,
    pub metadata_edit_music_id: String,
    pub metadata_edit_file_path: String,
    pub metadata_edit_file_name: String,
    pub metadata_edit_original: MetadataFormData,
    pub metadata_edit_form: MetadataFormData,
    pub metadata_edit_matching_pic: bool,
    pub metadata_edit_matching_lyric: bool,
    // 在线歌曲换源（MusicList/MusicToggleModal）
    pub deep_link_songlist_index: Option<i64>,
    pub deep_link_songlist_source: Option<String>,
    pub deep_link_songlist_id: Option<String>,
    pub toggle_source_open: bool,
    pub toggle_source_seq: u64,
    pub toggle_source_loading: bool,
    pub toggle_source_error: bool,
    pub toggle_source_sources: Vec<String>,
    pub toggle_source_active: String,
    pub toggle_source_lists: BTreeMap<String, Vec<Value>>,
    pub toggle_source_selected: Option<Value>,
    pub toggle_source_list_id: String,
    pub toggle_source_original: Value,
    pub toggle_source_duplicate_pending: bool,
    pub health_lines: Vec<String>,
    /// 官方上游版本信息（定制版专属，对应 store/version/state.ts 的 official）。
    pub official_version_latest: Option<String>,
    pub official_version_error: bool,
    pub official_version_checking: bool,
    /// 软件更新页展示状态（对应 store/version 的 versionInfo 子集）。
    pub version_check_latest: Option<String>,
    pub version_check_error: bool,
    pub version_check_is_latest: bool,
    /// 更新弹窗完整状态（对应 store/version/state.ts 的 versionInfo/ignoreVersion/progress）。
    pub version_status: String,
    pub version_checking: bool,
    pub version_is_unknown: bool,
    pub version_new: Option<Value>,
    pub version_ignore: Option<String>,
    pub version_downloaded_path: Option<String>,
    pub version_download_current: u64,
    pub version_download_total: u64,
    /// 安装未知应用权限确认弹窗 / 等待从系统设置页返回。
    pub pending_update_install_permission: bool,
    pub pending_update_install_wait: bool,
    /// 听歌统计（设置页首页底部 PlayCountBlock）。
    pub play_count: PlayCountTracker,
    pub play_count_path: PathBuf,

    // 音源状态
    pub source_status: bool,
    pub source_message: String,
    pub source_apis: usize,
    pub source_version: String,

    // 播放状态
    pub queue: Vec<Value>,
    pub queue_index: usize,
    pub queue_list_id: Option<String>,
    /// 原生 Media3 队列镜像（对应原版 `playList.ts list` 每次 add/remove 后从 `TrackPlayer.getQueue()` 整体拉回）。
    pub native_queue_mirror: Vec<Value>,
    /// 下一首 URL 预加载状态机（对应 B27 `core/init/player/preloadNextMusic.ts`）。
    pub preload_next: PreloadNextController,
    /// `getNextPlayMusicInfo()` 的随机模式预选缓存（对应原版模块级 `randomNextMusicInfo`）。
    pub random_next_music_info: Option<Value>,
    /// 随机播放已播放列表（对应原版 `store/player/state.playedList`）。
    pub played_list: Vec<Value>,
    /// 启动恢复播放：`prepare_play` 需要写回原保存的进度（原版 handleRestorePlay 的 setProgress）。
    pub pending_restore_progress: Option<(f64, f64)>,
    /// 本次取链成功后的队列是否自动播放（正常播放为 true；启动恢复按 player.startupAutoPlay）。
    pub pending_play_autoplay: bool,
    /// 本次队列起点（毫秒）：启动恢复时等于恢复进度（原版 handleRestorePlay 的 setProgress）。
    pub pending_play_start_position_ms: i64,
    /// 当前播放位置/总时长（毫秒），由主循环 Media3 轮询写入；每 2s 节流落盘进度。
    pub play_progress_now_ms: f64,
    pub play_progress_max_ms: f64,
    pub last_progress_save_at_ms: i64,
    pub repeat_mode: String,
    pub play_seq: u64,
    pub current_music: Option<Value>,
    pub current_url: String,
    pub current_quality: String,
    pub current_source_label: String,
    pub current_pic: Option<String>,
    /// 当前曲目取链结果是否低码率/片段子源（通知栏音质/子源标签用，对应 playerState.playLowBitrate/playSource.fragment）。
    pub current_low_bitrate: bool,
    pub current_source_fragment: bool,
    /// 当前曲目原始歌词文本（蓝牙全歌词 `playerState.musicInfo.lrc`）。
    pub current_lrc_raw: String,
    /// 对应原版 `playerState.lastLyric`：最近一次通知栏远程歌词行（`undefined` 表示显示歌名）。
    pub last_remote_lyric: Option<String>,
    /// 最近一次下发到原生通知栏的标题/歌手/专辑签名，避免同值重复 JNI。
    pub last_notification_signature: Option<String>,
    /// 播放详情 MoreBtn「添加列表」暂存的当前歌曲（scope = "playdetail"）。
    pub play_detail_add_music: Option<Value>,
    pub lyric_lines: Vec<LyricLine>,
    pub lyric_index: usize,
    /// 歌词内容代数：每次换歌清空/加载歌词递增，供 UI 拖动进度线状态重置。
    pub lyric_generation: u64,
    pub status_text: String,
    /// PlayerBar 的 Status 文案（原版 player store statusText；不与其他 Toast 混用）。
    pub player_status_text: String,
    pub loading_url: bool,
    /// 首次播放权限提醒（对应原版 handlePlay 首次初始化前的通知/电池优化提醒）。
    pub permission_prompt_kind: Option<PermissionPromptKind>,
    pub permission_prompt_title: String,
    pub permission_prompt_message: String,
    pub permission_prompt_texts: Option<PermissionPromptTexts>,
    pub first_play_permission_checked: bool,
    pub pending_first_play_request: Option<PlayRequest>,
    pub permission_awaiting_resume: Option<PermissionPromptKind>,
    pub permission_resume_due: Option<std::time::Instant>,
    /// 桌面歌词开启缺少悬浮窗权限时的确认框（对应 DesktopLyricEnable）。
    pub pending_overlay_permission_prompt: bool,
    /// 当前下载尝试代次与取消令牌：暂停/删除/重试时立刻置位令牌并移除活动代次，
    /// 让下载线程在 100ms 内中断且忽略迟到的进度/结果（对应原版下载取消语义）。
    pub download_attempt_seq: u64,
    pub download_active_attempts: BTreeMap<String, u64>,
    pub download_attempt_cancels: BTreeMap<String, (u64, Arc<AtomicBool>)>,
    /// 自动重试队列：(到期时刻, musicInfo, quality, retryCount)。
    pub download_retry_due: Vec<(std::time::Instant, Value, String, u32)>,
    /// 定时关闭（对应原版 core/player/timeoutExit.ts + TimeoutExitEditModal）。
    pub timeout_exit: TimeoutExitController,
    timeout_platform: TimeoutPlatformAdapter,
    pub timeout_exit_is_played_stop: bool,
    pub timeout_exit_modal_open: bool,
    pub timeout_exit_input: String,
    timeout_anchor: std::time::Instant,
    /// 对应原版 `volumeFade.ts` 单例：睡眠渐弱与切歌淡入淡出共用同一实例。
    timeout_fade: VolumeFadeController,
    timeout_fade_next_ms: Option<f64>,
    /// 切歌/恢复淡入淡出状态（`player.fadeOnTrackChange`）。
    track_fade: Option<TrackFadeState>,
}

impl AppController {
    pub fn new(storage: Storage, app_dir: PathBuf) -> Result<Self, String> {
        let data = DataStore::new(storage.clone());
        let mut common = CommonCore::new();
        common.init_setting(&data)?;

        let store = Arc::new(Mutex::new(UserApiStore::new()));
        let setting_value = Arc::new(Mutex::new(Value::Object(common.setting.setting.clone())));
        let options = UserApiServiceOptions::new("").with_storage(storage.clone());
        let (user_api, user_api_events) =
            UserApiController::new(data.clone(), store, setting_value.clone(), options)?;

        let now_ms = chrono::Utc::now().timestamp_millis();
        let script = builtin_source_script();
        let _outcome = user_api.startup_user_apis(
            Some(script),
            APP_VERSION,
            true,
            now_ms,
            "zh_cn",
            "001",
        );
        if let Some(obj) = setting_value.lock().unwrap().as_object() {
            common.setting.setting = obj.clone();
        }
        // 持久化启动阶段写回的 common.apiSource，避免下次启动丢失当前音源。
        let _ = common.update_setting(&data, &Map::new());

        let service_client = user_api.service_client();
        let snap = service_client.snapshot();
        let sdk_http: Arc<dyn SdkHttp> = Arc::new(HttpSdkClient::new(APP_VERSION));
        let music_sdk = Arc::new(
            UserApiMusicSdk::new(service_client.clone()).with_builtin_platform_adapters(APP_VERSION),
        );
        let private_logs = app_dir.join("logs");
        let public_logs = crate::plugins::permissions::public_download_dir()
            .map(|dir| PathBuf::from(dir).join("lx-music").join("logs"));
        let runtime_log = RuntimeLog::resolve(public_logs, private_logs);
        let health = HealthLogRuntime::new(runtime_log.dir());
        let online = Arc::new(
            OnlineMusicService::new(
                data.clone(),
                music_sdk,
                health,
                Value::Object(common.setting.setting.clone()),
                snap.quality_list.clone(),
                snap.fallback_owners.clone(),
                Arc::new(|| true),
            )
            .with_api_init_gate(user_api.gate()),
        );

        let mut list = ListCore::new();
        let user_lists = list.get_user_lists(&data);
        list.set_user_list(user_lists);
        let saved_id = data.get_list_prev_select_id();
        let active_id = if list.state.all_list.iter().any(|info| {
            info.get("id").and_then(Value::as_str) == Some(saved_id.as_str())
        }) {
            saved_id
        } else {
            LIST_IDS_LOVE.to_string()
        };
        list.state.set_active_list(&active_id);
        list.get_list_musics(&data, LIST_IDS_LOVE);
        let mylist_songs = list.get_list_musics(&data, &active_id);
        list.set_add_music_location_type(
            common
                .setting
                .setting
                .get("list.addMusicLocationType")
                .and_then(Value::as_str)
                .unwrap_or("top"),
        );

        let repeat_mode = common
            .setting
            .setting
            .get("player.togglePlayMethod")
            .and_then(Value::as_str)
            .unwrap_or("listLoop")
            .to_string();
        let search_history: Vec<String> = data.get_search_history();
        let search_setting = data.get_search_setting();
        let search_type = match search_setting.get("type").and_then(Value::as_str) {
            Some("songlist") => "songlist".to_string(),
            _ => "music".to_string(),
        };
        let saved_source = search_setting
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or("all");
        let search_source = if saved_source == "all"
            || crate::config::source_availability::is_playback_source_enabled(saved_source)
        {
            saved_source.to_string()
        } else {
            "all".to_string()
        };
        // 对应原版 getSongListSetting()：默认 { source:'kw', sortId:'new', tagName:'', tagId:'' }。
        let song_list_setting = data.get_song_list_setting();
        let saved_sl_source = song_list_setting
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or("kw");
        let songlist_source = if crate::config::source_availability::is_playback_source_enabled(saved_sl_source)
            && crate::utils::music_sdk::songlist::sort_list(saved_sl_source).is_some()
        {
            saved_sl_source.to_string()
        } else {
            "kw".to_string()
        };
        let sorts = crate::utils::music_sdk::songlist::sort_list(&songlist_source)
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default();
        let saved_sort_id = song_list_setting
            .get("sortId")
            .and_then(Value::as_str)
            .unwrap_or("");
        let songlist_sort_id = if sorts.iter().any(|item| item.get("id").and_then(Value::as_str) == Some(saved_sort_id)) {
            saved_sort_id.to_string()
        } else {
            sorts
                .first()
                .and_then(|item| item.get("id"))
                .and_then(Value::as_str)
                .unwrap_or("new")
                .to_string()
        };
        let songlist_tag_id = song_list_setting
            .get("tagId")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let songlist_tag_name = song_list_setting
            .get("tagName")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        // 对应原版 Leaderboard/Vertical useEffect：getLeaderboardSetting() 首次读取默认
        // { source: 'kw', boardId: 'kw__16' }，后续恢复上次保存的设置。
        let leaderboard_setting = data.get_leaderboard_setting();
        let leaderboard_source = leaderboard_setting
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or("kw")
            .to_string();
        let leaderboard_board_id = leaderboard_setting
            .get("boardId")
            .and_then(Value::as_str)
            .unwrap_or("kw__16")
            .to_string();
        let leaderboard_detail_info = crate::store::leaderboard::default_list_detail_info();
        common.state.font_size = data.get_font_size();
        let active_theme = theme::resolve_theme(
            &common.setting.setting,
            crate::plugins::permissions::is_night_mode(),
        );
        let setting = common.setting.setting.clone();
        let mut dislike = DislikeCore::new();
        dislike.get_dislike_info(&data);
        let version_ignore = data.get_ignore_version();
        let mut controller = Self {
            data,
            common,
            list,
            user_api,
            service_client,
            sdk_http,
            online,
            app_dir: app_dir.clone(),
            setting,
            active_theme,
            show_all_themes: false,
            is_enable_user_api_log: true,
            log_text: String::new(),
            log_modal_category: String::new(),
            health_report_json: String::new(),
            health_digest_token: String::new(),
            health_digest_status: String::new(),
            health_snapshot: Value::Null,
            health_sources: Vec::new(),
            health_page_error: String::new(),
            health_probe_info: String::new(),
            health_summary: crate::core::health_status::HealthSummary::default(),
            health_expanded_id: None,
            health_banners: String::new(),
            health_banner_risk: String::new(),
            health_banner_decline: String::new(),
            health_diag_has: false,
            health_diag_open: false,
            health_diag_collapsed: String::new(),
            health_diag_coverage: String::new(),
            health_diag_coverage_full: false,
            health_diag_detail: String::new(),
            health_config_open: false,
            health_config_data: None,
            health_config_inputs: BTreeMap::new(),
            health_config_bools: Map::new(),
            health_config_secrets: BTreeMap::new(),
            health_config_secret_dirty: HashSet::new(),
            health_config_errors: Map::new(),
            health_config_error: String::new(),
            pending_health_probe_id: None,
            pending_health_probe_outcome: String::new(),
            pending_health_probe_all: false,
            license_camera_denied: false,
            license_busy: false,
            license_error: String::new(),
            license_message: String::new(),
            log_modal_open: false,
            source_online_open: false,
            source_online_url: String::new(),
            source_online_loading: false,
            source_online_pending_url: String::new(),
            source_update_doing: false,
            source_update_plan: None,
            source_update_reload: None,
            source_update_confirm_open: false,
            source_update_confirm_title: String::new(),
            source_update_confirm_message: String::new(),
            log_modal_title: String::new(),
            log_modal_has_text: false,
            runtime_log,
            pending_cache_action: None,
            user_api_events: Some(user_api_events),
            search_source,
            search_type,
            search_query: String::new(),
            search_songs: Vec::new(),
            search_songlists: Vec::new(),
            search_history,
            hot_search: Vec::new(),
            search_page: 1,
            search_has_more: false,
            search_status: "idle".to_string(),
            search_tips_allowed: false,
            search_seq: 0,
            leaderboard_source,
            leaderboard_board_id: leaderboard_board_id.clone(),
            leaderboard_active_board_id: leaderboard_board_id,
            leaderboard_board_name: String::new(),
            leaderboard_boards: Vec::new(),
            leaderboard_boards_seq: 0,
            leaderboard_detail_info,
            leaderboard_songs: Vec::new(),
            leaderboard_detail_status: "idle".to_string(),
            leaderboard_detail_seq: 0,
            leaderboard_collect_pending: false,
            leaderboard_ui: OnlineListUiState::default(),
            search_ui: OnlineListUiState::default(),
            songlist_detail_ui: OnlineListUiState::default(),
            online_scope: "leaderboard".to_string(),
            pending_new_list_name: None,
            pending_new_list_position: None,
            songlist_detail_source: String::new(),
            songlist_detail_id: String::new(),
            songlist_detail_route: Value::Object(Map::new()),
            songlist_detail_info: Value::Object(Map::new()),
            songlist_detail_songs: Vec::new(),
            songlist_detail_page: 1,
            songlist_detail_max_page: 1,
            songlist_detail_status: "idle".to_string(),
            songlist_detail_seq: 0,
            songlist_collect_pending: false,
            pending_collect_update: None,
            songlist_source,
            songlist_sort_id,
            songlist_tag_id,
            songlist_tag_name,
            songlist_list: Vec::new(),
            songlist_covers: HashMap::new(),
            songlist_covers_requesting: HashSet::new(),
            songlist_page: 1,
            songlist_has_more: false,
            songlist_status: "idle".to_string(),
            songlist_seq: 0,
            songlist_tags_seq: 0,
            songlist_tags_loading: false,
            songlist_tags_source: String::new(),
            songlist_store_source: String::new(),
            songlist_store_sort_id: String::new(),
            songlist_store_tag_id: String::new(),
            mylist_id: active_id,
            mylist_songs,
            mylist_ui: OnlineListUiState::default(),
            mylist_search_active: false,
            mylist_search_keyword: String::new(),
            mylist_search_indices: Vec::new(),
            mylist_add_is_move: false,
            mylist_position_target: None,
            pending_mylist_confirm: None,
            dislike,
            temp_play_list: Vec::new(),
            mylist_drawer_menu_index: None,
            mylist_name_edit_position: 0,
            mylist_name_edit_rename: None,
            mylist_sort_target_id: None,
            duplicate_list_id: String::new(),
            duplicate_list_name: String::new(),
            duplicate_items: Vec::new(),
            duplicate_selected: Vec::new(),
            choose_path_title: String::new(),
            choose_path_cwd: String::new(),
            choose_path_dir_only: false,
            choose_path_filter: Vec::new(),
            choose_path_items: Vec::new(),
            choose_path_parent_stack: Vec::new(),
            choose_path_purpose: None,
            pending_storage_resume: None,
            pending_system_pick: false,
            pending_system_picker_fallback: false,
            pending_startup_permission_prompt: false,
            pending_permission_settings_dialog: false,
            permission_wait_ticks: 0,
            metadata_edit_open: false,
            metadata_edit_processing: false,
            metadata_edit_seq: 0,
            metadata_edit_list_id: String::new(),
            metadata_edit_music_id: String::new(),
            metadata_edit_file_path: String::new(),
            metadata_edit_file_name: String::new(),
            metadata_edit_original: MetadataFormData::default(),
            metadata_edit_form: MetadataFormData::default(),
            metadata_edit_matching_pic: false,
            metadata_edit_matching_lyric: false,
            deep_link_songlist_index: None,
            deep_link_songlist_source: None,
            deep_link_songlist_id: None,
            toggle_source_open: false,
            toggle_source_seq: 0,
            toggle_source_loading: false,
            toggle_source_error: false,
            toggle_source_sources: Vec::new(),
            toggle_source_active: String::new(),
            toggle_source_lists: BTreeMap::new(),
            toggle_source_selected: None,
            toggle_source_list_id: String::new(),
            toggle_source_original: Value::Null,
            toggle_source_duplicate_pending: false,
            health_lines: Vec::new(),
            official_version_latest: None,
            official_version_error: false,
            official_version_checking: false,
            version_check_latest: None,
            version_check_error: false,
            version_check_is_latest: false,
            version_status: "checking".to_string(),
            version_checking: false,
            version_is_unknown: false,
            version_new: None,
            version_ignore,
            version_downloaded_path: None,
            version_download_current: 0,
            version_download_total: 0,
            pending_update_install_permission: false,
            pending_update_install_wait: false,
            play_count: PlayCountTracker::new(),
            play_count_path: app_dir.join("playCount.json"),
            source_status: snap.status.status,
            source_message: snap.status.message.clone().unwrap_or_default(),
            source_apis: snap.apis.len(),
            source_version: snap.active_source_version.clone(),
            queue: Vec::new(),
            native_queue_mirror: Vec::new(),
            preload_next: PreloadNextController::new(),
            random_next_music_info: None,
            queue_index: 0,
            queue_list_id: None,
            played_list: Vec::new(),
            pending_restore_progress: None,
            pending_play_autoplay: true,
            pending_play_start_position_ms: 0,
            play_progress_now_ms: 0.0,
            play_progress_max_ms: 0.0,
            last_progress_save_at_ms: 0,
            repeat_mode,
            play_seq: 0,
            current_music: None,
            current_url: String::new(),
            current_quality: String::new(),
            current_source_label: String::new(),
            current_pic: None,
            current_low_bitrate: false,
            current_source_fragment: false,
            current_lrc_raw: String::new(),
            last_remote_lyric: None,
            last_notification_signature: None,
            play_detail_add_music: None,
            lyric_lines: Vec::new(),
            lyric_index: 0,
            lyric_generation: 0,
            status_text: String::new(),
            player_status_text: String::new(),
            loading_url: false,
            permission_prompt_kind: None,
            permission_prompt_title: String::new(),
            permission_prompt_message: String::new(),
            permission_prompt_texts: None,
            first_play_permission_checked: false,
            pending_first_play_request: None,
            permission_awaiting_resume: None,
            permission_resume_due: None,
            pending_overlay_permission_prompt: false,
            download_attempt_seq: 0,
            download_active_attempts: BTreeMap::new(),
            download_attempt_cancels: BTreeMap::new(),
            download_retry_due: Vec::new(),
            timeout_exit: TimeoutExitController::new(),
            timeout_platform: TimeoutPlatformAdapter::default(),
            timeout_exit_is_played_stop: false,
            timeout_exit_modal_open: false,
            timeout_exit_input: String::new(),
            timeout_anchor: std::time::Instant::now(),
            timeout_fade: VolumeFadeController::new(),
            timeout_fade_next_ms: None,
            track_fade: None,
        };
        controller.apply_player_setting();
        controller.apply_desktop_lyric_style();
        controller.refresh_runtime();
        controller.load_health_lines();
        controller.init_play_count();
        controller.log_startup_debug();
        controller.drain_user_api_runtime_logs();
        Ok(controller)
    }


    /// 当前语言查词（与原版 `global.i18n.t(key)` 一致，缺键回退 zh_cn）。
    /// 对应原版 `formatTime(time)`（TimeoutExitEditModal）：小时不补零，分/秒补零，负值不调用。
    fn timeout_format_modal_time(time: f64) -> String {
        let mut t = time;
        let h = (t / 3600.0).trunc() as i64;
        let h_str = if h > 0 { format!("{h}:") } else { String::new() };
        t %= 3600.0;
        let m = (t / 60.0).trunc() as i64;
        let s = (t % 60.0).trunc() as i64;
        format!("{h_str}{m:02}:{s:02}")
    }

    /// 对应原版 DrawerNav 的 `remainText`（小时大于 0 时 `h:mm:ss`，否则 `mm:ss`）。
    fn timeout_format_sidebar_time(time: f64) -> String {
        let t = time.max(0.0);
        let h = (t / 3600.0).floor() as i64;
        let m = ((t % 3600.0) / 60.0).floor() as i64;
        let s = (t % 60.0).floor() as i64;
        if h > 0 {
            format!("{h}:{m:02}:{s:02}")
        } else {
            format!("{m:02}:{s:02}")
        }
    }

    fn timeout_now_ms(&self) -> f64 {
        self.timeout_anchor.elapsed().as_secs_f64() * 1000.0
    }

    fn timeout_refresh_clock(&mut self) -> f64 {
        let now = self.timeout_now_ms();
        self.timeout_platform.now_ms = now;
        now
    }

    fn timeout_exit_played_enabled(&self) -> bool {
        self.setting
            .get("player.timeoutExitPlayed")
            .map(js_truthy)
            .unwrap_or(true)
    }

    pub fn timeout_exit_time_info(&mut self) -> (f64, bool) {
        self.timeout_refresh_clock();
        let time = self.timeout_exit.get_time(&self.timeout_platform);
        (time, self.timeout_exit_is_played_stop)
    }

    /// 对应 `TimeoutExitEditModal` 的 Status 文案。
    pub fn timeout_exit_status_text(&mut self) -> String {
        let (time, _) = self.timeout_exit_time_info();
        let i18n = self.current_i18n();
        if time < 0.0 {
            i18n.t("timeout_exit_tip_off")
        } else {
            let mut vals = Map::new();
            vals.insert("time".into(), Value::String(Self::timeout_format_modal_time(time)));
            i18n.t_with("timeout_exit_tip_on", &vals)
        }
    }

    pub fn timeout_exit_wait_tip(&self) -> String {
        if self.timeout_exit_is_played_stop {
            self.current_i18n().t("timeout_exit_btn_wait_tip")
        } else {
            String::new()
        }
    }

    pub fn timeout_exit_dialog_labels(&mut self) -> (String, String) {
        let (time, is_played_stop) = self.timeout_exit_time_info();
        let i18n = self.current_i18n();
        let cancel_key = if time < 0.0 {
            if is_played_stop { "timeout_exit_btn_wait_cancel" } else { "cancel" }
        } else {
            "timeout_exit_btn_cancel"
        };
        let confirm_key = if time < 0.0 { "confirm" } else { "timeout_exit_btn_update" };
        (i18n.t(cancel_key), i18n.t(confirm_key))
    }

    /// 侧边栏/播放页「定时关闭」入口文案。
    pub fn timeout_exit_menu_text(&mut self) -> String {
        let (time, is_played_stop) = self.timeout_exit_time_info();
        let i18n = self.current_i18n();
        if time >= 0.0 {
            let mut vals = Map::new();
            vals.insert(
                "time".into(),
                Value::String(Self::timeout_format_sidebar_time(time)),
            );
            i18n.t_with("timeout_exit_sidebar_remaining", &vals)
        } else if is_played_stop {
            i18n.t("timeout_exit_sidebar_waiting")
        } else {
            i18n.t("nav_timeout_exit")
        }
    }

    pub fn timeout_exit_open_modal(&mut self) {
        self.timeout_exit_modal_open = true;
        let existing = self
            .setting
            .get("player.timeoutExit")
            .filter(|v| js_truthy(v))
            .map(|v| js_string(Some(v)))
            .unwrap_or_default();
        self.timeout_exit_input = existing;
    }

    pub fn timeout_exit_close_modal(&mut self) {
        self.timeout_exit_modal_open = false;
    }

    /// 对应 `TimeoutExitEditModal.handleCancel` + ConfirmAlert `handleCancel` 总会关闭弹窗。
    pub fn timeout_exit_cancel_action(&mut self) {
        self.timeout_exit_modal_open = false;
        self.timeout_refresh_clock();
        let (time, is_played_stop) = self.timeout_exit_time_info();
        if is_played_stop {
            self.timeout_exit
                .cancel(&self.timeout_platform, &mut self.timeout_exit_is_played_stop);
            self.drain_timeout_effects();
            return;
        }
        if time < 0.0 {
            return;
        }
        let setting = self.setting.clone();
        let is_played_stop = self.timeout_exit_is_played_stop;
        self.timeout_exit
            .stop(&mut self.timeout_platform, &setting, is_played_stop);
        self.drain_timeout_effects();
        self.status_text = self.current_i18n().t("timeout_exit_tip_cancel");
    }

    /// 对应 `TimeoutExitEditModal.handleConfirm`：`/([1-9]\d*)/` 取首段、上限 1440 分钟、
    /// 成功先 cancelTimeoutExit 再 startTimeoutExit(分钟*60) 并写回 `player.timeoutExit`。
    pub fn timeout_exit_confirm_action(&mut self) {
        let raw = self.timeout_exit_input.trim().to_string();
        let parsed = {
            let bytes = raw.as_bytes();
            let mut start = None;
            for i in 0..bytes.len() {
                if bytes[i].is_ascii_digit() && bytes[i] != b'0' {
                    start = Some(i);
                    break;
                }
            }
            start.map(|i| {
                let mut end = i + 1;
                while end < bytes.len() && bytes[end].is_ascii_digit() {
                    end += 1;
                }
                raw[i..end].to_string()
            })
        };
        let Some(digits) = parsed else {
            if !raw.is_empty() {
                self.status_text = self.current_i18n().t("input_error");
            }
            return;
        };
        let minutes: i64 = digits.parse().unwrap_or(0);
        if minutes > 1440 {
            let mut vals = Map::new();
            vals.insert("num".into(), Value::String("1440".into()));
            self.status_text = self.current_i18n().t_with("timeout_exit_tip_max", &vals);
            return;
        }
        self.timeout_refresh_clock();
        self.timeout_exit
            .cancel(&self.timeout_platform, &mut self.timeout_exit_is_played_stop);
        let setting = self.setting.clone();
        let is_played_stop = self.timeout_exit_is_played_stop;
        self.timeout_exit
            .start(&mut self.timeout_platform, &setting, minutes as f64 * 60.0, is_played_stop);
        let initial = self.timeout_exit.get_timeout_exit_time();
        let mut vals = Map::new();
        vals.insert(
            "time".into(),
            Value::String(Self::timeout_format_modal_time(initial)),
        );
        self.status_text = self.current_i18n().t_with("timeout_exit_tip_on", &vals);
        self.drain_timeout_effects();
        let _ = self.update_setting_value("player.timeoutExit", Value::String(minutes.to_string()));
        self.timeout_exit_modal_open = false;
    }

    /// 对应 `startTimeoutExit` / `stopTimeoutExit` / `cancelTimeoutExit` 的测试与运行时入口。
    pub fn timeout_exit_start_seconds(&mut self, seconds: f64) {
        self.timeout_refresh_clock();
        let setting = self.setting.clone();
        let is_played_stop = self.timeout_exit_is_played_stop;
        self.timeout_exit
            .start(&mut self.timeout_platform, &setting, seconds, is_played_stop);
        self.drain_timeout_effects();
    }

    pub fn timeout_exit_stop(&mut self) {
        self.timeout_refresh_clock();
        let setting = self.setting.clone();
        let is_played_stop = self.timeout_exit_is_played_stop;
        self.timeout_exit
            .stop(&mut self.timeout_platform, &setting, is_played_stop);
        self.drain_timeout_effects();
    }

    pub fn timeout_exit_cancel_played_stop(&mut self) {
        self.timeout_exit
            .cancel(&self.timeout_platform, &mut self.timeout_exit_is_played_stop);
        self.drain_timeout_effects();
    }

    /// 用户重新开始/切换播放时 `global.lx.isPlayedStop &&= false`。
    pub fn timeout_exit_reset_played_stop(&mut self) {
        self.timeout_exit_is_played_stop = false;
    }

    /// 对应原版 `playNext`/`playPrev` 的 `withTrackChangeFade` 启动阶段：
    /// 开关关闭或播放器未就绪返回 `Immediate`；否则从目标音量淡出到 0，
    /// 完成后由主循环 `take_track_fade_action` 取走切歌动作并执行。
    pub fn begin_track_change(&mut self, action: PendingTrackAction) -> TrackFadeStart {
        let mut platform = BridgeVolumeFadePlatform;
        self.begin_track_change_with(&mut platform, action)
    }

    fn begin_track_change_with(
        &mut self,
        platform: &mut dyn VolumeFadePlatform,
        action: PendingTrackAction,
    ) -> TrackFadeStart {
        if let Some(state) = &self.track_fade {
            if state.phase == TrackFadePhase::SwitchPending {
                return TrackFadeStart::Ignored;
            }
        }
        let fade_ms = get_track_change_fade_ms(&self.setting);
        let target_volume = get_fade_target_volume(&self.setting);
        if fade_ms <= 0.0 || !platform.is_ready() {
            self.track_fade = None;
            self.timeout_fade_next_ms = None;
            return TrackFadeStart::Immediate;
        }
        let outcome = self
            .timeout_fade
            .fade_volume_to(platform, target_volume, 0.0, fade_ms, None);
        match outcome {
            FadeStartOutcome::InProgress => {
                let now = self.timeout_now_ms();
                self.track_fade = Some(TrackFadeState {
                    phase: TrackFadePhase::FadingOut,
                    action: Some(action),
                    target_volume,
                    fade_ms,
                });
                self.timeout_fade_next_ms = Some(now + 60.0);
                TrackFadeStart::Started
            }
            FadeStartOutcome::CompletedSingleStep { .. } => {
                self.track_fade = Some(TrackFadeState {
                    phase: TrackFadePhase::SwitchPending,
                    action: Some(action),
                    target_volume,
                    fade_ms,
                });
                self.timeout_fade_next_ms = None;
                TrackFadeStart::Started
            }
            FadeStartOutcome::CompletedNotReady => {
                self.track_fade = None;
                self.timeout_fade_next_ms = None;
                TrackFadeStart::Immediate
            }
        }
    }

    /// 主循环/测试推进切歌淡出淡入一步：到点执行（必要时补帧以保持 60ms 步长总时长）。
    pub fn track_fade_tick_at(&mut self, now_ms: f64) {
        let mut platform = BridgeVolumeFadePlatform;
        self.track_fade_tick_with(now_ms, &mut platform);
    }

    fn track_fade_tick_with(&mut self, now_ms: f64, platform: &mut dyn VolumeFadePlatform) {
        let Some(mut due) = self.timeout_fade_next_ms else { return };
        if now_ms < due {
            return;
        }
        let mut completed = false;
        for _ in 0..64 {
            if now_ms < due {
                break;
            }
            match self.timeout_fade.tick(platform) {
                FadeTickOutcome::Wrote { next_delay_ms, .. } => {
                    due += next_delay_ms;
                }
                FadeTickOutcome::Completed { .. } | FadeTickOutcome::CancelledNotReady => {
                    completed = true;
                    break;
                }
                FadeTickOutcome::Stale => break,
            }
        }
        if completed {
            self.timeout_fade_next_ms = None;
            if let Some(state) = &mut self.track_fade {
                match state.phase {
                    TrackFadePhase::FadingOut => state.phase = TrackFadePhase::SwitchPending,
                    TrackFadePhase::FadingIn => self.track_fade = None,
                    TrackFadePhase::SwitchPending => {}
                }
            }
        } else if self.timeout_fade.has_timer() {
            self.timeout_fade_next_ms = Some(due);
        } else {
            self.timeout_fade_next_ms = None;
        }
    }

    /// 淡出结束后取走待执行的切歌动作（只取一次；取走后等待新曲 Play 结果淡入）。
    pub fn take_track_fade_action(&mut self) -> Option<PendingTrackAction> {
        let state = self.track_fade.as_mut()?;
        if state.phase != TrackFadePhase::SwitchPending {
            return None;
        }
        state.action.take()
    }

    /// 对应 `withTrackChangeFade` 的 finally：切歌完成（含无需切歌/取链失败）后启动 0→目标音量淡入。
    pub fn finish_track_switch_fade_in(&mut self) {
        let now = self.timeout_now_ms();
        let mut platform = BridgeVolumeFadePlatform;
        self.finish_track_switch_fade_in_with(now, &mut platform);
    }

    fn finish_track_switch_fade_in_with(&mut self, now_ms: f64, platform: &mut dyn VolumeFadePlatform) {
        let Some(state) = self.track_fade.as_ref() else { return };
        if state.phase != TrackFadePhase::SwitchPending || state.action.is_some() {
            return;
        }
        let target_volume = state.target_volume;
        let fade_ms = state.fade_ms;
        let outcome = self.timeout_fade.fade_volume_to(
            platform,
            0.0,
            target_volume,
            fade_ms,
            None,
        );
        match outcome {
            FadeStartOutcome::InProgress => {
                if let Some(state) = self.track_fade.as_mut() {
                    state.phase = TrackFadePhase::FadingIn;
                }
                self.timeout_fade_next_ms = Some(now_ms + 60.0);
            }
            _ => {
                self.track_fade = None;
                self.timeout_fade_next_ms = None;
            }
        }
    }

    /// 对应 `withResumeFade` 起播前：开启切歌淡入淡出且就绪时先把音量写 0，返回是否继续淡入。
    pub fn prepare_resume_fade(&mut self) -> bool {
        let mut platform = BridgeVolumeFadePlatform;
        self.prepare_resume_fade_with(&mut platform)
    }

    fn prepare_resume_fade_with(&mut self, platform: &mut dyn VolumeFadePlatform) -> bool {
        let fade_ms = get_track_change_fade_ms(&self.setting);
        let target_volume = get_fade_target_volume(&self.setting);
        if fade_ms <= 0.0 || !platform.is_ready() {
            return false;
        }
        // 对应 await fadeVolumeTo(target, 0, 0)：单帧立即写入 0。
        let _ = self
            .timeout_fade
            .fade_volume_to(platform, target_volume, 0.0, 0.0, None);
        true
    }

    /// 对应 `withResumeFade` 的 finally：起播后启动 0→目标音量淡入。
    pub fn finish_resume_fade_in(&mut self) {
        let now = self.timeout_now_ms();
        let mut platform = BridgeVolumeFadePlatform;
        self.finish_resume_fade_in_with(now, &mut platform);
    }

    fn finish_resume_fade_in_with(&mut self, now_ms: f64, platform: &mut dyn VolumeFadePlatform) {
        let fade_ms = get_track_change_fade_ms(&self.setting);
        let target_volume = get_fade_target_volume(&self.setting);
        if fade_ms <= 0.0 || !platform.is_ready() {
            self.track_fade = None;
            self.timeout_fade_next_ms = None;
            return;
        }
        let outcome = self
            .timeout_fade
            .fade_volume_to(platform, 0.0, target_volume, fade_ms, None);
        if matches!(outcome, FadeStartOutcome::InProgress) {
            self.track_fade = Some(TrackFadeState {
                phase: TrackFadePhase::FadingIn,
                action: None,
                target_volume,
                fade_ms,
            });
            self.timeout_fade_next_ms = Some(now_ms + 60.0);
        } else {
            self.track_fade = None;
            self.timeout_fade_next_ms = None;
        }
    }

    fn drain_timeout_effects(&mut self) {
        let effects = std::mem::take(&mut self.timeout_platform.effects);
        let now = self.timeout_platform.now_ms;
        for effect in effects {
            match effect {
                TimeoutPlatformEffect::ExitApp(reason) => {
                    self.exit_app_now(&reason);
                }
                TimeoutPlatformEffect::SetVolume(volume) => {
                    self.timeout_fade_next_ms = None;
                    bridge::set_volume(volume as f32);
                }
                TimeoutPlatformEffect::CancelVolumeFade => {
                    self.timeout_fade.cancel_volume_fade();
                    self.timeout_fade_next_ms = None;
                }
                TimeoutPlatformEffect::FadeOutForSleep { fade_ms, from } => {
                    // 共享单例：睡眠渐弱取代尚未完成的切歌渐变。
                    self.track_fade = None;
                    let mut platform = BridgeVolumeFadePlatform;
                    match self.timeout_fade.fade_out_for_sleep(&mut platform, fade_ms, from) {
                        Some(FadeStartOutcome::InProgress) => {
                            self.timeout_fade_next_ms = Some(now + 60.0);
                        }
                        _ => {
                            self.timeout_fade_next_ms = None;
                        }
                    }
                }
            }
        }
    }

    /// 主循环调用：以控制器自有时钟基准推进定时关闭/渐弱。
    pub fn timeout_exit_tick(&mut self, is_playing: bool) {
        let now_ms = self.timeout_now_ms();
        self.timeout_exit_tick_at(now_ms, is_playing);
    }

    /// 主循环每 60ms 调用：推进睡眠渐弱、渐弱到点、主定时到点并落地副作用。
    pub fn timeout_exit_tick_at(&mut self, now_ms: f64, is_playing: bool) {
        self.timeout_platform.now_ms = now_ms;
        self.track_fade_tick_at(now_ms);
        if let Some(due) = self.timeout_platform.fade_due_ms {
            if now_ms >= due && self.timeout_exit.is_fade_timeout_active() {
                self.timeout_platform.fade_due_ms = None;
                let setting = self.setting.clone();
                let played = self.timeout_exit_played_enabled();
                self.timeout_exit.on_fade_timeout(
                    &mut self.timeout_platform,
                    &setting,
                    played,
                    is_playing,
                );
                self.drain_timeout_effects();
            }
        }
        if let Some(due) = self.timeout_platform.bg_due_ms {
            if now_ms >= due && self.timeout_exit.is_bg_timeout_active() {
                let setting = self.setting.clone();
                let played = self.timeout_exit_played_enabled();
                // 先取出时间钩子前的状态；on_bg_timeout 内部会 clear_timeout 并把 time 置 -1。
                let mut is_played_stop = self.timeout_exit_is_played_stop;
                self.timeout_exit.on_bg_timeout(
                    &mut self.timeout_platform,
                    &setting,
                    played,
                    is_playing,
                    &mut is_played_stop,
                );
                self.timeout_exit_is_played_stop = is_played_stop;
                self.drain_timeout_effects();
            }
        }
    }

    /// `timeoutExit.ts exit()` 的非播放结束路径：隐藏桌面歌词、释放播放器后再退出。
    pub fn exit_app_now(&mut self, reason: &str) {
        log::info!("Handle Exit App, Reason: {reason}");
        let _ = bridge::stop();
        let _ = crate::plugins::desktop_lyric::hide();
        let _ = bridge::release();
        crate::plugins::permissions::exit_app();
    }

    /// 原版 `BackHandler.exitApp()`：退到桌面而不杀进程。
    pub fn back_to_home(&mut self) {
        let _ = crate::plugins::permissions::move_task_to_back();
    }

    pub fn i18n_text(&self, key: &str) -> String {
        let locale = self
            .setting
            .get("common.langId")
            .and_then(Value::as_str)
            .unwrap_or("zh_cn");
        crate::lang::create_i18n(locale).t(key)
    }


    /// 读取 `ui_i18n::CUSTOM_I18N` 中仅供 Rust 动态状态/提示使用的中文、繁体、英文文案。
    pub fn custom_text(&self, key: &str) -> String {
        let locale = self.current_i18n().locale;
        crate::ui_i18n::custom_text(&locale, key).to_string()
    }

    /// B27 三语占位符替换（`{name}`/`{n}` 等）。
    pub fn i18n_format(&self, key: &str, params: &[(&str, String)]) -> String {
        let mut text = self.i18n_text(key);
        for (k, v) in params {
            text = text.replace(&format!("{{{k}}}"), v);
        }
        text
    }

    /// 自定义三语表（`ui_i18n::CUSTOM_I18N`）占位符替换。
    pub fn custom_format(&self, key: &str, params: &[(&str, String)]) -> String {
        let mut text = self.custom_text(key);
        for (k, v) in params {
            text = text.replace(&format!("{{{k}}}"), v);
        }
        text
    }

    pub fn i18n_text_with(&self, key: &str, vals: &serde_json::Map<String, Value>) -> String {
        let locale = self
            .setting
            .get("common.langId")
            .and_then(Value::as_str)
            .unwrap_or("zh_cn");
        crate::lang::create_i18n(locale).t_with(key, vals)
    }

    /// 对应原版 `addTempPlayList([{ listId: LIST_IDS.PLAY_LATER(null), musicInfo, isTop }])`。
    pub fn add_deep_link_temp_music(&mut self, music: Value, is_top: bool) {
        let entry = json!({
            "musicInfo": music,
            "listId": Value::Null,
            "isTempPlay": true,
        });
        if is_top {
            self.temp_play_list.insert(0, entry);
        } else {
            self.temp_play_list.push(entry);
        }
    }

    fn current_play_info_for_list(&self) -> Option<Value> {
        let music = self.current_music.clone()?;
        if music.get("progress").is_some() {
            music.pointer("/metadata/musicInfo").cloned()
        } else {
            Some(music)
        }
    }

    /// 对应 `collectMusic()`：仅添加当前歌曲到「我的收藏」，不切换状态。
    pub fn collect_current_music(&mut self) {
        let Some(music) = self.current_play_info_for_list() else { return };
        let id = music.get("id").map(|v| js_string(Some(v))).unwrap_or_default();
        if id.is_empty() {
            return;
        }
        let location = self
            .setting
            .get("list.addMusicLocationType")
            .and_then(Value::as_str)
            .unwrap_or("top")
            .to_string();
        let _ = self
            .list
            .list_music_add(&self.data, LIST_IDS_LOVE, vec![clean_music_info(&music)], &location);
        if self.mylist_id == LIST_IDS_LOVE {
            self.mylist_songs = self.list.get_list_musics(&self.data, LIST_IDS_LOVE);
        }
    }

    /// 对应 `uncollectMusic()`：从「我的收藏」移除当前歌曲。
    pub fn uncollect_current_music(&mut self) {
        let Some(music) = self.current_play_info_for_list() else { return };
        let id = music.get("id").map(|v| js_string(Some(v))).unwrap_or_default();
        if id.is_empty() {
            return;
        }
        let _ = self.list.list_music_remove(&self.data, LIST_IDS_LOVE, &[id]);
        if self.mylist_id == LIST_IDS_LOVE {
            self.mylist_songs = self.list.get_list_musics(&self.data, LIST_IDS_LOVE);
        }
    }

    pub fn current_i18n(&self) -> crate::lang::I18n {
        let locale = self
            .setting
            .get("common.langId")
            .and_then(Value::as_str)
            .unwrap_or("zh_cn");
        crate::lang::create_i18n(locale)
    }

    fn open_permission_prompt(&mut self, kind: PermissionPromptKind) {
        let texts = permission_prompt::prompt_texts(&self.current_i18n(), kind);
        self.permission_prompt_kind = Some(kind);
        self.permission_prompt_title = texts.title.clone();
        self.permission_prompt_message = texts.message.clone();
        self.permission_prompt_texts = Some(texts);
    }

    /// 对应原版 `checkNotificationPermission` / `checkIgnoringBatteryOptimization` 的
    /// 「已隐藏直接跳过，已开启直接跳过，否则展示提醒」判定。
    pub fn maybe_show_permission_prompt(&mut self, kind: PermissionPromptKind, enabled: bool) -> bool {
        if self.permission_prompt_kind.is_some() {
            return false;
        }
        if permission_prompt::should_show_prompt(&self.data.storage, kind, enabled) {
            self.open_permission_prompt(kind);
            true
        } else {
            false
        }
    }

    fn check_battery_optimization_prompt(&mut self) {
        let enabled = crate::plugins::permissions::is_ignoring_battery_optimization();
        if self.maybe_show_permission_prompt(PermissionPromptKind::BatteryOptimization, enabled) {
            // 仅设置弹窗状态，由 UI 展示。
        }
    }

    /// 首次播放 `handlePlay` 入口的权限检查：
    /// 返回 true 表示通知权限提醒已弹出、首次播放请求被暂存，需等用户处理并返回后继续；
    /// 返回 false 表示不阻塞播放（电池优化提醒可能已通过 `permission_prompt_kind` 弹出）。
    pub fn check_first_play_permission_gate(&mut self) -> bool {
        if self.first_play_permission_checked {
            return false;
        }
        self.first_play_permission_checked = true;
        let notifications_enabled = crate::plugins::permissions::is_notifications_enabled();
        if self.maybe_show_permission_prompt(PermissionPromptKind::Notification, notifications_enabled) {
            return true;
        }
        // 原版 `void checkIgnoringBatteryOptimization()`：不阻塞播放器初始化。
        self.check_battery_optimization_prompt();
        false
    }

    /// 通知权限提醒处理完毕（点击任一按钮或从系统设置返回复查后）：
    /// 触发电池优化提醒并取出被暂存的首次播放请求。
    pub fn resolve_notification_permission_gate(&mut self) -> Option<PlayRequest> {
        self.check_battery_optimization_prompt();
        self.pending_first_play_request.take()
    }

    /// 「不再提醒」：写隐藏位 `'1'` 并 toast `disagree_tip`；返回被关闭的提醒类型。
    pub fn on_permission_prompt_never_show(&mut self) -> Option<PermissionPromptKind> {
        let kind = self.permission_prompt_kind.take()?;
        let _ = permission_prompt::mark_prompt_hidden(&self.data.storage, kind);
        self.permission_prompt_title.clear();
        self.permission_prompt_message.clear();
        self.permission_prompt_texts = None;
        self.status_text = self.i18n_text("disagree_tip");
        Some(kind)
    }

    /// 「我就不」：不写隐藏位，仅 toast `disagree_tip`。
    pub fn on_permission_prompt_disagree(&mut self) -> Option<PermissionPromptKind> {
        let kind = self.permission_prompt_kind.take()?;
        self.permission_prompt_title.clear();
        self.permission_prompt_message.clear();
        self.permission_prompt_texts = None;
        self.status_text = self.i18n_text("disagree_tip");
        Some(kind)
    }

    /// 「去开启/去设置」：关闭弹窗并返回类型，由 UI 侧调用对应系统页面。
    pub fn on_permission_prompt_agree(&mut self) -> Option<PermissionPromptKind> {
        let kind = self.permission_prompt_kind.take()?;
        self.permission_prompt_title.clear();
        self.permission_prompt_message.clear();
        self.permission_prompt_texts = None;
        Some(kind)
    }

    /// 从系统设置页返回前台（对应原版 AppState `active`）：延后 1 秒复查权限。
    pub fn on_permission_resume_event(&mut self, now: std::time::Instant) {
        if self.permission_awaiting_resume.is_some() {
            self.permission_resume_due = Some(now + std::time::Duration::from_secs(1));
        }
    }

    /// 复查到期的权限等待：未开启则 toast `disagree_tip`；返回刚结束等待的权限类型。
    pub fn poll_permission_resume(&mut self, now: std::time::Instant) -> Option<PermissionPromptKind> {
        let kind = self.permission_awaiting_resume?;
        let due = self.permission_resume_due?;
        if now < due {
            return None;
        }
        let enabled = match kind {
            PermissionPromptKind::Notification => {
                crate::plugins::permissions::is_notifications_enabled()
            }
            PermissionPromptKind::BatteryOptimization => {
                crate::plugins::permissions::is_ignoring_battery_optimization()
            }
        };
        self.permission_awaiting_resume = None;
        self.permission_resume_due = None;
        if !enabled {
            self.status_text = self.i18n_text("disagree_tip");
        }
        Some(kind)
    }

    /// 桌面歌词开启/关闭（对应 DesktopLyricEnable）：
    /// 开启前若无悬浮窗权限，不落库、不显示，返回 false 并标记待弹确认框。
    pub fn set_desktop_lyric_enabled(&mut self, enabled: bool) -> bool {
        if enabled {
            #[cfg(target_os = "android")]
            if !crate::plugins::permissions::has_overlay_permission() {
                self.pending_overlay_permission_prompt = true;
                return false;
            }
            let _ = self.update_setting_value("desktopLyric.enable", Value::Bool(true));
            true
        } else {
            let _ = self.update_setting_value("desktopLyric.enable", Value::Bool(false));
            true
        }
    }

    /// 悬浮窗授权确认框「我就不」：保持桌面歌词关闭并 toast `disagree_tip`。
    pub fn cancel_overlay_permission_prompt(&mut self) {
        self.pending_overlay_permission_prompt = false;
        let _ = self.update_setting_value("desktopLyric.enable", Value::Bool(false));
        self.status_text = self.i18n_text("disagree_tip");
    }

    /// 悬浮窗授权确认框「去开启」：关闭确认框，由 UI 打开系统悬浮窗设置页。
    pub fn confirm_overlay_permission_prompt(&mut self) {
        self.pending_overlay_permission_prompt = false;
    }

    fn now_ms() -> i64 {
        chrono::Utc::now().timestamp_millis()
    }

    fn load_play_count_saved(&self) -> Option<Value> {
        fs::read_to_string(&self.play_count_path)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
    }

    /// 对应 `initPlayCount`：读 `playCount.json`，跨天归零，未初始化前不计数。
    pub fn init_play_count(&mut self) {
        let saved = self.load_play_count_saved();
        if self.play_count.init_from_saved(saved.as_ref(), Self::now_ms()) {
            self.save_play_count();
        }
    }

    fn save_play_count(&self) {
        if let Ok(text) = serde_json::to_string(self.play_count.get()) {
            let _ = fs::write(&self.play_count_path, text);
        }
    }

    /// 对应 `syncPlayState(playing)`：按当前曲目的 `source:id` 计次并累计真实播放时长。
    pub fn play_count_sync(&mut self, playing: bool, now_ms: i64) {
        let key = self.current_music.as_ref().map(|m| {
            format!(
                "{}:{}",
                m.get("source").and_then(Value::as_str).unwrap_or(""),
                m.get("id").and_then(Value::as_str).unwrap_or("")
            )
        });
        if self.play_count.sync_play_state(playing, key.as_deref(), now_ms) {
            self.save_play_count();
        }
    }

    /// 定时结算与切后台结算（对应 `flush()`）。
    pub fn play_count_flush(&mut self, now_ms: i64) {
        if self.play_count.flush(now_ms) {
            self.save_play_count();
        }
    }

    /// 对应 `DrawerNav.tsx` Header：累计播放次数与今日次数/今日时长（`dayTime` 秒）。
    pub fn drawer_stats_texts(&self) -> (String, String) {
        let d = self.play_count.get();
        let i18n = self.current_i18n();
        let mut total_vals = Map::new();
        total_vals.insert("num".into(), Value::String(d.played_count.to_string()));
        let total = i18n.t_with("drawer_stats_total", &total_vals);
        let h = d.day_time / 3600;
        let m = (d.day_time % 3600) / 60;
        let s = d.day_time % 60;
        let time = if h > 0 {
            format!("{h}:{m:02}:{s:02}")
        } else {
            format!("{m}:{s:02}")
        };
        let mut today_vals = Map::new();
        today_vals.insert("today".into(), Value::String(d.day_count.to_string()));
        today_vals.insert("time".into(), Value::String(time));
        let today = i18n.t_with("drawer_stats_today", &today_vals);
        (total, today)
    }

    pub fn play_count_summary_text(&self) -> String {
        let d = self.play_count.get();
        let h = d.play_time / 3600;
        let m = (d.play_time % 3600) / 60;
        let mut time_vals = Map::new();
        time_vals.insert("h".into(), Value::String(h.to_string()));
        time_vals.insert("m".into(), Value::String(m.to_string()));
        let time = if h > 0 {
            self.i18n_text_with("setting_play_count_time_hm", &time_vals)
        } else {
            self.i18n_text_with("setting_play_count_time_m", &time_vals)
        };
        let mut vals = Map::new();
        vals.insert("count".into(), Value::String(d.played_count.to_string()));
        vals.insert("day".into(), Value::String(d.day_count.to_string()));
        vals.insert("time".into(), Value::String(time));
        self.i18n_text_with("setting_play_count_summary", &vals)
    }

    /// 开始一次官方版本检查；原版 `checkOfficialUpdate` 在 checking 时直接返回。
    pub fn begin_official_version_check(&mut self) -> bool {
        if self.official_version_checking {
            return false;
        }
        self.official_version_checking = true;
        self.official_version_error = false;
        true
    }

    /// 应用官方版本检查结果；返回需弹窗时的 `(latest, base)`。
    pub fn apply_official_version_result(
        &mut self,
        result: Result<String, String>,
        show_modal_if_new: bool,
    ) -> Option<(String, String)> {
        self.official_version_checking = false;
        let base = crate::core::version::get_base_version().to_string();
        let shown = self.data.get_official_version_shown();
        let update = crate::core::version::evaluate_official_version(
            &base,
            result,
            shown.as_deref(),
            show_modal_if_new,
        );
        self.official_version_latest = update.latest.clone();
        self.official_version_error = update.is_error;
        if update.should_show_modal {
            if let Some(latest) = &update.latest {
                let _ = self.data.save_official_version_shown(Some(latest));
                return Some((latest.clone(), base));
            }
        }
        None
    }

    pub fn official_version_status_text(&self) -> String {
        let key = if self.official_version_error {
            "official_status_failed"
        } else if let Some(latest) = &self.official_version_latest {
            if crate::core::version::compare_official_version(
                latest,
                crate::core::version::get_base_version(),
            ) <= 0
            {
                "official_status_latest"
            } else {
                "official_status_update"
            }
        } else {
            "official_status_checking"
        };
        self.i18n_text(key)
    }

    pub fn official_version_line(&self) -> String {
        let latest = match &self.official_version_latest {
            Some(v) => format!("v{v}"),
            None => "-".to_string(),
        };
        format!(
            "{}{}v{} · {}{}（{}）",
            self.i18n_text("official_label_upstream"),
            self.i18n_text("official_label_base"),
            crate::core::version::get_base_version(),
            self.i18n_text("official_label_latest"),
            latest,
            self.official_version_status_text()
        )
    }

    pub fn version_section_title(&self) -> String {
        let key = if self.version_check_error {
            "version_title_unknown"
        } else if self.version_check_latest.is_some() {
            if self.version_check_is_latest {
                "version_title_latest"
            } else {
                "version_title_new"
            }
        } else {
            "version_title_checking"
        };
        self.i18n_text(key)
    }

    pub fn version_section_tip(&self) -> String {
        if self.version_check_error {
            self.i18n_text("version_tip_unknown")
        } else {
            String::new()
        }
    }

    /// 开始检查更新（防并发，对应 `versionActions.setVersionInfo({status:'checking'})`）。
    pub fn begin_version_check(&mut self) -> bool {
        if self.version_checking {
            return false;
        }
        self.version_checking = true;
        self.version_status = "checking".to_string();
        true
    }

    /// 应用 `CheckVersion` 结果；新版本未忽略时返回需要打开更新弹窗。
    pub fn apply_version_check_result(
        &mut self,
        result: Result<Option<Value>, String>,
    ) -> VersionCheckOutcome {
        self.version_checking = false;
        let info = match result {
            Ok(Some(info)) => {
                let version = info
                    .get("version")
                    .and_then(Value::as_str)
                    .or_else(|| info.get("versionName").and_then(Value::as_str))
                    .unwrap_or("")
                    .trim_start_matches('v')
                    .to_string();
                if version.is_empty() {
                    None
                } else {
                    Some((version, info))
                }
            }
            _ => None,
        };
        if let Some((version, mut info)) = info {
            if let Some(obj) = info.as_object_mut() {
                obj.insert("version".into(), Value::String(version.clone()));
            }
            self.version_new = Some(info);
            self.version_check_latest = Some(version.clone());
            self.version_check_error = false;
            self.version_is_unknown = false;
            self.version_status = "idle".to_string();
            if crate::core::version::compare_ver_with_build(APP_VERSION, &version) != -1 {
                self.version_check_is_latest = true;
                return VersionCheckOutcome::Latest;
            }
            self.version_check_is_latest = false;
            let ignored = self.version_ignore.as_deref() == Some(version.as_str());
            return VersionCheckOutcome::New { show_modal: !ignored };
        }
        // 原版：所有源失败时 newVersion={version:'0.0.0',desc:'',history:[]}，isUnknown/status='error'
        self.version_new = Some(json!({"version": "0.0.0", "desc": "", "history": []}));
        self.version_check_latest = None;
        self.version_check_error = true;
        self.version_check_is_latest = false;
        self.version_is_unknown = true;
        self.version_status = "error".to_string();
        let now = Self::now_ms();
        let last = self.data.get_ignore_version_fail_tip_time();
        let show_tip = !(now - last < 7 * 86_400_000);
        if show_tip {
            let _ = self.data.save_ignore_version_fail_tip_time(Some(now));
        }
        VersionCheckOutcome::Unknown { show_tip }
    }

    pub fn version_modal_view(
        &self,
    ) -> (
        crate::core::version::VersionModalView,
        crate::core::version::VersionConfirmAction,
    ) {
        crate::core::version::build_version_modal_view(
            self.version_check_is_latest && self.version_new.is_some(),
            self.version_is_unknown,
            &self.version_status,
            self.version_new.as_ref(),
            APP_VERSION,
            self.version_ignore.as_deref(),
            self.version_download_current,
            self.version_download_total,
        )
    }

    /// 忽略/取消忽略当前新版本并持久化 `@ignore_version`。
    pub fn toggle_version_ignore(&mut self) {
        let Some(version) = self
            .version_new
            .as_ref()
            .and_then(|v| v.get("version"))
            .and_then(Value::as_str)
            .map(str::to_string)
        else {
            return;
        };
        if version == "0.0.0" {
            return;
        }
        if self.version_ignore.as_deref() == Some(version.as_str()) {
            self.version_ignore = None;
        } else {
            self.version_ignore = Some(version);
        }
        let _ = self.data.save_ignore_version(self.version_ignore.as_deref());
    }

    pub fn begin_update_download(&mut self) -> bool {
        if self.version_status == "downloading" {
            return false;
        }
        self.version_status = "downloading".to_string();
        self.version_download_current = 0;
        self.version_download_total = 0;
        self.version_downloaded_path = None;
        true
    }

    pub fn apply_update_download_progress(&mut self, current: f64, total: f64) {
        if self.version_status != "downloading" {
            return;
        }
        self.version_download_current = current.max(0.0) as u64;
        self.version_download_total = total.max(0.0) as u64;
    }

    /// 应用 APK 下载结果：成功置 downloaded 并记录路径，失败置 error。
    pub fn apply_update_download_result(&mut self, result: Result<String, String>) -> bool {
        match result {
            Ok(path) => {
                self.version_status = "downloaded".to_string();
                self.version_downloaded_path = Some(path);
                true
            }
            Err(_) => {
                self.version_status = "error".to_string();
                false
            }
        }
    }

    /// 生成在线更新下载计划：ABI 选择、URL 列表（直连 + 镜像）、保存路径（公共下载目录优先，缓存目录兜底）。
    pub fn update_download_plan(&self) -> Option<(String, Vec<String>, Vec<String>)> {
        let version = self
            .version_new
            .as_ref()?
            .get("version")?
            .as_str()?
            .to_string();
        if version.is_empty() || version == "0.0.0" {
            return None;
        }
        let abis = crate::plugins::permissions::supported_abis();
        let abi = crate::core::version::SUPPORTED_ABIS
            .iter()
            .find(|abi| abis.iter().any(|s| s == *abi))
            .copied()
            .unwrap_or("universal")
            .to_string();
        let urls = crate::core::version::apk_url_list(&version, &abi);
        let file_name = format!("mobile-app-v{version}.apk");
        let mut save_paths = Vec::new();
        if let Some(dir) = crate::plugins::permissions::public_download_dir() {
            if !dir.trim().is_empty() {
                save_paths.push(PathBuf::from(dir).join(&file_name).to_string_lossy().into_owned());
            }
        }
        let cache_path = self.app_dir.join("update_cache").join(&file_name);
        let cache_str = cache_path.to_string_lossy().into_owned();
        if !save_paths.contains(&cache_str) {
            save_paths.push(cache_str);
        }
        Some((version, urls, save_paths))
    }

    /// 轮询时刷新音源服务快照并同步到在线取链服务。
    pub fn refresh_runtime(&mut self) {
        let snap = self.service_client.snapshot();
        self.source_status = snap.status.status;
        self.source_message = snap.status.message.clone().unwrap_or_default();
        self.source_apis = snap.apis.len();
        self.source_version = snap.active_source_version.clone();
        self.online.update_runtime_state(
            Value::Object(self.setting.clone()),
            snap.quality_list.clone(),
            snap.fallback_owners.clone(),
        );
    }

    pub fn apply_player_setting(&mut self) {
        let volume = self
            .setting
            .get("player.volume")
            .and_then(Value::as_f64)
            .unwrap_or(1.0) as f32;
        bridge::set_volume(volume);
        let rate = self
            .setting
            .get("player.playbackRate")
            .and_then(Value::as_f64)
            .unwrap_or(1.0) as f32;
        bridge::set_playback_rate(rate);
        let pitch = self
            .setting
            .get("player.playbackPitch")
            .and_then(Value::as_f64)
            .unwrap_or(1.0) as f32;
        bridge::set_pitch(pitch);
        let eq_enabled = self
            .setting
            .get("player.equalizer.enable")
            .map(js_truthy)
            .unwrap_or(false);
        bridge::set_equalizer_enabled(eq_enabled);
        let bands = self
            .setting
            .get("player.equalizer.bands")
            .and_then(Value::as_str)
            .unwrap_or("0,0,0,0,0");
        bridge::set_equalizer_bands(bands);
        let handle_audio_focus = self
            .setting
            .get("player.isHandleAudioFocus")
            .map(js_truthy)
            .unwrap_or(true);
        let auto_resume = handle_audio_focus
            && self
                .setting
                .get("player.autoResumeAfterInterrupt")
                .map(js_truthy)
                .unwrap_or(true);
        let duck_on_transient = handle_audio_focus
            && self
                .setting
                .get("player.duckOnTransientDuck")
                .map(js_truthy)
                .unwrap_or(true);
        bridge::update_focus_options(handle_audio_focus, auto_resume, duck_on_transient);
        let audio_offload = self
            .setting
            .get("player.isEnableAudioOffload")
            .map(js_truthy)
            .unwrap_or(false);
        bridge::set_audio_offload(audio_offload);
        self.apply_repeat_mode();
        let desktop_lyric = self
            .setting
            .get("desktopLyric.enable")
            .map(js_truthy)
            .unwrap_or(false);
        bridge::set_lyric_button_active(desktop_lyric);
    }

    fn apply_repeat_mode(&mut self) {
        let native = mode_to_native(&self.repeat_mode);
        // B27 原生播放器保持 RepeatMode.Off / 非 shuffle：单曲/列表/随机切歌由 JS/Rust 在
        // URL 轨结束进入 default 占位轨时统一调度（utils.ts setLoop 未被主链路使用）。
        // 若把 Media3 repeat 设为 ONE/ALL，双轨队列会直接循环 URL 轨或吞掉占位轨切歌事件。
        bridge::set_repeat_mode(0);
        bridge::set_shuffle(false);
        // 对应原版 repeatMode.ts syncNotificationRepeatMode：同步通知栏播放模式按钮图标。
        bridge::set_notification_repeat_mode(native);
    }

    /// 对应原版 `syncListFromQueue()`：把原生 `TrackPlayer.getQueue()` 拉回作为队列唯一镜像。
    /// 解析失败时保留旧镜像（原版 catch 后仅记录错误，不清空）。
    pub fn sync_native_queue_mirror(&mut self, queue_json: &str) {
        if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(queue_json) {
            self.native_queue_mirror = items;
        }
    }

    pub fn setting_value(&self, key: &str) -> Value {
        self.setting.get(key).cloned().unwrap_or(Value::Null)
    }

    pub fn update_setting_value(&mut self, key: &str, value: Value) -> Result<(), String> {
        if key == "desktopLyric.enable" && js_truthy(&value) {
            #[cfg(target_os = "android")]
            if !crate::plugins::permissions::has_overlay_permission() {
                // 对应原版 DesktopLyricEnable：无悬浮窗权限时开启失败，不改设置值。
                self.pending_overlay_permission_prompt = true;
                return Ok(());
            }
        }
        let mut patch = Map::new();
        patch.insert(key.to_string(), value.clone());
        let result = self.common.update_setting(&self.data, &patch)?;
        self.setting = self.common.setting.setting.clone();
        self.online.update_runtime_state(
            Value::Object(self.setting.clone()),
            self.service_client.snapshot().quality_list,
            self.service_client.snapshot().fallback_owners,
        );
        if key == "player.togglePlayMethod" {
            let previous_mode = self.repeat_mode.clone();
            if let Some(mode) = self.setting.get(key).and_then(Value::as_str) {
                self.repeat_mode = mode.to_string();
            }
            if previous_mode != self.repeat_mode {
                // 原版 configUpdated：切换播放模式时清空已播放列表；切到随机时把当前非临时曲目加入。
                self.played_list.clear();
                if self.repeat_mode == "random" {
                    if let (Some(list_id), Some(music)) =
                        (self.queue_list_id.clone(), self.current_music.clone())
                    {
                        if list_id != LIST_IDS_TEMP {
                            self.add_played_entry(&list_id, &music);
                        }
                    }
                }
            }
            self.apply_repeat_mode();
            // 对应 B27 preloadNextMusic.ts `configUpdated`：已有非临时预加载信息时，
            // 重置随机预选缓存与预加载状态，并把基准进度设为当前播放进度。
            let now_play_time = self.play_progress_now_ms.max(0.0) / 1000.0;
            if self.preload_next.on_toggle_method_config_updated(true, now_play_time) {
                self.random_next_music_info = None;
            }
        } else if key == "player.volume" {
            // 对应原版 PlayDetail 音量滑块走 TrackPlayer.setUserVolume：通知焦点策略用户已接管音量。
            let volume = self
                .setting
                .get("player.volume")
                .and_then(Value::as_f64)
                .unwrap_or(1.0) as f32;
            bridge::set_user_volume(volume);
        } else if key == "player.playbackRate"
            || key == "player.playbackPitch"
            || key == "player.equalizer.enable"
            || key == "player.equalizer.bands"
            || key == "player.isHandleAudioFocus"
            || key == "player.autoResumeAfterInterrupt"
            || key == "player.duckOnTransientDuck"
            || key == "player.isEnableAudioOffload"
        {
            self.apply_player_setting();
        } else if key == "desktopLyric.enable" {
            let enabled = self.setting.get(key).map(js_truthy).unwrap_or(false);
            if enabled {
                self.apply_desktop_lyric_style();
                let _ = crate::plugins::desktop_lyric::show();
                if let Some(line) = self.lyric_lines.get(self.lyric_index) {
                    crate::plugins::desktop_lyric::update(&line.text);
                }
            } else {
                let _ = crate::plugins::desktop_lyric::hide();
            }
            // 对应原版 desktopLyric.ts syncLyricButtonState：通知栏「词」按钮随桌面歌词开关切换高亮。
            bridge::set_lyric_button_active(enabled);
        } else if key.starts_with("desktopLyric.") {
            self.apply_desktop_lyric_style();
        } else if key == "theme.id" || key == "common.isAutoTheme" {
            self.refresh_theme();
        } else if key == "common.langId" {
            // 对应原版 setLanguage：写 common.langId 并通知平台应用语言。
            let locale = value.as_str().unwrap_or("zh_cn").to_string();
            struct NoopPlatform;
            impl crate::core::common::CommonPlatform for NoopPlatform {
                fn apply_language(&mut self, _locale: &str) {}
                fn hide_desktop_lyric(&mut self) {}
                fn destroy_player(&mut self) {}
                fn hide_desktop_lyric_view(&mut self) {}
                fn exit_app(&mut self) {}
            }
            let mut platform = NoopPlatform;
            let _ = self.common.set_language(&self.data, &locale, &mut platform);
        } else if key == "list.addMusicLocationType" {
            self.list.set_add_music_location_type(value.as_str().unwrap_or("top"));
        }
        self.apply_notification_setting_change(key);
        let _ = result;
        Ok(())
    }

    /// 对应原版 `theme.ts setTheme(id)` + `getTheme()`：写入 theme.id 并按自动亮暗模式解析当前调色板。
    pub fn refresh_theme(&mut self) {
        self.active_theme = theme::resolve_theme(
            &self.setting,
            crate::plugins::permissions::is_night_mode(),
        );
    }

    pub fn theme_palette(&self) -> &'static ThemePalette {
        theme::find_theme(self.active_theme.id).unwrap_or(&theme::THEMES[0])
    }

    /// 对应原版 `core/common.ts setFontSize(size)`：写 CommonState 并持久化 `saveFontSize`。
    pub fn set_font_size(&mut self, size: f64) -> Result<(), String> {
        self.common
            .set_font_size(&self.data, size)
            .map_err(|err| err.to_string())
    }

    /// 对应原版 `desktopLyric.ts showDesktopLyric` / `setTextSize` / `setAlpha` / `setWidth` /
    /// `setMaxLineNum` / `setLyricTextPosition` / `setColor` / `toggleLock` / `setSingleLine` /
    /// `setShowToggleAnima` 的参数换算与下发。
    pub fn apply_desktop_lyric_style(&self) {
        let number = |key: &str, default: f64| {
            self.setting
                .get(key)
                .and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
                .unwrap_or(default)
        };
        let string = |key: &str, default: &str| {
            self.setting
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or(default)
                .to_string()
        };
        let flag = |key: &str, default: bool| {
            self.setting
                .get(key)
                .map(js_truthy)
                .unwrap_or(default)
        };
        let _ = crate::plugins::desktop_lyric::set_text_size(number("desktopLyric.style.fontSize", 180.0));
        let _ = crate::plugins::desktop_lyric::set_alpha(number("desktopLyric.style.opacity", 100.0));
        let _ = crate::plugins::desktop_lyric::set_width(number("desktopLyric.width", 100.0) as i32);
        let _ = crate::plugins::desktop_lyric::set_max_line_num(number("desktopLyric.maxLineNum", 5.0) as i32);
        let _ = crate::plugins::desktop_lyric::set_text_position(
            &string("desktopLyric.textPosition.x", "center"),
            &string("desktopLyric.textPosition.y", "center"),
        );
        let _ = crate::plugins::desktop_lyric::set_color(
            &string("desktopLyric.style.lyricUnplayColor", "rgba(255, 255, 255, 1)"),
            &string("desktopLyric.style.lyricPlayedColor", "rgba(7, 197, 86, 1)"),
            &string("desktopLyric.style.lyricShadowColor", "rgba(0, 0, 0, 0.6)"),
        );
        let _ = crate::plugins::desktop_lyric::set_lock(flag("desktopLyric.isLock", true));
        let _ = crate::plugins::desktop_lyric::set_single_line(flag("desktopLyric.isSingleLine", false));
        let _ = crate::plugins::desktop_lyric::set_show_toggle_anima(flag("desktopLyric.showToggleAnima", true));
    }

    /// 设置控件提交：CheckBoxItem（含运行时开关 @userApiLog）。
    pub fn commit_setting_bool(&mut self, key: &str, value: bool) -> Result<(), String> {
        match key {
            "@userApiLog" => {
                self.is_enable_user_api_log = value;
                self.service_client.set_enable_source_log(value);
                Ok(())
            }
            _ => self.update_setting_value(key, Value::Bool(value)),
        }
    }

    /// 设置控件提交：SubTitle + CheckBox 选项（含字体大小/桌面歌词主题色特殊项）。
    pub fn commit_setting_option(&mut self, key: &str, option: &str) -> Result<(), String> {
        match key {
            "@fontSize" => {
                let size = option.parse::<f64>().map_err(|_| self.custom_text("c_font_size_invalid"))?;
                self.set_font_size(size)
            }
            "@desktopLyricTheme" => {
                let mut parts = option.splitn(2, '|');
                let played = parts.next().unwrap_or("#08e664");
                let shadow = parts.next().unwrap_or("rgba(0,0,0,0.6)");
                self.update_setting_value("desktopLyric.style.lyricPlayedColor", Value::String(played.to_string()))?;
                self.update_setting_value("desktopLyric.style.lyricShadowColor", Value::String(shadow.to_string()))
            }
            _ => self.update_setting_value(key, Value::String(option.to_string())),
        }
    }

    /// 设置控件提交：InputItem（当前仅原版 MaxCache.tsx 的 player.cacheSize）。
    pub fn commit_setting_input(&mut self, key: &str, raw: &str) -> Result<(), String> {
        if key != "player.cacheSize" {
            return self.update_setting_value(key, Value::String(raw.to_string()));
        }
        const MAX_SIZE: i64 = 1024 * 1024 * 1024;
        let parsed = raw.trim().parse::<i64>().ok();
        let size = match parsed {
            None => String::new(),
            Some(n) if n < 0 => String::new(),
            Some(n) if n > MAX_SIZE => MAX_SIZE.to_string(),
            Some(n) => n.to_string(),
        };
        let current = self
            .setting
            .get(key)
            .and_then(|v| v.as_str().map(str::to_string).or_else(|| v.as_i64().map(|n| n.to_string())))
            .unwrap_or_default();
        if current == size {
            return Ok(());
        }
        self.update_setting_value(key, Value::String(size))?;
        self.status_text = self.i18n_text("setting_play_cache_size_save_tip");
        Ok(())
    }

    /// 设置控件提交：Slider。
    pub fn commit_setting_number(&mut self, key: &str, value: f64) -> Result<(), String> {
        let number = if value.fract() == 0.0 { json!(value as i64) } else { json!(value) };
        self.update_setting_value(key, number)
    }

    /// 对应原版 CacheModule.getAppCacheSize + TrackPlayer.getCacheSize：
    /// 只统计真实缓存目录字节，不再按元数据条数伪造 1KB/条。
    fn cache_dir_size(&self) -> f64 {
        crate::plugins::permissions::app_cache_size(&self.app_dir)
    }

    pub fn cache_size_text(&self) -> String {
        let bytes = self.cache_dir_size();
        format!(
            "{}{}",
            self.i18n_text("setting_other_cache_size"),
            crate::utils::common::size_formate(bytes)
        )
    }

    /// 对应原版 getMetaCache 计数的 `x + y` 展示（其他音源键数 + 歌词键数）。
    pub fn cache_meta_tip(&self) -> String {
        let meta = self.data.get_meta_cache();
        let other = meta
            .get("otherSourceKeys")
            .and_then(Value::as_array)
            .map(|a| a.len())
            .unwrap_or(0);
        let lyric = meta
            .get("lyricKeys")
            .and_then(Value::as_array)
            .map(|a| a.len())
            .unwrap_or(0);
        if other == 0 && lyric == 0 {
            String::new()
        } else {
            format!("{other} + {lyric}")
        }
    }

    fn clear_cache_dir(&self) {
        let _ = crate::plugins::permissions::clear_app_cache(&self.app_dir);
    }

    /// CleanCache.tsx 清缓存时重置的三类权限提示标记。
    fn reset_permission_prompt_flags(&self) {
        for key in [
            "@notification_tip_enable",
            "@startup_permission_tip",
            "@ignoring_battery_optimization_tip_enable",
        ] {
            let _ = self.data.storage.remove_data(key);
        }
    }

    pub fn cache_action_needs_confirm(action: &str) -> bool {
        matches!(
            action,
            "cache_all" | "cache_resource" | "cache_url" | "cache_lyric" | "cache_other_source"
        )
    }

    /// 对应原版 CleanCache.tsx 的确认后动作序列（含清日志与重置权限提示标记）。
    pub fn apply_cache_action(&mut self, action: &str) {
        match action {
            "cache_all" => {
                self.clear_cache_dir();
                let _ = self.data.clear_music_url(None);
                let _ = self.data.clear_other_source(None);
                let _ = self.data.clear_lyric(None);
                let _ = self.data.clear_edited_lyric();
                let _ = self.runtime_log.clear_logs(None);
                self.reset_permission_prompt_flags();
                self.status_text = self.i18n_text("setting_other_cache_clear_success_tip");
            }
            "cache_resource" => {
                self.clear_cache_dir();
                self.reset_permission_prompt_flags();
                self.status_text = self.i18n_text("setting_other_cache_clear_success_tip");
            }
            "cache_url" => {
                let _ = self.data.clear_music_url(None);
                self.status_text = self.i18n_text("setting_other_cache_clear_success_tip");
            }
            "cache_lyric" => {
                let _ = self.data.clear_lyric(None);
                let _ = self.data.clear_edited_lyric();
                self.status_text = self.i18n_text("setting_other_cache_clear_success_tip");
            }
            "cache_other_source" => {
                let _ = self.data.clear_other_source(None);
                self.status_text = self.i18n_text("setting_other_cache_clear_success_tip");
            }
            _ => {}
        }
    }

    /// 设置页 Button / Link 回调（对应原版 CleanCache/Log/About/Theme 的按钮）。
    pub fn perform_setting_action(&mut self, action: &str) {
        match action {
            "theme_more" => self.show_all_themes = !self.show_all_themes,
            "cache_all" | "cache_resource" | "cache_url" | "cache_lyric" | "cache_other_source" => {
                self.apply_cache_action(action);
            }
            "log_view" => self.load_log_category("all"),
            "log_category_error" | "log_global_error" => self.load_log_category("error"),
            "log_category_source" | "log_source_api" => self.load_log_category("source"),
            "log_category_diagnose" | "log_play_diagnose" => self.load_log_category("diagnose"),
            "log_category_debug" => self.load_log_category("debug"),
            "log_clear" => { self.clear_all_runtime_logs(); }
            "log_permission_fix" => {
                if !crate::plugins::permissions::request_legacy_storage_permission()
                    && !crate::plugins::permissions::open_all_files_permission_settings()
                {
                    self.status_text = self.i18n_text("toast_storage_permission_denied");
                }
            }
            "about_license" => self.status_text = self.custom_text("c_about_license_hint"),
            "about_update" => self.status_text = self.custom_text("c_about_update_hint").replace("{version}", APP_VERSION),
            "about_home" => { let _ = crate::plugins::permissions::open_url("https://github.com/lyswhut/lx-music-mobile#readme"); }
            "about_releases" => { let _ = crate::plugins::permissions::open_url("https://github.com/lyswhut/lx-music-mobile/releases"); }
            "about_faq" => { let _ = crate::plugins::permissions::open_url("https://lyswhut.github.io/lx-music-doc/mobile/faq"); }
            "about_issue" => { let _ = crate::plugins::permissions::open_url("https://github.com/lyswhut/lx-music-mobile/issues?q=is%3Aissue+"); }
            "about_part" => { let _ = crate::plugins::permissions::open_url("https://github.com/lyswhut/lx-music-mobile#%E9%A1%B9%E7%9B%AE%E5%8D%8F%E8%AE%AE"); }
            "about_pact" => self.status_text = self.custom_text("c_about_pact_hint"),
            _ => {}
        }
    }

    /// 对应原版 `log.init` 后的首条调试日志 `App / 应用启动`（受 common.enableDebugLog 控制）。
    fn log_startup_debug(&self) {
        let enabled = self
            .setting
            .get("common.enableDebugLog")
            .map(crate::utils::js::js_truthy)
            .unwrap_or(true);
        if enabled {
            self.runtime_log
                .debug(crate::utils::logger::LogLevel::Info, "App", "应用启动");
        }
    }

    /// 把 UserApiService 推送的日志事件落到 source.log / debug.log。
    /// 对应原版 userApi log 桥：脚本日志写 source.log（受「记录自定义源日志」开关控制），
    /// 宿主侧告警写 debug 日志。
    pub fn drain_user_api_runtime_logs(&mut self) {
        let mut events = Vec::new();
        if let Some(rx) = self.user_api_events.as_ref() {
            while let Ok(event) = rx.try_recv() {
                events.push(event);
            }
        }
        if events.is_empty() {
            return;
        }
        let debug_enabled = self
            .setting
            .get("common.enableDebugLog")
            .map(crate::utils::js::js_truthy)
            .unwrap_or(true);
        for event in events {
            match event {
                UserApiControllerEvent::Service(UserApiServiceEvent::SourceLog { message, .. }) => {
                    if self.is_enable_user_api_log {
                        self.runtime_log.source(&message);
                    }
                }
                UserApiControllerEvent::Service(UserApiServiceEvent::HostLog { level, message }) => {
                    if !debug_enabled {
                        continue;
                    }
                    let lvl = match level.to_ascii_lowercase().as_str() {
                        "warn" | "warning" => crate::utils::logger::LogLevel::Warn,
                        "error" => crate::utils::logger::LogLevel::Error,
                        "debug" => crate::utils::logger::LogLevel::Debug,
                        _ => crate::utils::logger::LogLevel::Info,
                    };
                    self.runtime_log.debug(lvl, "userApi", &message);
                }
                UserApiControllerEvent::ApiSourceSwitchFailed { api_id, error } => {
                    self.runtime_log
                        .error(&format!("切换音源失败[{api_id}]: {error}"));
                }
                _ => {}
            }
        }
    }

    pub fn source_list(&self) -> Vec<Value> {
        let active_id = self
            .setting
            .get("common.apiSource")
            .and_then(Value::as_str)
            .unwrap_or("");
        self.data
            .get_user_api_list()
            .into_iter()
            .map(|mut info| {
                if let Some(obj) = info.as_object_mut() {
                    let is_active = obj.get("id").and_then(Value::as_str) == Some(active_id);
                    obj.insert("isActive".to_string(), Value::Bool(is_active));
                }
                info
            })
            .collect()
    }

    pub fn switch_source(&mut self, index: usize) -> Result<(), String> {
        self.switch_source_with_waiter(index).map(|_| ())
    }

    /// 对应原版 `setApiSource(id)`：写设置、切换宿主源并返回 init Promise 等待句柄。
    /// 供「更新音源」在线更新复用时等待脚本重新加载完成。
    fn switch_source_with_waiter(&mut self, index: usize) -> Result<ApiInitPromiseWaiter, String> {
        let list = self.source_list();
        let Some(info) = list.get(index) else {
            return Err(self.custom_text("c_source_not_found"));
        };
        let id = info.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        self.switch_source_id_with_waiter(
            &id,
            info.get("name").and_then(Value::as_str).unwrap_or(""),
        )
    }

    fn switch_source_id_with_waiter(
        &mut self,
        id: &str,
        name: &str,
    ) -> Result<ApiInitPromiseWaiter, String> {
        if id.is_empty() {
            return Err(self.custom_text("c_source_id_empty"));
        }
        self.update_setting_value("common.apiSource", Value::String(id.to_string()))?;
        let waiter = self.user_api.set_api_source(id, 0);
        self.status_text = self.custom_text("c_switching_source").replace("{name}", &name);
        Ok(waiter)
    }

    pub fn import_source_script(&mut self, script: &str) -> Result<Value, String> {
        let now = chrono::Utc::now().timestamp_millis();
        let info = crate::core::user_api::import_user_api(
            &self.data,
            &mut self.user_api.store().lock().unwrap(),
            script,
            now,
            "zh_cn",
            "001",
        )
        .map_err(|e| e.to_string())?;
        let id = info.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        let imported_name = info.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        self.status_text = self.custom_text("c_source_imported").replace("{name}", &imported_name);
        if !id.is_empty() {
            let _ = self.switch_source(
                self.source_list()
                    .iter()
                    .position(|v| v.get("id").and_then(Value::as_str) == Some(id.as_str()))
                    .unwrap_or(usize::MAX),
            );
        }
        Ok(info)
    }

    pub fn list_tabs(&self) -> Vec<Value> {
        self.list.state.all_list.clone()
    }

    pub fn switch_mylist(&mut self, id: &str) -> Vec<Value> {
        self.mylist_id = id.to_string();
        let _ = self.list.set_active_list(&self.data, id);
        self.mylist_songs = self.list.get_list_musics(&self.data, id);
        self.mylist_ui.selected.clear();
        self.mylist_ui.prev_select_index = None;
        self.mylist_ui.select_all = false;
        self.refresh_mylist_search();
        self.mylist_songs.clone()
    }

    pub fn refresh_mylist(&mut self) -> Vec<Value> {
        let id = self.mylist_id.clone();
        self.mylist_songs = self.list.get_list_musics(&self.data, &id);
        self.refresh_mylist_search();
        self.mylist_songs.clone()
    }

    /// 当前激活列表正在播放的行索引（对应原版 List `usePlayIndex`）。
    pub fn mylist_play_index(&self) -> i32 {
        if self.queue_list_id.as_deref() == Some(self.mylist_id.as_str()) {
            self.queue_index as i32
        } else {
            -1
        }
    }

    pub fn mylist_selected_musics(&self) -> Vec<Value> {
        self.mylist_ui
            .selected
            .iter()
            .filter_map(|idx| self.mylist_songs.get(*idx).cloned())
            .collect()
    }

    /// 对应 List.handleSelect：单选点选 / 区间连选（反向区间保持原版 reverse 顺序）。
    pub fn mylist_select_row(&mut self, index: usize, total: usize) {
        if index >= total {
            return;
        }
        if self.mylist_ui.select_mode == "range" {
            if self.mylist_ui.selected.is_empty() {
                self.mylist_ui.selected = vec![index];
                self.mylist_ui.prev_select_index = Some(index);
            } else if let Some(prev) = self.mylist_ui.prev_select_index {
                if prev == index {
                    self.mylist_ui.selected.clear();
                } else if index > prev {
                    self.mylist_ui.selected = (prev..=index).collect();
                } else {
                    self.mylist_ui.selected = (index..=prev).rev().collect();
                }
            } else {
                self.mylist_ui.selected = vec![index];
                self.mylist_ui.prev_select_index = Some(index);
            }
        } else {
            self.mylist_ui.prev_select_index = Some(index);
            if let Some(pos) = self.mylist_ui.selected.iter().position(|v| *v == index) {
                self.mylist_ui.selected.remove(pos);
            } else {
                self.mylist_ui.selected.push(index);
            }
        }
        self.mylist_ui.select_all = !self.mylist_ui.selected.is_empty()
            && self.mylist_ui.selected.len() == total;
    }

    pub fn mylist_select_all(&mut self, all: bool) {
        if all {
            self.mylist_ui.selected = (0..self.mylist_songs.len()).collect();
            self.mylist_ui.select_all = !self.mylist_ui.selected.is_empty();
        } else {
            self.mylist_ui.selected.clear();
            self.mylist_ui.select_all = false;
        }
    }

    pub fn mylist_enter_multi(&mut self, index: usize) {
        let ui = &mut self.mylist_ui;
        ui.multi_mode = true;
        ui.selected = vec![index];
        ui.prev_select_index = Some(index);
        ui.select_all = self.mylist_songs.len() == 1;
    }

    pub fn mylist_exit_multi(&mut self) {
        let ui = &mut self.mylist_ui;
        ui.multi_mode = false;
        ui.selected.clear();
        ui.prev_select_index = None;
        ui.select_all = false;
    }

    pub fn mylist_clear_selection(&mut self) {
        let ui = &mut self.mylist_ui;
        ui.selected.clear();
        ui.select_all = false;
    }

    pub fn mylist_switch_select_mode(&mut self, mode: &str) {
        self.mylist_ui.select_mode = if mode == "range" { "range" } else { "single" }.to_string();
    }

    pub fn remove_mylist_ids(&mut self, ids: &[String]) -> Result<(), String> {
        let list_id = self.mylist_id.clone();
        self.list
            .list_music_remove(&self.data, &list_id, ids)
            .map(|_| ())
            .map_err(|e| e.to_string())?;
        self.refresh_mylist();
        self.mylist_clear_selection();
        Ok(())
    }

    pub fn update_mylist_position(&mut self, position: usize, ids: &[String]) -> Result<(), String> {
        let list_id = self.mylist_id.clone();
        self.list
            .list_music_update_position(&self.data, &list_id, position, ids)
            .map(|_| ())
            .map_err(|e| e.to_string())?;
        self.refresh_mylist();
        self.mylist_clear_selection();
        Ok(())
    }

    /// 对应 MyList/MusicList/listAction.ts `searchListMusic`：
    /// 先按 name/singer/album 完全包含分组，再对剩余项做字符间 `.*` 模糊匹配并按相似度降序。
    pub fn compute_mylist_search(&self, text: &str) -> Vec<usize> {
        let text_lower = text.to_lowercase();
        if text.is_empty() {
            return Vec::new();
        }
        let mut name_set = Vec::new();
        let mut singer_set = Vec::new();
        let mut album_set = Vec::new();
        for (idx, music) in self.mylist_songs.iter().enumerate() {
            let name = music.get("name").and_then(Value::as_str).unwrap_or("").to_lowercase();
            let singer = music.get("singer").and_then(Value::as_str).unwrap_or("").to_lowercase();
            let album = music
                .get("meta")
                .and_then(|m| m.get("albumName"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_lowercase();
            if name.contains(&text_lower) {
                name_set.push(idx);
            } else if singer.contains(&text_lower) {
                singer_set.push(idx);
            } else if album.contains(&text_lower) {
                album_set.push(idx);
            }
        }
        let needle: Vec<char> = text_lower.chars().collect();
        let mut fuzzy: Vec<(f64, usize)> = Vec::new();
        for (idx, music) in self.mylist_songs.iter().enumerate() {
            if name_set.contains(&idx) || singer_set.contains(&idx) || album_set.contains(&idx) {
                continue;
            }
            let name = music.get("name").and_then(Value::as_str).unwrap_or("");
            let singer = music.get("singer").and_then(Value::as_str).unwrap_or("");
            let album = music
                .get("meta")
                .and_then(|m| m.get("albumName"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let combined = format!("{name}{singer}{album}");
            let hay: Vec<char> = combined.to_lowercase().chars().collect();
            let mut pos = 0usize;
            let mut matched = true;
            for ch in &needle {
                if let Some(found) = hay[pos..].iter().position(|c| c == ch) {
                    pos += found + 1;
                } else {
                    matched = false;
                    break;
                }
            }
            if matched {
                sort_insert(&mut fuzzy, (similar(text, &combined), idx));
            }
        }
        let mut result = Vec::with_capacity(name_set.len() + singer_set.len() + album_set.len() + fuzzy.len());
        result.extend(name_set);
        result.extend(singer_set);
        result.extend(album_set);
        result.extend(fuzzy.into_iter().rev().map(|(_, idx)| idx));
        result
    }

    pub fn refresh_mylist_search(&mut self) {
        if self.mylist_search_keyword.is_empty() {
            self.mylist_search_indices.clear();
        } else {
            self.mylist_search_indices = self.compute_mylist_search(&self.mylist_search_keyword);
        }
    }

    pub fn set_mylist_search_keyword(&mut self, keyword: &str) {
        self.mylist_search_keyword = keyword.to_string();
        self.refresh_mylist_search();
    }

    pub fn mylist_search_musics(&self) -> Vec<Value> {
        self.mylist_search_indices
            .iter()
            .filter_map(|idx| self.mylist_songs.get(*idx).cloned())
            .collect()
    }

    /// 对应 ListMenu.hasEditMetadata：仅本地歌曲且文件存在时启用「编辑标签」。
    pub fn mylist_menu_can_edit_metadata(&self, music: &Value) -> bool {
        if music.get("source").and_then(Value::as_str) != Some("local") {
            return false;
        }
        let path = music.pointer("/meta/filePath").and_then(Value::as_str).unwrap_or("");
        !path.is_empty() && std::path::Path::new(path).is_file()
    }

    /// 对应 MusicList.handleEditMetadata → MetadataEditModal.show(filePath)。
    /// 返回 (seq, file_path) 供后台线程读取标签。
    pub fn open_local_metadata_edit(&mut self, index: usize) -> Option<(u64, String)> {
        let music = self.mylist_songs.get(index)?.clone();
        if music.get("source").and_then(Value::as_str) != Some("local") {
            return None;
        }
        let path = music.pointer("/meta/filePath").and_then(Value::as_str)?.to_string();
        if path.is_empty() || !std::path::Path::new(&path).is_file() {
            return None;
        }
        self.metadata_edit_seq = self.metadata_edit_seq.wrapping_add(1);
        self.metadata_edit_open = true;
        self.metadata_edit_processing = false;
        self.metadata_edit_list_id = self.mylist_id.clone();
        self.metadata_edit_music_id = js_string(music.get("id"));
        self.metadata_edit_file_path = path.clone();
        self.metadata_edit_file_name = std::path::Path::new(&path)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        self.metadata_edit_original = MetadataFormData::default();
        self.metadata_edit_form = MetadataFormData::default();
        self.metadata_edit_matching_pic = false;
        self.metadata_edit_matching_lyric = false;
        Some((self.metadata_edit_seq, path))
    }

    /// 后台读取标签完成：填充表单与原始快照；失败时关闭弹窗并由调用方 toast「移动失败」（原版文案）。
    pub fn apply_metadata_loaded(&mut self, seq: u64, result: Result<Value, String>) -> Result<(), String> {
        if seq != self.metadata_edit_seq || !self.metadata_edit_open {
            return Err("stale".to_string());
        }
        match result {
            Ok(value) => {
                let form = MetadataFormData {
                    name: value.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
                    singer: value.get("singer").and_then(Value::as_str).unwrap_or("").to_string(),
                    album_name: value.get("albumName").and_then(Value::as_str).unwrap_or("").to_string(),
                    pic: value.get("pic").and_then(Value::as_str).unwrap_or("").to_string(),
                    lyric: value.get("lyric").and_then(Value::as_str).unwrap_or("").to_string(),
                    interval: value.get("interval").and_then(Value::as_str).unwrap_or("").to_string(),
                };
                if let Some(name) = value.get("fileName").and_then(Value::as_str) {
                    self.metadata_edit_file_name = name.to_string();
                }
                self.metadata_edit_original = form.clone();
                self.metadata_edit_form = form;
                Ok(())
            }
            Err(err) => {
                self.metadata_edit_open = false;
                Err(err)
            }
        }
    }

    /// MetadataForm.handleUpdateName/Singer/AlbumName：JS substring(0,150) 截断。
    pub fn metadata_update_field(&mut self, field: &str, value: &str) {
        let truncated: String = value.chars().take(150).collect();
        match field {
            "name" => self.metadata_edit_form.name = truncated,
            "singer" => self.metadata_edit_form.singer = truncated,
            "albumName" => self.metadata_edit_form.album_name = truncated,
            "lyric" => self.metadata_edit_form.lyric = value.to_string(),
            "pic" => self.metadata_edit_form.pic = value.to_string(),
            _ => {}
        }
    }

    /// ParseName.parsePath：无扩展名时整体参与拆分（原版 A09-023 修复后的行为）。
    pub fn metadata_parse_file_name(&mut self, artist_first: bool) {
        let dot = self.metadata_edit_file_name.rfind('.');
        let base = match dot {
            Some(idx) if idx > 0 => &self.metadata_edit_file_name[..idx],
            _ => self.metadata_edit_file_name.as_str(),
        };
        let mut parts = base.split('-').map(|p| p.trim());
        let first = parts.next().unwrap_or("").to_string();
        let second = parts.next().unwrap_or("").to_string();
        let (name, singer) = if artist_first { (second, first) } else { (first, second) };
        self.metadata_edit_form.name = name.chars().take(150).collect();
        if !singer.is_empty() {
            self.metadata_edit_form.singer = singer.chars().take(150).collect();
        }
    }

    /// 保存前校验/生成差异载荷（对应 handleUpdate 的 trim、空歌名拦截与三项 diff）。
    pub fn metadata_build_save_payload(&self) -> Result<Value, &'static str> {
        let trimmed = MetadataFormData {
            name: self.metadata_edit_form.name.trim().to_string(),
            singer: self.metadata_edit_form.singer.trim().to_string(),
            album_name: self.metadata_edit_form.album_name.trim().to_string(),
            pic: self.metadata_edit_form.pic.clone(),
            lyric: self.metadata_edit_form.lyric.clone(),
            interval: self.metadata_edit_form.interval.clone(),
        };
        if trimmed.name.is_empty() {
            return Err("metadata_edit_modal_tip");
        }
        let orig = &self.metadata_edit_original;
        Ok(json!({
            "original": {
                "name": orig.name, "singer": orig.singer, "albumName": orig.album_name,
                "pic": orig.pic, "lyric": orig.lyric, "interval": orig.interval,
            },
            "form": {
                "name": trimmed.name, "singer": trimmed.singer, "albumName": trimmed.album_name,
                "pic": trimmed.pic, "lyric": trimmed.lyric, "interval": trimmed.interval,
            },
            "changedText": trimmed.name != orig.name || trimmed.singer != orig.singer || trimmed.album_name != orig.album_name,
            "changedPic": trimmed.pic != orig.pic,
            "changedLyric": trimmed.lyric != orig.lyric,
        }))
    }

    /// 保存成功后对应 handleUpdateMusicInfo：更新当前列表中的 name/singer/meta.albumName。
    pub fn apply_metadata_saved(&mut self, value: Value) {
        let name = value.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        let singer = value.get("singer").and_then(Value::as_str).unwrap_or("").to_string();
        let album_name = value.get("albumName").and_then(Value::as_str).unwrap_or("").to_string();
        let pic = value.get("pic").and_then(Value::as_str).unwrap_or("").to_string();
        let lyric = value.get("lyric").and_then(Value::as_str).unwrap_or("").to_string();
        let interval = value.get("interval").and_then(Value::as_str).unwrap_or("").to_string();
        self.metadata_edit_form = MetadataFormData {
            name: name.clone(),
            singer: singer.clone(),
            album_name: album_name.clone(),
            pic,
            lyric,
            interval,
        };
        let list_id = self.metadata_edit_list_id.clone();
        let music_id = self.metadata_edit_music_id.clone();
        let songs = self.list.get_list_musics(&self.data, &list_id);
        if let Some(mut music) = songs.into_iter().find(|m| js_string(m.get("id")) == music_id) {
            if let Some(obj) = music.as_object_mut() {
                obj.insert("name".to_string(), Value::String(name));
                obj.insert("singer".to_string(), Value::String(singer));
                if let Some(meta) = obj.get_mut("meta").and_then(Value::as_object_mut) {
                    meta.insert("albumName".to_string(), Value::String(album_name));
                }
            }
            let _ = self.list.list_music_update(
                &self.data,
                &[json!({"id": list_id, "musicInfo": music})],
            );
        }
        self.metadata_edit_open = false;
        self.metadata_edit_processing = false;
        if self.mylist_id == list_id {
            self.refresh_mylist();
        }
    }

    /// 构造在线匹配封面/歌词使用的本地 MusicInfo（对应原版 MetadataForm 中的内联对象）。
    pub fn metadata_match_music_info(&self) -> Value {
        let path = self.metadata_edit_file_path.clone();
        json!({
            "id": path,
            "interval": self.metadata_edit_form.interval,
            "meta": {
                "albumName": self.metadata_edit_form.album_name,
                "ext": "",
                "filePath": path,
                "songId": path,
            },
            "name": self.metadata_edit_form.name,
            "singer": self.metadata_edit_form.singer,
            "source": "local",
        })
    }

    /// 对应 `handleOnlineMatchPic` 的 `matcheingPic.has(path)` 防重入。
    pub fn metadata_match_pic_start(&mut self) -> Option<(u64, Value)> {
        if !self.metadata_edit_open || self.metadata_edit_matching_pic {
            return None;
        }
        self.metadata_edit_matching_pic = true;
        Some((self.metadata_edit_seq, self.metadata_match_music_info()))
    }

    pub fn metadata_match_lyric_start(&mut self) -> Option<(u64, Value)> {
        if !self.metadata_edit_open || self.metadata_edit_matching_lyric {
            return None;
        }
        self.metadata_edit_matching_lyric = true;
        Some((self.metadata_edit_seq, self.metadata_match_music_info()))
    }

    pub fn metadata_match_pic_done(&mut self, seq: u64, result: Result<String, String>) {
        if seq != self.metadata_edit_seq {
            return;
        }
        self.metadata_edit_matching_pic = false;
        if let Ok(pic) = result {
            if self.metadata_edit_open && !pic.is_empty() {
                self.metadata_edit_form.pic = pic;
            }
        }
    }

    pub fn metadata_match_lyric_done(&mut self, seq: u64, result: Result<String, String>) {
        if seq != self.metadata_edit_seq {
            return;
        }
        self.metadata_edit_matching_lyric = false;
        if let Ok(lyric) = result {
            if self.metadata_edit_open {
                self.metadata_edit_form.lyric = lyric;
            }
        }
    }

    /// 打开 MusicToggleModal：返回 (seq, name, singer)，由后台按原版 searchMusic 跨源搜索。
    pub fn open_toggle_source(&mut self, index: usize) -> Option<(u64, String, String)> {
        let music = self.mylist_songs.get(index)?.clone();
        self.toggle_source_seq = self.toggle_source_seq.wrapping_add(1);
        self.toggle_source_open = true;
        self.toggle_source_loading = true;
        self.toggle_source_error = false;
        self.toggle_source_sources.clear();
        self.toggle_source_active.clear();
        self.toggle_source_lists.clear();
        self.toggle_source_selected = None;
        self.toggle_source_list_id = self.mylist_id.clone();
        self.toggle_source_original = music.clone();
        self.toggle_source_duplicate_pending = false;
        Some((
            self.toggle_source_seq,
            js_string(music.get("name")),
            js_string(music.get("singer")),
        ))
    }

    /// 应用多源搜索结果（已按源分组并转成新 MusicInfo）；reqSeq 过期结果丢弃。
    pub fn apply_toggle_source_search(&mut self, seq: u64, results: Vec<Value>) {
        if seq != self.toggle_source_seq || !self.toggle_source_open {
            return;
        }
        self.toggle_source_loading = false;
        self.toggle_source_error = false;
        self.toggle_source_sources.clear();
        self.toggle_source_lists.clear();
        for entry in results {
            let Some(source) = entry.get("source").and_then(Value::as_str) else { continue };
            let list: Vec<Value> = entry
                .get("list")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .map(crate::utils::music_info::to_new_music_info)
                        .collect()
                })
                .unwrap_or_default();
            if !self.toggle_source_sources.iter().any(|s| s == source) {
                self.toggle_source_sources.push(source.to_string());
            }
            self.toggle_source_lists.insert(source.to_string(), list);
        }
        if let Some(first) = self.toggle_source_sources.first().cloned() {
            self.toggle_source_active = first;
        }
    }

    pub fn fail_toggle_source_search(&mut self, seq: u64) {
        if seq != self.toggle_source_seq {
            return;
        }
        self.toggle_source_loading = false;
        self.toggle_source_error = true;
    }

    pub fn toggle_source_songs(&self) -> Vec<Value> {
        self.toggle_source_lists
            .get(&self.toggle_source_active)
            .cloned()
            .unwrap_or_default()
    }

    /// 对应 ListItem play 按钮：选中候选并加入稍后播放队首（是否 playNext 由 UI 层判断）。
    pub fn toggle_source_select_play(&mut self, index: usize) -> Option<Value> {
        let music = self.toggle_source_songs().get(index)?.clone();
        self.toggle_source_selected = Some(music.clone());
        // 原版 addTempPlayList([{ listId: LIST_IDS.PLAY_LATER(null), musicInfo, isTop: true }])
        self.temp_play_list.insert(0, json!({
            "musicInfo": music.clone(),
            "listId": "",
            "isTempPlay": true,
        }));
        Some(music)
    }

    pub fn toggle_source_confirm_enabled(&self) -> bool {
        let Some(selected) = &self.toggle_source_selected else { return false };
        let same = selected.get("id") == self.toggle_source_original.get("id");
        !same
    }

    /// 对应 listAction.ts handleToggleSource 的列表变换与播放联动判定。
    pub fn confirm_toggle_source(&mut self, duplicate_confirmed: bool) -> ToggleSourceOutcome {
        let Some(selected) = self.toggle_source_selected.clone() else {
            return ToggleSourceOutcome::Done;
        };
        let list_id = self.toggle_source_list_id.clone();
        let old = self.toggle_source_original.clone();
        let old_id = js_string(old.get("id"));
        let new_id = js_string(selected.get("id"));
        let songs = self.list.get_list_musics(&self.data, &list_id);
        let old_idx = songs.iter().position(|m| js_string(m.get("id")) == old_id);
        let Some(old_idx) = old_idx else {
            let add_type = self
                .setting
                .get("list.addMusicLocationType")
                .and_then(Value::as_str)
                .unwrap_or("top");
            if let Err(err) = self
                .list
                .list_music_add(&self.data, &list_id, vec![selected], add_type)
            {
                return ToggleSourceOutcome::Error(err);
            }
            self.toggle_source_open = false;
            if self.mylist_id == list_id {
                self.refresh_mylist();
            }
            return ToggleSourceOutcome::Done;
        };
        let dup_idx = songs.iter().position(|m| js_string(m.get("id")) == new_id);
        if dup_idx.is_some() && !duplicate_confirmed {
            self.toggle_source_duplicate_pending = true;
            return ToggleSourceOutcome::NeedDuplicateConfirm;
        }
        let mut remove_ids = vec![old_id.clone()];
        if dup_idx.is_some() {
            remove_ids.push(new_id.clone());
        }
        if let Err(err) = self.list.list_music_remove(&self.data, &list_id, &remove_ids) {
            return ToggleSourceOutcome::Error(err);
        }
        if let Err(err) = self
            .list
            .list_music_add(&self.data, &list_id, vec![selected], "bottom")
        {
            return ToggleSourceOutcome::Error(err);
        }
        let mut target_pos = old_idx;
        if let Some(di) = dup_idx {
            if di < old_idx {
                target_pos = old_idx - 1;
            }
        }
        if let Err(err) = self
            .list
            .list_music_update_position(&self.data, &list_id, target_pos, &[new_id.clone()])
        {
            return ToggleSourceOutcome::Error(err);
        }
        let playing_same = self.queue_list_id.as_deref() == Some(list_id.as_str())
            && self.current_music.as_ref().map(|m| js_string(m.get("id"))) == Some(old_id.clone());
        self.toggle_source_open = false;
        self.toggle_source_duplicate_pending = false;
        if self.mylist_id == list_id {
            self.refresh_mylist();
        }
        if playing_same {
            ToggleSourceOutcome::NeedPlay { list_id, music_id: new_id }
        } else {
            ToggleSourceOutcome::Done
        }
    }

    pub fn mylist_menu_can_source_detail(&self, music: &Value) -> bool {
        let (_, url) = self.share_music_parts(music);
        !url.is_empty()
    }

    pub fn mylist_menu_has_url_cache(&self, music: &Value) -> bool {
        self.data.has_music_url_by_music(music)
    }

    pub fn clear_music_url_cache(&self, music: &Value) -> Result<(), String> {
        self.data
            .clear_music_url_by_music(music)
            .map_err(|e| e.to_string())
    }

    pub fn music_disliked(&self, music: &Value) -> bool {
        self.dislike.has_dislike(music)
    }

    /// 对应 `core/dislikeList.ts addDislikeInfo([{ name, singer }])`。
    pub fn add_dislike_music(&mut self, music: &Value) -> Result<(), String> {
        let name = music.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        let singer = music.get("singer").and_then(Value::as_str).unwrap_or("").to_string();
        self.dislike
            .add_dislike_info(
                &self.data,
                &[DislikeMusicInfo {
                    name: if name.is_empty() { None } else { Some(name) },
                    singer: if singer.is_empty() { None } else { Some(singer) },
                }],
            )
            .map(|_| ())
    }

    pub fn current_music_disliked(&mut self) -> bool {
        let Some(music) = self.current_music.clone() else { return false };
        self.dislike.has_dislike(&music)
    }

    /// 对应原版 `addTempPlayList`：只入稍后播放队列并触发变更事件，不会自动起播；
    /// 后续 next/自动切歌由 `play_next_from_temp_list` 优先消费队首。
    pub fn add_play_later(&mut self, list_id: &str, musics: &[Value]) -> Option<PlayRequest> {
        for music in musics {
            self.temp_play_list.push(json!({
                "musicInfo": music,
                "listId": list_id,
                "isTempPlay": true,
            }));
        }
        None
    }

    /// 从稍后播放列表取队首并准备播放（对应原版 playNext 优先消费 tempPlayList）。
    pub fn play_next_from_temp_list(&mut self) -> Option<PlayRequest> {
        if self.temp_play_list.is_empty() {
            return None;
        }
        let entry = self.temp_play_list.remove(0);
        let music = entry.get("musicInfo").cloned().unwrap_or(Value::Null);
        let list_id = entry
            .get("listId")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| self.queue_list_id.clone());
        let mut queue = list_id
            .as_deref()
            .map(|id| self.list.get_list_musics(&self.data, id))
            .unwrap_or_default();
        let index = queue
            .iter()
            .position(|m| m.get("id") == music.get("id"))
            .unwrap_or_else(|| {
                queue = vec![music.clone()];
                0
            });
        // 来自 tempPlayList 的条目 isTempPlay=true：不写入随机已播放列表。
        self.prepare_play_inner(queue, index, list_id.as_deref(), true, false)
    }

    pub fn save_mylist_position(&self, position: f64) {
        let id = self.mylist_id.clone();
        let _ = self.data.save_list_position(&id, Some(position.max(0.0)));
    }

    pub fn mylist_saved_position(&self) -> f64 {
        self.data.get_list_position(&self.mylist_id)
    }

    pub fn mylist_fetching(&self) -> bool {
        self.list
            .state
            .fetching_list_status
            .get(&self.mylist_id)
            .copied()
            .unwrap_or(false)
    }

    /// 原版 `config/constant.ts LIST_SCROLL_POSITION_KEY`：我的列表抽屉列表独立滚动位置。
    pub fn mylist_list_saved_position(&self) -> f64 {
        self.data.get_list_position("__LIST_SCROLL_POSITION_KEY__")
    }

    pub fn save_mylist_list_position(&self, position: f64) {
        let _ = self
            .data
            .save_list_position("__LIST_SCROLL_POSITION_KEY__", Some(position.max(0.0)));
    }

    /// 对应 `ListNameEdit` 新建列表：`createUserList(position, [{ id: userlist_${now}, name, locationUpdateTime: now }])`。
    pub fn create_user_list_at(
        &mut self,
        position: usize,
        name: &str,
        now_ms: i64,
    ) -> Result<(), String> {
        let id = format!("userlist_{now_ms}");
        self.list.list_create(
            &self.data,
            position as isize,
            &[json!({
                "id": id,
                "name": name,
                "locationUpdateTime": now_ms,
            })],
        )
    }

    /// 对应 `ListNameEdit` 重命名：`updateUserList([{ ...listInfo, name }])`（保留 source/sourceListId 等原字段）。
    pub fn rename_user_list(&mut self, id: &str, name: &str) -> Result<(), String> {
        let Some(info) = self
            .list
            .state
            .user_list
            .iter()
            .find(|item| item.get("id").and_then(Value::as_str) == Some(id))
            .cloned()
        else {
            return Err(self.custom_text("c_list_not_found"));
        };
        let mut updated = info;
        if let Some(obj) = updated.as_object_mut() {
            obj.insert("name".to_string(), Value::String(name.to_string()));
        }
        self.list.list_update(&self.data, &[updated])
    }

    /// 对应 `handleRemove → removeUserList([id])`：删除列表、歌曲、滚动/更新时间缓存；
    /// 若删除的是当前激活列表，core 兜底切回 `love`，这里同步同步控制器中的当前列表与视图状态。
    pub fn remove_user_list(&mut self, id: &str) -> Result<(), String> {
        let was_active = self.mylist_id == id;
        self.list.list_remove(&self.data, &[id.to_string()])?;
        if was_active {
            self.mylist_id = self.list.state.active_list_id.clone();
            self.mylist_exit_multi();
            self.mylist_search_keyword.clear();
            self.mylist_search_indices.clear();
        }
        self.refresh_mylist();
        Ok(())
    }

    /// 对应 `ListMenu`：`rename/remove` 仅非 `love` 用户列表可用。
    pub fn mylist_list_menu_flags(&self, index: usize) -> (bool, bool) {
        let Some(info) = self.list_tabs().get(index).cloned() else {
            return (false, false);
        };
        let id = info.get("id").and_then(Value::as_str).unwrap_or("");
        if id == LIST_IDS_LOVE || id.is_empty() {
            return (false, false);
        }
        (true, true)
    }

    /// 对应原版 `ListMenu.tsx handleSetMenu` 的禁用条件：
    /// - `local_file` 仅在目标列表未处于 fetching 时可用；
    /// - `sync` 仅在用户列表带在线 source/sourceListId 且具备 songList 能力、且未 fetching 时可用；
    /// - 收藏列表禁用 rename/remove。
    pub fn mylist_list_menu_state(&self, index: usize) -> MylistListMenuState {
        let Some(info) = self.list_tabs().get(index).cloned() else {
            return MylistListMenuState::default();
        };
        let id = info.get("id").and_then(Value::as_str).unwrap_or("");
        let fetching = self
            .list
            .state
            .fetching_list_status
            .get(id)
            .copied()
            .unwrap_or(false);
        let local_file_enabled = !fetching;
        if id == LIST_IDS_LOVE || id.is_empty() {
            return MylistListMenuState {
                local_file_enabled,
                ..Default::default()
            };
        }
        let source = info.get("source").and_then(Value::as_str).unwrap_or("");
        let has_songlist = !source.is_empty()
            && crate::utils::music_sdk::songlist::sort_list(source).is_some();
        MylistListMenuState {
            rename_enabled: true,
            sync_enabled: has_songlist && local_file_enabled,
            local_file_enabled,
            remove_enabled: true,
        }
    }

    /// 读取待同步用户列表的 source/sourceListId；不满足条件返回 None。
    pub fn mylist_sync_target(&self, index: usize) -> Option<(String, String, String, String)> {
        let info = self.list_tabs().get(index).cloned()?;
        let id = info.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        if id == LIST_IDS_LOVE || id.is_empty() {
            return None;
        }
        let source = info.get("source").and_then(Value::as_str).unwrap_or("").to_string();
        let source_list_id = info
            .get("sourceListId")
            .map(|v| js_string(Some(v)))
            .unwrap_or_default();
        if source.is_empty()
            || source_list_id.is_empty()
            || crate::utils::music_sdk::songlist::sort_list(&source).is_none()
        {
            return None;
        }
        let name = info.get("name").and_then(Value::as_str).unwrap_or(&id).to_string();
        Some((id, name, source, source_list_id))
    }

    /// 打开内置文件选择器：重置上级目录栈并从外部存储根目录加载。
    pub fn choose_path_open(
        &mut self,
        title: &str,
        dir_only: bool,
        filter: Vec<String>,
        purpose: Option<ChoosePathPurpose>,
    ) -> Result<(), String> {
        self.choose_path_title = title.to_string();
        self.choose_path_dir_only = dir_only;
        self.choose_path_filter = filter;
        self.choose_path_purpose = purpose;
        self.choose_path_parent_stack.clear();
        let root = external_storage_roots()
            .into_iter()
            .next()
            .unwrap_or_else(|| "/".to_string());
        let items = browse_dir(&root, self.choose_path_dir_only, &self.choose_path_filter);
        match items {
            Ok(items) => {
                self.choose_path_cwd = root;
                self.choose_path_items = items;
                Ok(())
            }
            Err(err) => {
                self.choose_path_cwd = root;
                self.choose_path_items.clear();
                Err(err)
            }
        }
    }

    /// 刷新当前目录（对应 Header refresh：readDir(path, ..., isRefresh=true)）。
    pub fn choose_path_refresh(&mut self) -> Result<(), String> {
        let cwd = self.choose_path_cwd.clone();
        let items = browse_dir(&cwd, self.choose_path_dir_only, &self.choose_path_filter)?;
        self.choose_path_items = items;
        Ok(())
    }

    /// 进入目录（点击目录项或打开存储路径确认）：读取成功才切换 path 并记录上级栈。
    pub fn choose_path_enter(&mut self, path: &str) -> Result<(), String> {
        let items = browse_dir(path, self.choose_path_dir_only, &self.choose_path_filter)?;
        let old = self.choose_path_cwd.clone();
        if !old.is_empty() && path != old && path.starts_with(&old) {
            self.choose_path_parent_stack.push(old);
        }
        self.choose_path_cwd = path.to_string();
        self.choose_path_items = items;
        Ok(())
    }

    /// 返回上级目录（对应 `toParentDir`：无上级记录时返回权限不足错误）。
    pub fn choose_path_go_up(&mut self) -> Result<(), &'static str> {
        let Some(parent) = self.choose_path_parent_stack.pop() else {
            return Err("choose_path_permission_denied");
        };
        match browse_dir(&parent, self.choose_path_dir_only, &self.choose_path_filter) {
            Ok(items) => {
                self.choose_path_cwd = parent;
                self.choose_path_items = items;
                Ok(())
            }
            Err(_) => Err("choose_path_read_dir_failed"),
        }
    }

    /// 新建文件夹并进入（对应 NewFolderModal 创建成功后刷新当前目录并打开新目录）。
    pub fn choose_path_new_folder(&mut self, raw_name: &str) -> Result<(), String> {
        let name = validate_new_folder_name(raw_name).map_err(str::to_string)?;
        let new_path = create_folder(&self.choose_path_cwd, &name)
            .map_err(|e| {
                let mut vals = serde_json::Map::new();
                vals.insert("msg".to_string(), Value::String(e.clone()));
                self.i18n_text_with("choose_path_create_failed", &vals)
            })?;
        self.choose_path_enter(&new_path).map_err(|e| {
                let mut vals = serde_json::Map::new();
                vals.insert("msg".to_string(), Value::String(e.clone()));
                self.i18n_text_with("choose_path_read_dir_failed", &vals)
            })
    }

    /// 存储路径弹窗确认：校验路径合法性/可读性，进入目录并持久化上次打开路径。
    pub fn choose_path_open_storage_input(&mut self, raw: &str) -> Result<(), String> {
        validate_storage_path_input(raw).map_err(str::to_string)?;
        let path = raw.trim();
        if path.is_empty() {
            return Ok(());
        }
        if !is_readable_path(path) {
            return Err("choose_path_permission_denied".to_string());
        }
        self.choose_path_enter(path)?;
        let _ = self.data.save_open_storage_path(path);
        Ok(())
    }

    /// 对应 `Header`：读取外部存储根目录列表，筛掉不可读路径。
    pub fn choose_path_storage_roots(&self) -> Vec<String> {
        external_storage_roots()
            .into_iter()
            .filter(|p| is_readable_path(p))
            .collect()
    }

    /// 对应 `ListImportExport` 确认导入：读取 `.lxmc` 单列表文件并处理冲突。
    pub fn import_list_path(
        &mut self,
        path: &str,
        position: usize,
        now_ms: i64,
    ) -> ImportListOutcome {
        let part = match read_list_part(path) {
            Ok(part) => part,
            Err(err) => return ImportListOutcome::Failed(err),
        };
        let payload = match part {
            ListPartRead::Data(data) => data,
            ListPartRead::UnsupportedType(file_type) => {
                return ImportListOutcome::UnsupportedType(file_type)
            }
        };
        let Some(obj) = payload.as_object() else {
            return ImportListOutcome::Failed("invalid list data".to_string());
        };
        let id = obj.get("id").map(|v| js_string(Some(v))).unwrap_or_default();
        if id.is_empty() {
            return ImportListOutcome::Failed("missing list id".to_string());
        }
        // 试听列表已下线：旧版片段导入直接失败提示（Backup/actions.ts）。
        if id == "default" {
            return ImportListOutcome::Failed("legacy default list".to_string());
        }
        let import_name = obj
            .get("name")
            .map(|v| js_string(Some(v)))
            .unwrap_or_else(|| "list".to_string());
        if let Some(target) = self
            .list_tabs()
            .iter()
            .find(|info| info.get("id").map(|v| js_string(Some(v))) == Some(id.clone()))
        {
            let local_name = target
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or(&id)
                .to_string();
            return ImportListOutcome::Conflict {
                payload,
                position,
                import_name,
                local_name,
            };
        }
        match self.create_imported_list(payload, position, now_ms) {
            Ok(list_id) => ImportListOutcome::Created { list_id },
            Err(err) => ImportListOutcome::Failed(err),
        }
    }

    fn create_imported_list(
        &mut self,
        payload: Value,
        position: usize,
        now_ms: i64,
    ) -> Result<String, String> {
        let id = payload.get("id").map(|v| js_string(Some(v))).unwrap_or_default();
        if id.is_empty() {
            return Err("missing list id".to_string());
        }
        if id == "default" {
            return Err("legacy default list".to_string());
        }
        let mut params = Map::new();
        params.insert("id".to_string(), Value::String(id));
        params.insert(
            "name".to_string(),
            payload
                .get("name")
                .cloned()
                .unwrap_or_else(|| Value::String("list".to_string())),
        );
        params.insert(
            "list".to_string(),
            payload.get("list").cloned().unwrap_or_else(|| Value::Array(Vec::new())),
        );
        if let Some(source) = payload.get("source") {
            params.insert("source".to_string(), source.clone());
        }
        if let Some(source_list_id) = payload.get("sourceListId") {
            params.insert("sourceListId".to_string(), source_list_id.clone());
        }
        params.insert("position".to_string(), json!(position));
        let new_id = self
            .list
            .create_list(&self.data, &Value::Object(params), now_ms)?;
        self.refresh_mylist();
        Ok(new_id)
    }

    /// 冲突确认「覆盖掉」：保留本地列表名并用导入歌曲覆盖（`overwriteList`）。
    pub fn overwrite_imported_list(&mut self, mut payload: Value) -> Result<(), String> {
        let id = payload.get("id").map(|v| js_string(Some(v))).unwrap_or_default();
        if id.is_empty() {
            return Err("missing list id".to_string());
        }
        if id == "default" {
            return Err("legacy default list".to_string());
        }
        if let Some(local_name) = self
            .list_tabs()
            .iter()
            .find(|info| info.get("id").map(|v| js_string(Some(v))) == Some(id.clone()))
            .and_then(|info| info.get("name").cloned())
        {
            if let Some(obj) = payload.as_object_mut() {
                obj.insert("name".to_string(), local_name);
            }
        }
        self.list.overwrite_list(&self.data, &payload)?;
        self.refresh_mylist();
        Ok(())
    }

    /// 冲突弹窗取消「不要啊」：给导入列表 ID 追加 `__${Date.now()}` 后按新列表创建。
    pub fn create_conflicting_import_as_new(
        &mut self,
        mut payload: Value,
        position: usize,
        now_ms: i64,
    ) -> Result<String, String> {
        let id = payload.get("id").map(|v| js_string(Some(v))).unwrap_or_default();
        if let Some(obj) = payload.as_object_mut() {
            obj.insert("id".to_string(), Value::String(format!("{id}__{now_ms}")));
        }
        self.create_imported_list(payload, position, now_ms)
    }

    /// 导出单个列表到目录（`lx_list_part_${filterFileName(name)}.lxmc`）。
    pub fn export_user_list_to_dir(&mut self, list_id: &str, name_hint: &str, dir: &str) -> Result<String, String> {
        let info = self
            .list_tabs()
            .into_iter()
            .find(|info| info.get("id").and_then(Value::as_str) == Some(list_id))
            .unwrap_or_else(|| json!({"id": list_id, "name": name_hint}));
        let name = info
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(name_hint)
            .to_string();
        let songs = self.list.get_list_musics(&self.data, list_id);
        let payload = build_export_list_payload(&info, songs);
        let path = export_list_file_path(dir, &name);
        write_lxmc_file(&path, &payload)?;
        Ok(path)
    }

    /// 对应 `handleScanDownloadDir`：不存在「本地音乐」列表时按原版 createList 创建。
    pub fn ensure_local_music_list(&mut self, now_ms: i64) -> Result<String, String> {
        if let Some(info) = self
            .list
            .state
            .user_list
            .iter()
            .find(|info| info.get("id").and_then(Value::as_str) == Some("local_music"))
        {
            return Ok(info.get("id").and_then(Value::as_str).unwrap_or("local_music").to_string());
        }
        let id = self.list.create_list(
            &self.data,
            &json!({"id": "local_music", "name": self.i18n_text("list_local_music"), "position": -1}),
            now_ms,
        )?;
        self.refresh_mylist();
        Ok(id)
    }

    /// 应用本地歌曲扫描结果：先按原版加入占位歌曲（addMusicLocationType），
    /// 再用解析成功的元数据更新歌曲信息，最后移除解析失败条目。
    pub fn apply_local_scan_result(
        &mut self,
        list_id: &str,
        files: Vec<String>,
        infos: Vec<Value>,
        failed: Vec<String>,
        add_music_location_type: &str,
    ) -> Result<(), String> {
        let placeholders: Vec<Value> = files
            .iter()
            .map(|path| build_local_music_info_by_file_path(path))
            .collect();
        if !placeholders.is_empty() {
            self.list
                .list_music_add(&self.data, list_id, placeholders, add_music_location_type)?;
        }
        if !infos.is_empty() {
            let updates: Vec<Value> = infos
                .iter()
                .map(|info| json!({"id": list_id, "musicInfo": info}))
                .collect();
            self.list.list_music_update(&self.data, &updates)?;
        }
        if !failed.is_empty() {
            self.list.list_music_remove(&self.data, list_id, &failed)?;
        }
        if self.mylist_id == list_id || self.list.state.user_list.iter().any(|l| {
            l.get("id").and_then(Value::as_str) == Some(list_id)
        }) {
            self.refresh_mylist();
        }
        Ok(())
    }

    /// 本地扫描阶段 1：先按文件路径插入占位歌曲（对应原版 `addListMusics(... files.map(buildLocalMusicInfoByFilePath))`）。
    pub fn apply_local_scan_placeholders(
        &mut self,
        list_id: &str,
        files: &[String],
        add_music_location_type: &str,
    ) -> Result<(), String> {
        if files.is_empty() {
            return Ok(());
        }
        let placeholders: Vec<Value> = files
            .iter()
            .map(|path| build_local_music_info_by_file_path(path))
            .collect();
        self.list
            .list_music_add(&self.data, list_id, placeholders, add_music_location_type)?;
        if self.mylist_id == list_id
            || self
                .list
                .state
                .user_list
                .iter()
                .any(|l| l.get("id").and_then(Value::as_str) == Some(list_id))
        {
            self.refresh_mylist();
        }
        Ok(())
    }

    /// 本地扫描阶段 2：一批解析成功的歌曲替换占位信息。
    pub fn apply_local_scan_partial(&mut self, list_id: &str, infos: &[Value]) -> Result<(), String> {
        if infos.is_empty() {
            return Ok(());
        }
        let updates: Vec<Value> = infos
            .iter()
            .map(|info| json!({"id": list_id, "musicInfo": info}))
            .collect();
        self.list.list_music_update(&self.data, &updates)?;
        if self.mylist_id == list_id
            || self
                .list
                .state
                .user_list
                .iter()
                .any(|l| l.get("id").and_then(Value::as_str) == Some(list_id))
        {
            self.refresh_mylist();
        }
        Ok(())
    }

    /// 本地扫描收尾：写入最终解析结果并移除读取失败的占位歌曲。
    pub fn apply_local_scan_finish(
        &mut self,
        list_id: &str,
        infos: &[Value],
        failed: &[String],
    ) -> Result<(), String> {
        if !infos.is_empty() {
            let updates: Vec<Value> = infos
                .iter()
                .map(|info| json!({"id": list_id, "musicInfo": info}))
                .collect();
            self.list.list_music_update(&self.data, &updates)?;
        }
        if !failed.is_empty() {
            self.list.list_music_remove(&self.data, list_id, failed)?;
        }
        if self.mylist_id == list_id
            || self
                .list
                .state
                .user_list
                .iter()
                .any(|l| l.get("id").and_then(Value::as_str) == Some(list_id))
        {
            self.refresh_mylist();
        }
        Ok(())
    }

    /// 对应 `ListMusicSort.tsx handleSort`：按列表当前歌曲执行排序后
    /// `updateListMusicPosition(id, 0, ids)`，维护 fetching 状态并在失败时返回错误供 toast「移动失败」。
    pub fn sort_list_songs(
        &mut self,
        list_id: &str,
        field_name: &str,
        sort_type: &str,
    ) -> Result<(), String> {
        self.list.set_fetching_list_status(list_id, true);
        let mut songs = self.list.get_list_musics(&self.data, list_id);
        let locale_id = self
            .setting
            .get("common.langId")
            .and_then(Value::as_str)
            .unwrap_or("zh_cn")
            .to_string();
        sort_list_music_info(&mut songs, sort_type, field_name, &locale_id);
        let ids: Vec<String> = songs.iter().map(|music| js_string(music.get("id"))).collect();
        let result = self
            .list
            .list_music_update_position(&self.data, list_id, 0, &ids);
        self.list.set_fetching_list_status(list_id, false);
        match result {
            Ok(_) => {
                if self.mylist_id == list_id {
                    self.refresh_mylist();
                }
                Ok(())
            }
            Err(err) => Err(err.to_string()),
        }
    }

    /// 对应 `DuplicateMusic.tsx Modal.show` + `List.handleFilterList`：
    /// 读取目标列表歌曲并计算重复分组，清空选择。
    pub fn open_duplicate_music(&mut self, list_id: &str, list_name: &str) {
        let songs = self.list.get_list_musics(&self.data, list_id);
        let locale_id = self
            .setting
            .get("common.langId")
            .and_then(Value::as_str)
            .unwrap_or("zh_cn")
            .to_string();
        self.duplicate_list_id = list_id.to_string();
        self.duplicate_list_name = list_name.to_string();
        self.duplicate_items = filter_duplicate_music(&songs, true, &locale_id);
        self.duplicate_selected.clear();
    }

    pub fn close_duplicate_music(&mut self) {
        self.duplicate_list_id.clear();
        self.duplicate_list_name.clear();
        self.duplicate_items.clear();
        self.duplicate_selected.clear();
    }

    pub fn duplicate_toggle(&mut self, index: usize) {
        let Some(item) = self.duplicate_items.get(index) else {
            return;
        };
        let key = item.key();
        if let Some(pos) = self.duplicate_selected.iter().position(|k| *k == key) {
            self.duplicate_selected.remove(pos);
        } else {
            self.duplicate_selected.push(key);
        }
    }

    pub fn duplicate_is_selected(&self, item: &DuplicateMusicItem) -> bool {
        self.duplicate_selected.iter().any(|key| *key == item.key())
    }

    pub fn duplicate_selected_ids(&self) -> Vec<String> {
        let mut ids = Vec::new();
        for key in &self.duplicate_selected {
            if let Some(item) = self.duplicate_items.iter().find(|it| it.key() == *key) {
                let id = js_string(item.music_info.get("id"));
                if !id.is_empty() {
                    ids.push(id);
                }
            }
        }
        ids
    }

    /// 未选中单条移除：按原版 `handleRemoveList` 规则一次移除 1~2 条并同步清理选择。
    pub fn duplicate_remove_single_local(&mut self, index: usize) -> Vec<DuplicateMusicItem> {
        let removed = remove_duplicate_group(&mut self.duplicate_items, index);
        let removed_keys: HashSet<(String, usize)> = removed.iter().map(|it| it.key()).collect();
        self.duplicate_selected
            .retain(|key| !removed_keys.contains(key));
        removed
    }

    /// 批量移除确认后的本地清理：按原版 `onCancelSelect` 顺序逐项 `handleRemoveList` 并清空选择。
    pub fn duplicate_cleanup_after_bulk(&mut self) {
        let keys = self.duplicate_selected.clone();
        for key in keys {
            if let Some(idx) = self.duplicate_items.iter().position(|it| it.key() == key) {
                let _ = remove_duplicate_group(&mut self.duplicate_items, idx);
            }
        }
        self.duplicate_selected.clear();
    }

    /// 对应 `DuplicateMusic handlePlay`：在当前重复列表所属歌单中找到歌曲 id 的位置并返回整表+索引。
    pub fn duplicate_play_target(&mut self, index: usize) -> Option<(String, Vec<Value>, usize)> {
        let item = self.duplicate_items.get(index)?.clone();
        let list_id = self.duplicate_list_id.clone();
        let list = self.list.get_list_musics(&self.data, &list_id);
        let music_id = js_string(item.music_info.get("id"));
        let pos = list
            .iter()
            .position(|music| js_string(music.get("id")) == music_id)?;
        Some((list_id, list, pos))
    }

    pub fn toggle_love(&mut self, music: &Value) {
        let id = music.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        if id.is_empty() {
            return;
        }
        let loved = self
            .list
            .get_list_musics(&self.data, LIST_IDS_LOVE)
            .iter()
            .any(|m| m.get("id").and_then(Value::as_str) == Some(id.as_str()));
        if loved {
            let _ = self
                .list
                .list_music_remove(&self.data, LIST_IDS_LOVE, &[id]);
            self.status_text = self.custom_text("c_uncollected");
        } else {
            let _ = self.list.list_music_add(
                &self.data,
                LIST_IDS_LOVE,
                vec![clean_music_info(music)],
                "top",
            );
            self.status_text = self.custom_text("c_collected");
        }
        if self.mylist_id == LIST_IDS_LOVE {
            self.mylist_songs = self.list.get_list_musics(&self.data, LIST_IDS_LOVE);
        }
    }

    pub fn toggle_love_current(&mut self) {
        if let Some(music) = self.current_music.clone() {
            self.toggle_love(&music);
        }
    }

    pub fn remove_from_mylist(&mut self, index: usize) {
        let Some(music) = self.mylist_songs.get(index) else { return };
        let id = music.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        if id.is_empty() {
            return;
        }
        let list_id = self.mylist_id.clone();
        let _ = self
            .list
            .list_music_remove(&self.data, &list_id, &[id]);
        self.refresh_mylist();
        self.status_text = self.custom_text("c_removed_from_list");
    }

    pub fn is_current_loved(&mut self) -> bool {
        let Some(id) = self.current_music.as_ref().and_then(|m| m.get("id")).and_then(Value::as_str) else {
            return false;
        };
        self.list
            .get_list_musics(&self.data, LIST_IDS_LOVE)
            .iter()
            .any(|m| m.get("id").and_then(Value::as_str) == Some(id))
    }

    /// 对应原 `core/search/search.ts` 的 `addHistoryWord(word)`：
    /// 关闭 `search.isShowHistorySearch` 或空词直接忽略；首位不写库；其余去重、
    /// 满 15 条先截到 14 条再头插并持久化。
    pub fn record_search_history(&mut self, text: &str) {
        let text = text.trim();
        if text.is_empty() || !self.search_history_enabled() {
            return;
        }
        if let Some(index) = self.search_history.iter().position(|item| item == text) {
            if index == 0 {
                return;
            }
            self.search_history.remove(index);
        }
        if self.search_history.len() >= 15 {
            self.search_history.truncate(14);
        }
        self.search_history.insert(0, text.to_string());
        let _ = self.data.save_search_history(&self.search_history);
    }

    pub fn search_hot_search_enabled(&self) -> bool {
        self.setting
            .get("search.isShowHotSearch")
            .map(js_truthy)
            .unwrap_or(false)
    }

    pub fn search_history_enabled(&self) -> bool {
        self.setting
            .get("search.isShowHistorySearch")
            .map(js_truthy)
            .unwrap_or(false)
    }

    /// 对应原 `data.ts` 的 `saveSearchSetting({ source })`：仅值变化时写库。
    pub fn set_search_source(&mut self, source: &str) {
        if self.search_source == source {
            return;
        }
        self.search_source = source.to_string();
        let _ = self
            .data
            .save_search_setting(&json!({ "source": source }));
    }

    /// 对应原 `data.ts` 的 `saveSearchSetting({ type })`：仅值变化时写库。
    pub fn set_search_type(&mut self, search_type: &str) {
        let search_type = if search_type == "songlist" { "songlist" } else { "music" };
        if self.search_type == search_type {
            return;
        }
        self.search_type = search_type.to_string();
        let _ = self
            .data
            .save_search_setting(&json!({ "type": search_type }));
    }

    /// 对应原 `removeHistoryWord(index)`；越界不误删。
    pub fn remove_search_history(&mut self, index: usize) {
        if index >= self.search_history.len() {
            return;
        }
        self.search_history.remove(index);
        let _ = self.data.save_search_history(&self.search_history);
    }

    /// 对应原 `clearHistoryList()`。
    pub fn clear_search_history(&mut self) {
        self.search_history.clear();
        let _ = self.data.save_search_history(&self.search_history);
    }

    /// 歌单广场可用来源：原版 `songlistState.sources`（按 allSources 播放源顺序，排除不可用/无 sortList）。
    pub fn songlist_sources(&self) -> Vec<String> {
        ["kw", "kg", "tx", "wy", "mg"]
            .into_iter()
            .filter(|source| {
                crate::config::source_availability::is_playback_source_enabled(source)
                    && crate::utils::music_sdk::songlist::sort_list(source).is_some()
            })
            .map(str::to_string)
            .collect()
    }

    /// 对应原版 `songlistState.sortList[source]`。
    pub fn songlist_sorts(&self, source: &str) -> Vec<Value> {
        crate::utils::music_sdk::songlist::sort_list(source)
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
    }

    /// 对应原版 `handleSortChange(id)`：写 ref + `saveSongListSetting({ sortId })`。
    pub fn set_songlist_sort(&mut self, sort_id: &str) {
        if self.songlist_sort_id == sort_id {
            return;
        }
        self.songlist_sort_id = sort_id.to_string();
        let _ = self
            .data
            .save_song_list_setting(&json!({ "sortId": sort_id }));
    }

    /// 对应原版 `handleTagChange(name, id)`：写 ref + `saveSongListSetting({ tagName, tagId })`。
    pub fn set_songlist_tag(&mut self, name: &str, id: &str) {
        self.songlist_tag_name = name.to_string();
        self.songlist_tag_id = id.to_string();
        let _ = self.data.save_song_list_setting(&json!({
            "tagName": name,
            "tagId": id,
        }));
    }

    /// 对应原版 `handleSourceChange(source)`（含 A05-007 修复）：先查该源首个排序项，
    /// 缺失则整体不动；有效则 source=新源、tag 清空、sortId=首项并一次写回四个键。
    pub fn set_songlist_source(&mut self, source: &str) -> bool {
        if !self.songlist_sources().iter().any(|s| s == source) {
            return false;
        }
        let Some(first) = self.songlist_sorts(source).into_iter().next() else {
            return false;
        };
        let Some(first_id) = first.get("id").and_then(Value::as_str) else {
            return false;
        };
        self.songlist_source = source.to_string();
        self.songlist_tag_id.clear();
        self.songlist_tag_name.clear();
        self.songlist_sort_id = first_id.to_string();
        let _ = self.data.save_song_list_setting(&json!({
            "sortId": self.songlist_sort_id,
            "source": self.songlist_source,
            "tagId": "",
            "tagName": "",
        }));
        true
    }

    /// 搜索/榜单之后的新请求会作废旧代际（供 UI 持久化页码缓存判断）。
    pub fn next_songlist_seq(&mut self) -> u64 {
        self.songlist_seq = self.songlist_seq.wrapping_add(1);
        self.songlist_seq
    }

    /// 对应原 `search.ts` 的 `SearchType` 字符串值（`music` / `songlist`）。
    pub fn search_type_name(&self) -> &'static str {
        if self.search_type == "songlist" { "songlist" } else { "music" }
    }

    /// 对应 `MusicList.loadList` 开始：重置详情 store 状态与头部路由信息。
    pub fn songlist_detail_begin(&mut self, source: &str, id: &str, route: Value) {
        self.songlist_detail_source = source.to_string();
        self.songlist_detail_id = id.to_string();
        self.songlist_detail_route = route;
        self.songlist_detail_info = Value::Object(Map::new());
        self.songlist_detail_songs.clear();
        self.songlist_detail_page = 1;
        self.songlist_detail_max_page = 1;
        self.songlist_detail_status = "loading".to_string();
        self.songlist_detail_seq = self.songlist_detail_seq.wrapping_add(1);
    }

    pub fn next_songlist_detail_seq(&mut self) -> u64 {
        self.songlist_detail_seq = self.songlist_detail_seq.wrapping_add(1);
        self.songlist_detail_seq
    }

    /// 歌单详情头部四字段，严格对应原版 MusicList.tsx 中三处 `setInfo` 的取值优先级：
    /// - name: `info.name || listDetailInfo.info.name`（route 真值优先，否则详情 info）
    /// - desc: `listDetailInfo.info.desc || info.desc`（详情 desc 优先）
    /// - play_count: `info.play_count ?? listDetailInfo.info.play_count ?? ''`（route 只要非 null 就优先）
    /// - imgUrl: `info.img ?? listDetailInfo.info.img`（同上）
    pub fn songlist_detail_header(&self) -> (String, String, String, String) {
        fn str_of(value: Option<&Value>) -> String {
            match value {
                None | Some(Value::Null) => String::new(),
                Some(Value::String(s)) => s.clone(),
                Some(other) => js_string(Some(other)),
            }
        }
        let route = &self.songlist_detail_route;
        let info = &self.songlist_detail_info;
        let route_name = route.get("name").filter(|v| js_truthy(v)).map(|v| str_of(Some(v))).unwrap_or_default();
        let info_name = str_of(info.get("name"));
        let name = if !route_name.is_empty() { route_name } else { info_name };
        let info_desc = str_of(info.get("desc"));
        let desc = if !info_desc.is_empty() {
            info_desc
        } else {
            str_of(route.get("desc"))
        };
        let play_count = match route.get("play_count") {
            Some(v) if !v.is_null() => str_of(Some(v)),
            _ => str_of(info.get("play_count")),
        };
        let img = match route.get("img") {
            Some(v) if !v.is_null() => str_of(Some(v)),
            _ => str_of(info.get("img")),
        };
        (name, desc, play_count, img)
    }

    /// 对应 `info.img ?? listDetailInfo.info.img`（与 `songlist_detail_header` 第四项一致）。
    pub fn songlist_detail_img(&self) -> String {
        self.songlist_detail_header().3
    }

    pub fn songlist_cover_path(&self, url: &str) -> Option<&str> {
        self.songlist_covers.get(url).map(String::as_str)
    }

    /// 合并 Worker 下载回来的歌单封面，并清掉 requesting 标记。
    pub fn on_songlist_covers(&mut self, requested: &[String], entries: &[(String, String)]) {
        for (url, path) in entries {
            self.songlist_covers.insert(url.clone(), path.clone());
        }
        for url in requested {
            self.songlist_covers_requesting.remove(url);
        }
    }

    /// 对应 `listState.userList.find(l => l.sourceListId == listId || l.sourceListId == id)`。
    pub fn songlist_collected_list(&self, composite_id: &str, raw_id: &str) -> Option<Value> {
        self.list.state.user_list.iter().find(|list| {
            matches!(
                list.get("sourceListId").and_then(Value::as_str),
                Some(sl) if sl == composite_id || sl == raw_id
            )
        }).cloned()
    }

    /// 对应 `handleCollect` 新建分支：`createList({ name, id: `${source}_${toMD5(listId)}`, list, source, sourceListId: listId })`。
    pub fn songlist_collect_new(&mut self, params: &Value, now_ms: i64) -> Result<String, String> {
        self.songlist_collect_pending = false;
        self.pending_collect_update = None;
        match self.list.create_list(&self.data, params, now_ms) {
            Ok(id) => {
                self.status_text = self.i18n_text("collect_success");
                Ok(id)
            }
            Err(err) => {
                self.status_text = self.i18n_text("songlist_action_failed");
                Err(err)
            }
        }
    }

    /// 对应 `syncSourceList` 成功后的 `overwriteListMusics` + `setListUpdateTime` + toast。
    pub fn songlist_collect_sync_apply(
        &mut self,
        user_list_id: &str,
        list_name: &str,
        songs: Vec<Value>,
    ) {
        self.list.set_fetching_list_status(user_list_id, false);
        match self.list.list_music_overwrite(&self.data, user_list_id, songs) {
            Ok(_) => {
                let now_ms = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                let _ = self.data.set_list_update_time(user_list_id, now_ms);
                if self.mylist_id == user_list_id {
                    self.mylist_songs = self.list.get_list_musics(&self.data, user_list_id);
                }
                let vals = serde_json::Map::from_iter([("name".to_string(), Value::String(list_name.to_string()))]);
                        self.status_text = self.i18n_text_with("list_update_success", &vals);
            }
            Err(_) => {
                let vals = serde_json::Map::from_iter([("name".to_string(), Value::String(list_name.to_string()))]);
                        self.status_text = self.i18n_text_with("list_update_error", &vals);
            }
        }
    }

    /// 对应原版 `store/leaderboard/state.ts` 的 `sources`：具备榜单能力的启用平台。
    pub fn leaderboard_sources(&self) -> Vec<String> {
        crate::store::leaderboard::LeaderboardState::new().sources
    }

    pub fn next_leaderboard_boards_seq(&mut self) -> u64 {
        self.leaderboard_boards_seq = self.leaderboard_boards_seq.wrapping_add(1);
        self.leaderboard_boards_seq
    }

    /// 对应原版 `saveLeaderboardSetting({ source, boardId })`（DataStore 内部做合并写回）。
    pub fn save_leaderboard_setting(&mut self, source: &str, board_id: &str) {
        let _ = self
            .data
            .save_leaderboard_setting(&json!({ "source": source, "boardId": board_id }));
    }

    /// 对应 `MusicList.loadList` 未命中 store 缓存时的 `setListDetailInfo(id)`：
    /// 先 `clearListDetail()`，再按 `id.split('__')[0]` 写入 source / id；同时递增请求代际。
    pub fn begin_leaderboard_detail(&mut self, id: &str) -> u64 {
        use crate::store::leaderboard::LeaderboardActions;
        LeaderboardActions::clear_list_detail(&mut self.leaderboard_detail_info);
        let source = id.split("__").next().unwrap_or("");
        LeaderboardActions::set_list_detail_info(&mut self.leaderboard_detail_info, source, id);
        self.leaderboard_songs.clear();
        self.leaderboard_detail_status = "loading".to_string();
        self.leaderboard_detail_seq = self.leaderboard_detail_seq.wrapping_add(1);
        self.leaderboard_detail_seq
    }

    /// 对应 `MusicList.loadList` 的 store 缓存命中判定：
    /// `listDetailInfo.id == id && listDetailInfo.source == source && listDetailInfo.list.length`。
    pub fn leaderboard_detail_has_cache(&self, source: &str, id: &str) -> bool {
        self.leaderboard_detail_info.get("id").and_then(Value::as_str) == Some(id)
            && self.leaderboard_detail_info.get("source").and_then(Value::as_str) == Some(source)
            && self
                .leaderboard_detail_info
                .get("list")
                .and_then(Value::as_array)
                .map(|list| !list.is_empty())
                .unwrap_or(false)
    }

    /// 对应 `MusicList` 成功回调里的 `setListDetail(listDetail, id, page)`，并同步到控制器镜像。
    pub fn apply_leaderboard_detail(&mut self, result: &Value, id: &str, page: u32) -> Value {
        use crate::store::leaderboard::LeaderboardActions;
        let info = LeaderboardActions::set_list_detail(
            &mut self.leaderboard_detail_info,
            result,
            id,
            page,
        );
        self.leaderboard_songs = info
            .get("list")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        info
    }

    /// 对应 `clearListDetail()`（页面清理镜像；UI 已渲染的 OnlineList 行不随之清空）。
    pub fn clear_leaderboard_detail(&mut self) {
        crate::store::leaderboard::LeaderboardActions::clear_list_detail(
            &mut self.leaderboard_detail_info,
        );
        self.leaderboard_songs.clear();
    }

    /// 对应榜单 `handleCollect`：`userList.find(l => l.sourceListId == 'board__' + id)`。
    pub fn leaderboard_collected_list(&self, list_id: &str) -> Option<Value> {
        self.list
            .state
            .user_list
            .iter()
            .find(|list| list.get("sourceListId").and_then(Value::as_str) == Some(list_id))
            .cloned()
    }

    /// 对应榜单 `handleCollect` 新建参数（id 使用 `source + '_' + md5('board__' + boardId)`）。
    pub fn leaderboard_collect_params(
        source: &str,
        board_id: &str,
        name: &str,
        list: Vec<Value>,
    ) -> Value {
        let list_id = format!("board__{board_id}");
        json!({
            "name": name,
            "id": format!("{source}_{}", crate::utils::music_sdk::to_md5(&list_id)),
            "list": list,
            "source": source,
            "sourceListId": list_id,
        })
    }

    pub fn online_ui(&self, scope: &str) -> &OnlineListUiState {
        match scope {
            "search" => &self.search_ui,
            "songlist_detail" => &self.songlist_detail_ui,
            "mylist" => &self.mylist_ui,
            _ => &self.leaderboard_ui,
        }
    }

    pub fn online_ui_mut(&mut self, scope: &str) -> &mut OnlineListUiState {
        match scope {
            "search" => &mut self.search_ui,
            "songlist_detail" => &mut self.songlist_detail_ui,
            "mylist" => &mut self.mylist_ui,
            _ => &mut self.leaderboard_ui,
        }
    }

    /// 取 scope 对应 OnlineList 的当前歌曲快照（供行菜单/多选/下载/添加列表使用）。
    pub fn online_songs(&self, scope: &str) -> Vec<Value> {
        match scope {
            "search" => self.search_songs.clone(),
            "songlist_detail" => self.songlist_detail_songs.clone(),
            "mylist" => self.mylist_songs.clone(),
            _ => self.leaderboard_songs.clone(),
        }
    }

    pub fn reset_online_ui(&mut self, scope: &str) {
        *self.online_ui_mut(scope) = OnlineListUiState::default();
    }

    /// 对应 OnlineList `setList`：`!isAppend && selected.length` 时清空已选；每次列表替换/追加
    /// 都会把 MultipleModeBar 的 selectAll 状态置 false。
    pub fn online_after_list_update(&mut self, scope: &str, append: bool) {
        let ui = self.online_ui_mut(scope);
        if !append && !ui.selected.is_empty() {
            ui.selected.clear();
            ui.prev_select_index = None;
        }
        ui.select_all = false;
    }

    /// 对应 `OnlineList.handleLongPress` 进入多选模式。
    pub fn online_enter_multi(&mut self, scope: &str, index: usize) {
        let ui = self.online_ui_mut(scope);
        ui.multi_mode = true;
        ui.selected = vec![index];
        ui.prev_select_index = Some(index);
    }

    /// 对应 MultipleModeBar `exitSelectMode` + OnlineList 清空选中列表。
    /// 注意：原版 MultipleModeBar 常驻挂载，退出多选只隐藏，不复位 `isSelectAll`；
    /// 该状态仅在 `OnlineList.setList(...)`（每次加载/刷新/追加）时复位为 false。
    pub fn online_exit_multi(&mut self, scope: &str) {
        let ui = self.online_ui_mut(scope);
        ui.multi_mode = false;
        ui.selected.clear();
        ui.prev_select_index = None;
    }

    pub fn online_switch_select_mode(&mut self, scope: &str, mode: &str) {
        if mode == "single" || mode == "range" {
            self.online_ui_mut(scope).select_mode = mode.to_string();
        }
    }

    /// 严格对齐原版 `OnlineList.handleUpdateSelectedList` 的多选/连选与 selectAll 判定。
    pub fn online_select_row(&mut self, scope: &str, index: usize, total: usize) {
        if index >= total {
            return;
        }
        let ui = self.online_ui_mut(scope);
        let old_len = ui.selected.len();
        let mode = ui.select_mode.clone();
        if mode == "range" {
            if !ui.selected.is_empty() {
                let prev = ui.prev_select_index.unwrap_or(index);
                if prev == index {
                    ui.selected.clear();
                } else if index > prev {
                    ui.selected = (prev..=index).collect();
                } else {
                    let mut next: Vec<usize> = (index..=prev).collect();
                    next.reverse();
                    ui.selected = next;
                }
            } else {
                ui.selected = vec![index];
                ui.prev_select_index = Some(index);
            }
        } else {
            ui.prev_select_index = Some(index);
            if let Some(pos) = ui.selected.iter().position(|i| *i == index) {
                ui.selected.remove(pos);
            } else {
                ui.selected.push(index);
            }
        }
        // 原版：旧选中非空且新选中数==列表长度 → onSelectAll(true)；
        // 否则旧选中数==列表长度 → onSelectAll(false)。total==1 首次选中保持 false。
        let new_len = ui.selected.len();
        if old_len > 0 && new_len == total {
            ui.select_all = true;
        } else if old_len == total {
            ui.select_all = false;
        }
    }

    /// 对应 MultipleModeBar `handleSelectAll`：先翻转 isSelectAll，再全选/清空。
    pub fn online_toggle_select_all(&mut self, scope: &str, total: usize) {
        let ui = self.online_ui_mut(scope);
        ui.select_all = !ui.select_all;
        if ui.select_all {
            ui.selected = (0..total).collect();
        } else {
            ui.selected.clear();
        }
    }

    pub fn online_selected_musics(&self, scope: &str) -> Vec<Value> {
        let selected = &self.online_ui(scope).selected;
        let songs = match scope {
            "search" => &self.search_songs,
            "songlist_detail" => &self.songlist_detail_songs,
            "mylist" => &self.mylist_songs,
            _ => &self.leaderboard_songs,
        };
        selected
            .iter()
            .filter_map(|idx| songs.get(*idx).cloned())
            .collect()
    }

    pub fn leaderboard_after_list_update(&mut self, append: bool) {
        self.online_after_list_update("leaderboard", append);
    }

    pub fn leaderboard_enter_multi(&mut self, index: usize) {
        self.online_enter_multi("leaderboard", index);
    }

    pub fn leaderboard_exit_multi(&mut self) {
        self.online_exit_multi("leaderboard");
    }

    pub fn leaderboard_switch_select_mode(&mut self, mode: &str) {
        self.online_switch_select_mode("leaderboard", mode);
    }

    pub fn leaderboard_select_row(&mut self, index: usize, total: usize) {
        self.online_select_row("leaderboard", index, total);
    }

    pub fn leaderboard_toggle_select_all(&mut self, total: usize) {
        self.online_toggle_select_all("leaderboard", total);
    }

    pub fn leaderboard_selected_musics(&self) -> Vec<Value> {
        self.online_selected_musics("leaderboard")
    }

    /// 对应 `getAvailableQualitys(musicInfo)`：从当前音源快照的 qualityList 读取，
    /// 内置源按 `meta._qualitys` 双裁剪，自定义源按源声明 qualityList 裁剪。
    pub fn music_available_qualitys(&self, music: &Value) -> Vec<String> {
        let snap = self.service_client.snapshot();
        let source = music.get("source").and_then(Value::as_str).unwrap_or("");
        let list: Vec<String> = snap
            .quality_list
            .get(source)
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let owner = snap.fallback_owners.get(source).and_then(Value::as_str);
        let is_custom = owner == Some("source");
        get_available_qualitys(music, Some(&list), owner, is_custom)
    }

    /// 对应 ListItem 的音质角标：24bit / SQ / HQ（无高码率角标为空串）。
    pub fn music_quality_badge(&self, music: &Value) -> String {
        let available = self.music_available_qualitys(music);
        let has = |q: &str| available.iter().any(|item| item == q);
        if has("flac24bit") {
            "24bit".to_string()
        } else if has("flac") || has("wav") || has("ape") {
            "SQ".to_string()
        } else if has("320k") {
            "HQ".to_string()
        } else {
            String::new()
        }
    }

    /// 对应下载管理器 `startDownload`：同 id 已完成/已在队列中直接返回对应提示，不重复入队。
    pub fn queue_download_task(
        &mut self,
        music: &Value,
        quality: &str,
    ) -> DownloadStartOutcome {
        let music = clean_music_info(music);
        let task_id = music.get("id").map(|v| js_string(Some(v))).unwrap_or_default();
        if task_id.is_empty() {
            return DownloadStartOutcome::InQueue;
        }
        let existing = self
            .data
            .get_download_list()
            .into_iter()
            .find(|task| task.get("id").map(|v| js_string(Some(v))).as_deref() == Some(task_id.as_str()));
        if let Some(task) = existing {
            return if task.get("isComplate").map(js_truthy).unwrap_or(false) {
                DownloadStartOutcome::AlreadyDone
            } else {
                DownloadStartOutcome::InQueue
            };
        }
        // 对齐原版 startDownload 创建的 LX.Download.ListItem 初始形态。
        let task = json!({
            "id": task_id,
            "isComplate": false,
            "status": "waiting",
            "statusText": self.i18n_text("dl_status_waiting"),
            "statusKey": "dl_status_waiting",
            "downloaded": 0,
            "total": 0,
            "progress": 0,
            "speed": "",
            "metadata": {
                "musicInfo": music,
                "url": Value::Null,
                "quality": quality,
                "ext": "mp3",
                "fileName": "",
                "filePath": "",
            },
        });
        let mut list = self.data.get_download_list();
        list.push(task);
        let _ = self.data.save_download_list(&list);
        DownloadStartOutcome::Added
    }

    /// 对应 `startBatchDownload(selectedList)`：同 id 已存在（完成或未完成）都跳过，仅新增返回。
    pub fn queue_batch_downloads(
        &mut self,
        music_list: &[Value],
        high_quality: &str,
    ) -> Vec<(Value, String)> {
        let mut added = Vec::new();
        for music in music_list {
            let id = music.get("id").map(|v| js_string(Some(v))).unwrap_or_default();
            if id.is_empty() {
                continue;
            }
            let exists = self.data.get_download_list().iter().any(|task| {
                task.get("id").map(|v| js_string(Some(v))).as_deref() == Some(id.as_str())
            });
            if exists {
                continue;
            }
            // 原版 startBatchDownload 初始 metadata.quality 直接写 player.playQuality，
            // 不在此处按源裁剪；真实下载时再由下载管理器的音质回退逻辑处理。
            if self.queue_download_task(music, high_quality) == DownloadStartOutcome::Added {
                added.push((music.clone(), high_quality.to_string()));
            }
        }
        added
    }

    /// 对应 `shareMusic` 所需的歌曲标题与详情页 URL。
    pub fn share_music_parts(&self, music: &Value) -> (String, String) {
        let template = self.setting.get("download.fileName").and_then(Value::as_str);
        let name = music.get("name").and_then(Value::as_str);
        let singer = music.get("singer").and_then(Value::as_str);
        let title = crate::utils::file_name_template::format_file_name_template(
            template, name, singer,
        );
        let source = music.get("source").and_then(Value::as_str).unwrap_or("");
        let detail_url = if source == "local" {
            String::new()
        } else {
            let meta = music.get("meta").cloned().unwrap_or(Value::Null);
            let old = json!({
                "songmid": meta.get("songId").cloned().unwrap_or(Value::Null),
                "hash": meta.get("hash").cloned().unwrap_or(Value::Null),
                "albumId": meta.get("albumId").cloned().unwrap_or(Value::Null),
                "strMediaMid": meta.get("strMediaMid").cloned().unwrap_or(Value::Null),
                "albumMid": meta.get("albumMid").cloned().unwrap_or(Value::Null),
                "songId": meta.get("id").cloned().unwrap_or(Value::Null),
                "copyrightId": meta.get("copyrightId").cloned().unwrap_or(Value::Null),
                "id": meta.get("songId").cloned().unwrap_or(Value::Null),
            });
            crate::utils::music_sdk::platform::get_music_detail_page_url(source, &old).unwrap_or_default()
        };
        (title, detail_url)
    }

    /// 对应原版 `core/init/player/playInfo.ts`：
    /// 读 getPlayInfo → 校验列表与 index → 记录 restorePlayInfo → playList（不直接 play）。
    pub fn restore_playback_at_startup(&mut self) -> Option<PlayRequest> {
        let info = self.data.get_play_info()?;
        let list_id = info.get("listId").and_then(Value::as_str)?.to_string();
        if list_id.is_empty() || list_id == "default" || list_id == LIST_IDS_TEMP {
            return None;
        }
        let index = info.get("index").and_then(Value::as_i64)?;
        if index < 0 {
            return None;
        }
        let songs = self.list.get_list_musics(&self.data, &list_id);
        if songs.is_empty() || index as usize >= songs.len() {
            return None;
        }
        let read_number = |key: &str| -> f64 {
            match info.get(key) {
                Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
                Some(Value::String(s)) => s.parse::<f64>().unwrap_or(0.0),
                _ => 0.0,
            }
            .max(0.0)
        };
        let save_time = self.setting.get("player.isSavePlayTime").map(js_truthy).unwrap_or(true);
        let time = if save_time { read_number("time") } else { 0.0 };
        let max_time = read_number("maxTime");
        let autoplay = self.setting.get("player.startupAutoPlay").map(js_truthy).unwrap_or(false);
        self.pending_restore_progress = Some((time, max_time));
        self.pending_play_autoplay = autoplay;
        self.pending_play_start_position_ms = (time * 1000.0).round().max(0.0) as i64;
        // 原版 handleRestorePlay 直接 handlePlay，不经过 playList，也不把恢复曲目加入已播放列表。
        self.prepare_play_inner(songs, index as usize, Some(&list_id), false, false)
    }

    /// 原版 playProgress.ts `delaySavePlayInfo`：2s 节流保存 `{time,maxTime,listId,index}`。
    pub fn save_play_progress(&mut self, now_ms: i64) {
        let Some(list_id) = self.queue_list_id.clone() else { return };
        if list_id.is_empty() || list_id == LIST_IDS_TEMP || self.current_music.is_none() {
            return;
        }
        let save_time = self.setting.get("player.isSavePlayTime").map(js_truthy).unwrap_or(true);
        let time = if save_time {
            self.play_progress_now_ms.max(0.0) / 1000.0
        } else {
            0.0
        };
        let max_time = self.play_progress_max_ms.max(0.0) / 1000.0;
        self.data
            .save_play_info(&json!({
                "time": time,
                "maxTime": max_time,
                "listId": list_id,
                "index": self.queue_index as i64,
            }))
            .ok();
        self.last_progress_save_at_ms = now_ms;
    }

    /// 对应 B27 `getNextPlayMusicInfo()`：只预选下一首，不切歌；随机模式会写入 `randomNextMusicInfo`。
    fn peek_next_play_music_info(&mut self) -> Option<Value> {
        if let Some(first) = self.temp_play_list.first() {
            return Some(first.clone());
        }
        let current_id = self.current_music.as_ref().and_then(|m| m.get("id")).cloned();
        if self.current_music.is_none() {
            return None;
        }
        if let Some(cached) = self.random_next_music_info.clone() {
            return Some(cached);
        }
        let current_list_id = match self.queue_list_id.clone() {
            Some(id) if !id.is_empty() => id,
            _ => return None,
        };
        let current_list = self.queue.clone();
        let is_temp = current_list_id == LIST_IDS_TEMP;

        // 对应原版 playedList 清理：从当前曲之后起删除“属于当前列表但列表已不存在”的条目，
        // 保持 JS for 循环 remove 后 index++ 的数组缩短行为（与 queue.rs find_next_from_played 一致）。
        if !self.played_list.is_empty() {
            let lookup_id = if is_temp {
                current_list.get(self.queue_index).and_then(|m| m.get("id")).cloned()
            } else {
                current_id.clone()
            };
            let lookup_str = js_string(lookup_id.as_ref());
            let mut index = self
                .played_list
                .iter()
                .position(|e| js_string(e.pointer("/musicInfo/id")) == lookup_str)
                .map(|i| i as isize + 1)
                .unwrap_or(0);
            while index >= 0 && (index as usize) < self.played_list.len() {
                let entry = &self.played_list[index as usize];
                let entry_id = js_string(entry.pointer("/musicInfo/id"));
                let invalid = entry.get("listId").and_then(Value::as_str)
                    == Some(current_list_id.as_str())
                    && !current_list
                        .iter()
                        .any(|m| js_string(m.get("id")) == entry_id);
                if invalid {
                    self.played_list.remove(index as usize);
                    index += 1;
                    continue;
                }
                break;
            }
            if index >= 0 && (index as usize) < self.played_list.len() {
                return Some(self.played_list[index as usize].clone());
            }
        }

        let dislike_info = {
            let info = &self.dislike.state.dislike_info;
            crate::core::player::queue_filter::DislikeLookup {
                names: info.names.clone(),
                music_names: info.music_names.clone(),
                singer_names: info.singer_names.clone(),
            }
        };
        let player_music_info = current_list.get(self.queue_index).cloned();
        let outcome = crate::core::player::queue_filter::filter_list(
            &crate::core::player::queue_filter::FilterMusicListInput {
                played_list: self.played_list.clone(),
                list_id: current_list_id.clone(),
                list: current_list,
                player_music_info,
                dislike_info,
                is_next: true,
            },
        );
        if outcome.clear_played_list {
            self.played_list.clear();
        }
        let filtered_list = outcome.filtered_list;
        if filtered_list.is_empty() {
            return None;
        }
        let mut player_index = outcome.player_index;
        if player_index == -1 {
            player_index = 0;
        }
        let len = filtered_list.len();
        if player_index < 0 || player_index as usize >= len {
            return None;
        }
        let method = self
            .setting
            .get("player.togglePlayMethod")
            .and_then(Value::as_str)
            .unwrap_or("");
        let mut next_index = player_index;
        match method {
            "listLoop" => {
                next_index = if player_index as usize == len - 1 {
                    0
                } else {
                    player_index + 1
                };
            }
            "random" => {
                let nanos = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.subsec_nanos() as usize)
                    .unwrap_or(0);
                next_index = (nanos % len) as isize;
            }
            "list" => {
                next_index = if player_index as usize == len - 1 {
                    -1
                } else {
                    player_index + 1
                };
            }
            "singleLoop" => {}
            _ => return None,
        }
        if next_index < 0 || next_index as usize >= len {
            return None;
        }
        let next = json!({
            "musicInfo": filtered_list[next_index as usize].clone(),
            "listId": current_list_id,
            "isTempPlay": false,
        });
        if method == "random" {
            self.random_next_music_info = Some(next.clone());
        }
        Some(next)
    }

    /// 对应 B27 `preloadNextMusic.ts` 的 `playProgressChanged` + `preloadNextMusicUrl` 前半段：
    /// 仅在时长 >10s、距结尾 <10s 且尚无预加载信息时，按 3s 进度门限与 loading 守卫发起预加载；
    /// 返回需交给后台 worker 执行取链/缓存与 URL 校验/刷新刷新的请求。
    pub fn on_play_progress_changed(
        &mut self,
        now_play_time: f64,
        max_play_time: f64,
    ) -> Option<PreloadNextRequest> {
        if !(max_play_time > 10.0
            && max_play_time - now_play_time < 10.0
            && !self.preload_next.has_info())
        {
            return None;
        }
        let seq = match self.preload_next.begin_preload(now_play_time) {
            PreloadBegin::NeedNext { seq } => seq,
            PreloadBegin::SkippedLoading | PreloadBegin::SkippedProgressGate => return None,
        };
        let Some(entry) = self.peek_next_play_music_info() else {
            self.preload_next.complete_preload(seq);
            return None;
        };
        let music_info = entry.get("musicInfo").cloned().unwrap_or(Value::Null);
        if music_info.is_null() {
            self.preload_next.complete_preload(seq);
            return None;
        }
        let info_id = js_string(entry.pointer("/musicInfo/id"));
        let is_temp = entry.get("isTempPlay").map(js_truthy).unwrap_or(false);
        if !self.preload_next.set_pending_info(seq, Some(info_id.as_str()), is_temp) {
            return None;
        }
        Some(PreloadNextRequest { seq, music_info })
    }

    /// 后台预加载 worker 完成后收尾（过期代次由状态机忽略）。
    pub fn complete_preload_next(&mut self, seq: u64) {
        self.preload_next.complete_preload(seq);
    }

    pub fn prepare_play(
        &mut self,
        queue: Vec<Value>,
        index: usize,
        list_id: Option<&str>,
    ) -> Option<PlayRequest> {
        let is_temp_play = list_id.is_none() || list_id == Some(LIST_IDS_TEMP);
        self.prepare_play_inner(queue, index, list_id, is_temp_play, true)
    }

    /// 对应原版 `playList(listId, index)` / `playListById`：进入列表播放前按原版规则清理已播放列表
    /// （开启 `player.isAutoCleanPlayedList` 或切换了播放列表 id 时）。
    pub fn prepare_play_from_list(
        &mut self,
        queue: Vec<Value>,
        index: usize,
        list_id: Option<&str>,
    ) -> Option<PlayRequest> {
        let auto_clean = self
            .setting
            .get("player.isAutoCleanPlayedList")
            .map(js_truthy)
            .unwrap_or(false);
        if auto_clean || self.queue_list_id.as_deref() != list_id {
            self.played_list.clear();
        }
        self.prepare_play(queue, index, list_id)
    }

    fn prepare_play_inner(
        &mut self,
        queue: Vec<Value>,
        index: usize,
        list_id: Option<&str>,
        is_temp_play: bool,
        record_played: bool,
    ) -> Option<PlayRequest> {
        if queue.is_empty() || index >= queue.len() {
            return None;
        }
        let music = queue[index].clone();
        self.queue = queue;
        self.queue_index = index;
        self.queue_list_id = list_id.map(str::to_string);
        // 对应 B27 setPlayMusicInfo → musicToggled（重置预加载）与 handlePlay → resetRandomNextMusicInfo。
        self.preload_next.on_music_toggled();
        self.random_next_music_info = None;
        self.play_seq = self.play_seq.wrapping_add(1);
        self.current_music = Some(music.clone());
        if record_played && self.repeat_mode == "random" && !is_temp_play {
            if let Some(list_id) = list_id {
                self.add_played_entry(list_id, &music);
            }
        }
        self.current_url.clear();
        self.current_quality.clear();
        self.current_low_bitrate = false;
        self.current_source_fragment = false;
        self.current_lrc_raw.clear();
        self.last_remote_lyric = None;
        self.last_notification_signature = None;
        self.current_source_label.clear();
        self.lyric_lines.clear();
        self.lyric_index = 0;
        self.lyric_generation = self.lyric_generation.wrapping_add(1);
        self.loading_url = true;
        self.status_text = self.custom_text("c_loading_play_url");
        self.player_status_text = self.status_text.clone();
        let restore = self.pending_restore_progress.take();
        let (time, max_time) = restore.unwrap_or((0.0, 0.0));
        if restore.is_some() {
            // 对应 handleRestorePlay 的 setTimeout(setProgress(time)) → setProgress 回调刷新预加载基准进度。
            self.preload_next.set_pre_progress(time);
        }
        if restore.is_none() {
            self.pending_play_autoplay = true;
            self.pending_play_start_position_ms = 0;
        }
        // 原版 playProgress.ts：临时播放列表不写 playInfo；切歌时重置 time/maxTime 为 0
        // （启动恢复分支由 pending_restore_progress 写回原进度）。
        if list_id != Some(LIST_IDS_TEMP) {
            self.play_progress_now_ms = time * 1000.0;
            self.play_progress_max_ms = max_time * 1000.0;
            self.data
                .save_play_info(&json!({
                    "time": time,
                    "maxTime": max_time,
                    "listId": list_id,
                    "index": index as i64,
                }))
                .ok();
        }
        Some(PlayRequest {
            seq: self.play_seq,
            music_info: music,
        })
    }

    fn add_played_entry(&mut self, list_id: &str, music: &Value) {
        let id = music.get("id");
        if self
            .played_list
            .iter()
            .any(|e| js_string(e.pointer("/musicInfo/id")) == js_string(id))
        {
            return;
        }
        self.played_list.push(json!({
            "musicInfo": music,
            "listId": list_id,
            "isTempPlay": false,
        }));
    }

    fn queue_index_for_music_id(&self, id: Option<&Value>) -> Option<usize> {
        self.queue
            .iter()
            .position(|m| js_string(m.get("id")) == js_string(id))
    }

    pub fn play_at(&mut self, index: usize) -> Option<PlayRequest> {
        let queue = self.queue.clone();
        let list_id = self.queue_list_id.clone();
        self.prepare_play_from_list(queue, index, list_id.as_deref())
    }

    pub fn play_current(&mut self) -> Option<PlayRequest> {
        let music = self.current_music.clone()?;
        // 对应 B27 handlePlay 首行 resetRandomNextMusicInfo()。
        self.random_next_music_info = None;
        self.play_seq = self.play_seq.wrapping_add(1);
        self.loading_url = true;
        self.status_text = self.custom_text("c_loading_play_url");
        self.player_status_text = self.status_text.clone();
        Some(PlayRequest {
            seq: self.play_seq,
            music_info: music,
        })
    }

    pub fn next_or_prev(&mut self, delta: i64, manual: bool) -> Option<PlayRequest> {
        if delta > 0 && !self.temp_play_list.is_empty() {
            return self.play_next_from_temp_list();
        }
        if self.queue.is_empty() {
            // B27：试听列表下线后无当前歌曲时 playNext/playPrev 走原版 handleToggleStop（停止复位），不再兜底 default。
            return None;
        }
        let len = self.queue.len();
        if len == 1 && !manual {
            if matches!(self.repeat_mode.as_str(), "singleLoop" | "listLoop" | "random") {
                let queue = self.queue.clone();
                let list_id = self.queue_list_id.clone();
                let is_temp = list_id.is_none() || list_id.as_deref() == Some(LIST_IDS_TEMP);
                return self.prepare_play_inner(queue, 0, list_id.as_deref(), is_temp, true);
            }
            return None;
        }
        let list_id = self.queue_list_id.clone();
        let is_temp = list_id.is_none() || list_id.as_deref() == Some(LIST_IDS_TEMP);
        let current_id = self.current_music.as_ref().and_then(|m| m.get("id")).cloned();

        // 原版 playNextImpl/playPrevImpl：随机模式优先沿已播放列表的历史前进/后退。
        if self.repeat_mode == "random" && !is_temp && !self.played_list.is_empty() {
            if let Some(ref cid) = current_id {
                if let Some(cur_pos) = self
                    .played_list
                    .iter()
                    .position(|e| js_string(e.pointer("/musicInfo/id")) == js_string(Some(cid)))
                {
                    if delta > 0 {
                        let mut i = cur_pos + 1;
                        while i < self.played_list.len() {
                            let entry = self.played_list[i].clone();
                            let entry_list_id = entry
                                .get("listId")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            if list_id.as_deref() == Some(entry_list_id.as_str()) {
                                let entry_id = entry.pointer("/musicInfo/id").cloned();
                                if let Some(qidx) = self.queue_index_for_music_id(entry_id.as_ref()) {
                                    let queue = self.queue.clone();
                                    return self.prepare_play_inner(queue, qidx, list_id.as_deref(), false, true);
                                }
                                self.played_list.remove(i);
                                continue;
                            }
                            i += 1;
                        }
                    } else {
                        let mut i = cur_pos as isize - 1;
                        while i >= 0 {
                            let entry = self.played_list[i as usize].clone();
                            let entry_list_id = entry
                                .get("listId")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            if list_id.as_deref() == Some(entry_list_id.as_str()) {
                                let entry_id = entry.pointer("/musicInfo/id").cloned();
                                if let Some(qidx) = self.queue_index_for_music_id(entry_id.as_ref()) {
                                    let queue = self.queue.clone();
                                    return self.prepare_play_inner(queue, qidx, list_id.as_deref(), false, true);
                                }
                                self.played_list.remove(i as usize);
                                i -= 1;
                                continue;
                            }
                            i -= 1;
                        }
                    }
                }
            }
        }

        // 对应 B27 playNextImpl：已播放历史之后、filterList 之前优先消费 randomNextMusicInfo 预选缓存。
        if delta > 0 {
            if let Some(cached) = self.random_next_music_info.take() {
                let cached_list_id = cached
                    .get("listId")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let cached_id = cached.pointer("/musicInfo/id").cloned();
                let cached_is_temp = cached.get("isTempPlay").map(js_truthy).unwrap_or(false);
                if let Some(qidx) = self.queue_index_for_music_id(cached_id.as_ref()) {
                    let queue = self.queue.clone();
                    let target_list_id = cached_list_id.or(list_id);
                    return self.prepare_play_inner(
                        queue,
                        qidx,
                        target_list_id.as_deref(),
                        cached_is_temp,
                        true,
                    );
                }
            }
        }

        let next_index = if self.repeat_mode == "random" {
            if len <= 1 {
                0
            } else {
                let played_ids: Vec<Value> = self
                    .played_list
                    .iter()
                    .filter(|e| !e.get("isTempPlay").map(js_truthy).unwrap_or(false))
                    .filter(|e| e.get("listId").and_then(Value::as_str) == list_id.as_deref())
                    .filter_map(|e| e.pointer("/musicInfo/id").cloned())
                    .collect();
                let mut eligible: Vec<usize> = (0..len)
                    .filter(|i| {
                        let id = self.queue[*i].get("id");
                        !played_ids
                            .iter()
                            .any(|pid| js_string(Some(pid)) == js_string(id))
                    })
                    .collect();
                if eligible.is_empty() {
                    // 原版 filterList：已播放过滤为空且 playedList 非空时清空后回到完整可播列表。
                    if !self.played_list.is_empty() {
                        self.played_list.clear();
                    }
                    eligible = (0..len).collect();
                }
                let nanos = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.subsec_nanos() as usize)
                    .unwrap_or(0);
                eligible[nanos % eligible.len()]
            }
        } else if !manual && self.repeat_mode == "singleLoop" {
            self.queue_index
        } else if delta < 0 {
            if self.queue_index > 0 {
                self.queue_index - 1
            } else if matches!(self.repeat_mode.as_str(), "list" | "listLoop" | "random") || manual {
                len - 1
            } else {
                self.status_text = self.custom_text("c_first_song");
                return None;
            }
        } else if self.queue_index + 1 < len {
            self.queue_index + 1
        } else if matches!(self.repeat_mode.as_str(), "list" | "listLoop" | "random") || manual {
            0
        } else {
            self.status_text = self.custom_text("c_last_song");
            return None;
        };
        let queue = self.queue.clone();
        self.prepare_play_inner(queue, next_index, list_id.as_deref(), is_temp, true)
    }

    pub fn cycle_play_mode(&mut self) -> String {
        let list = ["list", "listLoop", "singleLoop", "random"];
        let idx = list.iter().position(|v| *v == self.repeat_mode).unwrap_or(1);
        let next = list[(idx + 1) % list.len()].to_string();
        let _ = self.update_setting_value("player.togglePlayMethod", json!(next));
        self.repeat_mode.clone()
    }

    pub fn on_playback_success(&mut self, seq: u64, music: Value, outcome: &MusicUrlOutcome, lyric: Option<Value>, pic: Option<String>) {
        if seq != self.play_seq {
            return;
        }
        self.loading_url = false;
        self.current_url = outcome.url.clone();
        self.current_quality = outcome.quality.clone();
        self.current_low_bitrate = outcome.low_bitrate;
        self.current_source_fragment = outcome.fragment;
        let sub = if outcome.sub_source_name.is_empty() {
            outcome.sub_source.clone()
        } else {
            outcome.sub_source_name.clone()
        };
        self.current_source_label = sub;
        self.current_lrc_raw = lyric
            .as_ref()
            .and_then(|info| info.get("lyric"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        self.last_remote_lyric = None;
        self.last_notification_signature = None;
        self.current_music = Some(music.clone());
        self.online
            .save_cached_music_url(&music, &outcome.quality, &outcome.url);
        if let Some(pic_url) = pic.filter(|p| !p.is_empty()) {
            if let Some(meta) = music.get("meta").cloned() {
                self.current_pic = Some(pic_url);
                let _ = meta;
            }
        }
        if let Some(lyric_info) = lyric {
            self.apply_lyric_info(&lyric_info);
        } else {
            self.lyric_lines.clear();
            self.lyric_index = 0;
            self.lyric_generation = self.lyric_generation.wrapping_add(1);
        }
        if self.setting.get("player.isSavePlayTime").map(js_truthy).unwrap_or(true) {
            if let Some(idx) = self.queue.get(self.queue_index).map(|m| m.get("id")).flatten() {
                let name = music.get("name").and_then(Value::as_str).unwrap_or("");
                self.status_text = self.custom_text("c_now_playing_song").replace("{name}", name);
                let _ = idx;
            }
        }
        self.status_text.clear();
        self.player_status_text.clear();
    }

    pub fn on_playback_failure(&mut self, seq: u64, message: &str) {
        if seq != self.play_seq {
            return;
        }
        self.loading_url = false;
        self.status_text = self.custom_text("c_play_failed_message").replace("{message}", message);
        self.player_status_text = self.status_text.clone();
    }

    /// 对应原版 `updateRemoteLyric(lrc?)`：更新 `lastLyric` 并按通知栏/蓝牙歌词开关刷新原生标题/歌手/专辑。
    pub fn update_remote_lyric(&mut self, lrc: Option<&str>) {
        let Some(music) = self.current_music.clone() else {
            self.last_remote_lyric = lrc.map(str::to_string);
            return;
        };
        let settings = crate::core::player::notification_metadata::NotificationSettings::from_setting(&self.setting);
        let titles = crate::core::player::notification_metadata::update_remote_lyric(lrc, &music, &settings);
        self.last_remote_lyric = lrc.map(str::to_string);
        let signature = format!("{}\u{0}{}\u{0}{}", titles.title, titles.artist, titles.album);
        if self.last_notification_signature.as_deref() == Some(signature.as_str()) {
            return;
        }
        self.last_notification_signature = Some(signature);
        bridge::update_now_playing_titles(&titles.title, &titles.artist, &titles.album);
    }

    /// 对应原版设置页切换通知栏歌词/蓝牙歌词/蓝牙全歌词时的即时刷新。
    pub fn apply_notification_setting_change(&mut self, key: &str) {
        match key {
            "player.isShowNotificationLyric" => {
                let show = self.setting.get(key).map(js_truthy).unwrap_or(false);
                let lrc = if show { self.last_remote_lyric.clone() } else { None };
                self.update_remote_lyric(lrc.as_deref());
            }
            "player.isShowBluetoothLyric" => {
                let show = self.setting.get(key).map(js_truthy).unwrap_or(false);
                if show {
                    // 原版 IsShowBluetoothLyric 开启时调用 showRemoteLyric(true) 并根据当前播放位置
                    // 重放当前歌词行；这里复用 lastLyric（主循环始终记录最近歌词行）立即刷新通知标题。
                    let lrc = self.last_remote_lyric.clone();
                    self.update_remote_lyric(lrc.as_deref());
                } else {
                    self.last_remote_lyric = None;
                    self.update_remote_lyric(None);
                }
            }
            "player.isShowBluetoothFullLyric" => {
                let show = self.setting.get(key).map(js_truthy).unwrap_or(false);
                if show && !self.current_lrc_raw.is_empty() {
                    bridge::update_now_playing_lyric(&self.current_lrc_raw);
                }
            }
            _ => {}
        }
    }

    fn apply_lyric_info(&mut self, info: &Value) {
        let lyric = info.get("lyric").and_then(Value::as_str).unwrap_or("");
        let tlrc = info.get("tlyric").and_then(Value::as_str).unwrap_or("");
        let rlrc = info.get("rlyric").and_then(Value::as_str).unwrap_or("");
        let raw = info.get("rawlrc").and_then(Value::as_str);
        let source_text = if lyric.is_empty() {
            raw.unwrap_or("")
        } else {
            lyric
        };
        self.lyric_lines = parse_lrc(source_text, tlrc, rlrc);
        self.lyric_index = 0;
        self.lyric_generation = self.lyric_generation.wrapping_add(1);
        if self.setting.get("desktopLyric.enable").map(js_truthy).unwrap_or(false) {
            if let Some(line) = self.lyric_lines.first() {
                crate::plugins::desktop_lyric::update(&line.text);
            }
        }
    }

    /// 根据播放进度更新当前歌词行，返回 (上一行, 当前行, 下一行)。
    pub fn lyric_at(&mut self, position_ms: f64) -> (String, String, String) {
        if self.lyric_lines.is_empty() {
            return (String::new(), self.custom_text("c_no_lyric"), String::new());
        }
        let mut idx = 0usize;
        for (i, line) in self.lyric_lines.iter().enumerate() {
            if line.time_ms <= position_ms + 120.0 {
                idx = i;
            } else {
                break;
            }
        }
        self.lyric_index = idx;
        let current = self.lyric_lines.get(idx);
        let prev = if idx > 0 { self.lyric_lines[idx - 1].text.clone() } else { String::new() };
        let next = if idx + 1 < self.lyric_lines.len() { self.lyric_lines[idx + 1].text.clone() } else { String::new() };
        let mut cur_text = current.map(|l| l.text.clone()).unwrap_or_default();
        if let Some(l) = current {
            // 对应 B27 plugins/lyric.ts setLyric：扩展歌词顺序先翻译、后罗马音。
            if !l.translation.is_empty()
                && self.setting.get("player.isShowLyricTranslation").map(js_truthy).unwrap_or(false)
            {
                cur_text.push('\n');
                cur_text.push_str(&l.translation);
            }
            if !l.roma.is_empty()
                && self.setting.get("player.isShowLyricRoma").map(js_truthy).unwrap_or(false)
            {
                cur_text.push('\n');
                cur_text.push_str(&l.roma);
            }
        }
        if self.setting.get("desktopLyric.enable").map(js_truthy).unwrap_or(false) {
            if let Some(l) = current {
                crate::plugins::desktop_lyric::update(&l.text);
            }
        }
        (prev, cur_text, next)
    }

    /// 标记首启存储权限说明已展示（对应原版 `@startup_permission_tip`）。
    pub fn mark_startup_permission_tip_shown(&mut self) {
        let _ = self.data.storage.save_data(
            "@startup_permission_tip",
            &serde_json::Value::String("1".to_string()),
        );
    }

    pub fn startup_permission_tip_shown(&self) -> bool {
        self.data.storage.get_data_raw("@startup_permission_tip").is_some()
    }

    /// 读取健康摘要上报配置（对应原版 healthDigestUpload getDigestToken）。
    pub fn load_health_digest_config(&mut self) {
        self.health_digest_token = self
            .data
            .storage
            .get_data::<String>("@health_digest_token")
            .unwrap_or_default()
            .trim()
            .to_string();
    }

    /// 保存 GitHub fine-grained PAT（仅 Issues: Read and write）。
    pub fn save_health_digest_token(&mut self, token: &str) {
        let trimmed = token.trim().to_string();
        self.health_digest_token = trimmed.clone();
        let _ = self.data.storage.save_data("@health_digest_token", &serde_json::Value::String(trimmed));
        self.health_digest_status = if self.health_digest_token.is_empty() {
            self.custom_text("c_digest_token_cleared")
        } else {
            self.custom_text("c_digest_token_saved")
        };
    }

    fn health_digest_device_id(&self, now: i64) -> String {
        let existing = self
            .data
            .storage
            .get_data::<String>("@health_digest_device_id")
            .unwrap_or_default();
        if existing.len() >= 8 && existing.len() <= 32 && existing.chars().all(|c| c.is_ascii_hexdigit()) {
            return existing;
        }
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        now.hash(&mut hasher);
        std::process::id().hash(&mut hasher);
        let a = hasher.finish();
        let b = a.rotate_left(17) ^ 0x9e3779b97f4a7c15;
        let id = format!("{a:016x}{b:016x}")[..16].to_string();
        let _ = self.data.storage.save_data("@health_digest_device_id", &serde_json::Value::String(id.clone()));
        id
    }

    /// 立即上报时构建摘要（对应原版 uploadDigestNow：手动不检查 20h 间隔）。
    pub fn prepare_health_digest_upload(&mut self) -> Result<(String, crate::core::health_digest::HealthDigest), String> {
        if self.health_digest_token.is_empty() {
            self.load_health_digest_config();
        }
        if self.health_digest_token.is_empty() {
            return Err(self.custom_text("c_digest_token_required"));
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let events = self.online.health().read_recent_health_events(5000, now);
        let source_version = self
            .data
            .storage
            .get_data::<String>("active_source_version")
            .or_else(|| self.data.storage.get_data::<String>("imported_builtin_source_version"));
        let meta = crate::core::health_digest::DigestMeta {
            device_id: self.health_digest_device_id(now),
            model: Some(String::new()),
            android: Some(String::new()),
            app_version: APP_VERSION.to_string(),
            build: Some(27),
            source_version,
            now: Some(now),
        };
        let digest = crate::core::health_digest::build_digest(&serde_json::Value::Array(events), &meta);
        self.health_digest_status = self.custom_text("c_digest_uploading");
        Ok((self.health_digest_token.clone(), digest))
    }

    /// 处理上报结果：成功记 last_upload_at；失败入队（最多 7 条/7 天，对应原版 enqueue）。
    pub fn apply_health_digest_result(
        &mut self,
        digest: &crate::core::health_digest::HealthDigest,
        ok: bool,
        status: Option<u16>,
        error: Option<&str>,
    ) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        if ok {
            let _ = self.data.storage.save_data("@health_digest_last_upload_at", &serde_json::Value::from(now));
            self.health_digest_status = self.custom_text("c_digest_success");
            return;
        }
        let mut queue = self
            .data
            .storage
            .get_data::<Vec<serde_json::Value>>("@health_digest_queue")
            .unwrap_or_default();
        queue = crate::core::health_digest::prune_digest_queue(&queue, now, |v| v.get("at").and_then(serde_json::Value::as_f64));
        queue.push(serde_json::json!({ "at": now, "digest": digest }));
        if queue.len() > 7 {
            let start = queue.len() - 7;
            queue = queue[start..].to_vec();
        }
        let _ = self.data.storage.save_data("@health_digest_queue", &serde_json::Value::Array(queue));
        let net_err = self.custom_text("c_network_error");
        self.health_digest_status = match status {
            Some(401) | Some(403) => self.custom_format("c_digest_fail_auth", &[("status", status.unwrap().to_string())]),
            Some(429) => self.custom_text("c_digest_fail_rate"),
            Some(code) => self.custom_format("c_digest_fail_http", &[("code", code.to_string())]),
            None => self.custom_format("c_digest_fail_other", &[("error", error.map(str::to_string).unwrap_or(net_err))]),
        };
    }

    fn health_platform_label(&self, id: &str) -> String {
        let key = format!("health_platform_{id}");
        let label = self.i18n_text(&key);
        if label.is_empty() { id.to_string() } else { label }
    }

    fn health_bound_source_id(&self, id: &str, raw: &Value) -> String {
        let snap = self.service_client.snapshot();
        if let Some(api) = snap.apis.get(id) {
            if api.has_action("toggle") {
                return id.to_string();
            }
        }
        if let Some(platforms) = raw.get("platforms").and_then(Value::as_array) {
            for p in platforms {
                if let Some(pid) = p.as_str() {
                    if let Some(api) = snap.apis.get(pid) {
                        if api.has_action("toggle") {
                            return pid.to_string();
                        }
                    }
                }
            }
        }
        let mut keys: Vec<&String> = snap.apis.keys().collect();
        keys.sort();
        keys.into_iter()
            .find(|k| snap.apis.get(*k).map(|a| a.has_action("toggle")).unwrap_or(false))
            .cloned()
            .unwrap_or_default()
    }

    pub fn toggle_health_expanded(&mut self, id: &str) {
        if self.health_expanded_id.as_deref() == Some(id) {
            self.health_expanded_id = None;
        } else {
            self.health_expanded_id = Some(id.to_string());
        }
    }

    pub fn toggle_health_diag(&mut self) {
        self.health_diag_open = !self.health_diag_open;
    }

    /// 对应原版 30s 自动刷新：静默刷新快照与诊断，失败不覆盖页面错误。
    pub fn auto_refresh_health_snapshot(&mut self) {
        let Some(source) = self.active_health_source() else { return };
        if let Ok(data) = self.service_client.get_health(&source) {
            if data.is_object() {
                self.health_snapshot = data;
            } else {
                self.health_snapshot = serde_json::Map::new().into();
            }
            self.rebuild_health_rows();
            self.health_page_error.clear();
            self.refresh_health_banners();
            let _ = self.refresh_health_report();
        }
    }

    pub fn active_health_source(&self) -> Option<String> {
        let snap = self.service_client.snapshot();
        if let Some(id) = snap.active_source_id.filter(|s| !s.is_empty()) {
            return Some(id);
        }
        let mut keys: Vec<String> = snap.apis.keys().cloned().collect();
        keys.sort();
        keys.into_iter().next()
    }

    /// 读取当前音源健康快照（对应原版 Health.loadHealth → getHealth）。
    pub fn refresh_health_snapshot(&mut self) -> Result<(), String> {
        let Some(source) = self.active_health_source() else {
            self.health_page_error = self.custom_text("c_health_no_source");
            return Err(self.health_page_error.clone());
        };
        match self.service_client.get_health(&source) {
            Ok(data) => {
                if data.is_object() {
                    self.health_snapshot = data;
                } else {
                    self.health_snapshot = serde_json::Map::new().into();
                }
                self.rebuild_health_rows();
                self.health_page_error.clear();
                let _ = self.refresh_health_report();
                Ok(())
            }
            Err(err) => {
                self.health_page_error = self.custom_text("c_health_load_failed");
                Err(format!("{}: {}", self.health_page_error, err.message))
            }
        }
    }

    fn health_source_label(&self, id: &str, fallback: &str) -> String {
        let key = format!("health_source_{id}");
        let label = self.i18n_text(&key);
        if !label.is_empty() {
            return label;
        }
        if !fallback.is_empty() {
            fallback.to_string()
        } else {
            id.to_string()
        }
    }

    /// 将健康快照映射为页面行（状态分类/排序/成功率/均时/健康分/质量矩阵）。
    pub fn rebuild_health_rows(&mut self) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let mut rows: Vec<(i32, f64, Value)> = Vec::new();
        let mut parsed_items: Vec<crate::core::health_status::HealthStatusItem> = Vec::new();
        if let Some(map) = self.health_snapshot.as_object() {
            for (key, raw) in map {
                if key.starts_with('_') || !raw.is_object() {
                    continue;
                }
                let item: crate::core::health_status::HealthStatusItem =
                    serde_json::from_value(raw.clone()).unwrap_or_default();
                let id = raw
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(key);
                let name_raw = raw.get("name").and_then(Value::as_str).unwrap_or("");
                let name = self.health_source_label(id, name_raw);
                let sampled = crate::core::health_status::has_health_sample(&item);
                let status = crate::core::health_status::classify_health_main_state(&item, sampled);
                parsed_items.push(item.clone());
                let state_text = self.i18n_text(status.key);
                let reason_text = {
                    let key = format!("health_reason_{}", status.reason.as_str());
                    let t = self.i18n_text(&key);
                    if t.is_empty() { status.reason.as_str().to_string() } else { t }
                };
                let rate_text = match item.success_rate {
                    Some(r) if sampled => format!("{:.0}%", r * 100.0),
                    _ => "-".to_string(),
                };
                let avg_time = raw.get("avgTime").and_then(Value::as_f64);
                let time_text = match avg_time {
                    Some(t) if sampled => format!("{:.0}ms", t),
                    _ => "-".to_string(),
                };
                let score_text = if sampled { format!("{:.1}", item.health_score) } else { "-".to_string() };
                let score_tone = if !sampled {
                    "muted"
                } else if item.health_score >= 3.0 {
                    "ok"
                } else if item.health_score >= -5.0 {
                    "normal"
                } else {
                    "bad"
                };
                let rate_tone = if !sampled || item.success_rate.is_none() {
                    "muted"
                } else if item.success_rate.unwrap_or(0.0) >= 0.6 {
                    "normal"
                } else {
                    "bad"
                };
                let state_tone = status.tone.as_str();
                let max_quality = raw
                    .get("maxQuality")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_uppercase();
                let enabled = raw.get("enabled").and_then(Value::as_bool).unwrap_or(item.enabled);
                let short_qualities: Vec<String> = raw
                    .get("qualityShortCircuit")
                    .and_then(Value::as_object)
                    .map(|m| {
                        let mut list: Vec<String> = m
                            .iter()
                            .filter(|(_, v)| v.as_bool() == Some(true))
                            .map(|(q, _)| q.to_uppercase())
                            .collect();
                        list.sort();
                        list
                    })
                    .unwrap_or_default();
                let short_actions: Vec<Value> = short_qualities
                    .iter()
                    .map(|q| {
                        let label = self.i18n_format(
                            "health_quality_retry_probe_quality",
                            &[("q", q.clone())],
                        );
                        json!({
                            "quality": q.to_lowercase(),
                            "label": if label.is_empty() { self.custom_format("c_health_retry_quality", &[("quality", q.clone())]) } else { label },
                        })
                    })
                    .collect();
                let blocked = crate::core::health_status::get_blocked_platforms(&item);
                let blocked_text = blocked
                    .iter()
                    .map(|b| {
                        let platform = self.health_platform_label(&b.platform);
                        match b.code.as_deref().or(b.reason.as_deref()) {
                            Some(detail) if !detail.is_empty() => format!("{platform}({detail})"),
                            _ => platform,
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("/");
                let using = raw
                    .get("lastUsedAt")
                    .and_then(Value::as_i64)
                    .map(|ts| ts > 0 && now - ts < 10 * 60 * 1000)
                    .unwrap_or(false);
                let base = match status.state {
                    crate::core::health_status::HealthMainState::Available => 0,
                    crate::core::health_status::HealthMainState::Degraded => 2,
                    crate::core::health_status::HealthMainState::Paused => 4,
                    crate::core::health_status::HealthMainState::Off => 6,
                };
                let rank = base + if matches!(status.state, crate::core::health_status::HealthMainState::Available) && using { 0 } else { 1 };
                let eta_ms = raw.get("probeEtaMs").and_then(Value::as_f64).unwrap_or(0.0);
                let eta_text = if enabled && eta_ms > 0.0 {
                    let minutes = ((eta_ms / 60_000.0).ceil() as i64).max(1);
                    let t = self.i18n_format("health_probe_eta", &[("m", minutes.to_string())]);
                    if t.is_empty() { self.custom_format("c_health_probe_eta", &[("minutes", minutes.to_string())]) } else { t }
                } else {
                    String::new()
                };
                let bound = self.health_bound_source_id(id, raw);
                let binding_text = if bound.is_empty() {
                    String::new()
                } else {
                    let tip = self.i18n_format("health_source_binding", &[("id", bound.clone())]);
                    if tip.is_empty() { self.custom_format("c_health_source_binding", &[("bound", bound.clone())]) } else { tip }
                };
                let mut matrix: Vec<Value> = Vec::new();
                for q in crate::core::health_status::build_quality_matrix_rows(raw) {
                    let mut parts = vec![q.quality.to_uppercase()];
                    let mut push_count = |key: &str, n: f64, always: bool| {
                        if always || n > 0.0 {
                            let t = self.i18n_format(key, &[("n", format!("{n:.0}"))]);
                            if !t.is_empty() {
                                parts.push(t);
                            }
                        }
                    };
                    push_count("health_q_req", q.req, true);
                    push_count("health_q_ok", q.success, true);
                    push_count("health_q_fail", q.fail, true);
                    push_count("health_q_biz", q.business_fail, false);
                    push_count("health_q_def", q.definitive_fail, false);
                    push_count("health_q_exp", q.link_expired, false);
                    let avg = match q.avg_time {
                        Some(v) => format!("{:.0}ms", v),
                        None => "-".to_string(),
                    };
                    parts.push(avg);
                    if q.state != "closed" {
                        parts.push(q.state.clone());
                    }
                    if q.rate_limited {
                        let t = self.i18n_text("health_q_limited");
                        parts.push(if t.is_empty() { self.custom_text("c_health_rate_limited") } else { t });
                    }
                    let tone = if q.rate_limited || q.state == "open" {
                        "bad"
                    } else if q.state == "half-open" {
                        "warn"
                    } else if q.has_sample {
                        "normal"
                    } else {
                        "muted"
                    };
                    matrix.push(json!({"text": parts.join(" · "), "tone": tone}));
                }
                let expanded = self.health_expanded_id.as_deref() == Some(id);
                rows.push((
                    rank,
                    item.health_score,
                    json!({
                        "id": id,
                        "name": name,
                        "quality": max_quality,
                        "rate": rate_text,
                        "rateTone": rate_tone,
                        "time": time_text,
                        "state": state_text,
                        "stateTone": state_tone,
                        "reason": reason_text,
                        "score": score_text,
                        "scoreTone": score_tone,
                        "enabled": enabled,
                        "shortQualities": short_qualities.join("/"),
                        "shortActions": short_actions,
                        "blocked": blocked_text,
                        "eta": eta_text,
                        "binding": binding_text,
                        "expanded": expanded,
                        "matrix": matrix,
                    }),
                ));
            }
        }
        rows.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal))
        });
        self.health_summary = crate::core::health_status::build_health_summary(&parsed_items);
        self.health_sources = rows.into_iter().map(|(_, _, v)| v).collect();
        self.refresh_health_banners();
    }

    fn refresh_health_banners(&mut self) {
        let Some(snap) = self.health_snapshot.as_object() else {
            self.health_banners.clear();
            self.health_banner_risk.clear();
            return;
        };
        let mut degraded: Vec<String> = Vec::new();
        if let Some(summary) = snap.get("_platformSummary").and_then(Value::as_object) {
            for (platform, v) in summary {
                if v.get("degraded").and_then(Value::as_bool) == Some(true) {
                    degraded.push(self.health_platform_label(platform));
                }
            }
        }
        let mut banners = Vec::new();
        if !degraded.is_empty() {
            let platforms = degraded.join("、");
            let mut line = self.i18n_format("health_platform_degraded", &[("platforms", platforms.clone())]);
            if line.is_empty() { line = self.custom_format("c_health_degraded_banner", &[("platforms", platforms.clone())]); }
            banners.push(line);
            if let Some(fallback) = snap.get("_fallbackPlatform").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                let label = self.health_platform_label(fallback);
                let mut l = self.i18n_format("health_platform_fallback", &[("platform", label.clone())]);
                if l.is_empty() { l = self.custom_format("c_health_fallback_banner", &[("platform", label.clone())]); }
                banners.push(l);
            }
        }
        self.health_banners = banners.join("\n");
        let mut risks = Vec::new();
        if let Some(risk_map) = snap.get("_platformRisk").and_then(Value::as_object) {
            for (platform, risk) in risk_map {
                let r = risk.get("risk").and_then(Value::as_str).unwrap_or("");
                let reason = risk.get("reason").and_then(Value::as_str).unwrap_or("");
                if r.is_empty() && reason.is_empty() {
                    continue;
                }
                let label = self.health_platform_label(platform);
                let risk_text = if r.is_empty() { "-" } else { r };
                let mut line = self.i18n_format(
                    "health_platform_risk",
                    &[("platform", label), ("risk", risk_text.to_string())],
                );
                if line.is_empty() { line = self.custom_format("c_health_risk_banner", &[("platform", platform.to_string()), ("risk", risk_text.to_string())]); }
                if !reason.is_empty() {
                    line.push('\n');
                    line.push_str(reason);
                }
                risks.push(line);
            }
        }
        self.health_banner_risk = risks.join("\n");
    }

    /// 切换音源启用/停用（对应原版 Health.toggleSource：暂停源点击恢复启用，停用清该源 URL 缓存）。
    pub fn toggle_health_source(&mut self, id: &str) -> Result<String, String> {
        let Some(source) = self.active_health_source() else {
            return Err(self.custom_text("c_health_no_source"));
        };
        let raw = self
            .health_snapshot
            .get(id)
            .cloned()
            .unwrap_or(Value::Null);
        let item: crate::core::health_status::HealthStatusItem =
            serde_json::from_value(raw).unwrap_or_default();
        let next_enabled = crate::core::health_status::resolve_toggle_enabled(&item, None);
        self.service_client
            .toggle(&source, id, next_enabled)
            .map_err(|e| e.message)?;
        if !next_enabled {
            let _ = self.data.clear_music_url_by_source(id);
        }
        let _ = self.refresh_health_snapshot();
        Ok(if next_enabled { self.custom_text("c_health_toggle_on") } else { self.custom_text("c_health_toggle_off") })
    }

    /// 单源探测（对应原版 probeOne：先只读探测，再由 UI 确认 apply）。
    pub fn probe_health_source(&mut self, id: &str, apply: bool) -> Result<String, String> {
        let Some(source) = self.active_health_source() else {
            return Err(self.custom_text("c_health_no_source"));
        };
        let res = self
            .service_client
            .probe_source(&source, id, apply)
            .map_err(|e| e.message)?;
        let outcome = res
            .get("outcome")
            .and_then(Value::as_str)
            .unwrap_or("UNKNOWN")
            .to_string();
        let name = self
            .health_sources
            .iter()
            .find(|r| r.get("id").and_then(Value::as_str) == Some(id))
            .and_then(|r| r.get("name").and_then(Value::as_str))
            .unwrap_or(id)
            .to_string();
        let info = if apply {
            self.custom_format("c_health_probe_applied", &[("name", name.clone()), ("outcome", outcome.clone())])
        } else {
            format!("{name}: {outcome}")
        };
        self.health_probe_info = info.clone();
        if apply {
            let _ = self.refresh_health_snapshot();
        }
        Ok(info)
    }

    /// 手动全局探测（对应原版 runProbe：确认后调用 probe，再刷新快照）。
    pub fn probe_all_health(&mut self) -> Result<String, String> {
        let Some(source) = self.active_health_source() else {
            return Err(self.custom_text("c_health_no_source"));
        };
        let res = self.service_client.probe(&source).map_err(|e| e.message)?;
        let info = if res.get("running").and_then(Value::as_bool) == Some(true) {
            self.custom_text("c_health_probe_running")
        } else {
            let active = res.get("active").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0);
            let sleeping = res.get("sleeping").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0);
            let done_at = res.get("doneAt").and_then(Value::as_i64).unwrap_or(0);
            let time = chrono::TimeZone::timestamp_millis_opt(&chrono::Local, done_at).single();
            let hhmm = time
                .map(|t| format!("{:02}:{:02}", chrono::Timelike::hour(&t), chrono::Timelike::minute(&t)))
                .unwrap_or_else(|| "--:--".to_string());
            self.custom_format("c_health_probe_last", &[("time", hhmm), ("active", active.to_string()), ("sleeping", sleeping.to_string())])
        };
        self.health_probe_info = info.clone();
        let _ = self.refresh_health_snapshot();
        Ok(info)
    }

    pub fn force_health_quality_probe(&mut self, id: &str, quality: &str) -> Result<String, String> {
        let Some(source) = self.active_health_source() else {
            return Err(self.custom_text("c_health_no_source"));
        };
        let res = self
            .service_client
            .force_quality_probe(&source, id, Some(quality))
            .map_err(|e| e.message)?;
        let q = quality.to_uppercase();
        if res.get("ok").and_then(Value::as_bool) == Some(true) {
            self.health_probe_info = self.custom_format("c_health_force_probe_ok", &[("quality", q.clone())]);
            let _ = self.refresh_health_snapshot();
            Ok(self.health_probe_info.clone())
        } else {
            Err(self.custom_text("c_health_force_probe_failed"))
        }
    }

    /// 打开音源配置弹窗（对应原版 showConfig：config 读模式）。
    pub fn open_health_config(&mut self) -> Result<(), String> {
        let Some(source) = self.active_health_source() else {
            return Err(self.custom_text("c_health_no_source"));
        };
        let data = self.service_client.config(&source, None).map_err(|e| e.message)?;
        if !data.is_object() {
            return Err(self.custom_text("c_health_no_config"));
        }
        self.health_config_errors.clear();
        self.health_config_error.clear();
        self.health_config_inputs.clear();
        self.health_config_bools.clear();
        self.health_config_secrets.clear();
        self.health_config_secret_dirty.clear();
        if let Some(obj) = data.as_object() {
            for key in crate::core::source_config::NUMERIC_CONFIG_KEYS {
                if let Some(v) = obj.get(*key).and_then(Value::as_f64) {
                    let shown = crate::core::source_config::ms_to_display(key, v);
                    self.health_config_inputs.insert(key.to_string(), Self::format_config_num(shown));
                }
            }
            for key in crate::core::source_config::BOOL_CONFIG_KEYS {
                if let Some(v) = obj.get(*key) {
                    let b = v.as_bool().unwrap_or_else(|| {
                        crate::core::source_config::bool_config_default(key).unwrap_or(false)
                    });
                    self.health_config_bools.insert(key.to_string(), Value::Bool(b));
                }
            }
            for key in crate::core::source_config::SECRET_CONFIG_KEYS {
                self.health_config_secrets.insert(key.to_string(), String::new());
            }
        }
        self.health_config_data = Some(data);
        self.health_config_open = true;
        Ok(())
    }

    pub fn format_config_num(n: f64) -> String {
        if !n.is_finite() {
            return "0".to_string();
        }
        if (n.fract()).abs() < 1e-9 {
            format!("{n:.0}")
        } else {
            let s = format!("{n}");
            s
        }
    }

    pub fn health_config_set_input(&mut self, key: &str, value: &str) {
        self.health_config_inputs.insert(key.to_string(), value.to_string());
        self.health_config_errors.remove(key);
    }

    pub fn health_config_set_preset(&mut self, key: &str, value: &str) {
        self.health_config_inputs.insert(key.to_string(), value.to_string());
    }

    pub fn health_config_restore_defaults(&mut self) {
        let Some(data) = self.health_config_data.as_ref().and_then(Value::as_object) else { return };
        for key in crate::core::source_config::NUMERIC_CONFIG_KEYS {
            if data.contains_key(*key) {
                if let Some(spec) = crate::core::source_config::numeric_config_spec(key) {
                    self.health_config_inputs
                        .insert((*key).to_string(), Self::format_config_num(spec.default));
                }
            }
        }
        for key in crate::core::source_config::BOOL_CONFIG_KEYS {
            if data.contains_key(*key) {
                if let Some(def) = crate::core::source_config::bool_config_default(key) {
                    self.health_config_bools.insert((*key).to_string(), Value::Bool(def));
                }
            }
        }
    }

    pub fn health_config_toggle_bool(&mut self, key: &str) {
        let cur = self
            .health_config_bools
            .get(key)
            .and_then(Value::as_bool)
            .unwrap_or(false);
        self.health_config_bools
            .insert(key.to_string(), Value::Bool(!cur));
    }

    pub fn health_config_set_secret(&mut self, key: &str, value: &str) {
        self.health_config_secrets.insert(key.to_string(), value.to_string());
        self.health_config_secret_dirty.insert(key.to_string());
        self.health_config_errors.remove(key);
    }

    pub fn health_config_clear_secret(&mut self, key: &str) {
        self.health_config_secrets.insert(key.to_string(), String::new());
        self.health_config_secret_dirty.insert(key.to_string());
    }

    /// 保存音源配置（对应原版 saveConfig：全量校验 → 只提交变化键 → config 写模式 → 合并本机保存）。
    pub fn save_health_config(&mut self) {
        self.health_config_error.clear();
        self.health_config_errors.clear();
        let Some(data) = self.health_config_data.clone() else {
            self.health_config_error = self.custom_text("c_health_save_failed");
            return;
        };
        let data_obj = data.as_object().cloned().unwrap_or_default();
        let secret_updates: BTreeMap<String, String> = self
            .health_config_secret_dirty
            .iter()
            .map(|k| {
                (
                    k.clone(),
                    self.health_config_secrets.get(k).cloned().unwrap_or_default(),
                )
            })
            .collect();
        let res = crate::core::source_config::build_config_updates(
            Some(&data_obj),
            &self.health_config_inputs,
            &self.health_config_bools,
            &secret_updates,
        );
        if !res.errors.is_empty() {
            let n = res.errors.len();
            self.health_config_errors = res.errors;
            self.health_config_error = self.custom_format("c_health_invalid_count", &[("count", n.to_string())]);
            return;
        }
        let updates = crate::core::source_config::pick_changed_updates(Some(&data_obj), &res.updates);
        if updates.is_empty() {
            self.health_config_open = false;
            self.health_probe_info = self.custom_text("c_health_no_changes");
            return;
        }
        let Some(source) = self.active_health_source() else {
            self.health_config_error = self.custom_text("c_health_save_failed");
            return;
        };
        let updates_value = Value::Object(updates.clone());
        if let Err(_err) = self.service_client.config(&source, Some(&updates_value)) {
            self.health_config_error = self.custom_text("c_health_save_failed");
            return;
        }
        let mut prev = self
            .data
            .storage
            .get_data::<Value>("lx_source_config")
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        for (k, v) in &updates {
            prev.insert(k.clone(), v.clone());
        }
        let _ = self
            .data
            .storage
            .save_data("lx_source_config", &Value::Object(prev));
        let n = updates.len();
        self.health_config_open = false;
        self.health_config_secret_dirty.clear();
        self.health_probe_info = self.custom_format("c_health_config_saved", &[("count", n.to_string())]);
        let _ = self.refresh_health_snapshot();
    }

    #[cfg(test)]
    pub fn health_config_error_text(code: &str) -> String {
        match code {
            "empty" => "不能为空".to_string(),
            "not-number" => "请输入数字".to_string(),
            "negative" => "不能为负数".to_string(),
            "zero-not-allowed" => "不能为 0".to_string(),
            "below-min" => "小于允许的最小值".to_string(),
            "above-max" => "超过允许的最大值".to_string(),
            "above-total-budget" => "不能超过竞速总预算".to_string(),
            "token-too-long" => "Token 过长".to_string(),
            "token-invalid" => "Token 格式不合法".to_string(),
            "not-in-source" => "该音源不支持此配置项".to_string(),
            "missing" => "缺少配置值".to_string(),
            "not-boolean" => "必须为布尔值".to_string(),
            other => other.to_string(),
        }
    }

    /// 按当前界面语言返回健康配置校验错误（B27 原版 `health_config_err_*` 键）。
    pub fn health_config_error_text_i18n(&self, code: &str) -> String {
        let key = match code {
            "empty" => "health_config_err_empty",
            "not-number" => "health_config_err_not_number",
            "negative" => "health_config_err_negative",
            "zero-not-allowed" => "health_config_err_zero",
            "below-min" => "health_config_err_below_min",
            "above-max" => "health_config_err_above_max",
            "above-total-budget" => "health_config_err_above_total_budget",
            "token-too-long" => "health_config_err_token_too_long",
            "token-invalid" => "health_config_err_token_invalid",
            "not-in-source" => "health_config_err_not_in_source",
            "missing" => "health_config_err_missing",
            "not-boolean" => "health_config_err_not_boolean",
            _ => return code.to_string(),
        };
        self.i18n_text(key)
    }

    /// 导出诊断证据包（对应原版 exportAndShareDiagnostics：脱敏证据包写入 logs 目录）。
    pub fn export_health_diagnostics(&mut self) -> Result<String, String> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let report_text = self.refresh_health_report();
        let report: serde_json::Value = serde_json::from_str(&self.health_report_json)
            .unwrap_or_else(|_| serde_json::json!({ "summary": report_text }));
        let events = self.online.health().read_recent_health_events(1000, now);
        let log_tail = self.online.health().read_diagnose_log_tail(100_000);
        let source_version = self
            .data
            .storage
            .get_data::<String>("active_source_version")
            .or_else(|| self.data.storage.get_data::<String>("imported_builtin_source_version"));
        let snapshot_opt = if self.health_snapshot.is_object() {
            Some(self.health_snapshot.clone())
        } else {
            None
        };
        let pkg = crate::core::health_diagnostics::build_evidence_package(
            &report,
            &events,
            snapshot_opt.as_ref(),
            None,
            if log_tail.is_empty() { None } else { Some(log_tail.as_str()) },
            Some(APP_VERSION),
            source_version.as_deref(),
        );
        let path = self
            .online
            .health()
            .export_diagnostics(&pkg, now)
            .ok_or_else(|| self.custom_text("c_diag_export_failed"))?;
        self.health_digest_status = self.custom_format("c_diag_exported", &[("path", path.clone())]);
        Ok(path)
    }

    fn zh_param_text(text: &str, params: Option<&serde_json::Map<String, Value>>) -> String {
        let mut out = text.to_string();
        if let Some(map) = params {
            for (k, v) in map {
                let val = match v {
                    Value::String(s) => s.clone(),
                    Value::Null => String::new(),
                    other => other.to_string(),
                };
                out = out.replace(&format!("{{{k}}}"), &val);
            }
        }
        out
    }

    fn localize_health_finding_zh(&self, finding: &Value) -> Value {
        let mut translate = |key: &str, params: Option<&serde_json::Map<String, Value>>| -> String {
            let raw = self.i18n_text(key);
            if raw.is_empty() {
                return key.to_string();
            }
            Self::zh_param_text(&raw, params)
        };
        crate::core::health_diagnostics::localize_health_finding(finding, &mut translate)
    }

    fn append_health_finding_lines(&self, lines: &mut Vec<String>, finding: &Value) {
        let f = self.localize_health_finding_zh(finding);
        let default_title = self.custom_text("c_health_abnormal");
        let title = f.get("title").and_then(Value::as_str).unwrap_or(&default_title);
        lines.push(format!("• {title}"));
        let detail = f.get("detail").and_then(Value::as_str).unwrap_or("");
        if !detail.is_empty() {
            lines.push(format!("  {detail}"));
        }
        let evidence = f.get("evidence").and_then(Value::as_str).unwrap_or("");
        if !evidence.is_empty() {
            lines.push(format!("  {evidence}"));
        }
        let suggestion = f.get("suggestion").and_then(Value::as_str).unwrap_or("");
        if !suggestion.is_empty() {
            lines.push(format!("  {}", self.custom_format("c_health_suggestion_inline", &[("text", suggestion.to_string())])));
        }
        if let Some(samples) = f.get("samples").and_then(Value::as_array) {
            for sample in samples {
                let ts = sample.get("ts").and_then(Value::as_i64).unwrap_or(0);
                let time = chrono::TimeZone::timestamp_millis_opt(&chrono::Local, ts)
                    .single()
                    .map(|t| t.format("%H:%M:%S").to_string())
                    .unwrap_or_else(|| "--:--:--".to_string());
                let source = sample.get("source").and_then(Value::as_str).unwrap_or("");
                let mut text = format!("  {time} · {source}");
                if let Some(code) = sample.get("code").and_then(Value::as_str).filter(|c| !c.is_empty()) {
                    text.push_str(&format!(" · {code}"));
                }
                if let Some(latency) = sample.get("latencyMs").and_then(Value::as_f64) {
                    text.push_str(&format!(" · {:.0}ms", latency));
                }
                if let Some(trace) = sample.get("traceId").and_then(Value::as_str).filter(|c| !c.is_empty()) {
                    text.push_str(&format!(" · {trace}"));
                }
                lines.push(text);
            }
        }
    }

    fn fill_health_diagnostics_view(&mut self, report: &Value) {
        let view = crate::core::health_diagnostics::build_health_diagnostics_view(report);
        self.health_diag_has = true;
        let stats = &view["stats"];
        let total = stats["total"].as_i64().unwrap_or(0);
        let ok = stats["ok"].as_i64().unwrap_or(0);
        let rate = stats["rateText"].as_str().unwrap_or("-");
        let finding_count = view["findingCount"].as_i64().unwrap_or(0);
        let cache_h24 = view["cacheHits"]["h24"].as_i64().unwrap_or(0);
        self.health_diag_collapsed = if total > 0 {
            let mut t = self.i18n_format(
                "health_diag_collapsed",
                &[
                    ("ok", ok.to_string()),
                    ("total", total.to_string()),
                    ("rateText", rate.to_string()),
                    ("findingCount", finding_count.to_string()),
                ],
            );
            if t.is_empty() {
                t = self.custom_format("c_health_diag_collapsed", &[("ok", ok.to_string()), ("total", total.to_string()), ("rate", rate.to_string()), ("finding_count", finding_count.to_string())]);
            }
            t
        } else if cache_h24 > 0 {
            self.i18n_format("health_diag_cache_collapsed", &[("n", cache_h24.to_string())])
        } else {
            let t = self.i18n_text("health_diag_none");
            if t.is_empty() { self.custom_text("c_health_diag_none") } else { t }
        };
        let coverage = &view["coverage"];
        let full = coverage["full"].as_bool().unwrap_or(false);
        let span = coverage["span"].as_str().unwrap_or("-");
        let mut cov_text = if full {
            let t = self.i18n_text("health_diag_coverage_full");
            if t.is_empty() { self.custom_text("c_health_diag_coverage_full") } else { t }
        } else {
            let t = self.i18n_format("health_diag_coverage_short", &[("span", span.to_string())]);
            if t.is_empty() { self.custom_format("c_health_diag_coverage_short", &[("span", span.to_string())]) } else { t }
        };
        if coverage["truncated"].as_bool().unwrap_or(false) {
            let t = self.i18n_text("health_diag_truncated");
            cov_text.push_str(" · ");
            let truncated_text = if t.is_empty() { self.custom_text("c_health_diag_truncated") } else { t };
            cov_text.push_str(&truncated_text);
        }
        self.health_diag_coverage_full = full;
        self.health_diag_coverage = cov_text;
        let mut lines: Vec<String> = Vec::new();
        let failed = stats["failed"].as_i64().unwrap_or(0);
        lines.push(self.custom_format("c_health_diag_chain_line", &[
            ("total", total.to_string()),
            ("ok", ok.to_string()),
            ("failed", failed.to_string()),
            ("rate", rate.to_string()),
        ]));
        let h1 = &view["h1"];
        if h1["empty"].as_bool().unwrap_or(true) {
            let t = self.i18n_text("health_diag_h1_none");
            lines.push(if t.is_empty() { self.custom_text("c_health_diag_h1_none") } else { t });
        } else {
            let t = self.i18n_format(
                "health_diag_h1",
                &[
                    ("n", h1["total"].as_i64().unwrap_or(0).to_string()),
                    ("ok", h1["ok"].as_i64().unwrap_or(0).to_string()),
                ],
            );
            lines.push(if t.is_empty() {
                self.custom_format("c_health_diag_h1", &[("n", h1["total"].as_i64().unwrap_or(0).to_string()), ("ok", h1["ok"].as_i64().unwrap_or(0).to_string())])
            } else { t });
        }
        for (block_key, label_key, custom_key) in [
            ("chain", "health_diag_chain", "c_health_diag_chain"),
            ("play", "health_diag_play", "c_health_diag_play"),
            ("playback", "health_diag_playback", "c_health_diag_playback"),
            ("probe", "health_diag_probe", "c_health_diag_probe"),
            ("preload", "health_diag_preload", "c_health_diag_preload"),
        ] {
            let b = &view["blocks"][block_key]["h24"];
            let label = {
                let t = self.i18n_text(label_key);
                if t.is_empty() { self.custom_text(custom_key) } else { t }
            };
            let t = self.i18n_format(
                "health_diag_block",
                &[
                    ("label", label.clone()),
                    ("total", b["total"].as_i64().unwrap_or(0).to_string()),
                    ("ok", b["ok"].as_i64().unwrap_or(0).to_string()),
                    ("rate", b["rateText"].as_str().unwrap_or("-").to_string()),
                ],
            );
            lines.push(if t.is_empty() {
                self.custom_format("c_health_diag_block", &[("label", label), ("total", b["total"].as_i64().unwrap_or(0).to_string()), ("ok", b["ok"].as_i64().unwrap_or(0).to_string()), ("rate", b["rateText"].as_str().unwrap_or("-").to_string())])
            } else { t });
        }
        let cache_t = self.i18n_format("health_diag_cache_hits", &[("n", cache_h24.to_string())]);
        lines.push(if cache_t.is_empty() { self.custom_format("c_health_diag_cache_hits", &[("n", cache_h24.to_string())]) } else { cache_t });
        let unweighted = view["weighting"]["unweightedSuccesses"].as_i64().unwrap_or(0);
        lines.push(if view["weighting"]["hasUnweighted"].as_bool().unwrap_or(false) {
            let t = self.i18n_format("health_diag_unweighted", &[("n", unweighted.to_string())]);
            if t.is_empty() { self.custom_format("c_health_diag_unweighted", &[("n", unweighted.to_string())]) } else { t }
        } else {
            let t = self.i18n_text("health_diag_weighted");
            if t.is_empty() { self.custom_text("c_health_diag_weighted") } else { t }
        });
        let codes = view["codes"].as_array().cloned().unwrap_or_default();
        let others = view["others"].as_array().cloned().unwrap_or_default();
        if full && !codes.is_empty() {
            let title = self.i18n_text("health_diag_codes");
            lines.push(String::new());
            lines.push(if title.is_empty() { self.custom_text("c_health_diag_codes") } else { title });
            for f in &codes {
                self.append_health_finding_lines(&mut lines, f);
            }
        }
        if !full && !(codes.is_empty() && others.is_empty()) {
            let t = self.i18n_text("health_diag_conclusions_disabled");
            lines.push(if t.is_empty() { self.custom_text("c_health_diag_conclusions_disabled") } else { t });
        }
        if full && !others.is_empty() {
            let title = self.i18n_text("health_diag_other");
            lines.push(String::new());
            lines.push(if title.is_empty() { self.custom_text("c_health_diag_other") } else { title });
            for f in &others {
                self.append_health_finding_lines(&mut lines, f);
            }
        }
        if view["empty"].as_bool().unwrap_or(false) {
            let t = self.i18n_text("health_diag_none");
            lines.push(if t.is_empty() { self.custom_text("c_health_diag_none") } else { t });
        }
        self.health_diag_detail = lines.join("\n");
        // 趋势预警单一来源：直接展示本地诊断报告里的 trend_decline finding。
        let decline_titles: Vec<String> = report
            .get("findings")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter(|f| f.get("id").and_then(Value::as_str) == Some("trend_decline"))
                    .map(|f| {
                        let loc = self.localize_health_finding_zh(f);
                        loc.get("title").and_then(Value::as_str).unwrap_or("").to_string()
                    })
                    .filter(|t| !t.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        if decline_titles.is_empty() {
            self.health_banner_decline.clear();
        } else {
            let prefix = self.i18n_text("health_declining");
            let prefix = if prefix.is_empty() { self.custom_text("c_health_trend_prefix") } else { prefix };
            let hint = self.i18n_text("health_decline_hint");
            let hint = if hint.is_empty() { self.custom_text("c_health_trend_hint") } else { hint };
            self.health_banner_decline = format!("{prefix} {}\n{hint}", decline_titles.join("、"));
        }
        let _ = report;
    }

    /// 构建对应原版 Health 页的诊断报告文本与 JSON（供页面展示/复制）。
    pub fn refresh_health_report(&mut self) -> String {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let events = self.online.health().read_recent_health_events(1000, now);
        let snapshot = if self.health_snapshot.is_object() {
            Some(&self.health_snapshot)
        } else {
            None
        };
        let report = crate::core::health_diagnostics::build_health_report(
            &events,
            snapshot,
            None,
            now as f64,
            false,
        );
        self.health_report_json = report.to_string();
        self.fill_health_diagnostics_view(&report);
        let windows = &report["windows"];
        let h24 = &windows["h24"];
        let h1 = &windows["h1"];
        let rate = h24["successRate"].as_f64().map(|r| format!("{:.0}%", r * 100.0)).unwrap_or_else(|| "-".into());
        let mut lines = Vec::new();
        lines.push(self.custom_format("c_health_diag_ts", &[("ts", now.to_string())]));
        let no_summary = self.custom_text("c_health_no_summary");
        lines.push(report["summary"].as_str().unwrap_or(&no_summary).to_string());
        lines.push(String::new());
        lines.push(self.custom_format(
            "c_health_report_24h",
            &[
                ("total", h24["total"].as_i64().unwrap_or(0).to_string()),
                ("ok", h24["ok"].as_i64().unwrap_or(0).to_string()),
                ("failed", h24["failed"].as_i64().unwrap_or(0).to_string()),
                ("rate", rate),
                ("h1", h1["total"].as_i64().unwrap_or(0).to_string()),
            ],
        ));
        let cov = &report["coverage"];
        lines.push(self.custom_format(
            "c_health_report_samples",
            &[
                ("count", cov["eventCount"].as_i64().unwrap_or(0).to_string()),
                ("span", crate::core::health_diagnostics::span_text(cov["coveredMs"].as_f64().unwrap_or(0.0))),
                ("tail", if cov["truncated"].as_bool().unwrap_or(false) { self.custom_text("c_health_log_truncated") } else { self.custom_text("c_health_log_complete") }),
            ],
        ));
        let findings = report["findings"].as_array().cloned().unwrap_or_default();
        lines.push(String::new());
        if findings.is_empty() {
            lines.push(self.custom_text("c_health_no_anomaly"));
        } else {
            lines.push(self.custom_format("c_health_anomaly_count", &[("count", findings.len().to_string())]));
            let abnormal = self.custom_text("c_health_abnormal");
            for (i, f) in findings.iter().enumerate() {
                let level = match f["level"].as_str().unwrap_or("") {
                    "error" | "high" | "critical" => self.custom_text("c_health_level_error"),
                    "warn" | "warning" | "medium" => self.custom_text("c_health_level_warn"),
                    _ => self.custom_text("c_health_level_info"),
                };
                lines.push(format!(
                    "{}. [{}] {}",
                    i + 1,
                    level,
                    f["title"].as_str().unwrap_or(&abnormal)
                ));
                let detail = f["detail"].as_str().unwrap_or("");
                if !detail.is_empty() {
                    lines.push(format!("   {}", detail));
                }
                let evidence = f["evidence"].as_str().unwrap_or("");
                if !evidence.is_empty() {
                    lines.push(self.custom_format("c_health_evidence_line", &[("text", evidence.to_string())]));
                }
                let suggestion = f["suggestion"].as_str().unwrap_or("");
                if !suggestion.is_empty() {
                    lines.push(self.custom_format("c_health_suggestion_line", &[("text", suggestion.to_string())]));
                }
            }
        }
        let recs = report["recommendations"].as_array().cloned().unwrap_or_default();
        if !recs.is_empty() {
            lines.push(String::new());
            lines.push(self.custom_text("c_health_recommendations"));
            for r in recs {
                if let Some(text) = r.as_str() {
                    lines.push(format!("- {text}"));
                }
            }
        }
        lines.push(String::new());
        let state_text = if self.source_status { self.custom_text("c_source_state_normal") } else { self.custom_text("c_source_state_initing") };
        let version = if self.source_version.is_empty() { "-".to_string() } else { self.source_version.clone() };
        lines.push(format!(
            "{}\n{}",
            self.custom_text("c_health_snapshot_header"),
            self.custom_format("c_source_summary_fmt", &[
                ("state", state_text),
                ("platforms", self.source_apis.to_string()),
                ("version", version),
                ("message", self.source_message.clone()),
            ]),
        ));
        lines.join("\n")
    }

    pub fn load_health_lines(&mut self) {
        let now = chrono::Utc::now().timestamp_millis();
        let events = self.online.health().read_recent_health_events(12, now);
        let mut lines = Vec::new();
        let state_text = if self.source_status { self.custom_text("c_source_state_normal") } else { self.custom_text("c_source_state_not_initing") };
        let version = if self.source_version.is_empty() { "-".to_string() } else { self.source_version.clone() };
        lines.push(self.custom_format("c_health_source_platform_line", &[
            ("state", state_text),
            ("platforms", self.source_apis.to_string()),
            ("version", version),
        ]));
        if !self.source_message.is_empty() && self.source_message != "initing" {
            lines.push(self.custom_format("c_health_status_message", &[("message", self.source_message.clone())]));
        }
        if events.is_empty() {
            lines.push(self.custom_text("c_health_no_logs"));
        } else {
            for event in events.iter().rev().take(10) {
                let kind = event.get("type").and_then(Value::as_str).unwrap_or("");
                let source = event.get("source").and_then(Value::as_str).unwrap_or("");
                let ok = event.get("ok").and_then(Value::as_bool);
                let quality = event.get("quality").and_then(Value::as_str).unwrap_or("");
                let msg = event.get("message").and_then(Value::as_str).unwrap_or("");
                lines.push(format!(
                    "[{}] {} {} {} {}",
                    kind,
                    source,
                    ok.map(|b| if b { self.custom_text("c_health_event_success") } else { self.custom_text("c_health_event_failure") }).unwrap_or_default(),
                    quality,
                    msg
                ).trim().to_string());
            }
        }
        self.health_lines = lines;
    }

    pub fn downloads_snapshot(&self) -> Vec<Value> {
        self.data.get_download_list()
    }

    /// 启动恢复下载列表（对应 B27 `initDownloadList`）：清洗列表、清理旧 attempt 临时文件、
    /// 按 `.part` 恢复断点进度并把遗留 `run` 按 `download.autoStartOnLaunch` 转为 waiting/pause。
    /// 返回需要由启动流程派发的 waiting 任务（仅已激活授权且开启自动继续时）。
    pub fn restore_downloads_on_launch(&mut self) -> Vec<(Value, String)> {
        let raw = self.data.get_download_list();
        if raw.is_empty() {
            return Vec::new();
        }
        let auto_setting = self.setting.get("download.autoStartOnLaunch").cloned();
        let i18n = self.current_i18n();
        let outcome = crate::core::download_manager::restore_download_list(
            Some(raw),
            auto_setting.as_ref(),
            &i18n,
            |path| std::fs::metadata(path).ok().map(|m| m.len()),
            |path| {
                let _ = std::fs::remove_file(path);
            },
        );
        if let Some(list) = outcome.list {
            if outcome.changed {
                let _ = self.data.save_download_list(&list);
            }
            if outcome.auto_start {
                let (_device, _status, activated, _revoked) = self.license_summary();
                if activated {
                    return self.waiting_downloads_to_start();
                }
            }
        }
        Vec::new()
    }

    /// 当前列表中可启动的 waiting 下载任务（排除已完成、已有在途尝试、等待重试定时器的任务）。
    pub fn waiting_downloads_to_start(&self) -> Vec<(Value, String)> {
        let default_quality = self
            .setting
            .get("player.playQuality")
            .and_then(Value::as_str)
            .unwrap_or("flac")
            .to_string();
        self.downloads_snapshot()
            .into_iter()
            .filter(|task| {
                !task.get("isComplate").map(js_truthy).unwrap_or(false)
                    && task.get("status").and_then(Value::as_str) == Some("waiting")
            })
            .filter_map(|task| {
                let id = task.get("id").map(|v| js_string(Some(v))).unwrap_or_default();
                if self.download_active_attempts.contains_key(&id) {
                    return None;
                }
                if self
                    .download_retry_due
                    .iter()
                    .any(|(_, music, ..)| music.get("id").map(|v| js_string(Some(v))) == Some(id.clone()))
                {
                    return None;
                }
                let music = task.pointer("/metadata/musicInfo")?.clone();
                let quality = task
                    .pointer("/metadata/quality")
                    .and_then(Value::as_str)
                    .filter(|q| !q.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| default_quality.clone());
                Some((music, quality))
            })
            .collect()
    }

    /// 对应下载错误分类：仅网络类失败允许自动重试（HTTP 5xx/408/429 与请求/读取数据错误）。
    pub fn is_network_download_error(err: &str) -> bool {
        if err.contains("网络请求失败") || err.contains("读取下载数据失败") || err.contains("连接") || err.contains("超时") {
            return true;
        }
        err.contains("HTTP 5")
            || err.contains("HTTP 408")
            || err.contains("HTTP 429")
    }

    pub fn download_retry_delay_ms(retry_count: u32) -> u64 {
        match retry_count {
            0 => 1_000,
            1 => 3_000,
            _ => 9_000,
        }
    }

    /// 仅 WiFi 下载拦截：非 WiFi 时置暂停并写原版 statusKey/statusText。
    pub fn mark_download_wifi_paused(&mut self, music: &Value) -> bool {
        let task_id = music
            .get("id")
            .map(|v| js_string(Some(v)))
            .unwrap_or_else(|| "unknown".to_string());
        let paused_text = self.i18n_text("dl_status_wifi_paused");
        let updated = self.download_update_task(&task_id, |t| {
            if let Some(obj) = t.as_object_mut() {
                obj.insert("status".into(), json!("pause"));
                obj.insert("statusKey".into(), json!("dl_status_wifi_paused"));
                obj.insert("statusText".into(), Value::String(paused_text.clone()));
                obj.insert("speed".into(), json!(""));
            }
        });
        if updated {
            self.status_text = self.i18n_text("dl_status_wifi_paused");
        }
        updated
    }

    fn download_task_id_from_music(music: &Value) -> String {
        music
            .get("id")
            .map(|v| js_string(Some(v)))
            .unwrap_or_else(|| "unknown".to_string())
    }

    /// 开始一次下载尝试：waiting/retrying → run，清空旧错误与速度；返回本次尝试代次与取消令牌。
    pub fn begin_download_attempt(&mut self, music: &Value) -> (u64, Arc<AtomicBool>) {
        let task_id = Self::download_task_id_from_music(music);
        if let Some((_, old)) = self.download_attempt_cancels.remove(&task_id) {
            old.store(true, Ordering::SeqCst);
        }
        self.download_attempt_seq = self.download_attempt_seq.saturating_add(1);
        let attempt_id = self.download_attempt_seq;
        let cancel = Arc::new(AtomicBool::new(false));
        self.download_attempt_cancels
            .insert(task_id.clone(), (attempt_id, cancel.clone()));
        self.download_active_attempts.insert(task_id.clone(), attempt_id);
        let fetching_text = self.i18n_text("dl_status_fetching");
        let updated = self.download_update_task(&task_id, |t| {
            if t.get("isComplate").map(js_truthy).unwrap_or(false) {
                return;
            }
            if let Some(obj) = t.as_object_mut() {
                obj.insert("status".into(), json!("run"));
                obj.insert("statusKey".into(), json!("dl_status_fetching"));
                obj.insert("statusText".into(), Value::String(fetching_text.clone()));
                obj.insert("error".into(), json!(""));
                obj.insert("speed".into(), json!(""));
            }
        });
        if !updated {
            self.download_active_attempts.remove(&task_id);
            self.download_attempt_cancels.remove(&task_id);
        }
        (attempt_id, cancel)
    }

    /// 当前任务是否仍处于指定尝试代次（用于丢弃暂停/删除/重试后迟到的进度与结果）。
    pub fn download_attempt_matches(&self, music: &Value, attempt_id: u64) -> bool {
        let task_id = Self::download_task_id_from_music(music);
        self.download_active_attempts.get(&task_id).copied() == Some(attempt_id)
    }

    /// 结束指定代次（结果已应用或自动重试已排期），清理活动标记与取消令牌。
    pub fn finish_download_attempt(&mut self, music: &Value, attempt_id: u64) {
        let task_id = Self::download_task_id_from_music(music);
        if self.download_active_attempts.get(&task_id).copied() == Some(attempt_id) {
            self.download_active_attempts.remove(&task_id);
        }
        let remove_token = self
            .download_attempt_cancels
            .get(&task_id)
            .map(|(seq, _)| *seq == attempt_id)
            .unwrap_or(false);
        if remove_token {
            self.download_attempt_cancels.remove(&task_id);
        }
    }

    /// 立即取消任务在途尝试：置位取消令牌并移除活动代次，后续进度/结果都会被忽略。
    pub fn cancel_download_attempt(&mut self, task_id: &str) -> bool {
        let removed = self.download_active_attempts.remove(task_id).is_some();
        if let Some((_, flag)) = self.download_attempt_cancels.remove(task_id) {
            flag.store(true, Ordering::SeqCst);
            return true;
        }
        removed
    }

    /// 失败结果先走自动重试：网络类错误且开启 autoRetry 且 retryCount < 3 时置 waiting 并排入延迟队列，
    /// 返回 true 表示已排重试、调用方不应写最终失败状态。
    pub fn maybe_schedule_download_retry(&mut self, music: &Value, quality: &str, err: &str) -> bool {
        let auto_retry = self.setting.get("download.autoRetry").map(js_truthy).unwrap_or(true);
        if !auto_retry || !Self::is_network_download_error(err) {
            return false;
        }
        let task_id = music
            .get("id")
            .map(|v| js_string(Some(v)))
            .unwrap_or_else(|| "unknown".to_string());
        let old_count = self
            .downloads_snapshot()
            .iter()
            .find(|t| t.get("id").and_then(Value::as_str) == Some(task_id.as_str()))
            .and_then(|t| t.get("retryCount").and_then(Value::as_u64))
            .unwrap_or(0) as u32;
        if old_count >= 3 {
            return false;
        }
        let next = old_count + 1;
        let retry_text = self.i18n_format(
            "dl_status_retrying",
            &[("num", next.to_string()), ("max", "3".to_string())],
        );
        let updated = self.download_update_task(&task_id, |t| {
            if t.get("isComplate").map(js_truthy).unwrap_or(false) {
                return;
            }
            if let Some(obj) = t.as_object_mut() {
                obj.insert("retryCount".into(), json!(next));
                obj.insert("status".into(), json!("waiting"));
                obj.insert("statusKey".into(), json!("dl_status_retrying"));
                obj.insert("statusText".into(), Value::String(retry_text.clone()));
                obj.insert("error".into(), json!(err));
                obj.insert("speed".into(), json!(""));
                if let Some(meta) = obj.get_mut("metadata").and_then(Value::as_object_mut) {
                    meta.insert("quality".into(), json!(quality));
                }
            }
        });
        if !updated {
            return false;
        }
        let delay = Self::download_retry_delay_ms(old_count);
        self.download_retry_due
            .push((std::time::Instant::now() + std::time::Duration::from_millis(delay), music.clone(), quality.to_string(), next));
        true
    }

    /// 取出到期的自动重试任务，并跳过已暂停/删除/已完成/代次不符的过期项。
    pub fn take_due_download_retries(&mut self) -> Vec<(Value, String)> {
        let now = std::time::Instant::now();
        let due: Vec<_> = self
            .download_retry_due
            .iter()
            .filter(|(at, ..)| *at <= now)
            .cloned()
            .collect();
        self.download_retry_due.retain(|(at, ..)| *at > now);
        let list = self.downloads_snapshot();
        let mut out = Vec::new();
        for (_, music, quality, retry_count) in due {
            let task_id = music
                .get("id")
                .map(|v| js_string(Some(v)))
                .unwrap_or_else(|| "unknown".to_string());
            let Some(task) = list
                .iter()
                .find(|t| t.get("id").and_then(Value::as_str) == Some(task_id.as_str()))
            else {
                continue;
            };
            if task.get("isComplate").map(js_truthy).unwrap_or(false) {
                continue;
            }
            if task.get("status").and_then(Value::as_str) != Some("waiting") {
                continue;
            }
            if task.get("retryCount").and_then(Value::as_u64).unwrap_or(0) as u32 != retry_count {
                continue;
            }
            out.push((music, quality));
        }
        out
    }

    fn purge_download_retry(&mut self, task_id: &str) {
        self.download_retry_due.retain(|(_, music, ..)| {
            music.get("id").map(|v| js_string(Some(v))).as_deref() != Some(task_id)
        });
    }

    /// 下载流式进度（对应 DownloadManager 运行中更新 progress/downloaded/total/speed）。
    pub fn record_download_progress(
        &mut self,
        music: &Value,
        quality: &str,
        attempt_id: u64,
        downloaded: f64,
        total: f64,
        speed: &str,
    ) {
        if !self.download_attempt_matches(music, attempt_id) {
            return;
        }
        let task_id = music
            .get("id")
            .map(|v| js_string(Some(v)))
            .unwrap_or_else(|| "unknown".to_string());
        let mut list = self.data.get_download_list();
        let Some(slot) = list
            .iter_mut()
            .find(|t| t.get("id").and_then(Value::as_str) == Some(task_id.as_str()))
        else {
            return;
        };
        if slot.get("isComplate").map(crate::utils::js::js_truthy).unwrap_or(false) {
            return;
        }
        let progress = if total > 0.0 {
            (downloaded / total * 100.0).clamp(0.0, 100.0)
        } else {
            0.0
        };
        if let Some(obj) = slot.as_object_mut() {
            obj.insert("status".into(), json!("run"));
            obj.insert("statusText".into(), Value::String(self.i18n_text("dl_status_running")));
            obj.insert("statusKey".into(), json!("dl_status_running"));
            obj.insert("downloaded".into(), json!(downloaded));
            obj.insert("total".into(), json!(total));
            obj.insert("progress".into(), json!(progress));
            obj.insert("speed".into(), json!(speed));
            if let Some(meta) = obj.get_mut("metadata").and_then(Value::as_object_mut) {
                if !quality.is_empty() {
                    meta.insert("quality".into(), json!(quality));
                }
            }
        }
        let _ = self.data.save_download_list(&list);
    }

    pub fn record_download_result(
        &mut self,
        music: &Value,
        quality: &str,
        attempt_id: u64,
        result: &Result<String, String>,
    ) {
        if !self.download_attempt_matches(music, attempt_id) {
            return;
        }
        let task_id = Self::download_task_id_from_music(music);
        let mut list = self.data.get_download_list();
        let name = row_title(music);
        let existing = list
            .iter()
            .find(|t| t.get("id").and_then(Value::as_str) == Some(task_id.as_str()))
            .cloned();
        let old_meta = existing
            .as_ref()
            .and_then(|t| t.get("metadata"))
            .cloned()
            .unwrap_or(Value::Null);
        let fallback_quality = old_meta
            .get("quality")
            .and_then(Value::as_str)
            .filter(|q| !q.is_empty())
            .or_else(|| self.setting.get("player.playQuality").and_then(Value::as_str))
            .unwrap_or("128k");
        let final_quality = if quality.is_empty() { fallback_quality } else { quality };
        let ext = old_meta
            .get("ext")
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
            .unwrap_or("mp3");
        let mut meta = old_meta.as_object().cloned().unwrap_or_default();
        meta.insert("musicInfo".to_string(), clean_music_info(music));
        meta.insert("quality".to_string(), json!(final_quality));
        meta.insert("ext".to_string(), json!(ext));
        let completed_text = self.i18n_text("dl_status_completed");
        let error_text = self.i18n_text("dl_status_error");
        let mut task = match existing {
            Some(Value::Object(obj)) => obj,
            _ => {
                let mut obj = serde_json::Map::new();
                obj.insert("id".to_string(), json!(task_id));
                obj.insert("downloaded".to_string(), json!(0));
                obj.insert("total".to_string(), json!(0));
                obj
            }
        };
        match result {
            Ok(path) => {
                let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                let file_name = std::path::Path::new(path)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("{name} - {}", row_artist(music)));
                meta.insert("fileName".to_string(), json!(file_name));
                meta.insert("filePath".to_string(), json!(path));
                task.insert("isComplate".to_string(), json!(true));
                task.insert("status".to_string(), json!("completed"));
                task.insert("statusText".to_string(), Value::String(completed_text.clone()));
                task.insert("statusKey".to_string(), json!("dl_status_completed"));
                task.remove("error");
                task.insert("progress".to_string(), json!(100));
                task.insert("retryCount".to_string(), json!(0));
                task.insert("downloaded".to_string(), json!(size));
                task.insert("total".to_string(), json!(size));
                task.insert("speed".to_string(), json!(""));
                task.insert("metadata".to_string(), Value::Object(meta));
                let vals = serde_json::Map::from_iter([("name".to_string(), Value::String(name.clone()))]);
            self.status_text = self.i18n_text_with("dl_toast_downloaded", &vals);
            }
            Err(err) => {
                meta.insert("filePath".to_string(), json!(""));
                task.insert("isComplate".to_string(), json!(false));
                task.insert("status".to_string(), json!("error"));
                task.insert("statusText".to_string(), Value::String(error_text.clone()));
                task.insert("statusKey".to_string(), json!("dl_status_error"));
                task.insert("error".to_string(), json!(err));
                task.insert("speed".to_string(), json!(""));
                task.insert("statusText".to_string(), Value::String(error_text.clone()));
                task.insert("metadata".to_string(), Value::Object(meta));
                self.status_text = self.custom_text("c_download_failed_message").replace("{error}", &err);
            }
        }
        let task = Value::Object(task);
        if let Some(slot) = list
            .iter_mut()
            .find(|t| t.get("id").and_then(Value::as_str) == Some(task_id.as_str()))
        {
            *slot = task;
        } else {
            list.push(task);
        }
        let _ = self.data.save_download_list(&list);
        self.finish_download_attempt(music, attempt_id);
    }
}

pub fn clean_music_info(music: &Value) -> Value {
    let mut cloned = music.clone();
    if let Some(obj) = cloned.as_object_mut() {
        obj.remove("url");
        obj.remove("playUrl");
        obj.remove("isPlaying");
    }
    cloned
}

pub fn interval_to_ms(value: Option<&Value>) -> i64 {
    match value {
        Some(Value::Number(n)) => {
            let v = n.as_f64().unwrap_or(0.0);
            if v > 10_000.0 {
                v as i64
            } else {
                (v * 1000.0).round() as i64
            }
        }
        Some(Value::String(s)) => {
            let mut total = 0f64;
            let mut unit = 1f64;
            for part in s.split(':').rev() {
                let n = part.trim().parse::<f64>().unwrap_or(0.0);
                total += n * unit;
                unit *= 60.0;
            }
            (total * 1000.0).round() as i64
        }
        _ => 0,
    }
}

/// 解析 LRC 与翻译歌词为按时间排序的行；`tlrc` 按毫秒就近 80ms 匹配。
pub fn parse_lrc(lrc: &str, tlrc: &str, rlrc: &str) -> Vec<LyricLine> {
    fn parse_one(text: &str) -> Vec<(f64, String)> {
        let mut out = Vec::new();
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() {
                continue;
            }
            let mut rest = line;
            let mut times: Vec<f64> = Vec::new();
            while rest.starts_with('[') {
                let Some(end) = rest.find(']') else { break };
                let label = &rest[1..end];
                if let Some(t) = parse_time_label(label) {
                    times.push(t);
                    rest = rest[end + 1..].trim_start();
                } else {
                    break;
                }
            }
            if times.is_empty() {
                continue;
            }
            let body = rest.trim().to_string();
            if body.is_empty() {
                continue;
            }
            for t in times {
                out.push((t, body.clone()));
            }
        }
        out.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        out
    }
    fn parse_time_label(label: &str) -> Option<f64> {
        let mut parts = label.split(':');
        let minutes: f64 = parts.next()?.trim().parse().ok()?;
        let seconds: f64 = parts.next()?.trim().parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some(minutes * 60_000.0 + seconds * 1000.0)
    }
    let base = parse_one(lrc);
    let trans = parse_one(tlrc);
    let roma = parse_one(rlrc);
    let mut lookup: BTreeMap<i64, String> = BTreeMap::new();
    for (t, s) in trans {
        lookup.entry(t.round() as i64).or_insert(s);
    }
    let mut roma_lookup: BTreeMap<i64, String> = BTreeMap::new();
    for (t, s) in roma {
        roma_lookup.entry(t.round() as i64).or_insert(s);
    }
    base.into_iter()
        .map(|(t, text)| {
            let key = t.round() as i64;
            let mut translation = String::new();
            for delta in [0i64, -80, 80, -40, 40, -160, 160] {
                if let Some(found) = lookup.get(&(key + delta)) {
                    translation = found.clone();
                    break;
                }
            }
            let mut roma_text = String::new();
            for delta in [0i64, -80, 80, -40, 40, -160, 160] {
                if let Some(found) = roma_lookup.get(&(key + delta)) {
                    roma_text = found.clone();
                    break;
                }
            }
            LyricLine {
                time_ms: t,
                text,
                translation,
                roma: roma_text,
            }
        })
        .collect()
}

/// 供 UI 把歌单搜索结果/歌曲信息归一化为用于列表显示的字段。
pub fn row_title(music: &Value) -> String {
    music
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("未知歌曲")
        .to_string()
}

pub fn row_artist(music: &Value) -> String {
    match music.get("singer") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("/"),
        _ => "未知歌手".to_string(),
    }
}

pub fn row_duration(music: &Value) -> String {
    let ms = interval_to_ms(music.get("interval"));
    if ms <= 0 {
        return "--:--".to_string();
    }
    let sec = ms / 1000;
    format!("{:02}:{:02}", sec / 60, sec % 60)
}

pub fn row_source(music: &Value) -> String {
    music
        .get("source")
        .and_then(Value::as_str)
        .map(|s| match s {
            "kw" => "酷我",
            "kg" => "酷狗",
            "tx" => "QQ",
            "wy" => "网易",
            "mg" => "咪咕",
            "au" => "Audius",
            "local" => "本地",
            _ => s,
        })
        .unwrap_or("")
        .to_string()
}

// ===== 第一步页面与交互收口：下载任务管理 / 日志分类 / 音源管理 / 离线授权 =====

fn download_str<'a>(task: &'a Value, key: &str) -> &'a str {
    task.get(key).and_then(Value::as_str).unwrap_or("")
}

fn download_is_completed(task: &Value) -> bool {
    task.get("isComplate").map(crate::utils::js::js_truthy).unwrap_or(false)
}

fn download_meta_music(task: &Value) -> Option<Value> {
    task.get("metadata").and_then(|m| m.get("musicInfo")).cloned()
}

fn download_meta_path(task: &Value, key: &str) -> String {
    task.get("metadata")
        .and_then(|m| m.get(key))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

impl AppController {
fn download_update_task<F>(&mut self, id: &str, mut f: F) -> bool
where
    F: FnMut(&mut Value),
{
    let mut list = self.downloads_snapshot();
    let Some(task) = list.iter_mut().find(|t| download_str(t, "id") == id) else {
        return false;
    };
    f(task);
    let _ = self.data.save_download_list(&list);
    true
}

/// 已完成下载任务的文件动作定位（对应 downloadUiActions checkDownloadedFile）：
/// 成功返回 (filePath, 曲名)，失败返回原版提示文案（文件不存在/文件已被删除）。
/// 对应 downloadUiActions.playDownload：返回已完成且文件仍存在的下载任务完整对象。
pub fn download_task_for_play(&mut self, id: &str) -> Result<Value, String> {
    let task = self
        .downloads_snapshot()
        .into_iter()
        .find(|t| t.get("id").and_then(Value::as_str) == Some(id));
    let not_found = self.i18n_text("toast_file_not_exist");
    let Some(task) = task else {
        return Err(not_found);
    };
    if !task.get("isComplate").map(js_truthy).unwrap_or(false) {
        return Err(not_found);
    }
    let path = task.pointer("/metadata/filePath").and_then(Value::as_str).unwrap_or("");
    if path.is_empty() {
        return Err(not_found);
    }
    if !std::path::Path::new(path).exists() {
        return Err(self.i18n_text("toast_file_deleted"));
    }
    Ok(task)
}

pub fn download_completed_file_for_action(&mut self, id: &str) -> Result<(String, String), String> {
    let task = self
        .downloads_snapshot()
        .into_iter()
        .find(|t| t.get("id").and_then(Value::as_str) == Some(id));
    let not_found = self.i18n_text("toast_file_not_exist");
    let Some(task) = task else {
        return Err(not_found);
    };
    if !task.get("isComplate").map(js_truthy).unwrap_or(false) {
        return Err(not_found);
    }
    let path = task
        .pointer("/metadata/filePath")
        .and_then(Value::as_str)
        .filter(|p| !p.is_empty())
        .map(str::to_string);
    let Some(path) = path else {
        return Err(not_found);
    };
    if !std::path::Path::new(&path).exists() {
        return Err(self.i18n_text("toast_file_deleted"));
    }
    let name = task
        .pointer("/metadata/musicInfo/name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    Ok((path, name))
}

/// 删除下载任务：对应原版 `removeDownload`，清理 `.part` 残件，已完成任务同时删除文件。
pub fn download_remove_task(&mut self, id: &str) -> bool {
    self.purge_download_retry(id);
    let list = self.downloads_snapshot();
    let Some(task) = list.iter().find(|t| download_str(t, "id") == id) else {
        return false;
    };
    let file_path = download_meta_path(task, "filePath");
    let part_path = download_meta_path(task, "partPath");
    let mut paths = std::collections::BTreeSet::new();
    if !part_path.is_empty() {
        paths.insert(part_path);
    }
    if !file_path.is_empty() {
        paths.insert(format!("{file_path}.part"));
        paths.insert(format!("{file_path}.lxpart"));
    }
    for p in paths {
        let _ = std::fs::remove_file(p);
    }
    if download_is_completed(task) && !file_path.is_empty() {
        let _ = std::fs::remove_file(&file_path);
    }
    self.cancel_download_attempt(id);
    let next: Vec<Value> = list
        .into_iter()
        .filter(|t| download_str(t, "id") != id)
        .collect();
    let _ = self.data.save_download_list(&next);
    true
}

/// 暂停单个下载任务：仅 waiting/run 可暂停（与原版 pauseDownload 条件一致）。
pub fn download_pause_task(&mut self, id: &str) -> bool {
    let list = self.downloads_snapshot();
    let Some(task) = list.iter().find(|t| download_str(t, "id") == id) else {
        return false;
    };
    if download_is_completed(task) {
        return false;
    }
    let status = download_str(task, "status");
    if status != "waiting" && status != "run" {
        return false;
    }
    self.purge_download_retry(id);
    let paused_text = self.i18n_text("dl_status_paused");
    let updated = self.download_update_task(id, |t| {
        if let Some(obj) = t.as_object_mut() {
            obj.insert("status".into(), Value::String("pause".into()));
            obj.insert("statusKey".into(), Value::String("dl_status_paused".into()));
            obj.insert("statusText".into(), Value::String(paused_text.clone()));
            obj.insert("speed".into(), Value::String(String::new()));
        }
    });
    if updated {
        self.cancel_download_attempt(id);
    }
    updated
}

/// 暂停全部：waiting/run 全部置 pause。
pub fn download_pause_all(&mut self) {
    let mut list = self.downloads_snapshot();
    for task in list.iter_mut() {
        if download_is_completed(task) {
            continue;
        }
        let status = download_str(task, "status");
        if status == "run" || status == "waiting" {
            if let Some(obj) = task.as_object_mut() {
                obj.insert("status".into(), Value::String("pause".into()));
                obj.insert("statusKey".into(), Value::String("dl_status_paused".into()));
                obj.insert("statusText".into(), Value::String(self.i18n_text("dl_status_paused")));
                obj.insert("speed".into(), Value::String(String::new()));
            }
        }
    }
    let active_ids: std::collections::BTreeSet<String> = list
        .iter()
        .filter(|t| !download_is_completed(t))
        .filter_map(|t| t.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    for id in &active_ids {
        self.cancel_download_attempt(id);
    }
    self.download_retry_due.retain(|(_, music, ..)| {
        music
            .get("id")
            .map(|v| js_string(Some(v)))
            .map(|id| active_ids.contains(&id))
            .unwrap_or(false)
    });
    let _ = self.data.save_download_list(&list);
    self.status_text = self.i18n_text("toast_paused_all");
}

/// 准备续传/重试：把任务置回 waiting 并返回 `(task_id, musicInfo, quality)` 供 worker 调度。
pub fn download_prepare_resume(&mut self, id: &str, retry: bool) -> Option<(String, Value, String)> {
    let list = self.downloads_snapshot();
    let task = list.iter().find(|t| download_str(t, "id") == id)?;
    if download_is_completed(task) {
        return None;
    }
    let status = download_str(task, "status");
    if retry {
        if status != "error" {
            return None;
        }
    } else if status != "pause" && status != "error" && status != "waiting" {
        return None;
    }
    let music = download_meta_music(task)?;
    let quality = task
        .get("metadata")
        .and_then(|m| m.get("quality"))
        .and_then(Value::as_str)
        .unwrap_or("320k")
        .to_string();
    self.cancel_download_attempt(id);
    self.purge_download_retry(id);
    let waiting_text = self.i18n_text("dl_status_waiting");
    let updated = self.download_update_task(id, |t| {
        if let Some(obj) = t.as_object_mut() {
            obj.insert("status".into(), Value::String("waiting".into()));
            obj.insert("statusKey".into(), Value::String("dl_status_waiting".into()));
            obj.insert("statusText".into(), Value::String(waiting_text.clone()));
            obj.insert("error".into(), Value::String(String::new()));
            obj.insert("speed".into(), Value::String(String::new()));
            obj.insert("progress".into(), serde_json::json!(0));
            obj.insert("downloaded".into(), serde_json::json!(0));
            obj.insert("retryCount".into(), serde_json::json!(0));
        }
    });
    self.purge_download_retry(id);
    if !updated {
        return None;
    }
    Some((id.to_string(), music, quality))
}

/// 全部继续：所有 pause 任务置 waiting，返回待调度的 `(id, musicInfo, quality)` 列表。
pub fn download_prepare_resume_all(&mut self) -> Vec<(String, Value, String)> {
    let list = self.downloads_snapshot();
    let mut out = Vec::new();
    for task in &list {
        if download_is_completed(task) || download_str(task, "status") != "pause" {
            continue;
        }
        let Some(music) = download_meta_music(task) else { continue };
        let quality = task
            .get("metadata")
            .and_then(|m| m.get("quality"))
            .and_then(Value::as_str)
            .unwrap_or("320k")
            .to_string();
        out.push((download_str(task, "id").to_string(), music, quality));
    }
    let waiting_text = self.i18n_text("dl_status_waiting");
    for (id, _, _) in &out {
        self.cancel_download_attempt(id);
        let waiting_text = waiting_text.clone();
        self.download_update_task(id, |t| {
            if let Some(obj) = t.as_object_mut() {
                obj.insert("status".into(), Value::String("waiting".into()));
                obj.insert("statusKey".into(), Value::String("dl_status_waiting".into()));
                obj.insert("statusText".into(), Value::String(waiting_text.clone()));
                obj.insert("error".into(), Value::String(String::new()));
            }
        });
    }
    out
}

/// 清空已完成任务（对应 clearCompleted：只移除任务，不删除已完成文件）。
pub fn download_clear_completed(&mut self) -> usize {
    let list = self.downloads_snapshot();
    let before = list.len();
    let next: Vec<Value> = list.into_iter().filter(|t| !download_is_completed(t)).collect();
    let removed = before - next.len();
    let _ = self.data.save_download_list(&next);
    self.status_text = self.i18n_text("toast_cleared_finished");
    removed
}

/// 未完成任务上移/下移（只有在未完成任务段内相邻才交换）。
pub fn download_move_task(&mut self, id: &str, direction: &str) -> bool {
    let mut list = self.downloads_snapshot();
    let active_indices: Vec<usize> = list
        .iter()
        .enumerate()
        .filter(|(_, t)| !download_is_completed(t))
        .map(|(i, _)| i)
        .collect();
    let Some(pos) = active_indices
        .iter()
        .position(|&i| download_str(&list[i], "id") == id)
    else {
        return false;
    };
    let target_pos = match direction {
        "up" if pos > 0 => pos - 1,
        "down" if pos + 1 < active_indices.len() => pos + 1,
        _ => return false,
    };
    let a = active_indices[pos];
    let b = active_indices[target_pos];
    list.swap(a, b);
    let _ = self.data.save_download_list(&list);
    true
}

/// 下载目录：设置前真实创建目录并做写探针，失败保持原设置不动。
pub fn download_apply_dir(&mut self, raw: &str) -> Result<(), String> {
    let path = raw.trim();
    let target = if path.is_empty() {
        self.app_dir.join("downloads")
    } else {
        std::path::PathBuf::from(path)
    };
    std::fs::create_dir_all(&target).map_err(|e| self.custom_format("c_download_dir_unreachable", &[("error", e.to_string())]))?;
    let probe = target.join(".lx_write_probe");
    std::fs::write(&probe, b"ok").map_err(|e| self.custom_format("c_download_dir_not_writable", &[("error", e.to_string())]))?;
    let _ = std::fs::remove_file(&probe);
    let value = if path.is_empty() {
        String::new()
    } else {
        target.to_string_lossy().into_owned()
    };
    self.update_setting_value("download.dir", Value::String(value))?;
    self.status_text = if path.is_empty() {
        self.i18n_text("dl_toast_dir_reset")
    } else {
        self.i18n_text("dl_toast_dir_updated")
    };
    Ok(())
}

/// 当前生效的下载目录（空设置为默认 `app_dir/downloads`）。
pub fn download_dir_display(&self) -> String {
    let configured = self
        .setting
        .get("download.dir")
        .and_then(Value::as_str)
        .unwrap_or("");
    if configured.trim().is_empty() {
        self.app_dir.join("downloads").to_string_lossy().into_owned()
    } else {
        configured.to_string()
    }
}

/// 当前生效日志目录（公共目录可用时优先，否则应用私有目录）。
pub fn log_dir_display(&self) -> String {
    self.runtime_log.dir().to_string_lossy().into_owned()
}

pub fn log_dir_is_public(&self) -> bool {
    self.runtime_log.is_using_public_dir()
}

/// 对应原版 `checkLogPermission`：真实写探针（私有目录恒可写；公共目录在启动 resolve 时探针）。
pub fn log_dir_writable(&self) -> bool {
    let dir = self.runtime_log.dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let probe = dir.join(".write_probe");
    let ok = std::fs::write(&probe, b"ok").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

/// 读取指定分类运行日志并打开日志弹窗。
/// 分类对齐原版 LogCategory：error/source/diagnose/debug；别名 global_error/source_api/play_diagnose
/// 仍兼容，all/未知值按缺省读取全部四类。
pub fn load_log_category(&mut self, category: &str) {
    self.drain_user_api_runtime_logs();
    let cat = LogCategory::from_key(category);
    let raw = match cat {
        Some(c) => self.runtime_log.get_logs(Some(c)),
        None => self.runtime_log.get_logs(None),
    };
    let has_text = !raw.trim().is_empty();
    self.log_modal_category = cat.map(|c| c.key().to_string()).unwrap_or_else(|| "all".to_string());
    self.log_modal_title = cat.map(|c| c.label().to_string()).unwrap_or_else(|| self.i18n_text("setting_log"));
    self.log_modal_has_text = has_text;
    self.log_text = if has_text {
        raw
    } else {
        self.i18n_text("setting_other_log_tip_null")
    };
    self.log_modal_open = true;
}

pub fn close_log_modal(&mut self) {
    self.log_modal_open = false;
}

/// 对应原版 clearLogs(category)：清空当前分类文件内容并重读；返回实际清空的文件数。
pub fn clear_log_modal_category(&mut self) -> usize {
    let category = self.log_modal_category.clone();
    let cat = LogCategory::from_key(&category);
    let cleared = self.runtime_log.clear_logs(cat);
    self.load_log_category(&category);
    self.status_text = self.i18n_text("setting_other_log_tip_clean_success");
    cleared
}

/// 对应原版 clearLogs()：清空四类固定日志（不删健康 JSONL / 导出诊断文件）。
pub fn clear_all_runtime_logs(&mut self) -> usize {
    let cleared = self.runtime_log.clear_logs(None);
    self.log_text.clear();
    self.log_modal_has_text = false;
    self.log_modal_open = false;
    self.status_text = self.i18n_text("setting_other_log_tip_clean_success");
    cleared
}


/// 对应 ScriptImportOnline 的 URL 归一：trim 后必须以 http:// 或 https:// 开头，否则清空且不导入。
pub fn normalize_online_source_url(raw: &str) -> Option<String> {
    let url = raw.trim();
    if url.starts_with("http://") || url.starts_with("https://") {
        Some(url.to_string())
    } else {
        None
    }
}

/// 对应 ImportBtn.handleAction：自定义源总数 > 20 时禁止继续导入并提示。
    pub fn can_open_source_import(&mut self) -> bool {
        if self.source_list().len() > 20 {
            self.status_text = self.i18n_text("user_api_max_tip");
            false
        } else {
            true
        }
    }

    pub fn open_source_online_import(&mut self) -> bool {
        if !self.can_open_source_import() {
            return false;
        }
        self.source_online_open = true;
        self.source_online_url.clear();
        self.source_online_loading = false;
        self.source_online_pending_url.clear();
        true
    }

    pub fn close_source_online_import(&mut self) {
        self.source_online_open = false;
        self.source_online_loading = false;
        self.source_online_pending_url.clear();
    }

    pub fn set_source_online_url(&mut self, url: &str) {
        self.source_online_url = url.to_string();
    }

    /// 校验在线导入按钮：非法链接按原版清空输入并直接返回 false。
    pub fn begin_source_online_fetch(&mut self) -> Option<String> {
        match Self::normalize_online_source_url(&self.source_online_url) {
            Some(url) => {
                self.source_online_url = url.clone();
                self.source_online_pending_url = url.clone();
                self.source_online_loading = true;
                Some(url)
            }
            None => {
                self.source_online_url.clear();
                None
            }
        }
    }

    /// 处理在线导入抓取结果：成功则按 9,000,000 字符上限校验后导入并关闭弹窗；
    /// 失败保持弹窗并写 toast 文案，同时复位 loading。
    pub fn apply_source_online_result(&mut self, result: Result<String, String>) -> Result<(), String> {
        self.source_online_loading = false;
        match result {
            Ok(script) => {
                if script.chars().count() > 9_000_000 {
                    let msg = self.i18n_format("user_api_import_failed_tip", &[("message", self.i18n_text("source_update_too_large"))]);
                    self.status_text = msg.clone();
                    Err(msg)
                } else {
                    let outcome = self.import_source_script(&script);
                    // 原版脚本抓取成功后即关闭在线导入弹窗，解析/导入失败仅 toast。
                    self.close_source_online_import();
                    match outcome {
                        Ok(_) => {
                            self.status_text = self.i18n_text("user_api_import_success_tip");
                            Ok(())
                        }
                        Err(err) => {
                            let msg = self.i18n_format("user_api_import_failed_tip", &[("message", err)]);
                            self.status_text = msg.clone();
                            Err(msg)
                        }
                    }
                }
            }
            Err(err) => {
                let msg = self.i18n_format("user_api_import_failed_tip", &[("message", err)]);
                self.status_text = msg.clone();
                Err(msg)
            }
        }
    }

fn source_storage_string(&self, key: &str) -> String {
        self.data
            .storage
            .get_data_raw(key)
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default()
    }

    fn save_source_storage(&self, key: &str, value: Value) {
        let _ = self.data.storage.save_data(key, &value);
    }

    fn remove_source_storage(&self, key: &str) {
        let _ = self.data.storage.remove_data(key);
    }

    /// 音源管理页状态行：当前音源版本 + 上次检查时间（对应 Source.tsx updatePanel）。
    pub fn source_update_panel_text(&self) -> String {
        let active = self
            .setting
            .get("common.apiSource")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let current_version = if active.is_empty() {
            String::new()
        } else {
            parse_source_version(&self.data.get_user_api_script(&active))
        };
        let current_label = if current_version.is_empty() {
            self.i18n_text("source_version_unknown")
        } else {
            current_version
        };
        let current_part = self
            .i18n_text("source_update_panel_current")
            .replace("{version}", &current_label);
        let last_check_at = self
            .setting
            .get("common.sourceUpdateLastCheckAt")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let last_part = if last_check_at > 0 {
            match chrono::TimeZone::timestamp_millis_opt(&chrono::Local, last_check_at).single() {
                Some(dt) => self
                    .i18n_text("source_update_panel_last_check")
                    .replace("{time}", &dt.format("%m-%d %H:%M").to_string()),
                None => self.i18n_text("source_update_panel_never"),
            }
        } else {
            self.i18n_text("source_update_panel_never")
        };
        format!("{current_part} · {last_part}")
    }

    /// 对应 handleUpdateSource 开头：先 markChecked 写入当前时间，再防重入进入 checking。
    pub fn begin_source_update_check(&mut self) -> bool {
        let now = chrono::Utc::now().timestamp_millis();
        let _ = self.update_setting_value("common.sourceUpdateLastCheckAt", Value::from(now));
        if self.source_update_doing {
            return false;
        }
        self.source_update_doing = true;
        self.source_update_confirm_open = false;
        self.source_update_plan = None;
        self.source_update_reload = None;
        self.status_text = self.i18n_text("source_update_checking");
        true
    }

    fn source_update_fetch_failure_message(&self, err: &SourceUpdateFetchError) -> String {
        match err {
            SourceUpdateFetchError::Http(status) => self
                .i18n_text("source_update_http_error")
                .replace("{status}", &status.to_string()),
            SourceUpdateFetchError::NotManifest => self.i18n_text("source_update_not_manifest"),
            // 与原版一致：无候选时除 HTTP / 非 manifest 外的失败（超时、过大、坏脚本、网络错误）
            // 统一按 source_update_bad_script 报错。
            _ => self.i18n_text("source_update_bad_script"),
        }
    }

    /// 启动式 pending 对账（在检查更新比较版本前执行）：迟到成功则提升、孤儿清理、非 active 阻断导入。
    fn reconcile_pending_builtin_source(&mut self) {
        let pending_source_id = self
            .source_storage_string(BUILTIN_SOURCE_STORAGE_KEYS.pending_source_id)
            .trim()
            .to_string();
        if pending_source_id.is_empty() {
            return;
        }
        let active_id = self
            .setting
            .get("common.apiSource")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let source_ids: Vec<String> = self
            .data
            .get_user_api_list()
            .iter()
            .filter_map(|api| api.get("id").and_then(Value::as_str).map(str::to_string))
            .collect();
        let pending_script = if active_id == pending_source_id {
            self.data.get_user_api_script(&pending_source_id)
        } else {
            String::new()
        };
        let pending_version = parse_source_version(&pending_script);
        let decision = decide_pending_builtin_switch(
            &pending_source_id,
            &source_ids,
            &active_id,
            &pending_version,
        );
        match decision.action {
            PendingBuiltinSwitchAction::PromoteActive => {
                let previous_builtin_id =
                    self.source_storage_string(BUILTIN_SOURCE_STORAGE_KEYS.source_id);
                self.save_source_storage(
                    BUILTIN_SOURCE_STORAGE_KEYS.has_imported,
                    Value::Bool(true),
                );
                self.save_source_storage(
                    BUILTIN_SOURCE_STORAGE_KEYS.imported_version,
                    Value::String(decision.promote_version),
                );
                self.save_source_storage(
                    BUILTIN_SOURCE_STORAGE_KEYS.source_id,
                    Value::String(pending_source_id.clone()),
                );
                self.remove_source_storage(BUILTIN_SOURCE_STORAGE_KEYS.pending_source_id);
                if !previous_builtin_id.is_empty() && previous_builtin_id != pending_source_id {
                    let store_arc = self.user_api.store();
                    let mut store = store_arc.lock().unwrap();
                    let _ = crate::core::user_api::remove_user_api(
                        &self.data,
                        &mut store,
                        &[previous_builtin_id],
                    );
                }
            }
            PendingBuiltinSwitchAction::BlockImport => {
                {
                    let store_arc = self.user_api.store();
                    let mut store = store_arc.lock().unwrap();
                    let _ = crate::core::user_api::remove_user_api(
                        &self.data,
                        &mut store,
                        &[pending_source_id],
                    );
                }
                self.remove_source_storage(BUILTIN_SOURCE_STORAGE_KEYS.pending_source_id);
            }
            PendingBuiltinSwitchAction::ClearStale | PendingBuiltinSwitchAction::None => {
                self.remove_source_storage(BUILTIN_SOURCE_STORAGE_KEYS.pending_source_id);
            }
        }
    }

    /// 处理 4 镜像检查结果：对账 pending → 解析目标与版本基线 → 比较版本 → 需升级则进入完整性校验。
    pub fn on_source_update_check_result(
        &mut self,
        result: Result<(String, String), SourceUpdateFetchError>,
    ) -> SourceUpdateNextStep {
        let (remote_script, remote_version) = match result {
            Ok(v) => v,
            Err(err) => {
                let message = self.source_update_fetch_failure_message(&err);
                self.source_update_doing = false;
                self.source_update_plan = None;
                self.status_text = self
                    .i18n_text("source_update_check_fail")
                    .replace("{message}", &message);
                return SourceUpdateNextStep::None;
            }
        };
        if remote_version.trim().is_empty() {
            self.source_update_doing = false;
            self.source_update_plan = None;
            self.status_text = self
                .i18n_text("source_update_check_fail")
                .replace("{message}", &self.i18n_text("source_update_bad_script"));
            return SourceUpdateNextStep::None;
        }

        self.reconcile_pending_builtin_source();

        let stored_builtin_id = self.source_storage_string(BUILTIN_SOURCE_STORAGE_KEYS.source_id);
        let imported_version =
            self.source_storage_string(BUILTIN_SOURCE_STORAGE_KEYS.imported_version);
        let list_values = self.data.get_user_api_list();
        let target_list: Vec<BuiltinTargetSource> = list_values
            .iter()
            .filter_map(|api| {
                let obj = api.as_object()?;
                Some(BuiltinTargetSource {
                    id: obj.get("id").and_then(Value::as_str).unwrap_or("").to_string(),
                    name: obj.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
                })
            })
            .collect();
        let active_id = self
            .setting
            .get("common.apiSource")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let target = resolve_builtin_target(
            &stored_builtin_id,
            &active_id,
            &target_list,
            BUILTIN_SOURCE_NAME,
        );
        let target_script = if target.target_id.is_empty() {
            String::new()
        } else {
            self.data.get_user_api_script(&target.target_id)
        };
        let builtin_script = if !stored_builtin_id.is_empty()
            && stored_builtin_id != target.target_id
        {
            self.data.get_user_api_script(&stored_builtin_id)
        } else {
            String::new()
        };
        let active_source_name = target_list
            .iter()
            .find(|api| api.id == active_id)
            .map(|api| api.name.clone())
            .unwrap_or_default();
        let baseline = resolve_source_update_baseline(&SourceUpdateBaselineInput {
            builtin_script,
            imported_version,
            active_source_name,
            active_script: target_script.clone(),
            target_script,
        });
        let local_version = baseline.version;
        let local_label = if local_version.is_empty() {
            self.i18n_text("source_version_unknown")
        } else {
            local_version.clone()
        };
        let comparison = if local_version.is_empty() {
            None
        } else {
            compare_source_versions(&remote_version, &local_version)
        };
        if comparison == Some(0) {
            self.source_update_doing = false;
            self.source_update_plan = None;
            self.status_text = self
                .i18n_text("source_update_latest")
                .replace("{version}", &remote_version);
            return SourceUpdateNextStep::None;
        }
        if matches!(comparison, Some(c) if c < 0) {
            self.source_update_doing = false;
            self.source_update_plan = None;
            self.status_text = self
                .i18n_text("source_update_remote_older")
                .replace("{local}", &local_label)
                .replace("{remote}", &remote_version);
            return SourceUpdateNextStep::None;
        }

        self.source_update_plan = Some(SourceUpdatePlan {
            script: remote_script.clone(),
            version: remote_version.clone(),
            local_version,
            target_id: target.target_id,
            target_reason: target.reason,
            stored_builtin_id,
        });
        SourceUpdateNextStep::Verify {
            script: remote_script,
            version: remote_version,
        }
    }

    /// 处理 manifest 完整性校验结果；通过后构造确认弹窗文案并返回是否应弹窗。
    pub fn on_source_update_verify_result(&mut self, integrity_ok: bool) -> bool {
        if !integrity_ok {
            self.source_update_doing = false;
            self.source_update_plan = None;
            self.source_update_confirm_open = false;
            self.status_text = self.i18n_text("source_update_integrity_fail");
            return false;
        }
        let Some(plan) = self.source_update_plan.clone() else {
            self.source_update_doing = false;
            return false;
        };
        let local_label = if plan.local_version.is_empty() {
            self.i18n_text("source_version_unknown")
        } else {
            plan.local_version.clone()
        };
        self.source_update_confirm_title = self.i18n_text("source_update_new_version_title");
        self.source_update_confirm_message = self
            .i18n_text("source_update_new_version_msg")
            .replace("{local}", &local_label)
            .replace("{remote}", &plan.version);
        self.source_update_confirm_open = true;
        true
    }

    /// 对应 Alert 取消按钮：结束 updating，不修改任何音源数据。
    pub fn cancel_source_update_confirm(&mut self) {
        self.source_update_confirm_open = false;
        self.source_update_doing = false;
        self.source_update_plan = None;
    }

    fn save_online_builtin_keys(&self, id: &str, remote_version: &str) {
        self.save_source_storage(BUILTIN_SOURCE_STORAGE_KEYS.has_imported, Value::Bool(true));
        self.save_source_storage(
            BUILTIN_SOURCE_STORAGE_KEYS.imported_version,
            Value::String(remote_version.to_string()),
        );
        self.save_source_storage(
            BUILTIN_SOURCE_STORAGE_KEYS.source_id,
            Value::String(id.to_string()),
        );
        self.save_source_storage(
            BUILTIN_SOURCE_STORAGE_KEYS.app_version,
            Value::String(APP_VERSION.to_string()),
        );
    }

    fn set_source_update_failure(&mut self, message: String) {
        self.source_update_confirm_open = false;
        self.source_update_doing = false;
        self.status_text = self
            .i18n_text("source_update_fail")
            .replace("{message}", &message);
    }

    /// 对应 Alert 确认按钮：覆盖/新增内置源并切源；需要等待 init 时返回 waiter 由后台线程等 8 秒。
    pub fn confirm_source_update(&mut self) -> Option<ApiInitPromiseWaiter> {
        self.source_update_confirm_open = false;
        let Some(plan) = self.source_update_plan.take() else {
            self.source_update_doing = false;
            return None;
        };
        if plan.target_reason == BuiltinTargetReason::Ambiguous {
            let msg = self.i18n_text("source_update_ambiguous");
            self.set_source_update_failure(msg);
            return None;
        }
        let active_before = self
            .setting
            .get("common.apiSource")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if !plan.target_id.is_empty() {
            let overwrite_result = {
                let store_arc = self.user_api.store();
                let mut store = store_arc.lock().unwrap();
                crate::core::user_api::overwrite_user_api(
                    &self.data,
                    &mut store,
                    &plan.target_id,
                    &plan.script,
                )
            };
            if let Err(err) = overwrite_result {
                let msg = self.i18n_text(err.i18n_key());
                self.set_source_update_failure(msg);
                return None;
            }
            if plan.target_id == active_before {
                let name = self
                    .source_list()
                    .into_iter()
                    .find(|s| s.get("id").and_then(Value::as_str) == Some(plan.target_id.as_str()))
                    .and_then(|s| s.get("name").and_then(Value::as_str).map(str::to_string))
                    .unwrap_or_default();
                match self.switch_source_id_with_waiter(&plan.target_id, &name) {
                    Ok(waiter) => {
                        self.source_update_reload = Some(SourceUpdateReloadKind::Existing {
                            target_id: plan.target_id,
                            version: plan.version,
                        });
                        return Some(waiter);
                    }
                    Err(err) => {
                        self.set_source_update_failure(err);
                        return None;
                    }
                }
            }
            self.save_online_builtin_keys(&plan.target_id, &plan.version);
            self.remove_source_storage(BUILTIN_SOURCE_STORAGE_KEYS.pending_source_id);
            self.source_update_doing = false;
            self.status_text = self
                .i18n_text("source_update_ok")
                .replace("{version}", &plan.version);
            return None;
        }

        let now = chrono::Utc::now().timestamp_millis();
        let import_result = {
            let store_arc = self.user_api.store();
            let mut store = store_arc.lock().unwrap();
            crate::core::user_api::import_user_api(
                &self.data,
                &mut store,
                &plan.script,
                now,
                "zh_cn",
                "001",
            )
        };
        let info = match import_result {
            Ok(info) => info,
            Err(err) => {
                let msg = self.i18n_text(err.i18n_key());
                self.set_source_update_failure(msg);
                return None;
            }
        };
        let new_id = info
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let new_name = info
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        self.save_source_storage(
            BUILTIN_SOURCE_STORAGE_KEYS.pending_source_id,
            Value::String(new_id.clone()),
        );
        match self.switch_source_id_with_waiter(&new_id, &new_name) {
            Ok(waiter) => {
                self.source_update_reload = Some(SourceUpdateReloadKind::New {
                    new_id,
                    old_builtin_id: plan.stored_builtin_id,
                    version: plan.version,
                });
                Some(waiter)
            }
            Err(err) => {
                self.set_source_update_failure(err);
                None
            }
        }
    }

    /// 后台等待 init 的结果回传：按超时/失败/成功完成收尾与内置源旧条目清理。
    pub fn on_source_reload_result(&mut self, result: Option<bool>) -> bool {
        self.source_update_doing = false;
        let Some(kind) = self.source_update_reload.take() else {
            return false;
        };
        match kind {
            SourceUpdateReloadKind::Existing { target_id, version } => match result {
                Some(true) => {
                    self.save_online_builtin_keys(&target_id, &version);
                    self.remove_source_storage(BUILTIN_SOURCE_STORAGE_KEYS.pending_source_id);
                    self.status_text = self
                        .i18n_text("source_update_ok")
                        .replace("{version}", &version);
                }
                None => {
                    let msg = self.i18n_text("source_update_reload_timeout");
                    self.set_source_update_failure(msg);
                }
                Some(false) => {
                    let msg = self.i18n_text("source_update_reload_failed");
                    self.set_source_update_failure(msg);
                }
            },
            SourceUpdateReloadKind::New {
                new_id,
                old_builtin_id,
                version,
            } => match result {
                Some(true) => {
                    self.save_online_builtin_keys(&new_id, &version);
                    if !old_builtin_id.is_empty() && old_builtin_id != new_id {
                        let exists = self
                            .data
                            .get_user_api_list()
                            .iter()
                            .any(|api| api.get("id").and_then(Value::as_str) == Some(old_builtin_id.as_str()));
                        if exists {
                            let store_arc = self.user_api.store();
                            let mut store = store_arc.lock().unwrap();
                            let _ = crate::core::user_api::remove_user_api(
                                &self.data,
                                &mut store,
                                &[old_builtin_id],
                            );
                        }
                    }
                    self.remove_source_storage(BUILTIN_SOURCE_STORAGE_KEYS.pending_source_id);
                    self.status_text = self
                        .i18n_text("source_update_ok")
                        .replace("{version}", &version);
                }
                None => {
                    let msg = self.i18n_text("source_switch_timeout_keep_old");
                    self.set_source_update_failure(msg);
                }
                Some(false) => {
                    let msg = self.i18n_text("source_switch_failed_keep_old");
                    self.set_source_update_failure(msg);
                }
            },
        }
        true
    }

/// 删除自定义音源（对应 UserApiEditModal 删除按钮 + removeUserApi）。
pub fn remove_source_by_id(&mut self, id: &str) -> bool {
    if id.is_empty() {
        return false;
    }
    let store_arc = self.user_api.store();
    let mut store = store_arc.lock().unwrap();
    let _ = crate::core::user_api::remove_user_api(
        &self.data,
        &mut store,
        &[id.to_string()],
    );
    drop(store);
    let active = self
        .setting
        .get("common.apiSource")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if active == id {
        let _ = self.update_setting_value("common.apiSource", Value::String(String::new()));
        let _ = self.user_api.set_api_source("", 0);
    }
    self.status_text = self.custom_text("c_source_deleted");
    true
}

/// 切换自定义源“有新版本时是否提示”开关。
pub fn set_source_update_alert(&mut self, id: &str, enabled: bool) -> bool {
    if id.is_empty() {
        return false;
    }
    let store_arc = self.user_api.store();
    let mut store = store_arc.lock().unwrap();
    crate::core::user_api::set_user_api_allow_show_update_alert(&self.data, &mut store, id, enabled);
    true
}

/// 播放详情 MoreBtn「添加列表」：暂存当前歌曲并返回弹窗标题（原版 MusicAddBtn）。
pub fn begin_play_detail_add_list(&mut self) -> Option<String> {
    let music = self.current_music.clone()?;
    let title = self.custom_format("c_add_song_to_list", &[("name", music.get("name").and_then(Value::as_str).unwrap_or("").to_string())]);
    self.online_scope = "playdetail".to_string();
    self.play_detail_add_music = Some(music);
    Some(title)
}

pub fn license_service(&self) -> crate::core::license::LicenseService {
    crate::core::license::LicenseService::new(
        self.data.storage.clone(),
        std::sync::Arc::new(crate::plugins::permissions::PlatformDeviceIdentity),
    )
}

/// 离线授权弹窗（原版 LicenseModal）所需的完整展示字段：
/// (设备码, 状态文本, 授权 ID 提示, 吊销清单文本, 已激活, 已吊销, 是否有授权载荷)
pub fn license_modal_state(&self) -> (String, String, String, String, bool, bool, bool) {
    let st = match self.license_service().get_license_status() {
        Ok(st) => st,
        Err(_) => {
            return (
                String::new(),
                "读取中…".to_string(),
                String::new(),
                "尚未拉取过（离线不影响使用）".to_string(),
                false,
                false,
                false,
            );
        }
    };
    let device = crate::core::license::format_device_code_for_show(&st.device_code);
    let expires_text = match &st.payload {
        Some(payload) if payload.exp != 0 => {
            let date = chrono::TimeZone::timestamp_opt(&chrono::Local, payload.exp, 0)
                .single()
                .map(|d| d.format("%Y/%-m/%-d").to_string())
                .unwrap_or_else(|| payload.exp.to_string());
            format!("有效期至 {date}")
        }
        Some(_) => "永久有效".to_string(),
        None => String::new(),
    };
    let (status_text, revoked) = if st.revoked {
        ("已被吊销（发布者撤销了这台设备的授权）".to_string(), true)
    } else if st.activated {
        (format!("已激活 · {expires_text}"), false)
    } else {
        ("未激活（音源不可用）".to_string(), false)
    };
    let status_hint = st
        .payload
        .as_ref()
        .map(|payload| {
            let mut text = format!("授权 ID：{}", payload.id);
            if let Some(note) = payload.note.as_deref().filter(|note| !note.is_empty()) {
                text.push_str(" · ");
                text.push_str(note);
            }
            text
        })
        .unwrap_or_default();
    let revoke_text = if st.revoke_seq < 0 {
        "尚未拉取过（离线不影响使用）".to_string()
    } else {
        let time = chrono::TimeZone::timestamp_millis_opt(&chrono::Local, st.revoke_updated_at)
            .single()
            .map(|d| d.format("%Y/%-m/%-d %H:%M:%S").to_string())
            .unwrap_or_else(|| "-".to_string());
        format!("{time} · seq {}", st.revoke_seq)
    };
    let has_payload = st.payload.is_some();
    (
        device,
        status_text,
        status_hint,
        revoke_text,
        st.activated,
        revoked,
        has_payload,
    )
}

pub fn license_summary(&self) -> (String, String, bool, bool) {
    match self.license_service().get_license_status() {
        Ok(st) => {
            let device = crate::core::license::format_device_code_for_show(&st.device_code);
            if st.revoked {
                (device, "已被吊销（发布者撤销了这台设备的授权）".to_string(), false, true)
            } else if st.activated {
                let exp = st
                    .payload
                    .as_ref()
                    .map(|p| p.exp)
                    .unwrap_or(0);
                let exp_text = if exp == 0 {
                    "永久有效".to_string()
                } else {
                    let date = chrono::TimeZone::timestamp_opt(&chrono::Local, exp, 0)
                        .single()
                        .map(|d| d.format("%Y/%-m/%-d").to_string())
                        .unwrap_or_else(|| exp.to_string());
                    format!("有效期至 {date}")
                };
                (device, format!("已激活 · {exp_text}"), true, false)
            } else {
                (device, "未激活（音源不可用）".to_string(), false, false)
            }
        }
        Err(_) => (String::new(), "读取中…".to_string(), false, false),
    }
}

pub fn apply_license_revoke_result(&mut self, result: Result<String, String>) -> String {
    match result {
        Ok(body) => {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            match self.license_service().apply_revocation_text(&body, now) {
                Ok(changed) => {
                    if changed {
                        self.custom_text("c_license_revoke_updated")
                    } else {
                        self.custom_text("c_license_revoke_latest")
                    }
                }
                Err(err) => self.custom_format("c_license_revoke_invalid", &[("error", err)]),
            }
        }
        Err(err) => self.custom_format("c_license_revoke_fetch_failed", &[("error", err)]),
    }
}

pub fn activate_license_text(&mut self, text: &str) -> Result<(), String> {
    let normalized = crate::core::license::normalize_license_scan_text(text);
    self.license_service().activate_license(&normalized)?;
    self.status_text = self.custom_text("c_license_activated");
    Ok(())
}

pub fn deactivate_license(&mut self) -> Result<(), String> {
    self.license_service().deactivate_license()?;
    self.status_text = self.custom_text("c_license_logged_out");
    Ok(())
}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lrc_and_matches_translation() {
        let lrc = "[ti:晴天]\n[00:00.00]晴天\n[00:12.50]故事的小黄花\n[01:02.00]从出生那年就飘着";
        let tlrc = "[00:00.00]Sunny Day\n[00:12.50]The little yellow flower";
        let rlrc = "[00:12.50]gu shi de xiao huang hua";
        let lines = parse_lrc(lrc, tlrc, rlrc);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[1].text, "故事的小黄花");
        assert_eq!(lines[1].translation, "The little yellow flower");
        assert_eq!(lines[1].roma, "gu shi de xiao huang hua");
        assert_eq!(lines[2].time_ms, 62_000.0);
        assert_eq!(lines[2].roma, "");
    }

    #[test]
    fn controller_initializes_builtin_source_and_lists() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-app-controller-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");
        assert!(builtin_source_script().contains("豆包定制"));
        assert!(!app.source_list().is_empty(), "builtin source should be imported");
        for _ in 0..60 {
            app.refresh_runtime();
            if app.source_status {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(app.source_status, "builtin source should become ready: {}", app.source_message);
        assert!(app.source_apis > 0);
        let tabs = app.list_tabs();
        assert!(!tabs.iter().any(|t| t.get("id").and_then(Value::as_str) == Some("default")));
        assert!(tabs.iter().any(|t| t.get("id").and_then(Value::as_str) == Some("love")));
        assert_eq!(app.mylist_id, "love");
        app.update_setting_value("player.togglePlayMethod", json!("singleLoop")).unwrap();
        assert_eq!(app.repeat_mode, "singleLoop");
        app.commit_setting_option("@fontSize", "1.2").unwrap();
        assert!((app.common.state.font_size - 1.2).abs() < f64::EPSILON);
        app.commit_setting_option("@desktopLyricTheme", "#000000|#ffffff").unwrap();
        assert_eq!(app.setting_value("desktopLyric.style.lyricPlayedColor"), json!("#000000"));
        assert_eq!(app.setting_value("desktopLyric.style.lyricShadowColor"), json!("#ffffff"));
        app.commit_setting_bool("@userApiLog", false).unwrap();
        assert!(!app.is_enable_user_api_log);
        app.commit_setting_input("player.cacheSize", "-5").unwrap();
        assert_eq!(app.setting_value("player.cacheSize"), json!(""));
        app.commit_setting_input("player.cacheSize", "2048").unwrap();
        assert_eq!(app.setting_value("player.cacheSize"), json!("2048"));
        app.perform_setting_action("theme_more");
        assert!(app.show_all_themes);
        // 搜索默认设置与 B24 search 状态一致（source=all, type=music）。
        assert_eq!(app.search_source, "all");
        assert_eq!(app.search_type, "music");
        assert!(!app.search_hot_search_enabled());
        assert!(!app.search_history_enabled());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn search_settings_and_history_follow_b24_persistence_rules() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-search-controller-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");

        // 默认关闭历史搜索：即使搜索也不记录。
        app.record_search_history("晴天");
        assert!(app.search_history.is_empty());

        // 开启后：去重、首位不写库、满 15 条头插截断。
        app.update_setting_value("search.isShowHistorySearch", json!(true)).unwrap();
        app.record_search_history("晴天");
        assert_eq!(app.search_history, vec!["晴天".to_string()]);
        let stored = app.data.get_search_history();
        assert_eq!(stored, vec!["晴天".to_string()]);
        app.record_search_history("晴天");
        app.record_search_history("七里香");
        assert_eq!(app.data.get_search_history(), vec!["七里香".to_string(), "晴天".to_string()]);
        for i in 0..20 {
            app.record_search_history(&format!("w{i}"));
        }
        assert_eq!(app.search_history.len(), 15);
        assert_eq!(app.search_history[0], "w19");
        app.record_search_history("晴天");
        assert_eq!(app.search_history[0], "晴天");
        assert_eq!(app.search_history.len(), 15);

        // 长按删除越界不误删；清空写库。
        let before = app.search_history.clone();
        app.remove_search_history(99);
        assert_eq!(app.search_history, before);
        app.remove_search_history(0);
        assert_ne!(app.search_history.first(), Some(&"晴天".to_string()));
        app.clear_search_history();
        assert!(app.data.get_search_history().is_empty());

        // 源/类型写库，重启恢复。
        app.set_search_source("kw");
        app.set_search_type("songlist");
        let data = app.data.clone();
        let reloaded = AppController::new(Storage::new(FileStorage::new(dir.join("storage")).unwrap()), dir.clone())
            .expect("reload controller");
        assert_eq!(reloaded.search_source, "kw");
        assert_eq!(reloaded.search_type, "songlist");
        assert!(data.get_search_setting().get("source").is_some());
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn songlist_settings_follow_b24_content_rules() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-songlist-controller-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");

        // 默认 songList 设置：source=kw、sortId 为 kw 首个排序项（new）、tag 空。
        assert_eq!(app.songlist_source, "kw");
        assert_eq!(app.songlist_sort_id, "new");
        assert_eq!(app.songlist_tag_id, "");
        assert_eq!(app.songlist_tag_name, "");
        let sources = app.songlist_sources();
        assert_eq!(sources, vec!["kw", "kg", "tx", "wy", "mg"]);

        // 排序/标签写库并合并保留其他键。
        app.set_songlist_sort("hot");
        app.set_songlist_tag("热门", "100");
        let saved = app.data.get_song_list_setting();
        assert_eq!(saved["source"], "kw");
        assert_eq!(saved["sortId"], "hot");
        assert_eq!(saved["tagId"], "100");
        assert_eq!(saved["tagName"], "热门");

        // 切源：取新源首个排序项、清空 tag，并一次写回四键。
        assert!(app.set_songlist_source("kg"));
        assert_eq!(app.songlist_source, "kg");
        assert_eq!(app.songlist_sort_id, "5");
        assert_eq!(app.songlist_tag_id, "");
        assert_eq!(app.songlist_tag_name, "");
        let saved = app.data.get_song_list_setting();
        assert_eq!(saved["source"], "kg");
        assert_eq!(saved["sortId"], "5");
        assert_eq!(saved["tagId"], "");
        assert_eq!(saved["tagName"], "");

        // 无 sortList 的源/Audius：整体不动且不写库。
        assert!(!app.set_songlist_source("au"));
        assert!(!app.set_songlist_source("xm"));
        assert_eq!(app.songlist_source, "kg");
        assert_eq!(app.songlist_sort_id, "5");

        // 重启恢复最后一次设置。
        app.set_songlist_tag("经典", "20");
        let reloaded = AppController::new(
            Storage::new(FileStorage::new(dir.join("storage")).unwrap()),
            dir.clone(),
        )
        .expect("reload controller");
        assert_eq!(reloaded.songlist_source, "kg");
        assert_eq!(reloaded.songlist_sort_id, "5");
        assert_eq!(reloaded.songlist_tag_id, "20");
        assert_eq!(reloaded.songlist_tag_name, "经典");

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn songlist_detail_header_collect_and_sync_follow_b24_rules() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-songlist-detail-controller-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");

        // Header.setInfo 三处 setInfo 取值优先级：
        // name = info.name || listDetailInfo.info.name；
        // desc = listDetailInfo.info.desc || info.desc || ''；
        // play_count = (info.play_count ?? listDetailInfo.info.play_count) ?? ''；
        // img = info.img ?? listDetailInfo.info.img。
        app.songlist_detail_begin(
            "kw",
            "detail-1",
            json!({"name": "路由名", "desc": "路由简介", "play_count": 123, "img": "route.jpg"}),
        );
        assert_eq!(
            app.songlist_detail_header(),
            (
                "路由名".to_string(),
                "路由简介".to_string(),
                "123".to_string(),
                "route.jpg".to_string()
            )
        );
        app.songlist_detail_info = json!({
            "name": "详情名",
            "desc": "详情简介",
            "play_count": 456,
            "img": "info.jpg"
        });
        assert_eq!(
            app.songlist_detail_header(),
            (
                "路由名".to_string(),
                "详情简介".to_string(),
                "123".to_string(),
                "route.jpg".to_string()
            )
        );
        // 路由缺字段时回退详情字段；路由空 name 时回退详情 name。
        app.songlist_detail_begin("kw", "detail-1", json!({"name": ""}));
        app.songlist_detail_info = json!({
            "name": "详情名",
            "desc": "详情简介",
            "play_count": 456,
            "img": "info.jpg"
        });
        assert_eq!(
            app.songlist_detail_header(),
            (
                "详情名".to_string(),
                "详情简介".to_string(),
                "456".to_string(),
                "info.jpg".to_string()
            )
        );
        // play_count = 0 属于非 null，必须优先于详情值。
        app.songlist_detail_begin("kw", "detail-1", json!({"play_count": 0, "desc": ""}));
        app.songlist_detail_info = json!({"desc": "详情简介", "play_count": 456});
        let (_, _, play_count, _) = app.songlist_detail_header();
        assert_eq!(play_count, "0");

        // songlist_detail_begin 清空歌曲/详情并重置分页与状态。
        app.songlist_detail_songs = vec![json!({"id": "1"})];
        app.songlist_detail_page = 3;
        app.songlist_detail_begin("kg", "detail-2", json!({}));
        assert_eq!(app.songlist_detail_source, "kg");
        assert_eq!(app.songlist_detail_id, "detail-2");
        assert!(app.songlist_detail_songs.is_empty());
        assert_eq!(app.songlist_detail_info, json!({}));
        assert_eq!(app.songlist_detail_page, 1);
        assert_eq!(app.songlist_detail_status, "loading");

        // 重复收藏判定：sourceListId 命中复合键或历史裸 id 均可。
        app.list.state.user_list.push(json!({
            "id": "u-comp",
            "name": "复合收藏",
            "source": "kw",
            "sourceListId": "kw__detail-2"
        }));
        assert_eq!(
            app.songlist_collected_list("kw__detail-2", "detail-2")
                .and_then(|v| v.get("id").cloned()),
            Some(json!("u-comp"))
        );
        app.list.state.user_list.push(json!({
            "id": "u-raw",
            "name": "历史收藏",
            "source": "kw",
            "sourceListId": "detail-3"
        }));
        assert_eq!(
            app.songlist_collected_list("kw__detail-3", "detail-3")
                .and_then(|v| v.get("id").cloned()),
            Some(json!("u-raw"))
        );
        assert!(app.songlist_collected_list("kw__none", "none").is_none());

        // 新建收藏：createList 写库成功 → 收藏成功；清 pending。
        app.songlist_collect_pending = true;
        let created = app.songlist_collect_new(
            &json!({
                "name": "新收藏",
                "id": "kw_md5",
                "list": [{"id": "s1", "name": "A", "source": "kw"}],
                "source": "kw",
                "sourceListId": "kw__detail-2"
            }),
            1000,
        );
        assert_eq!(created.as_deref(), Ok("kw_md5"));
        assert_eq!(app.status_text, "收藏成功");
        assert!(!app.songlist_collect_pending);
        assert!(app.list.state.user_list.iter().any(|l| l.get("id") == Some(&json!("kw_md5"))));

        // 更新已收藏歌单成功：替换歌曲、写 updateTime、刷新当前我的列表并提示更新成功。
        app.mylist_id = "kw_md5".to_string();
        app.songlist_collect_sync_apply(
            "kw_md5",
            "新收藏",
            vec![json!({"id": "s2", "name": "B", "source": "kw"})],
        );
        assert_eq!(app.status_text, "「新收藏」更新成功");
        assert_eq!(app.mylist_songs.len(), 1);
        assert_eq!(app.mylist_songs[0].get("id"), Some(&json!("s2")));

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn leaderboard_settings_detail_and_collect_follow_b24_rules() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-leaderboard-controller-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");

        // 默认设置与来源表：kw/kg/tx/wy/mg（不含 au），默认 boardId=kw__16。
        assert_eq!(app.leaderboard_source, "kw");
        assert_eq!(app.leaderboard_board_id, "kw__16");
        assert_eq!(app.leaderboard_active_board_id, "kw__16");
        assert_eq!(app.leaderboard_sources(), vec!["kw", "kg", "tx", "wy", "mg"]);
        assert_eq!(app.leaderboard_detail_info["list"], json!([]));
        assert_eq!(app.leaderboard_detail_info["page"], 1);
        assert_eq!(app.leaderboard_detail_info["limit"], 30);

        // saveLeaderboardSetting 合并写回，重启恢复 source/boardId。
        app.save_leaderboard_setting("kg", "kg__6666");
        let reloaded = AppController::new(
            Storage::new(FileStorage::new(dir.join("storage")).unwrap()),
            dir.clone(),
        )
        .expect("reload controller");
        assert_eq!(reloaded.leaderboard_source, "kg");
        assert_eq!(reloaded.leaderboard_board_id, "kg__6666");
        // DataStore 默认值保留其他键（合并写回）。
        let saved = reloaded.data.get_leaderboard_setting();
        assert_eq!(saved["source"], "kg");
        assert_eq!(saved["boardId"], "kg__6666");

        // begin_leaderboard_detail：clear + setListDetailInfo(id.split('__')[0])，清空镜像并 loading。
        app.leaderboard_songs = vec![json!({"id": "old"})];
        app.leaderboard_detail_info["page"] = json!(3);
        let seq1 = app.begin_leaderboard_detail("kg__6666");
        assert_eq!(app.leaderboard_detail_info["source"], "kg");
        assert_eq!(app.leaderboard_detail_info["id"], "kg__6666");
        assert_eq!(app.leaderboard_detail_info["list"], json!([]));
        assert_eq!(app.leaderboard_detail_info["page"], 1);
        assert!(app.leaderboard_songs.is_empty());
        assert_eq!(app.leaderboard_detail_status, "loading");
        assert_eq!(app.leaderboard_detail_seq, seq1);
        assert!(!app.leaderboard_detail_has_cache("kg", "kg__6666"));

        // 第 1 页 setListDetail：page1 替换 list，total=55/limit=30 -> maxPage=2。
        let p1 = json!({
            "list": [{"id": "a"}, {"id": "b"}],
            "total": 55,
            "limit": 30,
            "source": "kg",
        });
        let info1 = app.apply_leaderboard_detail(&p1, "kg__6666", 1);
        assert_eq!(info1["page"], 1);
        assert_eq!(info1["maxPage"], 2);
        assert_eq!(app.leaderboard_songs.len(), 2);
        assert!(app.leaderboard_detail_has_cache("kg", "kg__6666"));
        assert!(!app.leaderboard_detail_has_cache("kw", "kg__6666"));
        assert!(!app.leaderboard_detail_has_cache("kg", "kw__16"));

        // 第 2 页 setListDetail：追加 list，maxPage<=page 判定在结果侧为 end。
        let p2 = json!({
            "list": [{"id": "c"}],
            "total": 55,
            "limit": 30,
            "source": "kg",
        });
        let info2 = app.apply_leaderboard_detail(&p2, "kg__6666", 2);
        assert_eq!(info2["page"], 2);
        assert_eq!(info2["maxPage"], 2);
        assert_eq!(app.leaderboard_songs.len(), 3);

        // clear 还原初始 listDetailInfo，并清空镜像。
        app.clear_leaderboard_detail();
        assert_eq!(app.leaderboard_detail_info["source"], Value::Null);
        assert_eq!(app.leaderboard_detail_info["id"], "");
        assert_eq!(app.leaderboard_detail_info["list"], json!([]));
        assert_eq!(app.leaderboard_detail_info["page"], 1);
        assert!(app.leaderboard_songs.is_empty());

        // handleCollect：重复收藏只认完全匹配的 sourceListId=board__<id>；新建参数 id 规则对齐原版。
        app.list.state.user_list.push(json!({
            "id": "u-board",
            "name": "榜单收藏",
            "source": "kw",
            "sourceListId": "board__kw__16"
        }));
        app.list.state.user_list.push(json!({
            "id": "u-rawboard",
            "name": "裸 id 不命中",
            "source": "kw",
            "sourceListId": "kw__16"
        }));
        assert_eq!(
            app.leaderboard_collected_list("board__kw__16")
                .and_then(|v| v.get("id").cloned()),
            Some(json!("u-board"))
        );
        assert!(app.leaderboard_collected_list("kw__16").is_some());
        assert!(app.leaderboard_collected_list("board__kg__6666").is_none());

        let params = AppController::leaderboard_collect_params(
            "kw",
            "kw__16",
            "热歌榜",
            vec![json!({"id": "s1", "name": "A", "source": "kw"})],
        );
        let expect_id = format!("kw_{}", crate::utils::music_sdk::to_md5("board__kw__16"));
        assert_eq!(params["id"], json!(expect_id));
        assert_eq!(params["name"], json!("热歌榜"));
        assert_eq!(params["source"], json!("kw"));
        assert_eq!(params["sourceListId"], json!("board__kw__16"));
        assert_eq!(params["list"].as_array().unwrap().len(), 1);

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn converts_interval_forms_and_cleans_runtime_fields() {
        assert_eq!(interval_to_ms(Some(&json!("03:45"))), 225_000);
        assert_eq!(interval_to_ms(Some(&json!(269.4))), 269_400);
        assert_eq!(interval_to_ms(Some(&json!(225000))), 225_000);
        let cleaned = clean_music_info(&json!({"id": "1", "url": "x", "name": "A"}));
        assert!(cleaned.get("url").is_none());
        assert_eq!(row_duration(&json!({"interval": "03:45"})), "03:45");
    }
    #[test]
    fn leaderboard_interaction_selection_and_download_queue_follow_b24_rules() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-leaderboard-interaction-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");

        // 单选 + 全选判定：旧选中非空且选满 → selectAll=true；选满后再取消一项 → false。
        app.leaderboard_enter_multi(1);
        assert!(app.leaderboard_ui.multi_mode);
        assert_eq!(app.leaderboard_ui.selected, vec![1]);
        app.leaderboard_select_row(2, 3);
        assert_eq!(app.leaderboard_ui.selected, vec![1, 2]);
        assert!(!app.leaderboard_ui.select_all);
        app.leaderboard_select_row(0, 3);
        assert_eq!(app.leaderboard_ui.selected, vec![1, 2, 0]);
        assert!(app.leaderboard_ui.select_all);
        app.leaderboard_select_row(1, 3);
        assert_eq!(app.leaderboard_ui.selected, vec![2, 0]);
        assert!(!app.leaderboard_ui.select_all);
        // 列表追加不清空已选但复位 selectAll；列表替换（page1）清空已选。
        app.leaderboard_ui.select_all = true;
        app.leaderboard_after_list_update(true);
        assert_eq!(app.leaderboard_ui.selected, vec![2, 0]);
        assert!(!app.leaderboard_ui.select_all);
        app.leaderboard_after_list_update(false);
        assert!(app.leaderboard_ui.selected.is_empty());
        assert_eq!(app.leaderboard_ui.prev_select_index, None);
        app.leaderboard_exit_multi();
        assert!(!app.leaderboard_ui.multi_mode);

        // 区间模式：同项取消；空选重新落点；向上/向下均含端点且反向选择顺序反转。
        app.leaderboard_enter_multi(1);
        app.leaderboard_switch_select_mode("range");
        app.leaderboard_select_row(1, 5);
        assert!(app.leaderboard_ui.selected.is_empty());
        app.leaderboard_select_row(3, 5);
        assert_eq!(app.leaderboard_ui.selected, vec![3]);
        assert_eq!(app.leaderboard_ui.prev_select_index, Some(3));
        app.leaderboard_select_row(1, 5);
        assert_eq!(app.leaderboard_ui.selected, vec![3, 2, 1]);
        assert_eq!(app.leaderboard_ui.prev_select_index, Some(3));
        app.leaderboard_toggle_select_all(5);
        assert_eq!(app.leaderboard_ui.selected, vec![0, 1, 2, 3, 4]);
        assert!(app.leaderboard_ui.select_all);
        app.leaderboard_toggle_select_all(5);
        assert!(app.leaderboard_ui.selected.is_empty());
        assert!(!app.leaderboard_ui.select_all);
        // 退出多选只清选中（原版 MultipleModeBar 常驻，isSelectAll 保留到下次 setList 复位）。
        app.leaderboard_toggle_select_all(5);
        app.leaderboard_exit_multi();
        assert!(app.leaderboard_ui.select_all);
        app.leaderboard_after_list_update(true);
        assert!(!app.leaderboard_ui.select_all);

        // 下载入队：waiting 任务写入 metadata.quality；重复入队/已完成后提示态不重复添加。
        let music = json!({
            "id": "s1", "name": "晴天", "singer": "周杰伦", "source": "kw",
            "interval": "04:29", "meta": {"songId": "SM1", "albumName": "叶惠美"}
        });
        assert_eq!(app.queue_download_task(&music, "320k"), DownloadStartOutcome::Added);
        let tasks = app.data.get_download_list();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0]["status"], "waiting");
        assert_eq!(tasks[0]["metadata"]["quality"], "320k");
        assert!(tasks[0].get("name").is_none());
        assert!(tasks[0].get("singe").is_none());
        assert_eq!(tasks[0]["metadata"]["fileName"], "");
        assert_eq!(app.queue_download_task(&music, "320k"), DownloadStartOutcome::InQueue);
        assert_eq!(app.data.get_download_list().len(), 1);

        let result_path = dir.join("晴天.mp3");
        std::fs::write(&result_path, b"audio").unwrap();
        let (attempt_id, _) = app.begin_download_attempt(&music);
        app.record_download_result(
            &music,
            "320k",
            attempt_id,
            &Ok(result_path.to_string_lossy().to_string()),
        );
        let tasks = app.data.get_download_list();
        assert_eq!(tasks[0]["status"], "completed");
        assert_eq!(tasks[0]["isComplate"], true);
        assert_eq!(tasks[0]["metadata"]["quality"], "320k");
        assert_eq!(tasks[0]["metadata"]["fileName"], "晴天.mp3");
        assert_eq!(app.queue_download_task(&music, "128k"), DownloadStartOutcome::AlreadyDone);

        let music2 = json!({"id": "s2", "name": "七里香", "singer": "周杰伦", "source": "kw"});
        let added = app.queue_batch_downloads(&[music.clone(), music2.clone()], "flac");
        assert_eq!(added.len(), 1);
        assert_eq!(added[0].0["id"], json!("s2"));
        assert_eq!(added[0].1, "flac");
        assert_eq!(app.data.get_download_list().len(), 2);

        // 分享标题/详情页链接（toOldMusicInfo 字段映射）。
        let (title, url) = app.share_music_parts(&music);
        assert_eq!(title, "晴天 - 周杰伦");
        assert_eq!(url, "http://www.kuwo.cn/play_detail/SM1");

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn online_list_scope_state_isolation_and_selected_musics() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-online-scope-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");

        app.search_songs = vec![
            json!({"id": "s1", "name": "晴天", "source": "kw"}),
            json!({"id": "s2", "name": "七里香", "source": "tx"}),
        ];
        app.songlist_detail_songs = vec![
            json!({"id": "d1", "name": "稻香", "source": "wy"}),
            json!({"id": "d2", "name": "夜曲", "source": "kg"}),
            json!({"id": "d3", "name": "告白气球", "source": "mg"}),
        ];

        // 搜索与歌单详情各自独立：同一套 OnlineList 多选/区间/全选判定按 scope 隔离。
        app.online_enter_multi("search", 0);
        app.online_select_row("search", 1, 2);
        assert_eq!(app.search_ui.selected, vec![0, 1]);
        assert!(app.search_ui.select_all);
        assert!(app.leaderboard_ui.selected.is_empty());
        assert!(app.songlist_detail_ui.selected.is_empty());

        app.online_enter_multi("songlist_detail", 1);
        app.online_switch_select_mode("songlist_detail", "range");
        app.online_select_row("songlist_detail", 2, 3);
        assert_eq!(app.songlist_detail_ui.selected, vec![1, 2]);
        assert_eq!(app.songlist_detail_ui.prev_select_index, Some(1));
        let picked: Vec<String> = app
            .online_selected_musics("songlist_detail")
            .iter()
            .filter_map(|m| m.get("id").and_then(Value::as_str).map(str::to_string))
            .collect();
        assert_eq!(picked, vec!["d2", "d3"]);

        // 追加页保留选中并复位 selectAll；替换页清空选中；不影响其他 scope。
        app.online_after_list_update("search", true);
        assert_eq!(app.search_ui.selected, vec![0, 1]);
        assert!(!app.search_ui.select_all);
        app.online_after_list_update("songlist_detail", false);
        assert!(app.songlist_detail_ui.selected.is_empty());
        assert_eq!(app.search_ui.selected, vec![0, 1]);

        app.reset_online_ui("search");
        assert!(app.search_ui.selected.is_empty());
        assert!(!app.search_ui.multi_mode);
        assert!(app.songlist_detail_ui.multi_mode);

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mylist_musiclist_search_multi_position_and_temp_queue_follow_b27_rules() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-mylist-controller-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");

        app.list
            .list_create(
                &app.data,
                0,
                &[json!({"id": "u_test", "name": "测试列表", "locationUpdateTime": null})],
            )
            .unwrap();
        let songs = vec![
            json!({"id": "m0", "name": "Alpha 周杰伦", "singer": "X", "source": "kw", "interval": "03:10", "meta": {"albumName": "A"}}),
            json!({"id": "m1", "name": "Beta", "singer": "周杰伦", "source": "kw", "interval": "03:20", "meta": {"albumName": "B"}}),
            json!({"id": "m2", "name": "Gamma", "singer": "Y", "source": "tx", "interval": "03:30", "meta": {"albumName": "周杰伦专辑"}}),
            json!({"id": "m3", "name": "周", "singer": "杰", "source": "wy", "interval": "03:40", "meta": {"albumName": "伦"}}),
        ];
        app.list.list_music_add(&app.data, "u_test", songs, "bottom").unwrap();
        app.switch_mylist("u_test");
        assert_eq!(app.mylist_songs.len(), 4);
        assert_eq!(app.mylist_play_index(), -1);

        // 搜索分组顺序：name → singer → album → 模糊（regex 跨字段字符匹配），且空关键字清空结果。
        app.set_mylist_search_keyword("周杰伦");
        let ids: Vec<String> = app
            .mylist_search_musics()
            .iter()
            .map(|m| m["id"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(ids, vec!["m0", "m1", "m2", "m3"]);
        app.set_mylist_search_keyword("");
        assert!(app.mylist_search_indices.is_empty());
        // 模糊匹配跨 name+singer+album 按字符顺序命中（原版 `.` 通配正则），且不重复收录完全匹配项。
        app.set_mylist_search_keyword("周杰伦X");
        let ids: Vec<String> = app
            .mylist_search_musics()
            .iter()
            .map(|m| m["id"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(ids, vec!["m0"]);
        app.set_mylist_search_keyword("周伦");
        assert_eq!(app.mylist_search_indices.len(), 4);

        // 多选：进入多选选中当前行；区间正向/反向按原版 slice 顺序；全选/反选；退出保留 selectMode。
        app.mylist_enter_multi(1);
        assert!(app.mylist_ui.multi_mode);
        assert_eq!(app.mylist_ui.selected, vec![1]);
        app.mylist_switch_select_mode("range");
        app.mylist_select_row(3, 4);
        assert_eq!(app.mylist_ui.selected, vec![1, 2, 3]);
        assert!(!app.mylist_ui.select_all);
        app.mylist_select_row(0, 4);
        assert_eq!(app.mylist_ui.selected, vec![1, 0]);
        assert!(!app.mylist_ui.select_all);
        app.mylist_enter_multi(2);
        app.mylist_select_all(true);
        assert_eq!(app.mylist_ui.selected, vec![0, 1, 2, 3]);
        assert!(app.mylist_ui.select_all);
        app.mylist_select_all(false);
        assert!(app.mylist_ui.selected.is_empty());
        app.mylist_exit_multi();
        assert!(!app.mylist_ui.multi_mode);
        assert!(app.mylist_ui.selected.is_empty());
        assert_eq!(app.mylist_ui.select_mode, "range");

        // 移除歌曲后搜索结果随列表刷新；调整位置按 0 基索引移动单曲/批量。
        app.remove_mylist_ids(&["m2".to_string()]).unwrap();
        assert_eq!(app.mylist_songs.len(), 3);
        assert!(app.mylist_songs.iter().all(|m| m["id"] != "m2"));
        app.update_mylist_position(0, &["m3".to_string()]).unwrap();
        assert_eq!(app.mylist_songs[0]["id"], json!("m3"));
        app.mylist_ui.selected = vec![0, 1];
        app.update_mylist_position(1, &["m3".to_string(), "m0".to_string()]).unwrap();
        assert!(app.mylist_ui.selected.is_empty());

        // 不喜欢写入 DislikeCore 并可查询。
        let disliked = json!({"id": "d0", "name": "晴天", "singer": "周杰伦", "source": "kw"});
        assert!(!app.music_disliked(&disliked));
        app.add_dislike_music(&disliked).unwrap();
        assert!(app.music_disliked(&disliked));

        // 稍后播放队列：仅入队（原版 addTempPlayList 不会自动起播）；
        // next_or_prev(1) 与自动切歌优先消费队首，且消费后当前曲目/队列索引同步更新。
        let first = json!({"id": "m3", "name": "周", "singer": "杰", "source": "wy", "interval": "03:40", "meta": {"albumName": "伦"}});
        assert!(app.add_play_later("u_test", &[first.clone()]).is_none());
        assert!(app.current_music.is_none());
        let second = json!({"id": "m0", "name": "Alpha 周杰伦", "singer": "X", "source": "kw", "interval": "03:10", "meta": {"albumName": "A"}});
        let third = json!({"id": "m1", "name": "Beta", "singer": "周杰伦", "source": "kw", "interval": "03:20", "meta": {"albumName": "B"}});
        assert!(app.add_play_later("u_test", &[second, third]).is_none());
        assert_eq!(app.temp_play_list.len(), 3);
        let req = app.next_or_prev(1, false).expect("下一曲优先消费稍后播放");
        assert_eq!(req.music_info["id"], json!("m3"));
        assert_eq!(app.temp_play_list.len(), 2);
        assert_eq!(app.queue_list_id.as_deref(), Some("u_test"));
        assert_eq!(app.current_music.as_ref().map(|m| m["id"].clone()), Some(json!("m3")));
        assert!(app.mylist_play_index() >= 0);
        let next = app.next_or_prev(1, false).expect("继续消费稍后播放队首");
        assert_eq!(next.music_info["id"], json!("m0"));
        assert_eq!(app.temp_play_list.len(), 1);

        // 滚动位置持久化到当前列表。
        app.save_mylist_position(321.0);
        assert_eq!(app.mylist_saved_position(), 321.0);
        app.switch_mylist("love");
        app.switch_mylist("u_test");
        assert_eq!(app.mylist_saved_position(), 321.0);

        // OnlineList scope 映射到 mylist 状态，共享弹窗读取同一份歌曲与选中集。
        assert_eq!(app.online_songs("mylist").len(), app.mylist_songs.len());
        app.mylist_ui.selected = vec![1];
        let picked = app.online_selected_musics("mylist");
        assert_eq!(picked.len(), 1);
        assert_eq!(app.online_ui("mylist").selected, vec![1]);
        assert!(app.mylist_menu_can_source_detail(&json!({"source": "kw", "name": "x", "meta": {"songId": "SM1"}})));
        assert!(!app.mylist_menu_can_source_detail(&json!({"source": "local", "name": "x", "meta": {}})));

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn mylist_drawer_manage_list_rename_create_remove_sort_and_duplicate_dialog() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-mylist-manage-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");

        // 新建位置/时间与列表菜单可用规则（love 禁止重命名/移除）。
        let now = 1_700_000_000_000i64;
        app.create_user_list_at(0, "歌单A", now).unwrap();
        app.create_user_list_at(1, "歌单B", now + 1).unwrap();
        let tabs = app.list_tabs();
        let ids: Vec<&str> = tabs.iter().filter_map(|t| t["id"].as_str()).collect();
        assert_eq!(ids, vec!["love", &format!("userlist_{now}"), &format!("userlist_{}", now + 1)]);
        assert_eq!(tabs[1]["name"], json!("歌单A"));
        assert_eq!(tabs[1]["locationUpdateTime"], json!(now));
        assert_eq!(app.mylist_list_menu_flags(0), (false, false));
        assert_eq!(app.mylist_list_menu_flags(1), (true, true));
        assert_eq!(app.mylist_list_menu_flags(9), (false, false));

        // 重命名保留 id/locationUpdateTime 等字段。
        let list_a = format!("userlist_{now}");
        let list_b = format!("userlist_{}", now + 1);
        app.rename_user_list(&list_a, "改名A").unwrap();
        let tabs = app.list_tabs();
        assert_eq!(tabs[1]["name"], json!("改名A"));
        assert_eq!(tabs[1]["id"], json!(list_a));
        assert_eq!(tabs[1]["locationUpdateTime"], json!(now));

        // 准备两首重复对：七里香(3:00, 5:00)、晴天(3:20, 4:00)。
        let songs = vec![
            json!({"id": "s1", "name": "晴天", "singer": "周杰伦", "source": "kw", "interval": "03:20", "meta": {"albumName": "叶惠美"}}),
            json!({"id": "s2", "name": "晴天 (Live)", "singer": "周杰伦", "source": "kw", "interval": "04:00", "meta": {"albumName": ""}}),
            json!({"id": "s3", "name": "七里香", "singer": "周杰伦", "source": "kw", "interval": "03:00", "meta": {"albumName": "七里香"}}),
            json!({"id": "s4", "name": "七里香", "singer": "周杰伦", "source": "wy", "interval": "05:00", "meta": {"albumName": "七里香"}}),
        ];
        app.list.list_music_add(&app.data, &list_a, songs, "top").unwrap();
        app.switch_mylist(&list_a);
        assert_eq!(app.mylist_songs.len(), 4);

        // 排序歌曲：时长升序并按 position=0 整体重排落库，结束后 fetching 复位。
        app.sort_list_songs(&list_a, "time", "up").unwrap();
        let order: Vec<&str> = app.mylist_songs.iter().filter_map(|m| m["id"].as_str()).collect();
        assert_eq!(order, vec!["s3", "s1", "s2", "s4"]);
        assert!(!app.list.state.fetching_list_status.get(&list_a).copied().unwrap_or(false));
        let on_disk: Vec<String> = app.data.get_list_musics(&list_a).iter().map(|m| js_string(m.get("id"))).collect();
        assert_eq!(on_disk, vec!["s3", "s1", "s2", "s4"]);

        // 重复歌曲弹窗：打开时按重复组过滤并分组排序；选择顺序与播放定位/移除按原版规则。
        app.open_duplicate_music(&list_a, "改名A");
        assert_eq!(app.duplicate_list_name, "改名A");
        let dup_ids: Vec<&str> = app.duplicate_items.iter().map(|it| it.id.as_str()).collect();
        assert_eq!(dup_ids, vec!["s3", "s4", "s1", "s2"]);
        app.duplicate_toggle(0);
        app.duplicate_toggle(2);
        assert!(app.duplicate_is_selected(&app.duplicate_items[0]));
        assert!(app.duplicate_is_selected(&app.duplicate_items[2]));
        assert_eq!(app.duplicate_selected_ids(), vec!["s3".to_string(), "s1".to_string()]);
        let (play_list_id, play_list, pos) = app.duplicate_play_target(3).expect("找到原列表位置");
        assert_eq!(play_list_id, list_a);
        assert_eq!(play_list[pos]["id"], json!("s2"));
        // 重复点击取消选择。
        app.duplicate_toggle(2);
        assert_eq!(app.duplicate_selected_ids(), vec!["s3".to_string()]);

        // 未选中单条移除：成对移除组内两条，并同步从 storage 删除。
        app.duplicate_selected.clear();
        let removed = app.duplicate_remove_single_local(0);
        let removed_ids: Vec<&str> = removed.iter().map(|it| it.id.as_str()).collect();
        assert_eq!(removed_ids, vec!["s3", "s4"]);
        assert_eq!(app.duplicate_items.len(), 2);
        let remove_res = app.list.list_music_remove(&app.data, &list_a, &removed_ids.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert!(remove_res.is_ok());
        assert_eq!(app.data.get_list_musics(&list_a).len(), 2);

        // 批量移除确认后的本地清理：选中一条会按 handleRemoveList 把同组 2 条都从弹窗移除（原版行为）。
        app.duplicate_toggle(0);
        assert_eq!(app.duplicate_selected_ids(), vec!["s1".to_string()]);
        app.duplicate_cleanup_after_bulk();
        assert!(app.duplicate_items.is_empty());
        assert!(app.duplicate_selected.is_empty());

        // 关闭弹窗清空状态。
        app.close_duplicate_music();
        assert!(app.duplicate_list_id.is_empty());
        assert!(app.duplicate_items.is_empty());

        // 抽屉列表独立滚动位置与歌曲滚动位置互不影响。
        app.save_mylist_position(111.0);
        app.save_mylist_list_position(222.0);
        assert_eq!(app.mylist_saved_position(), 111.0);
        assert_eq!(app.mylist_list_saved_position(), 222.0);

        // 删除非激活列表不影响当前列表；删除激活列表回退 love 并清空当前搜索/多选状态。
        app.remove_user_list(&list_b).unwrap();
        assert_eq!(app.mylist_id, list_a);
        app.set_mylist_search_keyword("晴天");
        app.mylist_enter_multi(0);
        app.remove_user_list(&list_a).unwrap();
        assert_eq!(app.mylist_id, "love");
        assert!(app.mylist_search_keyword.is_empty());
        assert!(!app.mylist_ui.multi_mode);
        assert!(app.list_tabs().iter().all(|t| t["id"] != json!(list_a)));
        assert!(app.data.get_list_musics(&list_a).is_empty());

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mylist_list_actions_import_export_local_scan_and_choose_path_core() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-mylist-file-actions-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");

        // 菜单可用态：收藏仅本地导入可用；带在线歌单/榜单来源的用户列表才启用同步；fetching 禁用本地文件与同步。
        assert_eq!(app.mylist_list_menu_state(0), MylistListMenuState {
            rename_enabled: false,
            sync_enabled: false,
            local_file_enabled: true,
            remove_enabled: false,
        });
        let now = 1_700_000_010_000i64;
        app.create_user_list_at(0, "列表A", now).unwrap();
        let list_a = format!("userlist_{now}");
        let tabs = app.list_tabs();
        assert_eq!(tabs.get(1).and_then(|i| i["id"].as_str()), Some(list_a.as_str()));
        assert_eq!(app.mylist_list_menu_state(1), MylistListMenuState {
            rename_enabled: true,
            sync_enabled: false,
            local_file_enabled: true,
            remove_enabled: true,
        });
        // 写入在线来源与 sourceListId 后启用同步；榜单 board__ 前缀也属于可同步范围。
        let all = app.data.get_user_lists();
        let mut next_all = all.clone();
        for item in &mut next_all {
            if item.get("id").and_then(Value::as_str) == Some(&list_a) {
                item["source"] = json!("kw");
                item["sourceListId"] = json!("12345");
            }
        }
        app.list.state.user_list = next_all.clone();
        app.list.state.all_list = {
            let mut list = vec![json!({"id": "love", "name": "我的收藏"})];
            list.extend(next_all);
            list
        };
        assert!(app.mylist_list_menu_state(1).sync_enabled);
        assert_eq!(app.mylist_sync_target(1), Some((
            list_a.clone(),
            "列表A".to_string(),
            "kw".to_string(),
            "12345".to_string(),
        )));
        app.list.set_fetching_list_status(&list_a, true);
        let fetching_state = app.mylist_list_menu_state(1);
        assert!(!fetching_state.local_file_enabled);
        assert!(!fetching_state.sync_enabled);
        app.list.set_fetching_list_status(&list_a, false);

        // 导出单个列表为 playListPart_v2 `.lxmc`（gzip JSON），歌曲与列表信息完整。
        let songs = vec![
            json!({"id": "kw_1", "name": "晴天", "singer": "周杰伦", "source": "kw", "interval": "04:29", "meta": {}}),
            json!({"id": "kw_2", "name": "七里香", "singer": "周杰伦", "source": "kw", "interval": "04:59", "meta": {}}),
        ];
        app.list.list_music_add(&app.data, &list_a, songs.clone(), "top").unwrap();
        let export_dir = dir.join("out");
        std::fs::create_dir_all(&export_dir).unwrap();
        let exported_path = app.export_user_list_to_dir(&list_a, "A", export_dir.to_str().unwrap()).unwrap();
        assert!(exported_path.ends_with(&format!("lx_list_part_列表A.lxmc")));
        let exported = crate::core::lxmc::read_lxmc_file(&exported_path).unwrap();
        assert_eq!(exported["type"], "playListPart_v2");
        assert_eq!(exported["data"]["id"], json!(list_a));
        assert_eq!(exported["data"]["list"].as_array().unwrap().len(), 2);

        // 导入到新 ID：按传入 position 插入并保留歌曲。
        let part_new = dir.join("new_part.lxmc");
        crate::core::lxmc::write_lxmc_file(
            part_new.to_str().unwrap(),
            &json!({
                "type": "playListPart_v2",
                "data": {
                    "id": "imported_list",
                    "name": "外部列表",
                    "source": "wy",
                    "sourceListId": "999",
                    "list": [{"id": "wy_1", "name": "夜曲", "singer": "周杰伦", "source": "wy", "interval": "03:46", "meta": {}}]
                }
            }),
        ).unwrap();
        let outcome = app.import_list_path(part_new.to_str().unwrap(), 0, now + 100);
        assert!(matches!(outcome, ImportListOutcome::Created { .. }));
        let tabs = app.list_tabs();
        assert_eq!(tabs[1]["id"], json!("imported_list"));
        assert_eq!(tabs[1]["name"], json!("外部列表"));
        assert_eq!(tabs[2]["id"], json!(list_a));
        assert_eq!(app.data.get_list_musics("imported_list").len(), 1);

        // 冲突：保留本地列表名覆盖歌曲；取消则 ID 追加 __now 作为新列表导入。
        let part_conflict = dir.join("conflict.lxmc");
        crate::core::lxmc::write_lxmc_file(
            part_conflict.to_str().unwrap(),
            &json!({
                "type": "playListPart_v2",
                "data": {"id": list_a, "name": "外部同名", "list": [{"id": "kw_9", "name": "新歌", "source": "kw"}]}
            }),
        ).unwrap();
        let conflict = app.import_list_path(part_conflict.to_str().unwrap(), 1, now + 200);
        let payload = match conflict {
            ImportListOutcome::Conflict { payload, import_name, local_name, .. } => {
                assert_eq!(import_name, "外部同名");
                assert_eq!(local_name, "列表A");
                payload
            }
            other => panic!("expected conflict, got {other:?}"),
        };
        app.overwrite_imported_list(payload.clone()).unwrap();
        let info_a = app.list_tabs().into_iter().find(|i| i["id"] == json!(list_a)).unwrap();
        assert_eq!(info_a["name"], json!("列表A"));
        let overwritten = app.data.get_list_musics(&list_a);
        assert_eq!(overwritten.len(), 1);
        assert_eq!(overwritten[0]["id"], json!("kw_9"));

        let new_id = app.create_conflicting_import_as_new(payload, 2, now + 300).unwrap();
        assert_eq!(new_id, format!("{list_a}__{}", now + 300));
        let created = app.list_tabs().into_iter().find(|i| i["id"] == json!(new_id)).unwrap();
        assert_eq!(created["name"], json!("外部同名"));

        // 非单列表类型返回 UnsupportedType，旧试听列表 ID 被拒绝。
        let setting_path = dir.join("setting.json");
        std::fs::write(&setting_path, r#"{"type":"setting","data":{}}"#).unwrap();
        assert!(matches!(
            app.import_list_path(setting_path.to_str().unwrap(), 0, now + 400),
            ImportListOutcome::UnsupportedType(t) if t == "setting"
        ));
        let legacy_path = dir.join("legacy.lxmc");
        crate::core::lxmc::write_lxmc_file(
            legacy_path.to_str().unwrap(),
            &json!({"type": "playListPart_v2", "data": {"id": "default", "name": "试听列表", "list": []}}),
        ).unwrap();
        assert!(matches!(
            app.import_list_path(legacy_path.to_str().unwrap(), 0, now + 500),
            ImportListOutcome::Failed(_)
        ));

        // 本地扫描应用：加入占位 → 成功元数据更新 → 失败条目移除；结果写入列表并按位置插入。
        let list_c = "local_scan_list";
        app.list.create_list(
            &app.data,
            &json!({"id": list_c, "name": "扫描列表", "position": -1}),
            now + 600,
        ).unwrap();
        let files = vec![
            "/music/a.mp3".to_string(),
            "/music/b.flac".to_string(),
            "/music/bad.mp3".to_string(),
        ];
        let infos = vec![
            json!({"id": "/music/a.mp3", "name": "晴天", "singer": "周杰伦", "source": "local", "interval": "04:29", "meta": {"filePath": "/music/a.mp3", "songId": "/music/a.mp3", "ext": "mp3", "albumName": "叶惠美", "picUrl": ""}}),
            json!({"id": "/music/b.flac", "name": "夜曲", "singer": "周杰伦", "source": "local", "interval": "03:46", "meta": {"filePath": "/music/b.flac", "songId": "/music/b.flac", "ext": "flac", "albumName": "", "picUrl": ""}}),
        ];
        let failed = vec!["/music/bad.mp3".to_string()];
        app.apply_local_scan_result(list_c, files, infos, failed, "top").unwrap();
        let got = app.data.get_list_musics(list_c);
        let ids: Vec<&str> = got.iter().filter_map(|m| m["id"].as_str()).collect();
        assert_eq!(ids.len(), 2);
        assert!(!ids.contains(&"/music/bad.mp3"));
        let loaded_ids: Vec<String> = got.iter().map(|m| js_string(m.get("id"))).collect();
        assert!(loaded_ids.contains(&"/music/a.mp3".to_string()));
        let a = got.iter().find(|m| m["id"] == json!("/music/a.mp3")).unwrap();
        assert_eq!(a["name"], json!("晴天"));
        assert_eq!(a["meta"]["albumName"], json!("叶惠美"));

        // ChoosePath 核心：进入子目录记录上级栈、返回上级、无记录返回权限错误、新建文件夹并进入。
        let browser_root = dir.join("browser");
        let sub = browser_root.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(browser_root.join("a.json"), b"{}").unwrap();
        app.choose_path_dir_only = true;
        app.choose_path_filter = vec!["json".to_string()];
        app.choose_path_cwd = browser_root.to_string_lossy().to_string();
        app.choose_path_enter(sub.to_str().unwrap()).unwrap();
        assert_eq!(app.choose_path_cwd, sub.to_string_lossy());
        app.choose_path_go_up().unwrap();
        assert_eq!(app.choose_path_cwd, browser_root.to_string_lossy());
        assert_eq!(app.choose_path_go_up(), Err("choose_path_permission_denied"));
        app.choose_path_new_folder("新目录").unwrap();
        assert!(app.choose_path_cwd.ends_with("新目录"));
        assert!(app.choose_path_new_folder("a/b").is_err());

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn metadata_edit_and_toggle_source_state_machine() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-meta-toggle-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).unwrap();
        // 本地 mp3 文件（合法最小 ID3v2 头 + 伪音频帧）
        let mp3 = dir.join("歌手 - 歌名.mp3");
        std::fs::create_dir_all(&dir).unwrap();
        let mut bytes = b"ID3\x03\x00\x00\x00\x00\x00\x00".to_vec();
        bytes.extend_from_slice(&[0xff, 0xfb, 0x90, 0x00, 1, 2, 3, 4]);
        std::fs::write(&mp3, bytes).unwrap();
        let local_music = json!({
            "id": mp3.to_string_lossy(),
            "name": "旧歌名",
            "singer": "旧歌手",
            "source": "local",
            "interval": "03:20",
            "meta": {"filePath": mp3.to_string_lossy(), "albumName": "旧专辑"},
        });
        let online_a = json!({"id": "a", "name": "A", "singer": "S", "source": "kw", "interval": "03:00", "meta": {"albumName": "Al"}});
        let online_b = json!({"id": "b", "name": "B", "singer": "S", "source": "wy", "interval": "03:00", "meta": {"albumName": "Al"}});
        app.list
            .list_music_add(&app.data, "u_meta", vec![local_music.clone(), online_a.clone(), online_b.clone()], "bottom")
            .unwrap();
        app.switch_mylist("u_meta");
        assert!(app.mylist_menu_can_edit_metadata(&local_music));
        assert!(!app.mylist_menu_can_edit_metadata(&online_a));

        // 打开标签编辑并应用后台读取结果。
        let (seq, path) = app.open_local_metadata_edit(0).unwrap();
        assert_eq!(path, mp3.to_string_lossy());
        app.apply_metadata_loaded(
            seq,
            Ok(json!({
                "name": "旧歌名", "singer": "旧歌手", "albumName": "旧专辑",
                "pic": "", "lyric": "", "interval": "03:20", "fileName": "歌手 - 歌名.mp3"
            })),
        )
        .unwrap();
        // 文件名解析：歌名 - 艺术家 / 艺术家 - 歌名。
        app.metadata_update_field("name", "x");
        app.metadata_parse_file_name(false);
        assert_eq!(app.metadata_edit_form.name, "歌手");
        assert_eq!(app.metadata_edit_form.singer, "歌名");
        app.metadata_parse_file_name(true);
        assert_eq!(app.metadata_edit_form.name, "歌名");
        assert_eq!(app.metadata_edit_form.singer, "歌手");
        // 150 字符截断与空歌名拦截。
        app.metadata_update_field("name", &"长".repeat(200));
        assert_eq!(app.metadata_edit_form.name.chars().count(), 150);
        app.metadata_update_field("name", "   ");
        assert!(app.metadata_build_save_payload().is_err());
        app.metadata_update_field("name", "新歌名");
        let payload = app.metadata_build_save_payload().unwrap();
        assert_eq!(payload["changedText"], json!(true));
        assert_eq!(payload["changedPic"], json!(false));
        app.apply_metadata_saved(payload["form"].clone());
        assert!(!app.metadata_edit_open);
        assert_eq!(app.mylist_songs[0]["name"], json!("新歌名"));
        assert_eq!(app.mylist_songs[0]["singer"], json!("歌手"));

        // 换源：跨源候选替换并保持原位置。
        let (seq, name, singer) = app.open_toggle_source(1).unwrap();
        assert_eq!((name.as_str(), singer.as_str()), ("A", "S"));
        app.apply_toggle_source_search(
            seq,
            vec![json!({
                "source": "tx",
                "list": [{"songmid": "c", "name": "C", "singer": "S", "interval": "03:00", "albumName": "Al"}]
            })],
        );
        assert_eq!(app.toggle_source_sources, vec!["tx".to_string()]);
        let _ = app.toggle_source_select_play(0).unwrap();
        assert_eq!(app.toggle_source_selected.as_ref().unwrap()["name"], json!("C"));
        assert_eq!(app.temp_play_list.len(), 1);
        assert_eq!(app.toggle_source_confirm_enabled(), true);
        let outcome = app.confirm_toggle_source(false);
        assert_eq!(outcome, ToggleSourceOutcome::Done);
        assert!(app.mylist_songs.iter().all(|m| m["name"] != "A"));
        assert_eq!(app.mylist_songs.len(), 3);
        assert_eq!(app.mylist_songs[1]["name"], json!("C"));

        // 换源命中重复：先要求确认，再移除重复项并替换；当前播放原曲时返回 NeedPlay。
        let dup_old = app.mylist_songs[2].clone();
        let dup_new = app.mylist_songs[1].clone();
        let (seq, _, _) = app.open_toggle_source(2).unwrap();
        app.toggle_source_selected = Some(dup_new.clone());
        app.toggle_source_list_id = "u_meta".to_string();
        app.toggle_source_original = dup_old.clone();
        app.current_music = Some(dup_old.clone());
        app.queue_list_id = Some("u_meta".to_string());
        let _ = seq;
        assert_eq!(app.confirm_toggle_source(false), ToggleSourceOutcome::NeedDuplicateConfirm);
        let outcome = app.confirm_toggle_source(true);
        assert!(matches!(outcome, ToggleSourceOutcome::NeedPlay { .. }));
        assert_eq!(app.mylist_songs.len(), 2);
        assert!(app.mylist_songs.iter().any(|m| m["id"] == dup_new["id"]));

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_page_actions_logs_and_license_surface_follow_b27() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-download-page-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");

        // 三个任务：运行中、失败、已完成（带真实文件）。
        let done_file = dir.join("done.mp3");
        std::fs::write(&done_file, b"mp3").unwrap();
        let task = |id: &str, status: &str, done: bool, path: &str| -> Value {
            json!({
                "id": id, "isComplate": done, "status": status, "statusText": "",
                "progress": 0, "downloaded": 12288, "total": 24576, "speed": "1.0 KB/s",
                "metadata": {
                    "quality": "320k", "fileName": "A - S.mp3", "filePath": path,
                    "musicInfo": {"id": id, "name": "A", "singer": "S", "source": "kw", "interval": "03:00"}
                }
            })
        };
        app.data
            .save_download_list(&[
                task("a", "run", false, ""),
                task("b", "error", false, ""),
                task("c", "complete", true, &done_file.to_string_lossy()),
            ])
            .unwrap();

        // 流式进度：running 任务按百分比更新 downloaded/total/speed。
        let (progress_attempt, progress_cancel) =
            app.begin_download_attempt(&json!({"id":"a","name":"A"}));
        app.record_download_progress(
            &json!({"id":"a","name":"A"}),
            "320k",
            progress_attempt,
            12288.0,
            24576.0,
            "2.0 KB/s",
        );
        let running = app.downloads_snapshot().into_iter().find(|t| t["id"] == "a").unwrap();
        assert_eq!(running["progress"], json!(50.0));
        assert_eq!(running["speed"], json!("2.0 KB/s"));

        // 暂停/恢复/重试状态机：暂停会立刻取消在途令牌并忽略迟到进度。
        assert!(app.download_pause_task("a"));
        assert!(progress_cancel.load(Ordering::SeqCst));
        app.record_download_progress(
            &json!({"id":"a","name":"A"}),
            "320k",
            progress_attempt,
            24576.0,
            24576.0,
            "9.0 KB/s",
        );
        let paused = app.downloads_snapshot().into_iter().find(|t| t["id"] == "a").unwrap();
        assert_eq!(paused["status"], "pause");
        assert_eq!(paused["progress"], json!(50.0));
        assert!(!app.download_pause_task("a"));
        let resumed = app.download_prepare_resume("a", false).expect("resume paused");
        assert_eq!(resumed.0, "a");
        assert_eq!(resumed.2, "320k");
        let retried = app.download_prepare_resume("b", true).expect("retry error");
        assert_eq!(retried.0, "b");
        assert!(app.download_prepare_resume("b", true).is_none());
        assert!(!app.download_prepare_resume("c", true).is_some());
        // 全部暂停/全部继续。
        app.download_pause_all();
        assert_eq!(app.downloads_snapshot().iter().filter(|t| t["status"] == "pause").count(), 2);
        let all = app.download_prepare_resume_all();
        assert_eq!(all.len(), 2);
        // 未完成任务排序只能在未完成段内交换。
        assert!(app.download_move_task("b", "up"));
        assert_eq!(app.downloads_snapshot()[0]["id"], "b");
        assert!(!app.download_move_task("c", "up"));
        // 清空已完成：只移除任务，不删文件。
        assert_eq!(app.download_clear_completed(), 1);
        assert!(!app.downloads_snapshot().iter().any(|t| t["id"] == "c"));
        assert!(done_file.exists());
        // 删除任务：删除对应已完成文件。
        app.data
            .save_download_list(&[task("d", "complete", true, &done_file.to_string_lossy())])
            .unwrap();
        assert!(app.download_remove_task("d"));
        assert!(!done_file.exists());

        // 下载目录写探针与默认目录重置。
        let custom = dir.join("my-downloads");
        app.download_apply_dir(&custom.to_string_lossy()).unwrap();
        assert_eq!(app.download_dir_display(), custom.to_string_lossy());
        app.download_apply_dir("").unwrap();
        assert!(app.download_dir_display().ends_with("downloads"));

        // 日志分类：四类固定文件分段读取，空分类给空提示。
        app.runtime_log.error("global error line");
        app.runtime_log.source("source line");
        app.load_log_category("global_error");
        assert!(app.log_modal_open);
        assert!(app.log_modal_has_text);
        assert_eq!(app.log_modal_title, "全局错误");
        assert!(app.log_text.contains("==== 全局错误 ===="));
        assert!(app.log_text.contains("global error line"));
        assert!(!app.log_text.contains("source line"));
        app.load_log_category("source_api");
        assert_eq!(app.log_modal_title, "音源日志");
        assert!(app.log_text.contains("==== 音源日志 ===="));
        assert!(app.log_text.contains("source line"));
        assert_eq!(app.clear_all_runtime_logs(), 4);
        assert!(!app.log_modal_open);
        app.load_log_category("all");
        assert_eq!(app.log_text, "日志是空的哦~");
        assert!(!app.log_modal_has_text);

        // 离线授权：未激活摘要 + 无效激活码不落库。
        let (device, status, activated, revoked) = app.license_summary();
        assert!(!device.is_empty());
        assert_eq!(status, "未激活（音源不可用）");
        assert!(!activated && !revoked);
        assert!(app.activate_license_text("not-a-license").is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }


    #[test]
    fn source_online_import_delete_confirm_and_update_alert_follow_b27() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-source-manage-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");

        assert_eq!(
            AppController::normalize_online_source_url("  https://example.com/a.js  "),
            Some("https://example.com/a.js".to_string())
        );
        assert_eq!(AppController::normalize_online_source_url("ftp://x"), None);
        assert_eq!(AppController::normalize_online_source_url(""), None);

        assert!(app.open_source_online_import());
        app.set_source_online_url("not-a-url");
        assert!(app.begin_source_online_fetch().is_none());
        assert!(app.source_online_url.is_empty());

        app.set_source_online_url("https://example.com/source.js");
        assert_eq!(app.begin_source_online_fetch().as_deref(), Some("https://example.com/source.js"));
        assert!(app.source_online_loading);
        let err = app.apply_source_online_result(Err("网络请求失败".into())).unwrap_err();
        assert!(err.contains("自定义源导入失败"));
        assert!(app.source_online_open);
        assert!(!app.source_online_loading);

        app.source_online_loading = true;
        let err = app.apply_source_online_result(Ok("x".repeat(9_000_001))).unwrap_err();
        assert!(err.contains("音源文件过大"));
        assert!(app.source_online_open);

        let script = "/**\n * @name 在线测试源\n * @description desc\n * @author tester\n * @homepage https://example.com\n * @version 1.0.0\n */\nconsole.log(1)";
        app.source_online_loading = true;
        assert!(app.apply_source_online_result(Ok(script.to_string())).is_ok());
        assert!(!app.source_online_open);
        assert_eq!(app.status_text, "导入成功 🎉");
        let imported = app.source_list().into_iter().find(|s| s["name"] == "在线测试源").expect("imported source");
        let id = imported["id"].as_str().unwrap().to_string();

        app.set_source_online_url("https://example.com/x.js");
        app.begin_source_online_fetch();
        app.close_source_online_import();
        assert!(!app.source_online_open);
        assert!(!app.source_online_loading);

        assert!(app.set_source_update_alert(&id, false));
        let listed = app.source_list().into_iter().find(|s| s["id"] == id.as_str()).unwrap();
        assert_eq!(listed["allowShowUpdateAlert"], Value::Bool(false));
        assert!(app.remove_source_by_id(&id));
        assert!(!app.source_list().iter().any(|s| s["id"] == id.as_str()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn play_detail_add_list_prepares_current_music_scope() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-playdetail-add-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");
        assert!(app.begin_play_detail_add_list().is_none());
        app.current_music = Some(json!({"id": "kw_1", "name": "晴天", "singer": "周杰伦", "source": "kw"}));
        let title = app.begin_play_detail_add_list().expect("title");
        assert_eq!(title, "添加 晴天 到...");
        assert_eq!(app.online_scope, "playdetail");
        assert_eq!(app.play_detail_add_music.as_ref().unwrap()["id"], "kw_1");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_wifi_pause_and_auto_retry_backoff_follow_b27() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-dl-retry-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");
        let music = json!({"id": "kw_retry", "name": "晴天", "singer": "周杰伦", "source": "kw"});
        app.data
            .save_download_list(&[json!({
                "id": "kw_retry", "isComplate": false, "status": "waiting", "statusText": "等待中",
                "progress": 0, "downloaded": 0, "total": 0, "speed": "",
                "metadata": {"quality": "320k", "fileName": "", "filePath": "", "musicInfo": music}
            })])
            .unwrap();

        assert!(AppController::is_network_download_error("网络请求失败：timeout"));
        assert!(AppController::is_network_download_error("下载失败：HTTP 503"));
        assert!(!AppController::is_network_download_error("下载失败：HTTP 404"));
        assert_eq!(AppController::download_retry_delay_ms(0), 1000);
        assert_eq!(AppController::download_retry_delay_ms(1), 3000);
        assert_eq!(AppController::download_retry_delay_ms(2), 9000);

        // 仅 WiFi 拦截：置暂停 + 原版 statusKey/statusText。
        assert!(app.mark_download_wifi_paused(&music));
        let task = app.downloads_snapshot().into_iter().find(|t| t["id"] == "kw_retry").unwrap();
        assert_eq!(task["status"], "pause");
        assert_eq!(task["statusKey"], "dl_status_wifi_paused");
        assert_eq!(task["statusText"], "非 WiFi 环境，已暂停");

        // 自动重试：状态置 waiting、retryCount+1、写入 waiting 文案并进延迟队列。
        let (retry_attempt, _) = app.begin_download_attempt(&music);
        assert!(retry_attempt > 0);
        assert_eq!(app.downloads_snapshot()[0]["status"], "run");
        assert!(app.maybe_schedule_download_retry(&music, "320k", "读取下载数据失败：reset"));
        let task = app.downloads_snapshot().into_iter().find(|t| t["id"] == "kw_retry").unwrap();
        assert_eq!(task["status"], "waiting");
        assert_eq!(task["retryCount"], 1);
        assert_eq!(task["statusText"], "等待重试 1/3");
        assert_eq!(app.download_retry_due.len(), 1);
        // 未到期不取；到期后取出一次。
        assert!(app.take_due_download_retries().is_empty());
        app.download_retry_due[0].0 = std::time::Instant::now() - std::time::Duration::from_millis(1);
        let due = app.take_due_download_retries();
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].0["id"], "kw_retry");
        assert!(app.take_due_download_retries().is_empty());

        // 手动暂停会清掉未到期重试。
        assert!(app.maybe_schedule_download_retry(&music, "320k", "网络请求失败"));
        assert_eq!(app.download_retry_due.len(), 1);
        assert!(app.download_pause_task("kw_retry"));
        assert!(app.download_retry_due.is_empty());

        // 重试上限 3 次后不再排重试；非网络错误/关闭开关也不重试。
        app.data.save_download_list(&[json!({
            "id": "kw_retry", "isComplate": false, "status": "error", "retryCount": 3,
            "metadata": {"quality": "320k", "musicInfo": music}
        })]).unwrap();
        assert!(!app.maybe_schedule_download_retry(&music, "320k", "网络请求失败"));
        app.data.save_download_list(&[json!({
            "id": "kw_retry", "isComplate": false, "status": "error", "retryCount": 0,
            "metadata": {"quality": "320k", "musicInfo": music}
        })]).unwrap();
        assert!(!app.maybe_schedule_download_retry(&music, "320k", "下载失败：HTTP 404"));
        let _ = app.commit_setting_bool("download.autoRetry", false);
        assert!(!app.maybe_schedule_download_retry(&music, "320k", "网络请求失败"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_completed_file_actions_validate_task_and_file() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-dl-open-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");
        let file = dir.join("song.mp3");
        std::fs::write(&file, b"mp3").unwrap();
        let path = file.to_string_lossy().to_string();
        app.data
            .save_download_list(&[
                json!({"id": "done", "isComplate": true, "metadata": {"filePath": path, "musicInfo": {"name": "晴天"}}}),
                json!({"id": "running", "isComplate": false, "metadata": {"filePath": path, "musicInfo": {"name": "x"}}}),
                json!({"id": "missing", "isComplate": true, "metadata": {"filePath": dir.join("gone.mp3").to_string_lossy(), "musicInfo": {"name": "y"}}}),
            ])
            .unwrap();
        let (p, name) = app.download_completed_file_for_action("done").unwrap();
        assert_eq!(p, path);
        assert_eq!(name, "晴天");
        assert_eq!(app.download_completed_file_for_action("running").unwrap_err(), "文件不存在");
        assert_eq!(app.download_completed_file_for_action("missing").unwrap_err(), "文件已被删除");
        assert_eq!(app.download_completed_file_for_action("nope").unwrap_err(), "文件不存在");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn log_category_clear_probe_and_download_play_prepare() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-log-dlplay-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");
        let logs = dir.join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        app.runtime_log.error("boom");
        app.runtime_log.source("source line");
        std::fs::write(logs.join("notes.txt"), "other\n").unwrap();
        assert!(app.log_dir_writable());
        assert!(!app.log_dir_is_public());
        app.load_log_category("source_api");
        assert_eq!(app.log_modal_category, "source");
        assert_eq!(app.clear_log_modal_category(), 1);
        assert!(logs.join("source.log").exists());
        assert_eq!(std::fs::read_to_string(logs.join("source.log")).unwrap(), "");
        assert!(logs.join("error.log").exists());
        assert!(!std::fs::read_to_string(logs.join("error.log")).unwrap().is_empty());
        assert!(logs.join("notes.txt").exists());
        assert_eq!(app.log_text, "日志是空的哦~");
        assert!(!app.log_modal_has_text);
        assert_eq!(app.status_text, "日志清理完成");

        let file = dir.join("done.mp3");
        std::fs::write(&file, b"mp3").unwrap();
        app.data
            .save_download_list(&[
                json!({"id": "done", "isComplate": true, "metadata": {"filePath": file.to_string_lossy(), "musicInfo": {"name": "晴天"}}}),
                json!({"id": "running", "isComplate": false, "metadata": {"musicInfo": {"name": "x"}}}),
            ])
            .unwrap();
        assert_eq!(app.download_task_for_play("done").unwrap()["id"], json!("done"));
        assert_eq!(app.download_task_for_play("running").unwrap_err(), "文件不存在");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn health_digest_config_prepare_and_export_diagnostics() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-health-digest-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");
        app.save_health_digest_token("");
        assert!(app.prepare_health_digest_upload().is_err());
        app.save_health_digest_token("  ghp_test_token  ");
        assert_eq!(app.health_digest_token, "ghp_test_token");
        let (token, digest) = app.prepare_health_digest_upload().unwrap();
        assert_eq!(token, "ghp_test_token");
        assert_eq!(digest.schema, "lx-health-digest/1");
        app.apply_health_digest_result(&digest, false, Some(401), None);
        assert!(app.health_digest_status.contains("401"));
        let q = app
            .data
            .storage
            .get_data::<Vec<serde_json::Value>>("@health_digest_queue")
            .unwrap();
        assert_eq!(q.len(), 1);
        app.apply_health_digest_result(&digest, true, Some(201), None);
        assert!(app.health_digest_status.contains("成功"));
        let path = app.export_health_diagnostics().unwrap();
        assert!(std::path::Path::new(&path).exists());
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains("lx-health-evidence"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn health_snapshot_rows_classify_sort_and_config_error_text() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-health-page-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");
        app.health_snapshot = json!({
            "_platformSummary": {"wy": {"degraded": true, "activeCount": 0, "deadCount": 1}},
            "_fallbackPlatform": "kw",
            "_platformRisk": {"kw": {"risk": "single-source", "reason": "仅剩单源"}},
            "cxzjaWy": {
                "id": "cxzjaWy", "name": "CXZJA 网易", "maxQuality": "flac",
                "enabled": true, "reqCount": 10, "probeCount": 0,
                "successRate": 0.9, "avgTime": 123.4, "healthScore": 8.2,
                "state": "closed", "lastUsedAt": chrono::Utc::now().timestamp_millis(),
                "probeEtaMs": 125000,
                "qualityShortCircuit": {"320k": true},
                "byQuality": {
                    "320k": {"req": 2, "success": 1, "fail": 1, "avgTime": 210, "state": "closed"}
                }
            },
            "offSrc": {
                "id": "offSrc", "name": "Off", "maxQuality": "128k",
                "enabled": false, "reqCount": 1, "successRate": 0.0,
                "healthScore": -6.0, "offReason": "USER_OFF"
            }
        });
        app.rebuild_health_rows();
        assert_eq!(app.health_sources.len(), 2);
        assert_eq!(app.health_sources[0]["id"], json!("cxzjaWy"));
        assert_eq!(app.health_sources[0]["state"], json!("可用"));
        assert_eq!(app.health_sources[0]["rate"], json!("90%"));
        assert_eq!(app.health_sources[0]["time"], json!("123ms"));
        assert_eq!(app.health_sources[0]["score"], json!("8.2"));
        assert_eq!(app.health_sources[0]["shortQualities"], json!("320K"));
        assert_eq!(app.health_sources[0]["eta"], json!("下次探测约 3 分钟后"));
        let short = app.health_sources[0]["shortActions"].as_array().unwrap();
        assert_eq!(short[0]["quality"], json!("320k"));
        assert!(short[0]["label"].as_str().unwrap().contains("320K"));
        let matrix = app.health_sources[0]["matrix"].as_array().unwrap();
        assert_eq!(matrix.len(), 4);
        assert!(matrix[1]["text"].as_str().unwrap().contains("请求 2"));
        assert_eq!(matrix[1]["tone"], json!("normal"));
        assert_eq!(app.health_summary.available, 1);
        assert_eq!(app.health_summary.off, 1);
        assert!(app.health_banners.contains("网易"));
        assert!(app.health_banners.contains("酷我"));
        assert!(app.health_banner_risk.contains("single-source"));
        assert!(app.health_banner_risk.contains("仅剩单源"));
        app.toggle_health_expanded("cxzjaWy");
        assert!(app.health_expanded_id.as_deref() == Some("cxzjaWy"));
        app.rebuild_health_rows();
        assert_eq!(app.health_sources[0]["expanded"], json!(true));
        app.toggle_health_expanded("cxzjaWy");
        app.rebuild_health_rows();
        assert_eq!(app.health_sources[0]["expanded"], json!(false));
        let report = app.refresh_health_report();
        assert!(!report.is_empty());
        assert!(app.health_diag_has);
        assert!(app.health_diag_coverage.contains("7 天") || app.health_diag_coverage.contains("覆盖"));
        assert!(!app.health_diag_collapsed.is_empty());
        assert!(!app.health_diag_detail.is_empty());
        app.toggle_health_diag();
        assert!(app.health_diag_open);
        // 配置预设与恢复默认：数值按 spec.default、开关按 bool_config_default。
        app.health_config_data = Some(json!({"cacheTtlMs": 21_600_000.0, "verifyDelivery": false}));
        app.health_config_inputs.insert("cacheTtlMs".into(), "24".into());
        app.health_config_bools.insert("verifyDelivery".into(), json!(false));
        app.health_config_set_preset("cacheTtlMs", "6");
        assert_eq!(app.health_config_inputs.get("cacheTtlMs").map(String::as_str), Some("6"));
        app.health_config_restore_defaults();
        assert_eq!(app.health_config_inputs.get("cacheTtlMs").map(String::as_str), Some("6"));
        assert_eq!(app.health_config_bools.get("verifyDelivery"), Some(&json!(true)));
        assert_eq!(app.health_sources[1]["state"], json!("已关闭"));
        assert_eq!(app.health_sources[1]["reason"], json!("手动关闭"));
        assert_eq!(AppController::health_config_error_text("above-total-budget"), "不能超过竞速总预算");
        app.save_health_digest_token("tok");
        app.health_config_data = None;
        app.save_health_config();
        assert_eq!(app.health_config_error, "保存失败");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn official_version_once_modal_and_play_count_persistence() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-official-playcount-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");
        let _ = app.data.save_official_version_shown(None);

        assert!(app.begin_official_version_check());
        assert!(!app.begin_official_version_check());
        let modal = app.apply_official_version_result(Ok("1.9.5".into()), true);
        assert_eq!(modal, Some(("1.9.5".to_string(), "1.9.4".to_string())));
        assert_eq!(app.official_version_status_text(), "有新版本 ⬆");
        assert!(app.official_version_line().contains("官方最新 v1.9.5（有新版本 ⬆）"));
        // 同一官方版本只弹一次
        assert!(app.begin_official_version_check());
        assert_eq!(app.apply_official_version_result(Ok("1.9.5".into()), true), None);
        assert!(app.begin_official_version_check());
        assert_eq!(app.apply_official_version_result(Err("net".into()), false), None);
        assert!(app.official_version_error);
        assert_eq!(app.official_version_status_text(), "获取失败");
        assert!(app.official_version_line().contains("官方最新 -（获取失败）"));

        let now = 1_700_000_000_000i64;
        app.current_music = Some(json!({"source": "kw", "id": "1"}));
        app.play_count_sync(true, now);
        app.play_count_sync(false, now + 2500);
        assert!(app.play_count_summary_text().contains("累计播放 1 次 · 今日 1 次"));
        let saved: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.join("playCount.json")).expect("saved play count"),
        )
        .unwrap();
        assert_eq!(saved["playedCount"], json!(1));
        assert_eq!(saved["playTime"], json!(2));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clean_cache_real_size_meta_tip_and_permission_reset() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-cache-clean-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");

        for action in ["cache_all", "cache_resource", "cache_url", "cache_lyric", "cache_other_source"] {
            assert!(AppController::cache_action_needs_confirm(action));
        }
        assert!(!AppController::cache_action_needs_confirm("theme_more"));

        std::fs::create_dir_all(dir.join("cache/sub")).unwrap();
        std::fs::write(dir.join("cache/sub/blob.bin"), vec![1u8; 2048]).unwrap();
        assert_eq!(
            app.cache_size_text(),
            format!("当前已用缓存大小：{}", crate::utils::common::size_formate(2048.0))
        );
        assert_eq!(app.cache_meta_tip(), "");
        app.data.save_other_source("src1", &[json!({"id": "a"})]).unwrap();
        app.data
            .save_lyric(&json!({"id": "m1"}), &json!({"lyric": "lrc"}))
            .unwrap();
        assert_eq!(app.cache_meta_tip(), "1 + 1");

        for key in [
            "@notification_tip_enable",
            "@startup_permission_tip",
            "@ignoring_battery_optimization_tip_enable",
        ] {
            app.data.storage.save_data(key, &json!("1")).unwrap();
        }
        app.runtime_log.error("cache log");
        app.perform_setting_action("cache_all");
        assert_eq!(app.status_text, "缓存清理完成");
        assert!(!dir.join("cache/sub/blob.bin").exists());
        assert_eq!(
            app.cache_size_text(),
            format!("当前已用缓存大小：{}", crate::utils::common::size_formate(0.0))
        );
        assert_eq!(app.cache_meta_tip(), "");
        assert_eq!(app.runtime_log.get_logs(None), "");
        for key in [
            "@notification_tip_enable",
            "@startup_permission_tip",
            "@ignoring_battery_optimization_tip_enable",
        ] {
            assert!(app.data.storage.get_data_raw(key).is_none(), "{key} should be reset");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn permission_prompts_and_desktop_lyric_overlay_gate_follow_b27() {
        use crate::core::player::permission_prompt::PermissionPromptKind;
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-permission-prompt-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");

        // 通知权限提醒：未开启时弹三按钮，文案与 zh-cn 一致。
        assert!(app.maybe_show_permission_prompt(PermissionPromptKind::Notification, false));
        assert_eq!(app.permission_prompt_kind, Some(PermissionPromptKind::Notification));
        assert_eq!(app.permission_prompt_title, "通知权限提醒");
        assert!(app.permission_prompt_message.contains("MusicService"));
        let texts = app.permission_prompt_texts.clone().unwrap();
        assert_eq!(
            (texts.never_show.as_str(), texts.disagree.as_str(), texts.agree.as_str()),
            ("不再提醒", "我就不", "去开启")
        );
        // 「不再提醒」写 @notification_tip_enable='1'，toast disagree_tip，后续不再弹。
        assert_eq!(app.on_permission_prompt_never_show(), Some(PermissionPromptKind::Notification));
        assert_eq!(app.data.storage.get_data_raw("@notification_tip_enable"), Some(json!("1")));
        assert_eq!(app.status_text, app.i18n_text("disagree_tip"));
        assert!(!app.maybe_show_permission_prompt(PermissionPromptKind::Notification, false));
        // 重置后（清缓存会删该键）再次可弹；「我就不」不写隐藏位且不残留弹窗。
        crate::core::player::permission_prompt::reset_prompt_hidden(
            &app.data.storage,
            PermissionPromptKind::Notification,
        );
        assert!(app.maybe_show_permission_prompt(PermissionPromptKind::Notification, false));
        assert_eq!(app.on_permission_prompt_disagree(), Some(PermissionPromptKind::Notification));
        assert!(app.data.storage.get_data_raw("@notification_tip_enable").is_none());
        assert!(app.permission_prompt_kind.is_none());

        // 电池优化提醒：按钮为「去设置」(agree_to)。
        assert!(app.maybe_show_permission_prompt(PermissionPromptKind::BatteryOptimization, false));
        assert_eq!(app.permission_prompt_title, "后台运行权限设置提醒");
        assert_eq!(app.permission_prompt_texts.as_ref().unwrap().agree, "去设置");
        assert_eq!(
            app.on_permission_prompt_agree(),
            Some(PermissionPromptKind::BatteryOptimization)
        );
        assert!(!app.maybe_show_permission_prompt(PermissionPromptKind::BatteryOptimization, true));

        // 通知门禁暂存首次播放请求：处理完通知后取出并触发电池/返回播放。
        let req = app
            .prepare_play(
                vec![json!({"id": "m1", "name": "晴天", "singer": "周杰伦", "source": "kw"})],
                0,
                Some("temp"),
            )
            .unwrap();
        app.pending_first_play_request = Some(req);
        app.permission_awaiting_resume = Some(PermissionPromptKind::Notification);
        let now = std::time::Instant::now();
        app.on_permission_resume_event(now);
        assert!(app.poll_permission_resume(now + std::time::Duration::from_millis(500)).is_none());
        // 桌面环境桩为已开启，复查通过且不 toast；取出暂存的首次播放请求。
        assert_eq!(
            app.poll_permission_resume(now + std::time::Duration::from_millis(1200)),
            Some(PermissionPromptKind::Notification)
        );
        assert!(app.poll_permission_resume(now + std::time::Duration::from_millis(2000)).is_none());
        assert!(app.resolve_notification_permission_gate().is_some());
        assert!(app.pending_first_play_request.is_none());

        // 桌面歌词悬浮窗确认框：取消保持关闭并 toast；确认只关闭确认框等待 UI 打开设置。
        app.pending_overlay_permission_prompt = true;
        app.cancel_overlay_permission_prompt();
        assert!(!app.pending_overlay_permission_prompt);
        assert_eq!(
            app.setting.get("desktopLyric.enable").and_then(Value::as_bool),
            Some(false)
        );
        assert_eq!(app.status_text, app.i18n_text("disagree_tip"));
        app.pending_overlay_permission_prompt = true;
        app.confirm_overlay_permission_prompt();
        assert!(!app.pending_overlay_permission_prompt);
        // 桌面（非 Android）开启不拦截：落库 true 并应用显示。
        assert!(app.set_desktop_lyric_enabled(true));
        assert_eq!(
            app.setting.get("desktopLyric.enable").and_then(Value::as_bool),
            Some(true)
        );
        assert!(app.set_desktop_lyric_enabled(false));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_cancel_and_stale_attempt_results_are_discarded() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-dl-cancel-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");
        let music = json!({"id": "c1", "name": "晴天", "singer": "周杰伦", "source": "kw"});
        assert_eq!(app.queue_download_task(&music, "320k"), DownloadStartOutcome::Added);

        // 尝试 1：收到进度后暂停，取消令牌置位，活动代次清除。
        let (attempt1, cancel1) = app.begin_download_attempt(&music);
        app.record_download_progress(&music, "320k", attempt1, 10.0, 100.0, "1 KB/s");
        let task = app.downloads_snapshot().into_iter().find(|t| t["id"] == "c1").unwrap();
        assert_eq!(task["status"], "run");
        assert_eq!(task["progress"], json!(10.0));
        assert!(app.download_pause_task("c1"));
        assert!(cancel1.load(Ordering::SeqCst));
        assert!(!app.download_attempt_matches(&music, attempt1));

        // 迟到的进度与成功结果都属于旧代次，必须被忽略，不得把暂停任务改成 run/完成。
        app.record_download_progress(&music, "320k", attempt1, 100.0, 100.0, "9 KB/s");
        let result_path = dir.join("晴天.mp3");
        std::fs::write(&result_path, b"audio").unwrap();
        app.record_download_result(
            &music,
            "320k",
            attempt1,
            &Ok(result_path.to_string_lossy().to_string()),
        );
        let task = app.downloads_snapshot().into_iter().find(|t| t["id"] == "c1").unwrap();
        assert_eq!(task["status"], "pause");
        assert_eq!(task["isComplate"], json!(false));
        assert_eq!(task["progress"], json!(10.0));

        // 恢复后开始尝试 2：旧代次结果仍无效，新代次结果正常落库并结束尝试。
        let resumed = app.download_prepare_resume("c1", false).expect("resume paused");
        assert_eq!(resumed.0, "c1");
        let (attempt2, cancel2) = app.begin_download_attempt(&music);
        assert!(attempt2 > attempt1);
        assert!(!cancel2.load(Ordering::SeqCst));
        app.record_download_progress(&music, "320k", attempt1, 99.0, 100.0, "8 KB/s");
        app.record_download_progress(&music, "320k", attempt2, 20.0, 100.0, "2 KB/s");
        let task = app.downloads_snapshot().into_iter().find(|t| t["id"] == "c1").unwrap();
        assert_eq!(task["status"], "run");
        assert_eq!(task["progress"], json!(20.0));
        app.record_download_result(
            &music,
            "320k",
            attempt2,
            &Ok(result_path.to_string_lossy().to_string()),
        );
        let task = app.downloads_snapshot().into_iter().find(|t| t["id"] == "c1").unwrap();
        assert_eq!(task["status"], "completed");
        assert_eq!(task["isComplate"], json!(true));
        assert!(!app.download_attempt_matches(&music, attempt2));

        // 删除运行中任务：令牌置位，迟到结果不会重新创建任务。
        let music2 = json!({"id": "c2", "name": "七里香", "singer": "周杰伦", "source": "kw"});
        assert_eq!(app.queue_download_task(&music2, "320k"), DownloadStartOutcome::Added);
        let (attempt3, cancel3) = app.begin_download_attempt(&music2);
        assert!(app.download_remove_task("c2"));
        assert!(cancel3.load(Ordering::SeqCst));
        app.record_download_result(
            &music2,
            "320k",
            attempt3,
            &Ok(result_path.to_string_lossy().to_string()),
        );
        assert!(!app.downloads_snapshot().iter().any(|t| t["id"] == "c2"));

        // 暂停全部同样会取消所有在途令牌。
        let music3 = json!({"id": "c3", "name": "稻香", "singer": "周杰伦", "source": "kw"});
        assert_eq!(app.queue_download_task(&music3, "320k"), DownloadStartOutcome::Added);
        let (_, cancel4) = app.begin_download_attempt(&music3);
        app.download_pause_all();
        assert!(cancel4.load(Ordering::SeqCst));
        assert!(!app.download_attempt_matches(&music3, 1));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_scan_placeholder_partial_and_finish_frames_follow_b27() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-scan-frames-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");
        let list_id = "scan_inc";
        app.list
            .create_list(
                &app.data,
                &json!({"id": list_id, "name": "扫描列表", "position": -1}),
                1000,
            )
            .unwrap();
        let files = vec![
            "/music/a.mp3".to_string(),
            "/music/b.flac".to_string(),
            "/music/bad.mp3".to_string(),
        ];
        // 阶段 1：占位歌曲先进入列表，名称取文件名。
        app.apply_local_scan_placeholders(list_id, &files, "top").unwrap();
        let rows = app.data.get_list_musics(list_id);
        assert_eq!(rows.len(), 3);
        let name_of = |app: &AppController, id: &str| -> String {
            app.data
                .get_list_musics(list_id)
                .into_iter()
                .find(|m| m["id"] == json!(id))
                .and_then(|m| m["name"].as_str().map(str::to_string))
                .unwrap_or_default()
        };
        assert_eq!(name_of(&app, "/music/a.mp3"), "a");
        assert_eq!(name_of(&app, "/music/bad.mp3"), "bad");

        // 阶段 2：第一批解析完成后只替换该批，未解析的占位仍在。
        let info_a = json!({"id": "/music/a.mp3", "name": "晴天", "singer": "周杰伦", "source": "local", "interval": "04:29", "meta": {"filePath": "/music/a.mp3", "songId": "/music/a.mp3", "ext": "mp3", "albumName": "叶惠美", "picUrl": ""}});
        app.apply_local_scan_partial(list_id, &[info_a]).unwrap();
        assert_eq!(name_of(&app, "/music/a.mp3"), "晴天");
        assert_eq!(name_of(&app, "/music/b.flac"), "b");
        assert_eq!(app.data.get_list_musics(list_id).len(), 3);

        // 收尾：写入剩余成功项并移除失败文件占位。
        let info_b = json!({"id": "/music/b.flac", "name": "夜曲", "singer": "周杰伦", "source": "local", "interval": "03:46", "meta": {"filePath": "/music/b.flac", "songId": "/music/b.flac", "ext": "flac", "albumName": "", "picUrl": ""}});
        app.apply_local_scan_finish(list_id, &[info_b], &["/music/bad.mp3".to_string()])
            .unwrap();
        let rows = app.data.get_list_musics(list_id);
        assert_eq!(rows.len(), 2);
        assert_eq!(name_of(&app, "/music/a.mp3"), "晴天");
        assert_eq!(name_of(&app, "/music/b.flac"), "夜曲");
        assert!(!rows.iter().any(|m| m["id"] == json!("/music/bad.mp3")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn source_update_mk_script(name: &str, version: &str) -> String {
        format!(
            "/**\n * @name {name}\n * @description desc\n * @author tester\n * @homepage https://example.com\n * @version {version}\n */\nconsole.log('{version}')"
        )
    }

    fn source_update_test_app(tag: &str) -> (AppController, PathBuf) {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-source-update-{tag}-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let app = AppController::new(storage, dir.clone()).expect("controller init");
        (app, dir)
    }

    fn source_update_set_script(app: &AppController, id: &str, script: &str) {
        let store_arc = app.user_api.store();
        let mut store = store_arc.lock().unwrap();
        crate::core::user_api::overwrite_user_api(&app.data, &mut store, id, script)
            .expect("overwrite script");
    }

    fn source_update_builtin_id(app: &AppController) -> String {
        app.source_list()
            .into_iter()
            .find(|s| s.get("name").and_then(Value::as_str) == Some(BUILTIN_SOURCE_NAME))
            .and_then(|s| s.get("id").and_then(Value::as_str).map(str::to_string))
            .expect("builtin source seeded at startup")
    }

    #[test]
    fn source_update_check_compare_and_non_active_overwrite_follows_b27() {
        let (mut app, dir) = source_update_test_app("check");
        let builtin_id = source_update_builtin_id(&app);
        let builtin_script = source_update_mk_script(BUILTIN_SOURCE_NAME, "8.15.0");
        source_update_set_script(&app, &builtin_id, &builtin_script);
        app.data
            .storage
            .save_data(BUILTIN_SOURCE_STORAGE_KEYS.source_id, &Value::String(builtin_id.clone()))
            .unwrap();
        app.data
            .storage
            .save_data(
                BUILTIN_SOURCE_STORAGE_KEYS.imported_version,
                &Value::String("8.15.0".into()),
            )
            .unwrap();
        // 导入另一音源并启用，内置源成为非启用目标：确认更新不应切源/打断当前播放。
        let other = app
            .import_source_script(&source_update_mk_script("其他测试源", "1.0.0"))
            .expect("import other");
        let other_id = other["id"].as_str().unwrap().to_string();
        assert_eq!(app.setting.get("common.apiSource"), Some(&Value::String(other_id.clone())));

        assert!(app.source_update_panel_text().contains("当前音源 v1.0.0"));
        assert!(app.source_update_panel_text().contains("上次检查：从未"));

        assert!(app.begin_source_update_check());
        assert_eq!(app.status_text, "正在检查更新...");
        assert!(app.source_update_panel_text().contains("上次检查 "));
        assert!(!app.source_update_panel_text().contains("上次检查：从未"));
        // updating 防重入，但每次进入仍 markChecked 更新上次检查时间。
        assert!(!app.begin_source_update_check());
        assert!(app.source_update_doing);

        let same = app.on_source_update_check_result(Ok((
            builtin_script.clone(),
            "8.15.0".into(),
        )));
        assert_eq!(same, SourceUpdateNextStep::None);
        assert!(!app.source_update_doing);
        assert_eq!(app.status_text, "已是最新版 v8.15.0");

        assert!(app.begin_source_update_check());
        let older = app.on_source_update_check_result(Ok((
            source_update_mk_script(BUILTIN_SOURCE_NAME, "8.14.0"),
            "8.14.0".into(),
        )));
        assert_eq!(older, SourceUpdateNextStep::None);
        assert!(!app.source_update_doing);
        assert!(app.status_text.contains("低于当前 v8.15.0"));

        // HTTP 状态错误与所有镜像失败时的降级文案。
        assert!(app.begin_source_update_check());
        assert_eq!(
            app.on_source_update_check_result(Err(crate::core::source_update::SourceUpdateFetchError::Http(403))),
            SourceUpdateNextStep::None
        );
        assert!(app.status_text.contains("HTTP 403"));
        assert!(!app.source_update_doing);
        assert!(app.begin_source_update_check());
        let _ = app.on_source_update_check_result(Err(
            crate::core::source_update::SourceUpdateFetchError::Timeout,
        ));
        assert!(app.status_text.contains("缺少有效的 @version"));

        // 确认升级：完整性校验失败 → fail-closed，不弹窗不写入。
        assert!(app.begin_source_update_check());
        let newer_script = source_update_mk_script(BUILTIN_SOURCE_NAME, "8.16.0");
        let next = app.on_source_update_check_result(Ok((newer_script.clone(), "8.16.0".into())));
        assert_eq!(
            next,
            SourceUpdateNextStep::Verify {
                script: newer_script.clone(),
                version: "8.16.0".into()
            }
        );
        assert!(!app.on_source_update_verify_result(false));
        assert!(!app.source_update_doing);
        assert!(!app.source_update_confirm_open);
        assert!(app.status_text.contains("完整性校验失败"));

        // 校验通过 → 弹窗文案含本地/远端版本；确认后覆盖非启用目标并记录全部内置源键。
        assert!(app.begin_source_update_check());
        let next = app.on_source_update_check_result(Ok((newer_script.clone(), "8.16.0".into())));
        assert!(matches!(next, SourceUpdateNextStep::Verify { .. }));
        assert!(app.on_source_update_verify_result(true));
        assert!(app.source_update_confirm_open);
        assert_eq!(app.source_update_confirm_title, "发现新音源版本");
        assert!(app.source_update_confirm_message.contains("当前版本：v8.15.0"));
        assert!(app.source_update_confirm_message.contains("最新版本：v8.16.0"));
        assert!(app.confirm_source_update().is_none());
        assert!(!app.source_update_confirm_open);
        assert!(!app.source_update_doing);
        assert_eq!(app.status_text, "已更新到 v8.16.0");
        assert_eq!(app.setting.get("common.apiSource"), Some(&Value::String(other_id.clone())));
        assert!(app.data.get_user_api_script(&builtin_id).contains("@version 8.16.0"));
        let read = |key: &str| app.data.storage.get_data_raw(key);
        assert_eq!(
            read(BUILTIN_SOURCE_STORAGE_KEYS.has_imported),
            Some(Value::Bool(true))
        );
        assert_eq!(
            read(BUILTIN_SOURCE_STORAGE_KEYS.imported_version),
            Some(Value::String("8.16.0".into()))
        );
        assert_eq!(
            read(BUILTIN_SOURCE_STORAGE_KEYS.source_id),
            Some(Value::String(builtin_id.clone()))
        );
        assert_eq!(
            read(BUILTIN_SOURCE_STORAGE_KEYS.app_version),
            Some(Value::String(APP_VERSION.into()))
        );
        assert!(read(BUILTIN_SOURCE_STORAGE_KEYS.pending_source_id).is_none());
        // 当前启用的其他源版本不受影响。
        assert!(app.source_update_panel_text().contains("当前音源 v1.0.0"));

        // 弹窗取消只复位状态，不改脚本与键。
        assert!(app.begin_source_update_check());
        let _ = app.on_source_update_check_result(Ok((
            source_update_mk_script(BUILTIN_SOURCE_NAME, "8.17.0"),
            "8.17.0".into(),
        )));
        assert!(app.on_source_update_verify_result(true));
        app.cancel_source_update_confirm();
        assert!(!app.source_update_confirm_open);
        assert!(!app.source_update_doing);
        assert!(app.source_update_plan.is_none());
        assert!(app.data.get_user_api_script(&builtin_id).contains("@version 8.16.0"));

        // 记录的上次检查时间被格式化为 MM-DD HH:mm。
        let panel = app.source_update_panel_text();
        assert!(panel.contains("上次检查 "));
        assert!(!panel.contains("从未"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn source_update_new_import_reload_and_existing_active_timeout_follow_b27() {
        // 1) 全新安装：库里没有任何同名内置源 → 新增并切源，等待 init 成功后才落内置源身份。
        let (mut app, dir) = source_update_test_app("new");
        let existing_ids: Vec<String> = app
            .source_list()
            .iter()
            .filter_map(|s| s.get("id").and_then(Value::as_str).map(str::to_string))
            .collect();
        for id in existing_ids {
            assert!(app.remove_source_by_id(&id));
        }
        for key in [
            BUILTIN_SOURCE_STORAGE_KEYS.has_imported,
            BUILTIN_SOURCE_STORAGE_KEYS.imported_version,
            BUILTIN_SOURCE_STORAGE_KEYS.source_id,
            BUILTIN_SOURCE_STORAGE_KEYS.pending_source_id,
            BUILTIN_SOURCE_STORAGE_KEYS.app_version,
        ] {
            let _ = app.data.storage.remove_data(key);
        }
        let other = app
            .import_source_script(&source_update_mk_script("其他测试源", "1.0.0"))
            .expect("import other");
        let other_id = other["id"].as_str().unwrap().to_string();
        assert!(app.begin_source_update_check());
        let remote = source_update_mk_script(BUILTIN_SOURCE_NAME, "8.15.0");
        assert!(matches!(
            app.on_source_update_check_result(Ok((remote.clone(), "8.15.0".into()))),
            SourceUpdateNextStep::Verify { .. }
        ));
        assert!(app.on_source_update_verify_result(true));
        assert!(app.source_update_confirm_message.contains("当前版本：v未知"));
        let waiter = app.confirm_source_update().expect("new import waits init");
        assert!(app.source_update_confirm_open == false);
        assert!(app.source_update_doing);
        let pending_id = app
            .data
            .storage
            .get_data_raw(BUILTIN_SOURCE_STORAGE_KEYS.pending_source_id)
            .and_then(|v| v.as_str().map(str::to_string))
            .expect("pending id persisted before switch");
        assert_ne!(pending_id, other_id);
        assert_ne!(pending_id, "");
        assert_eq!(
            app.setting.get("common.apiSource"),
            Some(&Value::String(pending_id.clone()))
        );
        let imported = app
            .source_list()
            .into_iter()
            .find(|s| s["id"] == json!(pending_id.as_str()))
            .expect("new builtin source imported");
        assert_eq!(imported["name"], json!(BUILTIN_SOURCE_NAME));
        // 切源超时不改键、不删 pending；成功后补齐 4 个键并清 pending。
        drop(waiter);
        assert!(app.on_source_reload_result(Some(true)));
        assert!(!app.source_update_doing);
        assert_eq!(app.status_text, "已更新到 v8.15.0");
        let read = |app: &AppController, key: &str| app.data.storage.get_data_raw(key);
        assert_eq!(
            read(&app, BUILTIN_SOURCE_STORAGE_KEYS.has_imported),
            Some(Value::Bool(true))
        );
        assert_eq!(
            read(&app, BUILTIN_SOURCE_STORAGE_KEYS.imported_version),
            Some(Value::String("8.15.0".into()))
        );
        assert_eq!(
            read(&app, BUILTIN_SOURCE_STORAGE_KEYS.source_id),
            Some(Value::String(pending_id.clone()))
        );
        assert_eq!(
            read(&app, BUILTIN_SOURCE_STORAGE_KEYS.app_version),
            Some(Value::String(APP_VERSION.into()))
        );
        assert!(read(&app, BUILTIN_SOURCE_STORAGE_KEYS.pending_source_id).is_none());

        // pending 命中 active 且有有效版本：下次检查前自动提升为正式内置源身份。
        app.data
            .storage
            .save_data(
                BUILTIN_SOURCE_STORAGE_KEYS.pending_source_id,
                &Value::String(pending_id.clone()),
            )
            .unwrap();
        app.data
            .storage
            .save_data(
                BUILTIN_SOURCE_STORAGE_KEYS.source_id,
                &Value::String("stale-old-builtin".into()),
            )
            .unwrap();
        app.data
            .storage
            .save_data(
                BUILTIN_SOURCE_STORAGE_KEYS.imported_version,
                &Value::String("1.0.0".into()),
            )
            .unwrap();
        assert!(app.begin_source_update_check());
        let _ = app.on_source_update_check_result(Ok((remote.clone(), "8.15.0".into())));
        assert_eq!(
            read(&app, BUILTIN_SOURCE_STORAGE_KEYS.imported_version),
            Some(Value::String("8.15.0".into()))
        );
        assert_eq!(
            read(&app, BUILTIN_SOURCE_STORAGE_KEYS.source_id),
            Some(Value::String(pending_id.clone()))
        );
        assert!(read(&app, BUILTIN_SOURCE_STORAGE_KEYS.pending_source_id).is_none());
        let _ = std::fs::remove_dir_all(&dir);

        // 2) 覆盖正在启用的内置源：等待 init 超时提示重启但不更新版本标记；明确失败提示 reload_failed；
        //    成功后才落全部键。
        let (mut app, dir) = source_update_test_app("active");
        let builtin_id = source_update_builtin_id(&app);
        source_update_set_script(
            &app,
            &builtin_id,
            &source_update_mk_script(BUILTIN_SOURCE_NAME, "8.15.0"),
        );
        app.data
            .storage
            .save_data(BUILTIN_SOURCE_STORAGE_KEYS.source_id, &Value::String(builtin_id.clone()))
            .unwrap();
        app.data
            .storage
            .save_data(
                BUILTIN_SOURCE_STORAGE_KEYS.imported_version,
                &Value::String("8.15.0".into()),
            )
            .unwrap();
        app.update_setting_value("common.apiSource", Value::String(builtin_id.clone()))
            .unwrap();
        assert!(app.begin_source_update_check());
        let script_816 = source_update_mk_script(BUILTIN_SOURCE_NAME, "8.16.0");
        assert!(matches!(
            app.on_source_update_check_result(Ok((script_816.clone(), "8.16.0".into()))),
            SourceUpdateNextStep::Verify { .. }
        ));
        assert!(app.on_source_update_verify_result(true));
        let waiter = app.confirm_source_update().expect("active overwrite waits reload");
        drop(waiter);
        assert!(app.data.get_user_api_script(&builtin_id).contains("@version 8.16.0"));
        assert_eq!(
            app.data
                .storage
                .get_data_raw(BUILTIN_SOURCE_STORAGE_KEYS.imported_version),
            Some(Value::String("8.15.0".into()))
        );
        assert!(app.on_source_reload_result(None));
        assert!(!app.source_update_doing);
        assert!(
            app.status_text.contains("8 秒内未就绪"),
            "unexpected status: {}",
            app.status_text
        );
        assert_eq!(
            app.data
                .storage
                .get_data_raw(BUILTIN_SOURCE_STORAGE_KEYS.imported_version),
            Some(Value::String("8.15.0".into()))
        );

        // 再升级到 8.17 并等待成功 → 版本键、App 版本键与 sourceId 全部写入。
        assert!(app.begin_source_update_check());
        let script_817 = source_update_mk_script(BUILTIN_SOURCE_NAME, "8.17.0");
        assert!(matches!(
            app.on_source_update_check_result(Ok((script_817, "8.17.0".into()))),
            SourceUpdateNextStep::Verify { .. }
        ));
        assert!(app.on_source_update_verify_result(true));
        let waiter = app.confirm_source_update().expect("active overwrite waits reload");
        drop(waiter);
        assert!(app.on_source_reload_result(Some(true)));
        assert_eq!(app.status_text, "已更新到 v8.17.0");
        assert_eq!(
            app.data
                .storage
                .get_data_raw(BUILTIN_SOURCE_STORAGE_KEYS.imported_version),
            Some(Value::String("8.17.0".into()))
        );
        assert_eq!(
            app.data
                .storage
                .get_data_raw(BUILTIN_SOURCE_STORAGE_KEYS.source_id),
            Some(Value::String(builtin_id.clone()))
        );
        assert_eq!(
            app.data
                .storage
                .get_data_raw(BUILTIN_SOURCE_STORAGE_KEYS.app_version),
            Some(Value::String(APP_VERSION.into()))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn source_update_pending_reconcile_block_import_and_stale_follow_b27() {
        let (mut app, dir) = source_update_test_app("block");
        let builtin_id = source_update_builtin_id(&app);
        let current_version = parse_source_version(&app.data.get_user_api_script(&builtin_id));
        assert!(!current_version.is_empty());
        let _other = app
            .import_source_script(&source_update_mk_script("其他测试源", "1.0.0"))
            .expect("import other");
        // pending 源存在但不属于当前启用源 → block-import：删除孤立 pending 源并清 pending 标记。
        app.data
            .storage
            .save_data(
                BUILTIN_SOURCE_STORAGE_KEYS.pending_source_id,
                &Value::String(builtin_id.clone()),
            )
            .unwrap();
        assert!(app.begin_source_update_check());
        let remote = source_update_mk_script(BUILTIN_SOURCE_NAME, &current_version);
        let _ = app.on_source_update_check_result(Ok((remote.clone(), current_version.clone())));
        assert!(!app.source_list().iter().any(|s| s["id"] == json!(builtin_id.as_str())));
        assert!(app
            .data
            .storage
            .get_data_raw(BUILTIN_SOURCE_STORAGE_KEYS.pending_source_id)
            .is_none());

        // pending 源已不存在（孤儿）→ 仅清理 pending 标记。
        app.data
            .storage
            .save_data(
                BUILTIN_SOURCE_STORAGE_KEYS.pending_source_id,
                &Value::String("missing-pending".into()),
            )
            .unwrap();
        assert!(app.begin_source_update_check());
        let _ = app.on_source_update_check_result(Ok((remote, current_version)));
        assert!(app
            .data
            .storage
            .get_data_raw(BUILTIN_SOURCE_STORAGE_KEYS.pending_source_id)
            .is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }


    #[test]
    fn timeout_exit_modal_parse_settings_and_cancel_follow_b27() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-timeout-exit-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");
        assert_eq!(app.timeout_exit.get_time(&app.timeout_platform), -1.0);
        app.timeout_exit_modal_open = true;
        app.timeout_exit_input = "abc0".into();
        app.timeout_exit_confirm_action();
        assert_eq!(app.status_text, app.i18n_text("input_error"));
        assert!(app.timeout_exit_modal_open);
        app.timeout_exit_input = "2000".into();
        app.timeout_exit_confirm_action();
        assert_eq!(
            app.status_text,
            app.current_i18n().t_with(
                "timeout_exit_tip_max",
                &{
                    let mut m = Map::new();
                    m.insert("num".into(), Value::String("1440".into()));
                    m
                }
            )
        );
        assert!(app.timeout_exit_modal_open);
        // 与原版 /([1-9]\d*)/ 一致：取首段正整数字符（"30abc" -> 30）。
        app.timeout_exit_input = " 30abc ".into();
        app.timeout_exit_confirm_action();
        assert!(!app.timeout_exit_modal_open);
        let mut vals = Map::new();
        vals.insert("time".into(), Value::String("30:00".into()));
        assert_eq!(app.status_text, app.current_i18n().t_with("timeout_exit_tip_on", &vals));
        assert_eq!(app.timeout_exit.get_timeout_exit_time(), 1800.0);
        assert_eq!(app.setting.get("player.timeoutExit"), Some(&Value::String("30".into())));
        assert!(app.timeout_exit_menu_text().contains("30:00"));
        // 取消活动定时：停止并 toast，player.timeoutExit 保留（原版仅 confirm 写设置）。
        app.timeout_exit_cancel_action();
        assert_eq!(app.status_text, app.i18n_text("timeout_exit_tip_cancel"));
        assert_eq!(app.timeout_exit.get_time(&app.timeout_platform), -1.0);
        assert_eq!(app.setting.get("player.timeoutExit"), Some(&Value::String("30".into())));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn timeout_exit_played_stop_waits_for_end_and_resets_on_user_play() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-timeout-exit-wait-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");
        app.timeout_exit_played_enabled();
        app.update_setting_value("player.timeoutExitPlayed", Value::Bool(true)).unwrap();
        app.timeout_exit_start_seconds(60.0);
        let now = app.timeout_platform.now_ms;
        app.timeout_exit_tick_at(now + 60_000.0, true);
        assert!(app.timeout_exit_is_played_stop);
        assert_eq!(app.timeout_exit.get_time(&app.timeout_platform), -1.0);
        assert_eq!(app.timeout_exit_menu_text(), app.i18n_text("timeout_exit_sidebar_waiting"));
        assert_eq!(app.timeout_exit_wait_tip(), app.i18n_text("timeout_exit_btn_wait_tip"));
        assert_eq!(app.timeout_exit_dialog_labels().0, app.i18n_text("timeout_exit_btn_wait_cancel"));
        // 取消等待状态：cancelTimeoutExit 清 isPlayedStop，不再停留等待。
        app.timeout_exit_cancel_action();
        assert!(!app.timeout_exit_is_played_stop);
        assert_eq!(app.timeout_exit_menu_text(), app.i18n_text("nav_timeout_exit"));
        // 用户重新播放会复位 isPlayedStop。
        app.timeout_exit_is_played_stop = true;
        app.timeout_exit_reset_played_stop();
        assert!(!app.timeout_exit_is_played_stop);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn startup_restore_and_progress_save_follow_b27_rules() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-restore-progress-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");
        app.list.list_music_add(
            &app.data,
            LIST_IDS_LOVE,
            vec![
                json!({"id": "kw_1", "name": "晴天", "singer": "周杰伦", "source": "kw", "interval": "04:29", "meta": {}}),
                json!({"id": "kw_2", "name": "七里香", "singer": "周杰伦", "source": "kw", "interval": "04:59", "meta": {}}),
            ],
            "bottom",
        ).unwrap();
        app.data.save_play_info(&json!({
            "listId": LIST_IDS_LOVE,
            "index": 1,
            "time": 42.5,
            "maxTime": 180.0,
        })).unwrap();
        // 默认 startupAutoPlay=false：恢复列表与进度但不自动播放。
        assert_eq!(app.setting.get("player.startupAutoPlay"), Some(&json!(false)));
        let req = app.restore_playback_at_startup().expect("restore play request");
        assert_eq!(req.music_info["id"], json!("kw_2"));
        assert_eq!(app.queue_index, 1);
        assert_eq!(app.queue_list_id.as_deref(), Some(LIST_IDS_LOVE));
        assert!(!app.pending_play_autoplay);
        assert_eq!(app.pending_play_start_position_ms, 42_500);
        let saved = app.data.get_play_info().unwrap();
        assert_eq!(saved["time"], json!(42.5));
        assert_eq!(saved["maxTime"], json!(180.0));
        assert_eq!(saved["index"], json!(1));

        // 2s 节流落盘当前播放进度（秒），isSavePlayTime 关闭时 time 记 0。
        app.play_progress_now_ms = 50_000.0;
        app.play_progress_max_ms = 180_000.0;
        app.save_play_progress(1234);
        let saved = app.data.get_play_info().unwrap();
        assert_eq!(saved["time"], json!(50.0));
        assert_eq!(saved["maxTime"], json!(180.0));
        assert_eq!(saved["listId"], json!(LIST_IDS_LOVE));
        assert_eq!(saved["index"], json!(1));
        assert_eq!(app.last_progress_save_at_ms, 1234);
        app.update_setting_value("player.isSavePlayTime", json!(false)).unwrap();
        app.save_play_progress(2345);
        assert_eq!(app.data.get_play_info().unwrap()["time"], json!(0.0));

        // 关闭进度保存恢复时 time 归零；startupAutoPlay=true 才自动播放。
        app.update_setting_value("player.startupAutoPlay", json!(true)).unwrap();
        app.data.save_play_info(&json!({
            "listId": LIST_IDS_LOVE,
            "index": 0,
            "time": 42.5,
            "maxTime": 180.0,
        })).unwrap();
        let req = app.restore_playback_at_startup().expect("restore play request 2");
        assert_eq!(req.music_info["id"], json!("kw_1"));
        assert!(app.pending_play_autoplay);
        assert_eq!(app.pending_play_start_position_ms, 0);

        // 旧 default 列表与越界 index 不恢复。
        app.data.save_play_info(&json!({"listId": "default", "index": 0, "time": 0})).unwrap();
        assert!(app.restore_playback_at_startup().is_none());
        app.data.save_play_info(&json!({"listId": LIST_IDS_LOVE, "index": 9, "time": 0})).unwrap();
        assert!(app.restore_playback_at_startup().is_none());

        // 歌词扩展显示：翻译在前、罗马音在后（对应 B27 plugins/lyric.ts extendedLyrics）。
        app.lyric_lines = parse_lrc(
            "[00:12.50]故事的小黄花",
            "[00:12.50]The little yellow flower",
            "[00:12.50]gu shi de xiao huang hua",
        );
        app.update_setting_value("player.isShowLyricTranslation", json!(true)).unwrap();
        app.update_setting_value("player.isShowLyricRoma", json!(true)).unwrap();
        let (_, current, _) = app.lyric_at(12_500.0);
        assert_eq!(current, "故事的小黄花\nThe little yellow flower\ngu shi de xiao huang hua");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn drawer_stats_use_today_time_and_total_play_count() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-drawer-stats-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");
        app.play_count.data.played_count = 123;
        app.play_count.data.day_count = 4;
        app.play_count.data.day_time = 3661;
        let (total, today) = app.drawer_stats_texts();
        assert_eq!(total, "累计播放 123 次");
        assert_eq!(today, "今日 4 次 · 时长 1:01:01");
        let _ = std::fs::remove_dir_all(&dir);
    }


    struct TrackFadeFakePlatform {
        ready: bool,
        volumes: Vec<f64>,
    }

    impl TrackFadeFakePlatform {
        fn new() -> Self {
            Self { ready: true, volumes: Vec::new() }
        }
    }

    impl VolumeFadePlatform for TrackFadeFakePlatform {
        fn is_ready(&self) -> bool {
            self.ready
        }
        fn set_volume(&mut self, volume: f64) {
            self.volumes.push(volume);
        }
    }

    fn track_fade_test_app() -> (AppController, PathBuf) {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-track-fade-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let app = AppController::new(storage, dir.clone()).expect("controller init");
        (app, dir)
    }

    #[test]
    fn track_change_fade_disabled_or_not_ready_is_immediate() {
        let (mut app, dir) = track_fade_test_app();
        let mut p = TrackFadeFakePlatform::new();
        app.update_setting_value("player.fadeOnTrackChange", json!(false)).unwrap();
        assert_eq!(
            app.begin_track_change_with(&mut p, PendingTrackAction::Next { manual: true }),
            TrackFadeStart::Immediate
        );
        assert!(p.volumes.is_empty());
        assert!(app.track_fade.is_none());

        app.update_setting_value("player.fadeOnTrackChange", json!(true)).unwrap();
        app.update_setting_value("player.volume", json!("0.6")).unwrap();
        p.ready = false;
        assert_eq!(
            app.begin_track_change_with(&mut p, PendingTrackAction::Prev { manual: true }),
            TrackFadeStart::Immediate
        );
        assert!(p.volumes.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn track_change_fade_runs_out_waits_for_switch_then_fades_in() {
        let (mut app, dir) = track_fade_test_app();
        let mut p = TrackFadeFakePlatform::new();
        app.update_setting_value("player.fadeOnTrackChange", json!(true)).unwrap();
        app.update_setting_value("player.fadeDurationMs", json!(300)).unwrap();
        app.update_setting_value("player.volume", json!("0.6")).unwrap();
        assert_eq!(
            app.begin_track_change_with(&mut p, PendingTrackAction::Next { manual: true }),
            TrackFadeStart::Started
        );
        let start = app.timeout_fade_next_ms.unwrap() - 60.0;
        assert_eq!(app.track_fade.as_ref().unwrap().phase, TrackFadePhase::FadingOut);
        // 首帧 0.6 -> 0.0 的第一帧（0.48）在启动时同步写入。
        assert!(!p.volumes.is_empty());
        assert!((p.volumes[0] - 0.48).abs() < 1e-9);

        // 120ms 一跳时一次补 2 帧，保证 5 帧总时长仍是 300ms。
        app.track_fade_tick_with(start + 120.0, &mut p);
        assert_eq!(p.volumes.len(), 3);
        assert_eq!(app.track_fade.as_ref().unwrap().phase, TrackFadePhase::FadingOut);
        app.track_fade_tick_with(start + 240.0, &mut p);
        assert_eq!(p.volumes.len(), 5);
        assert_eq!(app.track_fade.as_ref().unwrap().phase, TrackFadePhase::SwitchPending);
        assert!((p.volumes[4] - 0.0).abs() < 1e-9);

        // 淡出完成后取走切歌动作；等待切歌期间重复触发被忽略。
        assert_eq!(
            app.take_track_fade_action(),
            Some(PendingTrackAction::Next { manual: true })
        );
        assert_eq!(app.take_track_fade_action(), None);
        assert_eq!(
            app.begin_track_change_with(&mut p, PendingTrackAction::Prev { manual: true }),
            TrackFadeStart::Ignored
        );

        // 新曲起播后启动 0 -> 0.6 淡入，结束后清理状态并恢复目标音量。
        app.finish_track_switch_fade_in_with(start + 300.0, &mut p);
        assert_eq!(app.track_fade.as_ref().unwrap().phase, TrackFadePhase::FadingIn);
        let before = p.volumes.len();
        app.track_fade_tick_with(start + 600.0, &mut p);
        assert_eq!(p.volumes.len(), before + 4);
        assert_eq!(app.track_fade, None);
        assert!((p.volumes.last().copied().unwrap() - 0.6).abs() < 1e-9);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resume_fade_zeroes_volume_plays_then_fades_in() {
        let (mut app, dir) = track_fade_test_app();
        let mut p = TrackFadeFakePlatform::new();
        app.update_setting_value("player.fadeOnTrackChange", json!(true)).unwrap();
        app.update_setting_value("player.volume", json!(0.4)).unwrap();
        assert!(app.prepare_resume_fade_with(&mut p));
        assert_eq!(p.volumes, vec![0.0]);
        let start = app.timeout_now_ms();
        app.finish_resume_fade_in_with(start, &mut p);
        assert_eq!(app.track_fade.as_ref().unwrap().phase, TrackFadePhase::FadingIn);
        app.track_fade_tick_with(start + 300.0, &mut p);
        assert_eq!(app.track_fade, None);
        assert!((p.volumes.last().copied().unwrap() - 0.4).abs() < 1e-9);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn restore_downloads_on_launch_uses_auto_start_and_part_progress() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-restore-download-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");
        let target = dir.join("song.mp3");
        let part = dir.join("song.mp3.part");
        std::fs::write(&part, vec![7u8; 50]).unwrap();
        app.data
            .save_download_list(&[json!({
                "id": "kw_restore",
                "isComplate": false,
                "status": "run",
                "statusText": "下载中",
                "downloaded": 0,
                "total": 100,
                "progress": 0,
                "speed": "1 KB/s",
                "metadata": {
                    "musicInfo": {"id": "kw_restore", "name": "晴天", "singer": "周杰伦", "source": "kw"},
                    "quality": "320k",
                    "filePath": target.to_string_lossy(),
                    "partPath": "",
                }
            })])
            .unwrap();
        let _ = app.commit_setting_bool("download.autoStartOnLaunch", false);
        let start = app.restore_downloads_on_launch();
        assert!(start.is_empty());
        let task = app.downloads_snapshot().into_iter().next().unwrap();
        assert_eq!(task["status"], json!("pause"));
        assert_eq!(task["statusKey"], json!("dl_status_paused"));
        assert_eq!(task["downloaded"].as_f64(), Some(50.0));
        assert_eq!(task["progress"].as_f64(), Some(0.5));
        assert_eq!(task["metadata"]["partPath"], json!(part.to_string_lossy()));
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn deep_link_temp_list_and_collect_actions_follow_original_helpers() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-deeplink-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");
        let music = json!({"id": "kw_1", "name": "晴天", "singer": "周杰伦", "source": "kw"});
        app.add_deep_link_temp_music(music.clone(), true);
        app.add_deep_link_temp_music(json!({"id": "kw_2"}), false);
        assert_eq!(app.temp_play_list.len(), 2);
        assert_eq!(app.temp_play_list[0]["musicInfo"]["id"], json!("kw_1"));
        assert_eq!(app.temp_play_list[1]["musicInfo"]["id"], json!("kw_2"));

        app.current_music = Some(music.clone());
        app.collect_current_music();
        assert!(app.is_current_loved());
        app.collect_current_music();
        assert_eq!(app.list.get_list_musics(&app.data, crate::config::constant::LIST_IDS_LOVE).len(), 1);
        app.uncollect_current_music();
        assert!(!app.is_current_loved());
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cache_size_parse_follows_original_player_initial() {
        assert_eq!(cache_size_mb_from_value(Some(&json!("1024"))), 1024);
        assert_eq!(cache_size_mb_from_value(Some(&json!("2048abc"))), 2048);
        assert_eq!(cache_size_mb_from_value(Some(&json!(" 512 "))), 512);
        assert_eq!(cache_size_mb_from_value(Some(&json!(""))), 0);
        assert_eq!(cache_size_mb_from_value(Some(&json!(null))), 0);
        assert_eq!(cache_size_mb_from_value(Some(&json!(false))), 0);
        assert_eq!(cache_size_mb_from_value(Some(&json!("-5"))), 0);
        assert_eq!(cache_size_mb_from_value(Some(&json!(512))), 512);
        assert_eq!(cache_size_mb_from_value(None), 0);
        assert_eq!(
            cache_size_mb_from_value(Some(&json!("999999999999999999999999"))),
            CACHE_SIZE_MAX_MB
        );
    }

    #[test]
    fn random_played_list_and_auto_clean_follow_b27_playlist_rules() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-played-list-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");
        assert_eq!(cache_size_mb_from_value(app.setting.get("player.cacheSize")), 1024);
        let queue = vec![
            json!({"id": "a", "name": "A", "singer": "S", "source": "kw"}),
            json!({"id": "b", "name": "B", "singer": "S", "source": "kw"}),
            json!({"id": "c", "name": "C", "singer": "S", "source": "kw"}),
        ];
        app.update_setting_value("player.togglePlayMethod", json!("random")).unwrap();
        let req = app.prepare_play_from_list(queue.clone(), 0, Some("u_test")).unwrap();
        assert_eq!(req.music_info["id"], json!("a"));
        assert_eq!(app.played_list.len(), 1);
        assert_eq!(app.played_list[0]["musicInfo"]["id"], json!("a"));

        // 随机下一首排除已播放；随机上一首沿已播放历史回到 a，再下一首沿历史回到刚才那首。
        let second = app.next_or_prev(1, false).unwrap().music_info["id"].clone();
        assert_ne!(second, json!("a"));
        assert_eq!(app.played_list.len(), 2);
        assert_eq!(app.played_list[1]["musicInfo"]["id"], second);
        let back = app.next_or_prev(-1, false).unwrap();
        assert_eq!(back.music_info["id"], json!("a"));
        assert_eq!(app.played_list.len(), 2);
        let forward = app.next_or_prev(1, false).unwrap();
        assert_eq!(forward.music_info["id"], second);

        // 开启自动清理后，即使同列表直接点播也清空已播放列表。
        app.update_setting_value("player.isAutoCleanPlayedList", json!(true)).unwrap();
        app.prepare_play_from_list(queue.clone(), 2, Some("u_test")).unwrap();
        assert_eq!(app.played_list.len(), 1);
        assert_eq!(app.played_list[0]["musicInfo"]["id"], json!("c"));

        // 关闭自动清理：同列表直接点播保留历史并追加；切换列表清空。
        app.update_setting_value("player.isAutoCleanPlayedList", json!(false)).unwrap();
        app.prepare_play_from_list(queue.clone(), 1, Some("u_test")).unwrap();
        assert_eq!(app.played_list.len(), 2);
        app.prepare_play_from_list(queue.clone(), 0, Some("u_other")).unwrap();
        assert_eq!(app.played_list.len(), 1);
        assert_eq!(app.played_list[0]["listId"], json!("u_other"));

        // 播放模式切换清空已播放列表；切到 random 时把当前非临时曲目加入。
        app.update_setting_value("player.togglePlayMethod", json!("listLoop")).unwrap();
        assert!(app.played_list.is_empty());
        app.update_setting_value("player.togglePlayMethod", json!("random")).unwrap();
        assert_eq!(app.played_list.len(), 1);
        assert_eq!(app.played_list[0]["musicInfo"]["id"], json!("a"));

        // 全部歌曲都播放过后再下一次：清空已播放列表并从完整队列重新随机。
        let pair = vec![
            json!({"id": "x", "name": "X", "source": "kw"}),
            json!({"id": "y", "name": "Y", "source": "kw"}),
        ];
        app.prepare_play_from_list(pair.clone(), 0, Some("u_pair")).unwrap();
        app.next_or_prev(1, false).unwrap();
        assert_eq!(app.played_list.len(), 2);
        let replayed = app.next_or_prev(1, false).unwrap();
        assert!(pair.iter().any(|m| m["id"] == replayed.music_info["id"]));
        assert_eq!(app.played_list.len(), 1);
        assert_eq!(app.played_list[0]["musicInfo"]["id"], replayed.music_info["id"]);

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bluetooth_lyric_enabled_reapplies_current_remote_lyric_title() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-bt-lyric-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");
        app.current_music = Some(json!({"id": "kw_1", "name": "晴天", "singer": "周杰伦", "source": "kw"}));
        app.update_setting_value("player.isShowNotificationLyric", json!(false)).unwrap();
        app.update_setting_value("player.isShowBluetoothLyric", json!(false)).unwrap();
        let song_sig = format!("晴天\u{0}周杰伦\u{0}").to_string();
        let lyric_sig = format!("第一行\u{0}晴天 - 周杰伦\u{0}").to_string();

        // 两个歌词开关都关闭时仍记录 lastLyric，但通知标题保持歌名/歌手。
        app.update_remote_lyric(Some("第一行"));
        assert_eq!(app.last_remote_lyric.as_deref(), Some("第一行"));
        assert_eq!(app.last_notification_signature.as_deref(), Some(song_sig.as_str()));

        // 开启蓝牙歌词时按当前歌词行立即刷新标题/歌手（对齐 showRemoteLyric(true) 重放当前行）。
        app.update_setting_value("player.isShowBluetoothLyric", json!(true)).unwrap();
        assert_eq!(app.last_notification_signature.as_deref(), Some(lyric_sig.as_str()));

        // 开启通知栏歌词同理按 lastLyric 刷新；关闭蓝牙歌词则清空 lastLyric 并恢复歌名/歌手。
        app.update_setting_value("player.isShowNotificationLyric", json!(true)).unwrap();
        assert_eq!(app.last_notification_signature.as_deref(), Some(lyric_sig.as_str()));
        app.update_setting_value("player.isShowNotificationLyric", json!(false)).unwrap();
        app.update_setting_value("player.isShowBluetoothLyric", json!(false)).unwrap();
        assert_eq!(app.last_remote_lyric, None);
        assert_eq!(app.last_notification_signature.as_deref(), Some(song_sig.as_str()));

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn preload_next_progress_window_random_cache_and_next_consumption() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-preload-next-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");
        let queue = vec![
            json!({"id": "a", "name": "A", "singer": "S", "source": "kw"}),
            json!({"id": "b", "name": "B", "singer": "S", "source": "kw"}),
            json!({"id": "c", "name": "C", "singer": "S", "source": "kw"}),
        ];
        app.update_setting_value("player.togglePlayMethod", json!("random")).unwrap();
        app.prepare_play_from_list(queue.clone(), 0, Some("u_test")).unwrap();
        assert_eq!(app.played_list.len(), 1);
        // 时长 <=10s 或距结尾 >=10s 不触发；preProgress=0 时 95s 通过 3s 门限。
        assert!(app.on_play_progress_changed(9.5, 10.0).is_none());
        assert!(app.on_play_progress_changed(80.0, 100.0).is_none());
        let req = app.on_play_progress_changed(95.0, 100.0).expect("preload request");
        assert_ne!(req.music_info["id"], json!("a"));
        assert_eq!(app.preload_next.info(), req.music_info["id"].as_str());
        assert!(app.preload_next.is_loading());
        assert_eq!(
            app.random_next_music_info.as_ref().unwrap()["musicInfo"]["id"],
            req.music_info["id"]
        );
        // 已有 info 不再触发；后台完成后解除 loading。
        assert!(app.on_play_progress_changed(96.0, 100.0).is_none());
        app.complete_preload_next(req.seq);
        assert!(!app.preload_next.is_loading());
        // 自动下一首优先消费随机预选缓存，且切歌重置预加载/随机缓存。
        let next_req = app.next_or_prev(1, false).expect("play next");
        assert_eq!(next_req.music_info["id"], req.music_info["id"]);
        assert!(app.random_next_music_info.is_none());
        assert!(!app.preload_next.has_info());
        assert_eq!(app.played_list.len(), 2);
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn preload_next_config_updated_reset_stale_seq_and_temp_entry() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-preload-config-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");
        let queue = vec![
            json!({"id": "a", "name": "A", "source": "kw"}),
            json!({"id": "b", "name": "B", "source": "kw"}),
        ];
        app.update_setting_value("player.togglePlayMethod", json!("listLoop")).unwrap();
        app.prepare_play_from_list(queue.clone(), 0, Some("u_test")).unwrap();
        let req = app.on_play_progress_changed(95.0, 100.0).expect("preload b");
        assert_eq!(req.music_info["id"], json!("b"));
        app.complete_preload_next(req.seq);
        // configUpdated：已有非临时 info 时重置预加载与随机预选，并写入当前进度作基准。
        app.play_progress_now_ms = 42_000.0;
        app.random_next_music_info = Some(json!({
            "musicInfo": {"id": "b"},
            "listId": "u_test",
            "isTempPlay": false
        }));
        app.update_setting_value("player.togglePlayMethod", json!("listLoop")).unwrap();
        assert!(!app.preload_next.has_info());
        assert!(app.random_next_music_info.is_none());
        assert_eq!(app.preload_next.pre_progress(), 42.0);
        // 切歌重置代次：旧 seq 完成回调不影响新曲。
        let old_seq = app.preload_next.preload_seq();
        app.prepare_play_from_list(queue.clone(), 1, Some("u_test")).unwrap();
        assert_eq!(app.preload_next.preload_seq(), old_seq + 1);
        app.complete_preload_next(old_seq);
        // listLoop 下一首回绕到 a；新曲进度 95s 可再次预加载。
        let req2 = app.on_play_progress_changed(95.0, 100.0).expect("preload a");
        assert_eq!(req2.music_info["id"], json!("a"));
        // 临时播放条目不因 togglePlayMethod 改动重置。
        app.prepare_play_from_list(queue.clone(), 0, Some("u_test")).unwrap();
        app.add_play_later("u_test", &[json!({"id": "t", "name": "T", "source": "kw"})]);
        let req3 = app.on_play_progress_changed(95.0, 100.0).expect("preload temp");
        assert_eq!(req3.music_info["id"], json!("t"));
        assert!(app.preload_next.info_is_temp_play());
        let seq_before = app.preload_next.preload_seq();
        app.update_setting_value("player.togglePlayMethod", json!("listLoop")).unwrap();
        assert_eq!(app.preload_next.preload_seq(), seq_before);
        assert!(app.preload_next.has_info());
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn native_queue_mirror_replaces_only_on_valid_array() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        let dir = std::env::temp_dir().join(format!(
            "lx-native-queue-mirror-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");
        assert!(app.native_queue_mirror.is_empty());
        app.sync_native_queue_mirror(r#"[{"id":"a__//t1__//https://u"},{"id":"a__//t2__//default"}]"#);
        assert_eq!(app.native_queue_mirror.len(), 2);
        assert_eq!(app.native_queue_mirror[1]["id"], json!("a__//t2__//default"));
        // 非法 JSON / 非数组保留旧镜像（对应原版 catch 后仅 warn）。
        app.sync_native_queue_mirror("not-json");
        app.sync_native_queue_mirror("{}");
        assert_eq!(app.native_queue_mirror.len(), 2);
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

}
