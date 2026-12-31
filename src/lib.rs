use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use plugins::file_storage::FileStorage;
use plugins::storage::{Storage, StorageError};
use serde_json::{json, Value};
use slint::{ModelRc, SharedString, VecModel};

use crate::utils::js::js_truthy;
use crate::app_controller::{
    clean_music_info, interval_to_ms, row_artist, row_duration, row_source, row_title,
    AppController, ChoosePathPurpose, ImportListOutcome, MylistConfirmAction, PlayRequest,
    SourceUpdateNextStep,
};
use crate::core::path_browser::{default_download_music_dir, download_directory_path};
use crate::core::player::permission_prompt::PermissionPromptKind;
use crate::app_worker::{PlaySuccess, WorkerJob, WorkerResult};
use crate::utils::js::js_string;

slint::include_modules!();

pub mod app_controller;
pub mod app_worker;
pub mod config;
pub mod core;
pub mod lang;
pub mod plugins;
pub mod setting_defs;
pub mod ui_i18n;
pub mod ui_model;
pub mod ui_fonts;
pub mod store;
pub mod utils;

static APP_STORAGE: OnceLock<Storage> = OnceLock::new();
static APP_FILES_DIR: OnceLock<PathBuf> = OnceLock::new();

/// 初始化全局持久存储（文件后端）。重复调用返回已初始化的实例。
pub fn init_app_storage(dir: PathBuf) -> Result<&'static Storage, StorageError> {
    if let Some(storage) = APP_STORAGE.get() {
        return Ok(storage);
    }
    let backend = FileStorage::new(dir)?;
    let _ = APP_STORAGE.set(Storage::new(backend));
    Ok(APP_STORAGE.get().expect("APP_STORAGE initialized"))
}

pub fn app_storage() -> Option<&'static Storage> {
    APP_STORAGE.get()
}

fn format_time(ms: f64) -> String {
    let total = if ms.is_finite() && ms > 0.0 { (ms / 1000.0).floor() as u64 } else { 0 };
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

fn make_song_rows(items: &[Value]) -> ModelRc<SongRow> {
    let rows: Vec<SongRow> = items
        .iter()
        .map(|music| SongRow {
            cover: slint::Image::default(),
            title: row_title(music).into(),
            artist: row_artist(music).into(),
            duration: row_duration(music).into(),
            source: row_source(music).into(),
            source_label: String::new().into(),
            album: String::new().into(),
            quality: String::new().into(),
            selected: false,
            idx: 0,
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

fn load_cover_image(app: &AppController, url: &str) -> slint::Image {
    if url.is_empty() {
        return slint::Image::default();
    }
    match app.songlist_cover_path(url) {
        Some(path) => slint::Image::load_from_path(std::path::Path::new(path)).unwrap_or_default(),
        None => slint::Image::default(),
    }
}

/// 歌单网格/搜索结果行：对应原版 `<Image source={{ uri: item.img }} />` 的封面列。
fn make_songlist_rows(app: &AppController, items: &[Value]) -> ModelRc<SongRow> {
    let rows: Vec<SongRow> = items
        .iter()
        .enumerate()
        .map(|(idx, item)| {
            let url = item.get("img").and_then(Value::as_str).unwrap_or("");
            let source = row_source(item);
            SongRow {
                cover: load_cover_image(app, url),
                title: row_title(item).into(),
                artist: row_artist(item).into(),
                duration: row_duration(item).into(),
                source_label: if source.is_empty() {
                    String::new().into()
                } else {
                    search_source_label_for(app, &source).into()
                },
                source: source.into(),
                album: String::new().into(),
                quality: String::new().into(),
                selected: false,
                idx: idx as i32,
            }
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

fn request_songlist_covers(
    tx: &Sender<WorkerJob>,
    app: &mut AppController,
    urls: impl IntoIterator<Item = String>,
) {
    let mut request = Vec::new();
    for url in urls {
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            continue;
        }
        if app.songlist_covers.contains_key(&url) {
            continue;
        }
        if app.songlist_covers_requesting.insert(url.clone()) {
            request.push(url);
        }
    }
    if !request.is_empty() {
        let _ = tx.send(WorkerJob::FetchSonglistCovers { urls: request });
    }
}

fn songlist_item_urls(items: &[Value]) -> Vec<String> {
    items
        .iter()
        .filter_map(|item| item.get("img").and_then(Value::as_str))
        .filter(|url| !url.is_empty())
        .map(str::to_string)
        .collect()
}

pub(crate) fn row_artist_raw(music: &Value) -> String {
    match music.get("singer") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("/"),
        _ => String::new(),
    }
}

fn row_album(music: &Value) -> String {
    music
        .get("meta")
        .and_then(|m| m.get("albumName"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

/// OnlineList 行：序号、音质角标、来源角标（搜索聚合时）、歌手（可选专辑）、时长、
/// 更多按钮与多选选中态。scope 为 leaderboard / search / songlist_detail。
fn online_row_values(app: &AppController, scope: &str) -> Vec<SongRow> {
    let songs = match scope {
        "search" => &app.search_songs,
        "songlist_detail" => &app.songlist_detail_songs,
        _ => &app.leaderboard_songs,
    };
    let selected = &app.online_ui(scope).selected;
    songs
        .iter()
        .enumerate()
        .map(|(idx, music)| SongRow {
            cover: slint::Image::default(),
            title: row_title(music).into(),
            artist: row_artist_raw(music).into(),
            duration: row_duration(music).into(),
            source: row_source(music).into(),
            source_label: search_source_label_for(
                app,
                music.get("source").and_then(Value::as_str).unwrap_or(""),
            )
            .into(),
            album: row_album(music).into(),
            quality: app.music_quality_badge(music).into(),
            selected: selected.contains(&idx),
            idx: idx as i32,
        })
        .collect()
}

/// 按 scope 回写 OnlineList 行模型；排行榜保留横屏两列拆分。
fn push_online_rows(ui: &MainWindow, app: &AppController, scope: &str) {
    let rows = online_row_values(app, scope);
    match scope {
        "search" => {
            ui.set_search_results(ModelRc::new(VecModel::from(rows)));
        }
        "songlist_detail" => {
            ui.set_songlist_detail_songs(ModelRc::new(VecModel::from(rows)));
        }
        _ => {
            let left: Vec<SongRow> = rows.iter().filter(|r| r.idx % 2 == 0).cloned().collect();
            let right: Vec<SongRow> = rows.iter().filter(|r| r.idx % 2 == 1).cloned().collect();
            ui.set_leaderboard_songs(ModelRc::new(VecModel::from(rows)));
            ui.set_leaderboard_left_songs(ModelRc::new(VecModel::from(left)));
            ui.set_leaderboard_right_songs(ModelRc::new(VecModel::from(right)));
        }
    }
}

fn push_leaderboard_rows(ui: &MainWindow, app: &AppController) {
    push_online_rows(ui, app, "leaderboard");
}

/// 把指定 scope 的 OnlineList 多选 UI 属性同步到 Slint。
fn sync_online_multi_ui(ui: &MainWindow, app: &AppController, scope: &str) {
    let state = app.online_ui(scope);
    match scope {
        "search" => {
            ui.set_search_multi_mode(state.multi_mode);
            ui.set_search_select_all(state.select_all);
            ui.set_search_select_mode(state.select_mode.clone().into());
        }
        "songlist_detail" => {
            ui.set_songlist_detail_multi_mode(state.multi_mode);
            ui.set_songlist_detail_select_all(state.select_all);
            ui.set_songlist_detail_select_mode(state.select_mode.clone().into());
        }
        _ => {
            ui.set_leaderboard_multi_mode(state.multi_mode);
            ui.set_leaderboard_select_all(state.select_all);
            ui.set_leaderboard_select_mode(state.select_mode.clone().into());
        }
    }
}

fn make_chips(items: Vec<(String, String)>) -> ModelRc<ChipItem> {
    let rows: Vec<ChipItem> = items
        .into_iter()
        .map(|(id, label)| ChipItem {
            id: id.into(),
            label: label.into(),
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

/// 对应原版 `lang/zh-cn.json` 的 `source_real_*` / `source_alias_*`。
fn search_source_label(app: &AppController, source: &str, alias: bool) -> String {
    let key = format!("source_{}_{}", if alias { "alias" } else { "real" }, source);
    let label = app.i18n_text(&key);
    if label.is_empty() { source.to_string() } else { label }
}

fn search_source_label_for(app: &AppController, source: &str) -> String {
    let alias = app
        .setting
        .get("common.sourceNameType")
        .and_then(Value::as_str)
        == Some("alias");
    search_source_label(app, source, alias)
}

/// 对应原版 `store/search/music/state.ts`：源顺序 kw/kg/tx/wy/mg/all（au 默认关闭）。
fn search_source_chips(app: &AppController) -> ModelRc<ChipItem> {
    let items = ["kw", "kg", "tx", "wy", "mg", "all"]
        .into_iter()
        .filter(|source| {
            *source == "all"
                || crate::config::source_availability::is_playback_source_enabled(source)
        })
        .map(|source| (source.to_string(), search_source_label_for(app, source)))
        .collect();
    make_chips(items)
}

fn search_history_chips(app: &AppController) -> ModelRc<ChipItem> {
    make_chips(
        app.search_history
            .iter()
            .map(|word| (word.clone(), word.clone()))
            .collect(),
    )
}

/// 搜索页静态状态同步：类型页签、当前源、下拉菜单文案、热搜/历史开关与历史词。
fn sync_search_static(ui: &MainWindow, app: &AppController) {
    ui.set_search_type(if app.search_type == "songlist" { 1 } else { 0 });
    ui.set_search_source(app.search_source.clone().into());
    ui.set_search_source_label(search_source_label_for(app, &app.search_source).into());
    ui.set_show_hot_search(app.search_hot_search_enabled());
    ui.set_show_history_search(app.search_history_enabled());
    ui.set_search_history(search_history_chips(app));
    ui.set_search_show_album(
        app.setting
            .get("list.isShowAlbumName")
            .map(js_truthy)
            .unwrap_or(false),
    );
    ui.set_search_show_interval(
        app.setting
            .get("list.isShowInterval")
            .map(js_truthy)
            .unwrap_or(true),
    );
}

/// 对应原版列表 Footer：loading/end/error 文案；仅 error 可点击重试。
/// B27 三语模板替换：把 `Map<String, Value>` 交给 `AppController::i18n_text_with`。
fn tr_with(app: &AppController, key: &str, pairs: &[(&str, &str)]) -> String {
    let vals = pairs
        .iter()
        .map(|(k, v)| (k.to_string(), Value::String(v.to_string())))
        .collect();
    app.i18n_text_with(key, &vals)
}

fn apply_search_footer(ui: &MainWindow, app: &AppController, status: &str) {
    let (text, clickable) = match status {
        "refreshing" => (String::new(), false),
        "loading" => (app.i18n_text("list_loading"), false),
        "end" => (app.i18n_text("list_end"), false),
        "error" => (app.i18n_text("list_error"), true),
        _ => (String::new(), false),
    };
    ui.set_search_footer_text(text.into());
    ui.set_search_footer_clickable(clickable);
    // 原版 ScrollView onEndReached 仅在 status === 'idle' 时触发下一页；结束/错误走 Footer 分支。
    ui.set_search_can_load_more(status == "idle");
    ui.set_search_refreshing(status == "refreshing");
}

/// 对应原版 `loadList('', source, type)` / 清空输入：显示 BlankView 并按开关拉取热搜。
fn show_search_home(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
    clear_query: bool,
) {
    if clear_query {
        app.search_query.clear();
    }
    app.search_page = 1;
    app.search_has_more = false;
    app.search_status = "idle".to_string();
    app.search_tips_allowed = false;
    // BlankView 挂载时原版 List/OnlineList 卸载，多选会话、行菜单等交互状态随之复位。
    app.reset_online_ui("search");
    sync_online_multi_ui(ui, app, "search");
    ui.set_search_show_blank(true);
    ui.set_search_tips_visible(false);
    apply_search_footer(ui, app, "idle");
    if app.search_hot_search_enabled() {
        let _ = tx.send(WorkerJob::HotSearch {
            source: app.search_source.clone(),
        });
    }
}

/// 对应原版 `handleSearch(text)`：收起联想、写搜索文本、记历史、按当前类型/源请求第一页。
fn start_search(ui: &MainWindow, app: &mut AppController, tx: &Sender<WorkerJob>, raw: &str) {
    let query = raw.trim().to_string();
    ui.set_search_text(query.clone().into());
    app.search_query = query.clone();
    app.search_tips_allowed = false;
    ui.set_search_tips_visible(false);
    if query.is_empty() {
        show_search_home(ui, app, tx, false);
        return;
    }
    app.record_search_history(&query);
    sync_search_static(ui, app);
    load_search_page(ui, app, tx, 1, true);
}

/// 发起当前类别的搜索页请求；`fresh` 表示切词/切源/切类型，视觉上先清空列表进入 loading。
fn load_search_page(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
    page: u32,
    fresh: bool,
) {
    let query = app.search_query.clone();
    if query.is_empty() {
        show_search_home(ui, app, tx, false);
        return;
    }
    app.search_seq = app.search_seq.wrapping_add(1);
    let seq = app.search_seq;
    app.search_tips_allowed = false;
    ui.set_search_tips_visible(false);
    ui.set_search_show_blank(false);
    app.search_status = "loading".to_string();
    if fresh {
        app.search_page = 1;
        app.search_has_more = false;
        app.online_after_list_update("search", false);
        if app.search_type == "songlist" {
            ui.set_songlist_results(make_songlist_rows(&app, &[]));
        } else {
            ui.set_search_results(make_song_rows(&[]));
            sync_online_multi_ui(ui, app, "search");
        }
    }
    apply_search_footer(ui, app, "loading");
    let source = app.search_source.clone();
    let job = if app.search_type == "songlist" {
        WorkerJob::SearchSonglists {
            seq,
            query,
            source,
            page,
        }
    } else {
        WorkerJob::SearchSongs {
            seq,
            query,
            source,
            page,
        }
    };
    let _ = tx.send(job);
}

/// 对应原版 `lang/zh-cn.json` 的 `songlist_${tid}`（SortTab.tsx 用 tid 拼 key）。
fn songlist_sort_label(app: &AppController, tid: &str) -> String {
    let key = format!("songlist_{tid}");
    let label = app.i18n_text(&key);
    if label.is_empty() { tid.to_string() } else { label }
}

/// 对应原版 `songlistState.sources` + `SourceSelector`（来源名称随 `common.sourceNameType`）。
fn songlist_source_chips(app: &AppController) -> ModelRc<ChipItem> {
    make_chips(
        app.songlist_sources()
            .into_iter()
            .map(|source| {
                let label = search_source_label_for(app, &source);
                (source, label)
            })
            .collect(),
    )
}

/// 对应原版 `SortTab.setSource(source, activeTab)`：`songlistState.sortList[source] ?? []`。
fn songlist_sort_chips(app: &AppController) -> ModelRc<ChipItem> {
    make_chips(
        app.songlist_sorts(&app.songlist_source)
            .iter()
            .filter_map(|sort| {
                let id = sort.get("id").and_then(Value::as_str)?;
                let tid = sort.get("tid").and_then(Value::as_str).unwrap_or(id);
                Some((id.to_string(), songlist_sort_label(app, tid)))
            })
            .collect(),
    )
}

/// 对应原版 `SongList/TagList/List.tsx`：
/// `[默认项(组名空), 热门, ...tagInfo.tags].filter(t => t.list.length)`。
fn make_tag_groups(app: &AppController, info: &Value, _source: &str) -> ModelRc<TagGroupRow> {
    let mut groups: Vec<TagGroupRow> = Vec::new();
    let default_items = vec![ChipItem {
        id: "".into(),
        label: app.i18n_text("songlist_tag_default").into(),
    }];
    groups.push(TagGroupRow {
        name: "".into(),
        items: ModelRc::new(VecModel::from(default_items)),
    });
    let hot: Vec<ChipItem> = info
        .get("hotTag")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let name = item.get("name").and_then(Value::as_str)?;
                    let id = item.get("id").and_then(Value::as_str).unwrap_or("");
                    Some(ChipItem {
                        id: id.to_string().into(),
                        label: name.to_string().into(),
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if !hot.is_empty() {
        groups.push(TagGroupRow {
            name: app.i18n_text("songlist_tag_hot").into(),
            items: ModelRc::new(VecModel::from(hot)),
        });
    }
    if let Some(tag_groups) = info.get("tags").and_then(Value::as_array) {
        for group in tag_groups {
            let name = group.get("name").and_then(Value::as_str).unwrap_or("");
            let items: Vec<ChipItem> = group
                .get("list")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| {
                            let name = item.get("name").and_then(Value::as_str)?;
                            let id = item.get("id").and_then(Value::as_str).unwrap_or("");
                            Some(ChipItem {
                                id: id.to_string().into(),
                                label: name.to_string().into(),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            if !items.is_empty() {
                groups.push(TagGroupRow {
                    name: name.to_string().into(),
                    items: ModelRc::new(VecModel::from(items)),
                });
            }
        }
    }
    ModelRc::new(VecModel::from(groups))
}

/// TagList 首次加载中的占位：仅默认分组（`list.length == 1` 时显示“加载中...”）。
fn default_tag_groups(app: &AppController) -> ModelRc<TagGroupRow> {
    ModelRc::new(VecModel::from(vec![TagGroupRow {
        name: "".into(),
        items: ModelRc::new(VecModel::from(vec![ChipItem {
            id: "".into(),
            label: app.i18n_text("songlist_tag_default").into(),
        }])),
    }]))
}

fn apply_songlist_footer(ui: &MainWindow, app: &AppController, status: &str) {
    let (text, clickable) = match status {
        "loading" => (app.i18n_text("list_loading"), false),
        "end" => (app.i18n_text("list_end"), false),
        "error" => (app.i18n_text("list_error"), true),
        _ => (String::new(), false),
    };
    ui.set_songlist_footer_text(text.into());
    ui.set_songlist_footer_clickable(clickable);
    ui.set_songlist_can_load_more(status == "idle");
}

/// 同步歌单广场静态状态：来源下拉/排序页签/当前标签/网格/Footer。
fn sync_songlist_static(ui: &MainWindow, app: &AppController) {
    ui.set_songlist_source(app.songlist_source.clone().into());
    ui.set_songlist_source_label(search_source_label_for(app, &app.songlist_source).into());
    ui.set_songlist_sources(songlist_source_chips(app));
    ui.set_songlist_sorts(songlist_sort_chips(app));
    ui.set_songlist_sort_id(app.songlist_sort_id.clone().into());
    ui.set_songlist_tag_id(app.songlist_tag_id.clone().into());
    ui.set_songlist_tag_name(
        if app.songlist_tag_name.is_empty() {
            app.i18n_text("songlist_tag_default")
        } else {
            app.songlist_tag_name.clone()
        }
        .into(),
    );
    ui.set_songlist_items(make_songlist_rows(&app, &app.songlist_list));
    apply_songlist_footer(ui, app, &app.songlist_status);
}

/// 对应原版 SongList/List.tsx loadList/handleLoadMore：请求当前源/排序/标签的指定页。
fn load_songlist_page(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
    page: u32,
    fresh: bool,
) {
    // 原版 SongList/List.tsx loadList：listInfo 的 source/sortId/tagId 全匹配且 list 非空时
    // 不请求，直接把 store 列表回填 UI（重选同一排序/标签走此分支）。
    if fresh
        && !app.songlist_list.is_empty()
        && app.songlist_store_source == app.songlist_source
        && app.songlist_store_sort_id == app.songlist_sort_id
        && app.songlist_store_tag_id == app.songlist_tag_id
    {
        ui.set_songlist_items(make_songlist_rows(&app, &app.songlist_list));
        apply_songlist_footer(ui, app, &app.songlist_status);
        let covers = songlist_item_urls(&app.songlist_list);
        request_songlist_covers(tx, app, covers);
        return;
    }
    let seq = app.next_songlist_seq();
    app.songlist_status = "loading".to_string();
    if fresh {
        app.songlist_page = 1;
        app.songlist_has_more = false;
        app.songlist_list.clear();
        ui.set_songlist_items(make_songlist_rows(&app, &app.songlist_list));
    }
    apply_songlist_footer(ui, app, "loading");
    let _ = tx.send(WorkerJob::SonglistList {
        seq,
        source: app.songlist_source.clone(),
        sort_id: app.songlist_sort_id.clone(),
        tag_id: app.songlist_tag_id.clone(),
        page,
        reset_info: fresh,
        is_refresh: false,
    });
}

/// 从歌单广场/搜索歌单列表项提取原版路由 `info` 中会被头部使用的字段。
fn songlist_detail_route_from_item(item: &Value) -> Value {
    let mut map = serde_json::Map::new();
    for key in ["name", "desc", "play_count", "img"] {
        if let Some(value) = item.get(key) {
            if !value.is_null() {
                map.insert(key.to_string(), value.clone());
            }
        }
    }
    Value::Object(map)
}

fn apply_songlist_detail_header(ui: &MainWindow, app: &AppController) {
    let (name, desc, play_count, img) = app.songlist_detail_header();
    ui.set_songlist_detail_cover(load_cover_image(app, &img));
    ui.set_songlist_detail_name(name.into());
    ui.set_songlist_detail_desc(desc.into());
    ui.set_songlist_detail_play_count(play_count.into());
    ui.set_songlist_detail_show_album(
        app.setting
            .get("list.isShowAlbumName")
            .map(js_truthy)
            .unwrap_or(false),
    );
    ui.set_songlist_detail_show_interval(
        app.setting
            .get("list.isShowInterval")
            .map(js_truthy)
            .unwrap_or(true),
    );
}

fn apply_songlist_detail_footer(ui: &MainWindow, app: &AppController, status: &str) {
    let (text, clickable) = match status {
        "refreshing" => (String::new(), false),
        "loading" => (app.i18n_text("list_loading"), false),
        "end" => (app.i18n_text("list_end"), false),
        "error" => (app.i18n_text("list_error"), true),
        _ => (String::new(), false),
    };
    ui.set_songlist_detail_footer_text(text.into());
    ui.set_songlist_detail_footer_clickable(clickable);
    ui.set_songlist_detail_can_load_more(status == "idle");
    ui.set_songlist_detail_refreshing(status == "refreshing");
}

/// 对应 `SonglistDetail/MusicList.tsx` loadList/handleLoadMore/handleRefresh 的分页请求。
fn load_songlist_detail_page(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
    page: u32,
    reset_detail: bool,
    is_refresh: bool,
) {
    let seq = app.next_songlist_detail_seq();
    app.songlist_detail_status = if is_refresh { "refreshing" } else { "loading" }.to_string();
    apply_songlist_detail_footer(ui, app, &app.songlist_detail_status);
    let _ = tx.send(WorkerJob::SonglistDetail {
        seq,
        source: app.songlist_detail_source.clone(),
        id: app.songlist_detail_id.clone(),
        page,
        reset_detail,
        is_refresh,
    });
}

/// 对应 `navigations.pushSonglistDetailScreen(home, info)` 打开歌单详情。
fn open_songlist_detail(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
    source: &str,
    id: &str,
    route: Value,
) {
    app.songlist_detail_begin(source, id, route);
    app.reset_online_ui("songlist_detail");
    sync_online_multi_ui(ui, app, "songlist_detail");
    app.pending_collect_update = None;
    app.songlist_collect_pending = false;
    ui.set_duplicate_collect_dialog_open(false);
    ui.set_songlist_detail_songs(make_song_rows(&[]));
    apply_songlist_detail_header(ui, app);
    let detail_url = app.songlist_detail_img();
    request_songlist_covers(tx, app, [detail_url]);
    ui.set_show_songlist_detail(true);
    ui.set_status_text("".into());
    load_songlist_detail_page(ui, app, tx, 1, true, false);
}

/// 对应 `SonglistDetail/listAction.ts handlePlay`：先以当前已加载歌曲写临时播放列表并起播，
/// 再后台拉全量列表回填临时列表（若仍为当前临时歌单且正在播放该临时列表，同步替换队列）。
fn start_songlist_play(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
    index: usize,
) {
    let list = app.songlist_detail_songs.clone();
    if list.is_empty() || index >= list.len() {
        return;
    }
    let source = app.songlist_detail_source.clone();
    let id = app.songlist_detail_id.clone();
    let list_id = format!("{source}__{id}");
    if app.list.set_temp_list(&app.data, &list_id, &list).is_err() {
        app.status_text = app.i18n_text("songlist_action_failed");
        push_status(ui, app);
        return;
    }
    let request = app.prepare_play_from_list(list, index, Some(crate::config::constant::LIST_IDS_TEMP));
    ui.set_is_loved(app.is_current_loved());
    apply_playback_started(ui, app);
    if !dispatch_play(ui, app, tx, request) {
        ui.set_status_text(app.custom_text("c_bg_task_unavailable").into());
        return;
    }
    let _ = tx.send(WorkerJob::SonglistAll {
        purpose: crate::app_worker::SonglistAllPurpose::PlayAll {
            list_id: list_id.clone(),
        },
        source,
        id,
        is_refresh: false,
    });
}

/// 对应 `SonglistDetail/listAction.ts handleCollect` 入口：未收藏直接后台拉全量新建；
/// 已收藏弹 ConfirmAlert（重复收藏提示），确认后走 `syncSourceList`。
fn request_songlist_collect(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
) {
    if app.songlist_collect_pending {
        return;
    }
    let info_name = app
        .songlist_detail_info
        .get("name")
        .filter(|v| !v.is_null() && crate::utils::js::js_truthy(v))
        .map(|v| js_string(Some(v)))
        .unwrap_or_default();
    if info_name.is_empty() {
        return;
    }
    let source = app.songlist_detail_source.clone();
    let id = app.songlist_detail_id.clone();
    let list_id = format!("{source}__{id}");
    if let Some(target) = app.songlist_collected_list(&list_id, &id) {
        let target_id = target.get("id").map(|v| js_string(Some(v))).unwrap_or_default();
        let target_name = target
            .get("name")
            .map(|v| js_string(Some(v)))
            .unwrap_or_default();
        let target_source = target
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let target_source_list_id = target
            .get("sourceListId")
            .map(|v| js_string(Some(v)))
            .unwrap_or_default();
        app.pending_collect_update = Some(json!({
            "kind": "songlist",
            "user_list_id": target_id,
            "list_name": target_name,
            "source": target_source,
            "source_list_id": target_source_list_id,
        }));
        ui.set_duplicate_collect_message(
            tr_with(app, "duplicate_list_tip", &[("name", target_name.as_str())]).into(),
        );
        ui.set_duplicate_collect_dialog_open(true);
        return;
    }
    app.songlist_collect_pending = true;
    let _ = tx.send(WorkerJob::SonglistAll {
        purpose: crate::app_worker::SonglistAllPurpose::CollectNew {
            source: source.clone(),
            list_id,
            name: info_name,
        },
        source,
        id,
        is_refresh: false,
    });
}

/// 对应 JS `id.substring(0, 500)`（UTF-16 码元截断）。
fn js_substring_utf16(input: &str, max_units: usize) -> String {
    let mut out = String::new();
    let mut units = 0usize;
    for ch in input.chars() {
        let len = ch.len_utf16();
        if units + len > max_units {
            break;
        }
        out.push(ch);
        units += len;
    }
    out
}

/// 对应原版 Leaderboard/Vertical/HeaderBar/SourceSelector：来源表取 `leaderboardState.sources`，
/// 名称随 `common.sourceNameType` 显示 `source_real_*` / `source_alias_*`。
fn leaderboard_source_chips(app: &AppController) -> ModelRc<ChipItem> {
    let items = app
        .leaderboard_sources()
        .into_iter()
        .filter(|source| crate::config::source_availability::is_playback_source_enabled(source))
        .map(|source| {
            let label = search_source_label_for(app, &source);
            (source, label)
        })
        .collect();
    make_chips(items)
}

/// 对应原版 OnlineList Footer：loading/end/error 文案；仅 error 可点击重试。
fn apply_leaderboard_footer(ui: &MainWindow, app: &AppController, status: &str) {
    let (text, clickable) = match status {
        "refreshing" => (String::new(), false),
        "loading" => (app.i18n_text("list_loading"), false),
        "end" => (app.i18n_text("list_end"), false),
        "error" => (app.i18n_text("list_error"), true),
        _ => (String::new(), false),
    };
    ui.set_leaderboard_footer_text(text.into());
    ui.set_leaderboard_footer_clickable(clickable);
    ui.set_leaderboard_can_load_more(status == "idle");
    ui.set_leaderboard_refreshing(status == "refreshing");
}

fn leaderboard_board_chips(boards: &[Value]) -> ModelRc<ChipItem> {
    let items = boards
        .iter()
        .map(|board| {
            let id = board
                .get("id")
                .map(|v| js_string(Some(v)))
                .unwrap_or_default();
            let label = board
                .get("name")
                .map(|v| js_string(Some(v)))
                .unwrap_or_default();
            (id, label)
        })
        .collect();
    make_chips(items)
}

/// 设置页修改 `list.isShowAlbumName` / `list.isShowInterval` 后，立即刷新所有
/// OnlineList 页面（搜索 / 排行榜 / 歌单详情）的行显示属性。
fn sync_list_display_settings(ui: &MainWindow, app: &AppController) {
    let show_album = app
        .setting
        .get("list.isShowAlbumName")
        .map(js_truthy)
        .unwrap_or(false);
    let show_interval = app
        .setting
        .get("list.isShowInterval")
        .map(js_truthy)
        .unwrap_or(true);
    ui.set_search_show_album(show_album);
    ui.set_search_show_interval(show_interval);
    ui.set_leaderboard_show_album(show_album);
    ui.set_leaderboard_show_interval(show_interval);
    ui.set_songlist_detail_show_album(show_album);
    ui.set_songlist_detail_show_interval(show_interval);
}

fn sync_leaderboard_static(ui: &MainWindow, app: &AppController) {
    ui.set_leaderboard_source(app.leaderboard_source.clone().into());
    ui.set_leaderboard_source_label(search_source_label_for(app, &app.leaderboard_source).into());
    ui.set_leaderboard_sources(leaderboard_source_chips(app));
    ui.set_leaderboard_boards(leaderboard_board_chips(&app.leaderboard_boards));
    ui.set_leaderboard_active_board_id(app.leaderboard_active_board_id.clone().into());
    ui.set_leaderboard_board_name(app.leaderboard_board_name.clone().into());
    push_leaderboard_rows(&ui, app);
    apply_leaderboard_footer(ui, app, &app.leaderboard_detail_status);
    let drawer_left = app
        .setting
        .get("common.drawerLayoutPosition")
        .and_then(Value::as_str)
        != Some("right");
    ui.set_leaderboard_drawer_left(drawer_left);
    ui.set_leaderboard_show_album(
        app.setting
            .get("list.isShowAlbumName")
            .map(js_truthy)
            .unwrap_or(false),
    );
    ui.set_leaderboard_show_interval(
        app.setting
            .get("list.isShowInterval")
            .map(js_truthy)
            .unwrap_or(true),
    );
    ui.set_leaderboard_multi_mode(app.leaderboard_ui.multi_mode);
    ui.set_leaderboard_select_all(app.leaderboard_ui.select_all);
    ui.set_leaderboard_select_mode(app.leaderboard_ui.select_mode.clone().into());
    ui.set_leaderboard_row_menu_open(app.leaderboard_ui.menu_index.is_some());
    ui.set_leaderboard_row_menu_index(
        app.leaderboard_ui.menu_index
            .map(|v| v as i32)
            .unwrap_or(-1),
    );
}

/// 对应 `Leaderboard/MusicList.tsx` loadList：先清空 OnlineList，再判断 store 缓存命中，
/// 未命中才置 loading + setListDetailInfo(id) + getListDetail(id, 1)。
fn load_board_list(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
    source: &str,
    id: &str,
) {
    ui.set_leaderboard_songs(make_song_rows(&[]));
    // OnlineList.setList([], false)：列表替换时清空已选（若有）并把全选状态复位。
    app.leaderboard_after_list_update(false);
    if app.leaderboard_detail_has_cache(source, id) {
        app.leaderboard_songs = app
            .leaderboard_detail_info
            .get("list")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        push_leaderboard_rows(&ui, app);
        ui.set_leaderboard_multi_mode(app.leaderboard_ui.multi_mode);
        ui.set_leaderboard_select_all(app.leaderboard_ui.select_all);
        apply_leaderboard_footer(ui, app, &app.leaderboard_detail_status);
        return;
    }
    let seq = app.begin_leaderboard_detail(id);
    apply_leaderboard_footer(ui, app, "loading");
    let _ = tx.send(WorkerJob::LeaderboardDetail {
        seq,
        source: source.to_string(),
        id: id.to_string(),
        page: 1,
        reset_detail: true,
        is_refresh: false,
    });
}

/// 对应 OnlineList/listAction.handlePlay(musicInfo)：单曲写 `single__${Date.now()}` 临时列表起播。
fn start_online_single_play(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
    scope: &str,
    index: usize,
) -> bool {
    let Some(music) = app.online_songs(scope).get(index).cloned() else { return false };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let list_id = format!("single__{now}");
    let list = vec![music];
    if app.list.set_temp_list(&app.data, &list_id, &list).is_err() {
        ui.set_status_text(app.i18n_text("list_edit_action_tip_move_failed").into());
        return false;
    }
    let Some(request) = app.prepare_play_from_list(list, 0, Some(crate::config::constant::LIST_IDS_TEMP)) else {
        return false;
    };
    ui.set_is_loved(app.is_current_loved());
    apply_playback_started(ui, app);
    if !dispatch_play(ui, app, tx, Some(request)) {
        ui.set_status_text(app.custom_text("c_bg_task_unavailable").into());
        return false;
    }
    true
}

/// B27 `Search/MusicList.tsx handlePlayList`：把当前搜索结果写入
/// `search__${source}__${text}` 临时播放列表，再以 TEMP/index 起播。
fn start_search_play(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
    index: usize,
) -> bool {
    let list = app.search_songs.clone();
    if list.is_empty() || index >= list.len() {
        return false;
    }
    let list_id = format!("search__{}__{}", app.search_source, app.search_query);
    if app.list.set_temp_list(&app.data, &list_id, &list).is_err() {
        ui.set_status_text(app.i18n_text("songlist_action_failed").into());
        return false;
    }
    let Some(request) = app.prepare_play_from_list(list, index, Some(crate::config::constant::LIST_IDS_TEMP)) else {
        return false;
    };
    ui.set_is_loved(app.is_current_loved());
    apply_playback_started(ui, app);
    if !dispatch_play(ui, app, tx, Some(request)) {
        ui.set_status_text(app.custom_text("c_bg_task_unavailable").into());
        return false;
    }
    true
}

/// 对应 OnlineList.handlePress：多选模式走单选/连选；否则按
/// `list.isClickPlayList && onPlayList` 真值走整列表播放，否则单曲播放。
fn online_row_clicked(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
    scope: &str,
    index: usize,
) {
    let songs = app.online_songs(scope);
    if index >= songs.len() {
        return;
    }
    if app.online_ui(scope).multi_mode {
        let total = songs.len();
        app.online_select_row(scope, index, total);
        push_online_rows(ui, app, scope);
        sync_online_multi_ui(ui, app, scope);
        return;
    }
    let click_play_list = app
        .setting
        .get("list.isClickPlayList")
        .map(js_truthy)
        .unwrap_or(true);
    if !click_play_list {
        start_online_single_play(ui, app, tx, scope, index);
        return;
    }
    match scope {
        "leaderboard" => {
            let board_id = app
                .leaderboard_detail_info
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if !board_id.is_empty() {
                start_leaderboard_play(ui, app, tx, &board_id, index);
            }
        }
        "search" => {
            start_search_play(ui, app, tx, index);
        }
        "songlist_detail" => {
            start_songlist_play(ui, app, tx, index);
        }
        _ => {}
    }
}

fn leaderboard_refresh(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
) {
    // 原版 MusicList.handleRefresh：置 refreshing，保留当前详情 store 与已显示行，
    // getListDetail(id, 1, true)；不递增 reqSeq、不 setListDetailInfo。
    if app.leaderboard_detail_status == "refreshing" {
        return;
    }
    let id = app
        .leaderboard_detail_info
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let source = app
        .leaderboard_detail_info
        .get("source")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if id.is_empty() {
        return;
    }
    app.leaderboard_detail_status = "refreshing".to_string();
    apply_leaderboard_footer(ui, app, "refreshing");
    let _ = tx.send(WorkerJob::LeaderboardDetail {
        seq: app.leaderboard_detail_seq,
        source,
        id,
        page: 1,
        reset_detail: false,
        is_refresh: true,
    });
}

/// 对应 SonglistDetail/MusicList.tsx handleRefresh：保留当前已显示行，
/// 以当前 source/id 请求第 1 页 is_refresh=true。
fn refresh_songlist_detail(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
) {
    if app.songlist_detail_status == "refreshing" {
        return;
    }
    if app.songlist_detail_id.is_empty() || app.songlist_detail_source.is_empty() {
        return;
    }
    load_songlist_detail_page(ui, app, tx, 1, false, true);
}

/// 对应 Search/MusicList.tsx / SonglistList.tsx handleRefresh：
/// 保留已显示行，请求当前 query/source 第 1 页并置 refreshing。
fn refresh_search(ui: &MainWindow, app: &mut AppController, tx: &Sender<WorkerJob>) {
    if app.search_status == "refreshing" || app.search_query.is_empty() {
        return;
    }
    app.search_seq = app.search_seq.wrapping_add(1);
    let seq = app.search_seq;
    app.search_tips_allowed = false;
    ui.set_search_tips_visible(false);
    app.search_status = "refreshing".to_string();
    apply_search_footer(ui, app, "refreshing");
    let query = app.search_query.clone();
    let source = app.search_source.clone();
    let job = if app.search_type == "songlist" {
        WorkerJob::SearchSonglists {
            seq,
            query,
            source,
            page: 1,
        }
    } else {
        WorkerJob::SearchSongs {
            seq,
            query,
            source,
            page: 1,
        }
    };
    let _ = tx.send(job);
}

fn make_download_job(
    app: &AppController,
    music: Value,
    quality: String,
    attempt_id: u64,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> WorkerJob {
    let dir = app
        .setting
        .get("download.dir")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let template = app
        .setting
        .get("download.fileName")
        .and_then(Value::as_str)
        .unwrap_or("{title} - {artist}")
        .to_string();
    let max_task = app
        .setting
        .get("download.maxTask")
        .and_then(Value::as_f64)
        .map(|v| if v.is_finite() && v >= 1.0 { v.floor() as usize } else { 1 })
        .unwrap_or(1)
        .min(16);
    WorkerJob::Download {
        music_info: clean_music_info(&music),
        quality,
        dir,
        file_name_template: template,
        max_task,
        attempt_id,
        cancel,
    }
}

fn download_wifi_blocked(app: &AppController) -> bool {
    let only_wifi = app.setting.get("download.onlyWifi").map(js_truthy).unwrap_or(false);
    only_wifi && plugins::permissions::sdk_int() > 0 && !plugins::permissions::is_wifi_connected()
}

/// 统一下载派发：仅 WiFi 拦截 → 暂停等待；否则置 run/获取歌曲信息并发送 worker。
fn dispatch_download_attempt(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
    music: Value,
    quality: String,
) -> bool {
    if download_wifi_blocked(app) {
        app.mark_download_wifi_paused(&music);
        push_download(ui, app);
        push_status(ui, app);
        return false;
    }
    let (attempt_id, cancel) = app.begin_download_attempt(&music);
    let sent = tx
        .send(make_download_job(app, music.clone(), quality, attempt_id, cancel))
        .is_ok();
    if !sent {
        app.finish_download_attempt(&music, attempt_id);
        app.status_text = app.custom_text("c_download_task_send_failed");
    }
    sent
}

fn dispatch_due_download_retries(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
) {
    let due = app.take_due_download_retries();
    if due.is_empty() {
        return;
    }
    let mut any = false;
    for (music, quality) in due {
        if dispatch_download_attempt(ui, app, tx, music, quality) {
            any = true;
        }
    }
    if any {
        push_download(ui, app);
        push_status(ui, app);
    }
}

/// 按 B27 startNext 启动所有 waiting 下载任务（仅已激活授权时生效，worker 侧按 download.maxTask 控并发）。
fn dispatch_waiting_downloads(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
) {
    let (_device, _status, activated, _revoked) = app.license_summary();
    if !activated {
        return;
    }
    let tasks = app.waiting_downloads_to_start();
    if tasks.is_empty() {
        return;
    }
    let mut any = false;
    for (music, quality) in tasks {
        if dispatch_download_attempt(ui, app, tx, music, quality) {
            any = true;
        }
    }
    if any {
        push_download(ui, app);
        push_status(ui, app);
    }
}

fn send_worker_download(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
    music: Value,
    quality: String,
) {
    if dispatch_download_attempt(ui, app, tx, music, quality) {
        app.status_text = app.i18n_text("toast_added_to_queue");
    }
    push_download(ui, app);
    push_status(ui, app);
}

/// 对应 QualitySelect.onConfirm：按弹窗选择音质调用 startDownload(musicInfo, quality)。
fn confirm_online_quality(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
) {
    let scope = app.online_scope.clone();
    let Some(index) = app.online_ui(&scope).quality_index else { return };
    let Some(music) = app.online_songs(&scope).get(index).cloned() else { return };
    let quality = app.online_ui(&scope).quality_selected.clone();
    match app.queue_download_task(&music, &quality) {
        crate::app_controller::DownloadStartOutcome::Added => {
            send_worker_download(ui, app, tx, music, quality);
        }
        crate::app_controller::DownloadStartOutcome::AlreadyDone => {
            ui.set_status_text(app.i18n_text("toast_download_already_done").into());
        }
        crate::app_controller::DownloadStartOutcome::InQueue => {
            ui.set_status_text(app.i18n_text("toast_download_in_queue").into());
        }
    }
    app.online_ui_mut(&scope).quality_index = None;
    ui.set_leaderboard_quality_modal_open(false);
}

/// 对应 MultipleModeBar.onDownloadSelected → startBatchDownload(selectedList)。
fn download_online_selected(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
    scope: &str,
) {
    let selected = app.online_selected_musics(scope);
    if selected.is_empty() {
        return;
    }
    let high_quality = app
        .setting
        .get("player.playQuality")
        .and_then(Value::as_str)
        .unwrap_or("flac")
        .to_string();
    let added = app.queue_batch_downloads(&selected, &high_quality);
    if !added.is_empty() {
        ui.set_status_text(tr_with(app, "dl_toast_added_count", &[("count", &added.len().to_string())]).into());
        for (music, quality) in added {
            dispatch_download_attempt(ui, app, tx, music, quality);
        }
        push_download(ui, app);
        push_status(ui, app);
    }
    app.online_exit_multi(scope);
    push_online_rows(ui, app, scope);
    sync_online_multi_ui(ui, app, scope);
}

/// 对应 MusicAddModal / MusicMultiAddModal 列表按钮：单曲先查重（存在则提示且不关弹窗），
/// 批量直接添加；按 list.addMusicLocationType 插到顶/底；完成后退出多选并关闭弹窗。
fn online_add_to_list(
    ui: &MainWindow,
    app: &mut AppController,
    list_id: &str,
) -> bool {
    let scope = app.online_scope.clone();
    let playdetail_single = scope == "playdetail";
    let add_multi = if playdetail_single {
        false
    } else {
        app.online_ui(&scope).add_multi
    };
    let musics = if playdetail_single {
        app.play_detail_add_music.clone().into_iter().collect()
    } else if add_multi {
        app.online_selected_musics(&scope)
    } else {
        app.online_ui(&scope)
            .add_single_index
            .and_then(|idx| app.online_songs(&scope).get(idx).cloned())
            .into_iter()
            .collect()
    };
    if musics.is_empty() {
        return false;
    }
    if list_id.is_empty() {
        return false;
    }
    let list_id = list_id.to_string();
    if scope == "mylist" {
        let from_id = app.mylist_id.clone();
        let is_move = app.mylist_add_is_move;
        if !is_move && !add_multi {
            let exists = app
                .list
                .get_list_musics(&app.data, &list_id)
                .iter()
                .any(|m| {
                    let mid = m.get("id").map(|v| js_string(Some(v))).unwrap_or_default();
                    musics.iter().any(|item| {
                        item.get("id").map(|v| js_string(Some(v))).unwrap_or_default() == mid
                    })
                });
            if exists {
                ui.set_status_text(app.i18n_text("list_add_tip_exists").into());
                return false;
            }
        }
        let location = app
            .setting
            .get("list.addMusicLocationType")
            .and_then(Value::as_str)
            .unwrap_or("top")
            .to_string();
        let result = if is_move {
            app.list
                .list_music_move(&app.data, &from_id, &list_id, &musics, &location)
        } else {
            app.list
                .list_music_add(&app.data, &list_id, musics, &location)
        };
        match result {
            Ok(_) => {
                ui.set_status_text(app.i18n_text(if is_move { "list_edit_action_tip_move_success" } else { "list_edit_action_tip_add_success" }).into());
                app.refresh_mylist();
                app.mylist_clear_selection();
                app.mylist_ui.multi_mode = false;
                app.mylist_ui.prev_select_index = None;
                app.mylist_ui.add_multi = false;
                app.mylist_ui.add_single_index = None;
                app.mylist_add_is_move = false;
                ui.set_leaderboard_add_modal_open(false);
                ui.set_leaderboard_add_new_editing(false);
                ui.set_leaderboard_add_focus_pending(false);
                ui.set_leaderboard_add_new_name("".into());
                push_mylist(ui, app);
                true
            }
            Err(_) => {
                ui.set_status_text(app.i18n_text(if is_move { "list_edit_action_tip_move_failed" } else { "list_edit_action_tip_add_failed" }).into());
                false
            }
        }
    } else {
        if !add_multi {
            let exists = app
                .list
                .get_list_musics(&app.data, &list_id)
                .iter()
                .any(|m| {
                    let mid = m.get("id").map(|v| js_string(Some(v))).unwrap_or_default();
                    musics.iter().any(|item| {
                        item.get("id").map(|v| js_string(Some(v))).unwrap_or_default() == mid
                    })
                });
            if exists {
                ui.set_status_text(app.i18n_text("list_add_tip_exists").into());
                return false;
            }
        }
        let location = app
            .setting
            .get("list.addMusicLocationType")
            .and_then(Value::as_str)
            .unwrap_or("top")
            .to_string();
        let result = app
            .list
            .list_music_add(&app.data, &list_id, musics, &location);
        match result {
            Ok(_) => {
                ui.set_status_text(app.i18n_text("list_edit_action_tip_add_success").into());
                if app.mylist_id == list_id {
                    app.refresh_mylist();
                    push_mylist(ui, app);
                }
                if add_multi {
                    app.online_exit_multi(&scope);
                    push_online_rows(ui, app, &scope);
                    sync_online_multi_ui(ui, app, &scope);
                }
                if playdetail_single {
                    app.play_detail_add_music = None;
                } else {
                    let state = app.online_ui_mut(&scope);
                    state.add_multi = false;
                    state.add_single_index = None;
                }
                ui.set_leaderboard_add_modal_open(false);
                true
            }
            Err(_) => {
                ui.set_status_text(app.i18n_text("list_edit_action_tip_add_failed").into());
                false
            }
        }
    }
}

fn refresh_online_add_items(ui: &MainWindow, app: &AppController) {
    let scope = app.online_scope.as_str();
    let exclude_id: Option<&str> = if scope == "mylist" && app.online_ui("mylist").add_multi {
        Some(app.mylist_id.as_str())
    } else {
        None
    };
    // 对应 useMyList() = [loveList, ...userList]；OnlineList 的 listId 为 ''，不排除任何列表；
    // 我的列表添加/移动使用 MusicAddModal（单曲不排除当前列表）与 MusicMultiAddModal（批量排除当前列表）。
    let mut infos = Vec::with_capacity(1 + app.list.state.user_list.len());
    infos.push(app.list.state.love_list.clone());
    infos.extend(app.list.state.user_list.iter().cloned());
    let items: Vec<(String, String)> = infos
        .into_iter()
        .filter(|info| {
            exclude_id.map(|id| info.get("id").and_then(Value::as_str) != Some(id)).unwrap_or(true)
        })
        .map(|info| {
            let id = info.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            let name = info.get("name").and_then(Value::as_str).unwrap_or("").to_string();
            (id, name)
        })
        .collect();
    ui.set_leaderboard_add_items(make_chips(items));
}

fn create_user_list_from_name(
    ui: &MainWindow,
    app: &mut AppController,
    name: &str,
) -> bool {
    let name = name.trim().to_string();
    if name.is_empty() {
        return false;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let position = app.list.state.user_list.len();
    let result = app.list.list_create(
        &app.data,
        position as isize,
        &[serde_json::json!({
            "id": format!("userlist_{now}"),
            "name": name,
            "locationUpdateTime": Value::Null,
        })],
    );
    if result.is_ok() {
        refresh_online_add_items(ui, app);
        // 列表状态全局共享：新建后同步刷新我的列表抽屉与当前列表响应。
        push_mylist(ui, app);
        true
    } else {
        ui.set_status_text(app.i18n_text("list_edit_action_tip_add_failed").into());
        false
    }
}

/// 对应 MyList/MusicList/listAction.ts `handlePlay` → `playList(activeListId, index)`。
fn start_mylist_play(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
    index: usize,
) -> bool {
    let list = app.mylist_songs.clone();
    if list.is_empty() || index >= list.len() {
        return false;
    }
    let list_id = app.mylist_id.clone();
    let Some(request) = app.prepare_play_from_list(list, index, Some(&list_id)) else {
        return false;
    };
    ui.set_is_loved(app.is_current_loved());
    apply_playback_started(ui, app);
    if !dispatch_play(ui, app, tx, Some(request)) {
        ui.set_status_text(app.custom_text("c_bg_task_unavailable").into());
        return false;
    }
    true
}

/// 打开我的列表添加/移动弹窗（对应 MusicList index handleAddMusic / handleMoveMusic）。
fn open_mylist_add_modal(ui: &MainWindow, app: &mut AppController, is_move: bool, index: usize) {
    let Some(music) = app.mylist_songs.get(index).cloned() else { return };
    let selected = app.mylist_selected_musics();
    app.online_scope = "mylist".to_string();
    app.mylist_add_is_move = is_move;
    let title = if !selected.is_empty() {
        app.mylist_ui.add_multi = true;
        app.mylist_ui.add_single_index = None;
        format!(
            "{} {} {}",
            app.i18n_text(if is_move { "list_multi_add_title_first_move" } else { "list_multi_add_title_first_add" }),
            selected.len(),
            app.i18n_text("list_multi_add_title_last")
        )
    } else {
        app.mylist_ui.add_multi = false;
        app.mylist_ui.add_single_index = Some(index);
        format!(
            "{} {} {}",
            app.i18n_text(if is_move { "list_add_title_first_move" } else { "list_add_title_first_add" }),
            row_title(&music),
            app.i18n_text("list_add_title_last")
        )
    };
    app.mylist_ui.menu_index = None;
    refresh_online_add_items(ui, app);
    ui.set_mylist_menu_open(false);
    ui.set_mylist_menu_index(-1);
    ui.set_leaderboard_add_title(title.into());
    ui.set_leaderboard_add_new_editing(false);
    ui.set_leaderboard_add_focus_pending(false);
    ui.set_leaderboard_add_new_name("".into());
    ui.set_leaderboard_add_modal_open(true);
}

fn open_mylist_row_menu(ui: &MainWindow, app: &mut AppController, index: usize) {
    let Some(music) = app.mylist_songs.get(index).cloned() else { return };
    app.mylist_ui.menu_index = Some(index);
    let source_detail = app.mylist_menu_can_source_detail(&music);
    let remove_cache = app.mylist_menu_has_url_cache(&music);
    let dislike_enabled = !app.music_disliked(&music);
    let is_local = music.get("source").and_then(Value::as_str) == Some("local");
    let edit_metadata = app.mylist_menu_can_edit_metadata(&music);
    ui.set_mylist_menu_is_local(is_local);
    ui.set_mylist_menu_edit_metadata_enabled(edit_metadata);
    ui.set_mylist_menu_source_detail_enabled(source_detail);
    ui.set_mylist_menu_remove_cache_enabled(remove_cache);
    ui.set_mylist_menu_dislike_enabled(dislike_enabled);
    ui.set_mylist_menu_index(index as i32);
    ui.set_mylist_menu_open(true);
}

fn mylist_selected_ids(app: &AppController) -> Vec<String> {
    app.mylist_selected_musics()
        .iter()
        .map(|m| js_string(m.get("id")))
        .filter(|id| !id.is_empty())
        .collect()
}

fn share_online_music(
    ui: &MainWindow,
    app: &AppController,
    music: &Value,
) {
    let (title, detail_url) = app.share_music_parts(music);
    let name = music.get("name").and_then(Value::as_str).unwrap_or("");
    let share_type = app
        .setting
        .get("common.shareType")
        .and_then(Value::as_str)
        .unwrap_or("system");
    if share_type == "clipboard" {
        let text = if detail_url.is_empty() {
            title
        } else {
            format!("{title}\n{detail_url}")
        };
        if crate::plugins::permissions::copy_text(&text) {
            ui.set_status_text(app.i18n_text("copy_name_tip").into());
        }
    } else {
        let flat = title.chars().filter(|c| !c.is_whitespace()).collect::<String>();
        let text = if detail_url.is_empty() {
            flat
        } else {
            format!("{flat}\n{detail_url}")
        };
        let chooser_title = tr_with(app, "share_card_title_music", &[("name", name)]);
        if !crate::plugins::permissions::share_text(&chooser_title, &app.i18n_text("share_title_music"), &text) {
            ui.set_status_text(app.i18n_text("toast_share_failed").into());
        }
    }
}

/// 对应 Leaderboard/Vertical 首次挂载：读取持久设置里的 source/boardId，
/// 并行 getBoardsList(source) 回填抽屉与标题 + loadList(source, boardId)。
fn init_leaderboard(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
) {
    sync_leaderboard_static(ui, app);
    let source = app.leaderboard_source.clone();
    let seq = app.next_leaderboard_boards_seq();
    let _ = tx.send(WorkerJob::LeaderboardBoards {
        seq,
        source: source.clone(),
        select_mode: "init".to_string(),
    });
    let board_id = app.leaderboard_board_id.clone();
    load_board_list(ui, app, tx, &source, &board_id);
}

/// 以 `list` 写入临时播放列表并起播（对应 handlePlay 的前半段）：成功返回 true；
/// setTempList 失败时原版 await 抛错中断后续流程，这里返回 false 表示中止。
fn start_leaderboard_temp_play(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
    list_id: &str,
    list: &[Value],
    index: usize,
) -> bool {
    if list.is_empty() || index >= list.len() {
        return false;
    }
    if app.list.set_temp_list(&app.data, list_id, list).is_err() {
        return false;
    }
    let Some(request) = app.prepare_play_from_list(
        list.to_vec(),
        index,
        Some(crate::config::constant::LIST_IDS_TEMP),
    ) else {
        return false;
    };
    ui.set_is_loved(app.is_current_loved());
    apply_playback_started(ui, app);
    if !dispatch_play(ui, app, tx, Some(request)) {
        ui.set_status_text(app.custom_text("c_bg_task_unavailable").into());
        return false;
    }
    true
}

/// 对应 `Leaderboard/listAction.ts handlePlay`：
/// - 有当前详情 store 列表先写 temp 并起播（isPlayingList=true）；
/// - 列表为空先由后台取 getListDetail(id, 1)，拿到后再起播；
/// - 随后并行 await getListDetailAll(id)，按 isPlayingList / tempListMeta.id 决定回填或兜底起播。
fn start_leaderboard_play(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
    id: &str,
    index: usize,
) {
    let list_id = format!("board__{id}");
    // 原版 onPlayList / onPlay 传入 boardState.listDetailInfo.list（控制器镜像即 leaderboard_songs）。
    let list = app.leaderboard_songs.clone();
    if !list.is_empty() {
        if !start_leaderboard_temp_play(ui, app, tx, &list_id, &list, index) {
            return;
        }
        let _ = tx.send(WorkerJob::LeaderboardAll {
            purpose: crate::app_worker::LeaderboardAllPurpose::PlayAll {
                list_id,
                started: true,
                index,
            },
            id: id.to_string(),
            is_refresh: false,
        });
        return;
    }
    let _ = tx.send(WorkerJob::LeaderboardPlayFirst {
        id: id.to_string(),
        list_id,
        index,
    });
}

/// 对应 `Leaderboard/listAction.ts handleCollect` 入口：重复收藏弹确认框走 syncSourceList，
/// 否则后台拉全量列表后 createList（name/boardId/source/sourceListId 严格按原版）。
fn request_leaderboard_collect(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
    id: &str,
    name: &str,
    source: &str,
) {
    if app.leaderboard_collect_pending {
        return;
    }
    let list_id = format!("board__{id}");
    if let Some(target) = app.leaderboard_collected_list(&list_id) {
        let target_id = target.get("id").map(|v| js_string(Some(v))).unwrap_or_default();
        let target_name = target
            .get("name")
            .map(|v| js_string(Some(v)))
            .unwrap_or_default();
        let target_source = target
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let target_source_list_id = target
            .get("sourceListId")
            .map(|v| js_string(Some(v)))
            .unwrap_or_default();
        app.pending_collect_update = Some(json!({
            "kind": "board",
            "user_list_id": target_id,
            "list_name": target_name,
            "source": target_source,
            "source_list_id": target_source_list_id,
        }));
        ui.set_duplicate_collect_message(
            tr_with(app, "duplicate_list_tip", &[("name", target_name.as_str())]).into(),
        );
        ui.set_duplicate_collect_dialog_open(true);
        return;
    }
    app.leaderboard_collect_pending = true;
    let _ = tx.send(WorkerJob::LeaderboardAll {
        purpose: crate::app_worker::LeaderboardAllPurpose::CollectNew {
            source: source.to_string(),
            board_id: id.to_string(),
            name: name.to_string(),
        },
        id: id.to_string(),
        is_refresh: false,
    });
}

fn setting_categories(app: &AppController) -> Vec<(String, String, &'static str)> {
    setting_defs::GROUP_LIST
        .iter()
        .map(|(id, _title)| {
            let key = format!("setting_{id}");
            (id.to_string(), app.i18n_text(&key), "")
        })
        .collect()
}

/// 将当前语言的三语消息推送到 Slint 全局 L10n（对应原版 `useI18n` 触发重渲染）。
fn apply_ui_language(ui: &MainWindow, app: &AppController) {
    crate::ui_i18n::apply_ui_i18n(ui, &app.current_i18n());
}

fn build_setting_detail(app: &AppController, category: &str) -> (Vec<SettingRow>, Vec<String>) {
    let rows = setting_defs::build_detail(app, category);
    (rows, Vec::new())
}

fn make_setting_rows(rows: Vec<SettingRow>) -> ModelRc<SettingRow> {
    ModelRc::new(VecModel::from(rows))
}

fn make_source_rows(app: &AppController) -> ModelRc<SourceRow> {
    let rows: Vec<SourceRow> = app
        .source_list()
        .into_iter()
        .map(|info| {
            let unnamed = app.custom_text("c_unnamed_source");
            let name = info.get("name").and_then(Value::as_str).unwrap_or(&unnamed);
            let version = info.get("version").and_then(Value::as_str).unwrap_or("-");
            let author = info.get("author").and_then(Value::as_str).unwrap_or("");
            let active = info.get("isActive").and_then(Value::as_bool).unwrap_or(false);
            let description = info
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("")
                .lines()
                .next()
                .unwrap_or("");
            SourceRow {
                title: format!("{name} v{version}").into(),
                summary: format!("{author} · {description}").into(),
                active,
                id: info.get("id").and_then(Value::as_str).unwrap_or("").to_string().into(),
                update_alert: info.get("allowShowUpdateAlert").and_then(Value::as_bool).unwrap_or(true),
            }
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

fn source_summary_text(app: &AppController) -> String {
    let state = if app.source_status {
        app.custom_text("c_source_state_normal")
    } else {
        app.custom_text("c_source_state_initing")
    };
    let version = if app.source_version.is_empty() { "-".to_string() } else { app.source_version.clone() };
    app.custom_format(
        "c_source_summary_fmt",
        &[
            ("state", state),
            ("platforms", app.source_apis.to_string()),
            ("version", version),
            ("message", app.source_message.clone()),
        ],
    )
}

fn make_download_rows(app: &AppController) -> ModelRc<SongRow> {
    let rows: Vec<SongRow> = app
        .downloads_snapshot()
        .into_iter()
        .map(|task| {
            let meta = task.get("metadata");
            let music = meta.and_then(|m| m.get("musicInfo"));
            let title = music.map(row_title).unwrap_or_else(|| app.custom_text("c_unknown_song"));
            let artist = music.map(row_artist).unwrap_or_else(|| app.i18n_text("dl_unknown_singer"));
            let status_text = task
                .get("statusText")
                .and_then(Value::as_str)
                .or_else(|| task.get("status").and_then(Value::as_str))
                .unwrap_or("");
            SongRow {
                cover: slint::Image::default(),
                title: title.into(),
                artist: artist.into(),
                duration: "".into(),
                source: status_text.into(),
                source_label: String::new().into(),
                album: String::new().into(),
                quality: String::new().into(),
                selected: false,
                idx: 0,
            }
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

fn download_quality_label(app: &AppController, q: &str) -> String {
    match q {
        "128k" => "128kbps".into(),
        "320k" => "320kbps".into(),
        "flac" => "FLAC".into(),
        "flac24bit" => "FLAC 24bit".into(),
        "hires" => "Hi-Res".into(),
        other if other.is_empty() => app.custom_text("c_unknown_quality"),
        other => other.to_string(),
    }
}

fn download_size_text(bytes: f64) -> String {
    if !bytes.is_finite() || bytes <= 0.0 {
        return "0 B".into();
    }
    let units = ["B", "KB", "MB", "GB"];
    let mut v = bytes;
    let mut i = 0;
    while v >= 1024.0 && i + 1 < units.len() {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 { format!("{:.0} {}", v, units[i]) } else { format!("{:.1} {}", v, units[i]) }
}

fn make_download_page_rows(app: &AppController) -> Vec<DownloadRow> {
    app.downloads_snapshot()
        .into_iter()
        .enumerate()
        .map(|(idx, task)| {
            let meta = task.get("metadata");
            let music = meta.and_then(|m| m.get("musicInfo"));
            let title = music.map(row_title).unwrap_or_else(|| app.custom_text("c_unknown_song"));
            let artist = music.map(row_artist).unwrap_or_else(|| app.i18n_text("dl_unknown_singer"));
            let completed = task.get("isComplate").map(js_truthy).unwrap_or(false);
            let status = task.get("status").and_then(Value::as_str).unwrap_or("");
            let status_text = task.get("statusText").and_then(Value::as_str).unwrap_or("");
            let status_text = match status {
                "run" => app.i18n_text("dl_status_running"),
                "waiting" => app.i18n_text("dl_status_waiting"),
                "pause" => app.i18n_text("dl_status_paused"),
                "error" => app.i18n_text("dl_status_error"),
                "complete" => app.i18n_text("dl_status_completed"),
                _ if completed => app.i18n_text("dl_status_completed"),
                _ => status_text.to_string(),
            };
            let downloaded = task.get("downloaded").and_then(Value::as_f64).unwrap_or(0.0);
            let total = task.get("total").and_then(Value::as_f64).unwrap_or(0.0);
            let speed = task.get("speed").and_then(Value::as_str).unwrap_or("");
            let progress = task
                .get("progress")
                .and_then(Value::as_f64)
                .unwrap_or_else(|| if total > 0.0 { downloaded / total * 100.0 } else { 0.0 })
                .clamp(0.0, 100.0) as i32;
            let mut progress_text = String::new();
            if !completed {
                if total > 0.0 {
                    progress_text = if speed.is_empty() {
                        format!("{} / {}", download_size_text(downloaded), download_size_text(total))
                    } else {
                        format!("{speed} · {} / {}", download_size_text(downloaded), download_size_text(total))
                    };
                } else if downloaded > 0.0 {
                    progress_text = tr_with(app, "c_downloaded_amount", &[("size", &download_size_text(downloaded))]);
                }
                if let Some(err) = task.get("error").and_then(Value::as_str) {
                    if !err.is_empty() {
                        progress_text = format!("{} · {}", progress_text.trim_start_matches(" · "), err);
                    }
                }
            }
            let quality = meta
                .and_then(|m| m.get("quality"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let file_name = meta
                .and_then(|m| m.get("fileName"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let can_pause = !completed && (status == "run" || status == "waiting");
            let can_resume = !completed && (status == "pause" || status == "waiting");
            let can_retry = !completed && status == "error";
            DownloadRow {
                id: task.get("id").and_then(Value::as_str).unwrap_or("").to_string().into(),
                title: title.into(),
                artist: artist.into(),
                status: status.into(),
                status_text: status_text.into(),
                detail: String::new().into(),
                progress_text: progress_text.into(),
                quality: download_quality_label(app, &quality).into(),
                file_name: file_name.into(),
                progress,
                completed,
                can_pause,
                can_resume,
                can_retry,
                idx: idx as i32,
            }
        })
        .collect()
}

fn push_download(ui: &MainWindow, app: &AppController) {
    let list = app.downloads_snapshot();
    let active_count = list.iter().filter(|t| !t.get("isComplate").map(js_truthy).unwrap_or(false)).count();
    let completed_count = list.len() - active_count;
    let has_downloading = list.iter().any(|t| {
        !t.get("isComplate").map(js_truthy).unwrap_or(false)
            && matches!(t.get("status").and_then(Value::as_str), Some("run") | Some("waiting"))
    });
    let has_paused = list.iter().any(|t| {
        !t.get("isComplate").map(js_truthy).unwrap_or(false)
            && t.get("status").and_then(Value::as_str) == Some("pause")
    });
    ui.set_download_rows(ModelRc::new(VecModel::from(make_download_page_rows(app))));
    ui.set_download_songs(make_download_rows(app));
    ui.set_download_active_count(active_count as i32);
    let mut active_vals = serde_json::Map::new();
    active_vals.insert("num".into(), Value::String(active_count.to_string()));
    ui.set_download_active_text(app.i18n_text_with("dl_section_active", &active_vals).into());
    ui.set_download_completed_count(completed_count as i32);
    ui.set_download_has_downloading(has_downloading);
    ui.set_download_has_paused(has_paused);
    ui.set_download_queue_summary(if active_count > 0 {
        tr_with(
            app,
            "c_download_queue_summary_active",
            &[("active", &active_count.to_string()), ("completed", &completed_count.to_string())],
        )
        .into()
    } else if completed_count > 0 {
        tr_with(app, "c_download_queue_summary_completed", &[("completed", &completed_count.to_string())]).into()
    } else {
        app.i18n_text("dl_empty").into()
    });
    ui.set_download_settings_open(ui.get_download_settings_open());
    ui.set_download_dir(app.download_dir_display().into());
    let setting_str = |key: &str, fallback: &str| -> String {
        app.setting
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or(fallback)
            .to_string()
    };
    ui.set_download_file_name(setting_str("download.fileName", "{title} - {artist}").into());
    let setting_bool = |key: &str, fallback: bool| -> bool {
        app.setting.get(key).and_then(Value::as_bool).unwrap_or(fallback)
    };
    ui.set_download_only_wifi(setting_bool("download.onlyWifi", false));
    ui.set_download_auto_start(setting_bool("download.autoStartOnLaunch", true));
    ui.set_download_auto_retry(setting_bool("download.autoRetry", true));
    ui.set_download_notify_complete(setting_bool("download.notifyComplete", true));
    let max_task = app.setting.get("download.maxTask").and_then(Value::as_i64).unwrap_or(2).clamp(1, 5);
    ui.set_download_max_task(max_task as i32);
}

fn push_play_queue(ui: &MainWindow, app: &AppController) {
    let rows: Vec<PlayerQueueRow> = app
        .queue
        .iter()
        .enumerate()
        .map(|(idx, music)| PlayerQueueRow {
            title: row_title(music).into(),
            artist: row_artist(music).into(),
            source: row_source(music).into(),
            active: idx == app.queue_index,
            idx: idx as i32,
        })
        .collect();
    ui.set_play_queue_rows(ModelRc::new(VecModel::from(rows)));
}

fn push_license(ui: &MainWindow, app: &AppController) {
    let (device, status, status_hint, revoke_text, activated, revoked, has_payload) =
        app.license_modal_state();
    ui.set_license_device_code(device.into());
    ui.set_license_status_text(status.into());
    ui.set_license_status_hint(status_hint.into());
    ui.set_license_revoke_text(revoke_text.into());
    ui.set_license_activated(activated);
    ui.set_license_status_revoked(revoked);
    ui.set_license_has_payload(has_payload);
    ui.set_license_camera_denied(app.license_camera_denied);
    ui.set_license_busy(app.license_busy);
    ui.set_license_error(app.license_error.clone().into());
    ui.set_license_message(app.license_message.clone().into());
}

fn refresh_update_modal(ui: &MainWindow, app: &AppController) {
    let (view, _) = app.version_modal_view();
    ui.set_update_modal_title(view.title.into());
    ui.set_update_modal_latest(view.latest.into());
    ui.set_update_modal_current(view.current.into());
    ui.set_update_modal_desc(view.desc.into());
    let history_rows: Vec<VersionHistoryRow> = view
        .history
        .iter()
        .map(|item| VersionHistoryRow {
            version: item.version.clone().into(),
            desc: item.desc.clone().into(),
        })
        .collect();
    ui.set_update_modal_history(ModelRc::new(VecModel::from(history_rows)));
    ui.set_update_modal_tip(view.tip.into());
    ui.set_update_modal_ignore_visible(view.ignore_visible);
    ui.set_update_modal_ignore_label(view.ignore_label.into());
    ui.set_update_modal_close_label(view.close_label.into());
    ui.set_update_modal_confirm_visible(view.confirm_visible);
    ui.set_update_modal_confirm_label(view.confirm_label.into());
    ui.set_update_modal_confirm_enabled(view.confirm_enabled);
    let url = app
        .update_download_plan()
        .and_then(|(_, urls, _)| urls.into_iter().next())
        .unwrap_or_default();
    ui.set_update_modal_url(url.into());
}

fn open_update_modal(ui: &MainWindow, app: &AppController) {
    refresh_update_modal(ui, app);
    ui.set_update_modal_open(true);
}

fn handle_version_check_result(
    ui: &MainWindow,
    app: &mut AppController,
    result: Result<Option<Value>, String>,
) {
    let outcome = app.apply_version_check_result(result);
    push_setting_home_status(ui, app);
    match outcome {
        crate::app_controller::VersionCheckOutcome::Latest => {
            app.status_text = tr_with(app, "c_latest_version", &[("version", crate::app_controller::APP_VERSION)]);
        }
        crate::app_controller::VersionCheckOutcome::New { show_modal } => {
            if show_modal {
                let version = app
                    .version_new
                    .as_ref()
                    .and_then(|v| v.get("version"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                app.status_text = tr_with(app, "c_new_version", &[("version", version)]);
                open_update_modal(ui, app);
            } else {
                app.status_text = app.custom_text("c_version_ignored");
            }
        }
        crate::app_controller::VersionCheckOutcome::Unknown { show_tip } => {
            if show_tip {
                app.status_text = app.version_section_tip().to_string();
            }
        }
    }
}

fn try_install_update(ui: &MainWindow, app: &mut AppController) {
    let Some(path) = app.version_downloaded_path.clone() else {
        app.status_text = app.custom_text("c_install_path_missing");
        return;
    };
    if !std::path::Path::new(&path).exists() {
        app.status_text = app.custom_text("c_install_file_missing");
        return;
    }
    if crate::plugins::permissions::can_request_package_installs() {
        if crate::plugins::permissions::install_apk(&path) {
            app.status_text = app.custom_text("c_installer_starting");
        } else {
            app.status_text = app.custom_text("c_installer_fail");
        }
    } else {
        app.pending_update_install_permission = true;
        ui.set_simple_confirm_message(format!("{}\n{}", app.i18n_text("version_install_permission_title"), app.i18n_text("version_install_permission_msg")).into());
        ui.set_simple_confirm_confirm_text(app.custom_text("c_agree").into());
        ui.set_simple_confirm_cancel_text(app.i18n_text("cancel").into());
        ui.set_simple_confirm_bg_close(false);
        ui.set_simple_confirm_open(true);
    }
}

fn send_download_job(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
    music: Value,
    quality: String,
) {
    if dispatch_download_attempt(ui, app, tx, music, quality) {
        app.status_text = app.custom_text("c_downloading_now");
    }
    push_download(ui, app);
    push_status(ui, app);
}

fn setting_f64(app: &AppController, key: &str, default: f64) -> f64 {
    app.setting.get(key).and_then(Value::as_f64).unwrap_or(default)
}

fn setting_bool_val(app: &AppController, key: &str, default: bool) -> bool {
    app.setting.get(key).and_then(Value::as_bool).unwrap_or(default)
}

fn push_player_settings(ui: &MainWindow, app: &AppController) {
    ui.set_allow_progress_bar_seek(setting_bool_val(app, "common.allowProgressBarSeek", false));
    ui.set_ps_volume((setting_f64(app, "player.volume", 1.0) * 100.0).clamp(0.0, 100.0) as f32);
    ui.set_ps_rate((setting_f64(app, "player.playbackRate", 1.0) * 100.0).clamp(60.0, 200.0) as f32);
    ui.set_ps_pitch((setting_f64(app, "player.playbackPitch", 1.0) * 100.0).clamp(50.0, 200.0) as f32);
    ui.set_ps_fade_on_change(setting_bool_val(app, "player.fadeOnTrackChange", false));
    ui.set_ps_fade_on_sleep(setting_bool_val(app, "player.fadeOnSleepTimeout", false));
    ui.set_ps_fade_duration(setting_f64(app, "player.fadeDurationMs", 300.0) as f32);
    ui.set_ps_eq_enable(setting_bool_val(app, "player.equalizer.enable", false));
    let bands_csv = app
        .setting
        .get("player.equalizer.bands")
        .and_then(Value::as_str);
    let bands = crate::core::player::equalizer_bands::parse_bands(bands_csv);
    ui.set_ps_eq_levels(ModelRc::new(VecModel::from(
        bands.iter().map(|v| *v as f32).collect::<Vec<f32>>(),
    )));
    ui.set_ps_lyric_progress(setting_bool_val(app, "playDetail.isShowLyricProgressSetting", true));
    ui.set_ps_font_size(setting_f64(app, "playDetail.vertical.style.lrcFontSize", 210.0) as f32);
    ui.set_ps_h_font_size(setting_f64(app, "playDetail.horizontal.style.lrcFontSize", 220.0) as f32);
    let align = app
        .setting
        .get("playDetail.style.align")
        .and_then(Value::as_str)
        .unwrap_or("center")
        .to_string();
    ui.set_ps_align(align.into());
}

/// 把完整歌词行模型推送到 Slint 滚动歌词列表（对应 B27 Lyric.tsx 完整 FlatList 歌词）。
fn push_lyric_ui(ui: &MainWindow, app: &AppController) {
    let show_translation = setting_bool_val(app, "player.isShowLyricTranslation", false);
    let show_roma = setting_bool_val(app, "player.isShowLyricRoma", false);
    let active = app.lyric_index;
    let rows: Vec<LyricRow> = app
        .lyric_lines
        .iter()
        .enumerate()
        .map(|(idx, line)| LyricRow {
            text: line.text.clone().into(),
            translation: if show_translation { line.translation.clone() } else { String::new() }.into(),
            roma: if show_roma { line.roma.clone() } else { String::new() }.into(),
            active: idx == active,
        })
        .collect();
    ui.set_lyric_row_count(rows.len() as i32);
    ui.set_lyric_active_index(active as i32);
    ui.set_lyric_rows(ModelRc::new(VecModel::from(rows)));
    let token = ui.get_lyric_scroll_token().wrapping_add(1);
    ui.set_lyric_scroll_token(token);
}

/// 对应 B27 PlayDetail 屏幕常亮：横屏详情打开即常亮；竖屏仅歌词页常亮；退后台由平台层暂停时释放。
fn sync_player_keep_screen(ui: &MainWindow) {
    let open = ui.get_player_detail_open();
    let keep = open && (ui.get_wide_layout() || ui.get_detail_page() == 1);
    crate::plugins::permissions::set_keep_screen_on(keep);
}

fn clamp_play_index(len: usize, index: Option<i64>) -> usize {
    if len == 0 {
        return 0;
    }
    let one_based = match index {
        None => 1,
        Some(i) => {
            if i < 1 {
                1
            } else if i > len as i64 {
                len as i64
            } else {
                i
            }
        }
    };
    (one_based - 1) as usize
}

fn toggle_play_action(ui: &MainWindow, app: &mut AppController, tx: &Sender<WorkerJob>) {
    app.timeout_exit_reset_played_stop();
    if app.loading_url {
        return;
    }
    if ui.get_is_playing() {
        plugins::android_player::pause();
        ui.set_is_playing(false);
        return;
    }
    if app.current_url.is_empty() {
        let Some(request) = (if app.current_music.is_some() {
            app.play_current()
        } else {
            None
        }) else {
            return;
        };
        ui.set_is_playing(false);
        apply_playback_started(ui, app);
        let _ = dispatch_play(ui, app, tx, Some(request));
    } else {
        let resume_fade = app.prepare_resume_fade();
        plugins::android_player::play();
        if resume_fade {
            app.finish_resume_fade_in();
        }
        ui.set_is_playing(true);
    }
}

fn deep_link_track_next(ui: &MainWindow, app: &mut AppController, tx: &Sender<WorkerJob>) {
    let Some(request) = app.next_or_prev(1, true) else {
        push_status(ui, app);
        return;
    };
    apply_playback_started(ui, app);
    if !dispatch_play(ui, app, tx, Some(request)) {
        push_status(ui, app);
    }
}

fn run_deep_link_action(ui: &MainWindow, app: &mut AppController, tx: &Sender<WorkerJob>, link: &str) {
    let action = match crate::core::init::deeplink::parse_link(link) {
        Ok(action) => action,
        Err(err) => {
            let mut vals = serde_json::Map::new();
            vals.insert("message".to_string(), Value::String(err));
            ui.set_tip_dialog_title("".into());
            ui.set_tip_dialog_message(app.i18n_text_with("deep_link__handle_error_tip", &vals).into());
            ui.set_tip_dialog_open(true);
            return;
        }
    };
    match action {
        crate::core::init::deeplink::DeepLinkAction::Noop => {}
        crate::core::init::deeplink::DeepLinkAction::Player(name) => match name.as_str() {
            "play" | "togglePlay" => toggle_play_action(ui, app, tx),
            "pause" => {
                if ui.get_is_playing() {
                    plugins::android_player::pause();
                    ui.set_is_playing(false);
                }
            }
            "skipNext" => request_track_action(
                ui,
                app,
                tx,
                crate::app_controller::PendingTrackAction::Next { manual: true },
            ),
            "skipPrev" => request_track_action(
                ui,
                app,
                tx,
                crate::app_controller::PendingTrackAction::Prev { manual: true },
            ),
            "collect" => {
                app.collect_current_music();
                ui.set_is_loved(app.is_current_loved());
                if app.mylist_id == crate::config::constant::LIST_IDS_LOVE {
                    let songs = app.refresh_mylist();
                    ui.set_mylist_songs(make_song_rows(&songs));
                }
            }
            "uncollect" => {
                app.uncollect_current_music();
                ui.set_is_loved(app.is_current_loved());
                if app.mylist_id == crate::config::constant::LIST_IDS_LOVE {
                    let songs = app.refresh_mylist();
                    ui.set_mylist_songs(make_song_rows(&songs));
                }
            }
            "dislike" => {
                let music = app.current_music.clone().and_then(|m| {
                    if m.get("progress").is_some() {
                        m.pointer("/metadata/musicInfo").cloned()
                    } else {
                        Some(m)
                    }
                });
                if let Some(music) = music {
                    if app.add_dislike_music(&music).is_ok() && app.current_music_disliked() {
                        deep_link_track_next(ui, app, tx);
                    }
                }
            }
            _ => {}
        },
        crate::core::init::deeplink::DeepLinkAction::MusicPlay(music) => {
            let should_next = app.current_music.is_some();
            app.add_deep_link_temp_music(music, true);
            if should_next {
                deep_link_track_next(ui, app, tx);
            }
        }
        crate::core::init::deeplink::DeepLinkAction::MusicSearchPlay {
            name,
            singer,
            album_name,
            interval,
            play_later,
        } => {
            let id = format!(
                "sp_{}_s{}_a{}_i{}",
                name,
                singer,
                album_name,
                interval.as_deref().unwrap_or("")
            );
            let music_info = serde_json::json!({
                "name": name,
                "singer": singer,
                "interval": interval.unwrap_or_default(),
                "source": "local",
                "id": id,
                "meta": {"albumName": album_name},
            });
            let seq = app.toggle_source_seq.wrapping_add(0); // 仅用于结果幂等，不共享换源弹窗序号
            let _ = seq;
            let _ = tx.send(WorkerJob::DeepLinkSearchPlay {
                seq: 0,
                music_info,
                play_later,
            });
        }
        crate::core::init::deeplink::DeepLinkAction::SonglistPlay { source, link, index } => {
            app.deep_link_songlist_index = index;
            app.deep_link_songlist_source = Some(source.clone());
            app.deep_link_songlist_id = Some(link.clone());
            let _ = tx.send(WorkerJob::DeepLinkSonglist {
                seq: 0,
                source,
                id: link,
            });
        }
        crate::core::init::deeplink::DeepLinkAction::File(link) => {
            let show_file_error = |ui: &MainWindow, app: &AppController, message: &str| {
                let mut vals = serde_json::Map::new();
                vals.insert("message".to_string(), Value::String(message.to_string()));
                ui.set_tip_dialog_title("".into());
                ui.set_tip_dialog_message(app.i18n_text_with("deep_link__handle_error_tip", &vals).into());
                ui.set_tip_dialog_open(true);
            };
            let Some(path) = crate::plugins::permissions::resolve_content_uri(&link) else {
                show_file_error(ui, app, "Unknown file type");
                return;
            };
            let name = std::path::Path::new(&path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            let ext = std::path::Path::new(&name)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            match ext.as_str() {
                "json" | "lxmc" => {
                    let mut vals = serde_json::Map::new();
                    vals.insert("name".to_string(), Value::String(name));
                    app.pending_mylist_confirm = Some(MylistConfirmAction::DeepLinkImportList { path });
                    ui.set_simple_confirm_message(
                        app.i18n_text_with("deep_link_file_lxmc_confirm_tip", &vals).into(),
                    );
                    ui.set_simple_confirm_confirm_text(app.i18n_text("dialog_confirm").into());
                    ui.set_simple_confirm_cancel_text(app.i18n_text("dialog_cancel").into());
                    ui.set_simple_confirm_bg_close(true);
                    ui.set_simple_confirm_open(true);
                }
                "js" => {
                    let mut vals = serde_json::Map::new();
                    vals.insert("name".to_string(), Value::String(name));
                    app.pending_mylist_confirm = Some(MylistConfirmAction::DeepLinkImportSource { path });
                    ui.set_simple_confirm_message(
                        app.i18n_text_with("deep_link_file_js_confirm_tip", &vals).into(),
                    );
                    ui.set_simple_confirm_confirm_text(app.i18n_text("dialog_confirm").into());
                    ui.set_simple_confirm_cancel_text(app.i18n_text("dialog_cancel").into());
                    ui.set_simple_confirm_bg_close(true);
                    ui.set_simple_confirm_open(true);
                }
                "ogg" | "flac" | "wav" | "mp3" => {
                    let music = match crate::core::local_media::read_metadata(&path) {
                        Some(meta) => crate::core::local_media::build_local_music_info(&path, &meta),
                        None => crate::core::local_media::build_local_music_info_by_file_path(&path),
                    };
                    let should_next = app.current_music.is_some();
                    app.add_deep_link_temp_music(music, true);
                    if should_next {
                        deep_link_track_next(ui, app, tx);
                    }
                }
                _ => show_file_error(ui, app, "Unknown file type"),
            }
        }
    }
}

fn play_mode_label(app: &AppController, mode: &str) -> String {
    let key = match mode {
        "list" => "play_list_order",
        "singleLoop" => "play_single_loop",
        "random" => "play_list_random",
        _ => "play_list_loop",
    };
    app.i18n_text(key)
}

fn push_status(ui: &MainWindow, app: &AppController) {
    ui.set_status_text(app.status_text.clone().into());
}

/// 通知栏自定义按钮回调（对应 B27 `service.ts` 的 `remote-toggle-desktop-lyric` /
/// `remote-cycle-repeat` 事件监听）。在后台由主循环轮询消费并复用原版页面按钮逻辑。
fn handle_notification_action(
    ui: &MainWindow,
    app: &mut AppController,
    action: crate::core::player::notification_actions::NotificationAction,
) {
    use crate::core::player::notification_actions::{
        desktop_lyric_toggle_decision, DesktopLyricToggleDecision, NotificationAction,
    };
    match action {
        NotificationAction::ToggleDesktopLyric => {
            let enabled = app
                .setting_value("desktopLyric.enable")
                .as_bool()
                .unwrap_or(false);
            let has_permission = {
                #[cfg(target_os = "android")]
                {
                    crate::plugins::permissions::has_overlay_permission()
                }
                #[cfg(not(target_os = "android"))]
                {
                    true
                }
            };
            match desktop_lyric_toggle_decision(enabled, has_permission) {
                DesktopLyricToggleDecision::Disable => {
                    app.set_desktop_lyric_enabled(false);
                }
                DesktopLyricToggleDecision::Enable => {
                    if !app.set_desktop_lyric_enabled(true) {
                        let _ = app.update_setting_value("desktopLyric.enable", Value::Bool(false));
                        let msg = app.i18n_text("toast_desktop_lyric_permission_failed");
                        app.status_text = msg;
                    }
                }
                DesktopLyricToggleDecision::PermissionDenied => {
                    let _ = app.update_setting_value("desktopLyric.enable", Value::Bool(false));
                    let msg = app.i18n_text("toast_desktop_lyric_permission_failed");
                    app.status_text = msg;
                }
            }
            push_status(ui, app);
        }
        NotificationAction::CycleRepeat => {
            let mode = app.cycle_play_mode();
            ui.set_play_mode_text(play_mode_label(app, &mode).into());
        }
    }
}

/// 把时间/定时关闭/抽屉统计状态同步到 Slint（对应 B27 DrawerNav Header + TimeoutExit + 菜单开关）。
fn sync_timeout_exit_ui(ui: &MainWindow, app: &mut AppController) {
    let (total, today) = app.drawer_stats_texts();
    ui.set_drawer_stats_total(total.into());
    ui.set_drawer_stats_today(today.into());
    let show_back = app
        .setting
        .get("common.showBackBtn")
        .map(js_truthy)
        .unwrap_or(false);
    let show_exit = app
        .setting
        .get("common.showExitBtn")
        .map(js_truthy)
        .unwrap_or(true);
    ui.set_show_back_btn(show_back);
    ui.set_show_exit_btn(show_exit);
    let (time, _is_played_stop) = app.timeout_exit_time_info();
    ui.set_timeout_exit_active(time >= 0.0);
    ui.set_timeout_exit_menu_text(app.timeout_exit_menu_text().into());
    ui.set_timeout_exit_modal_open(app.timeout_exit_modal_open);
    ui.set_timeout_exit_status_text(app.timeout_exit_status_text().into());
    ui.set_timeout_exit_wait_tip(app.timeout_exit_wait_tip().into());
    if ui.get_timeout_exit_input().as_str() != app.timeout_exit_input {
        ui.set_timeout_exit_input(app.timeout_exit_input.clone().into());
    }
    let (cancel_text, confirm_text) = app.timeout_exit_dialog_labels();
    ui.set_timeout_exit_cancel_text(cancel_text.into());
    ui.set_timeout_exit_confirm_text(confirm_text.into());
    ui.set_timeout_exit_input_tip(app.i18n_text("timeout_exit_input_tip").into());
    ui.set_timeout_exit_min_text(app.i18n_text("timeout_exit_min").into());
    ui.set_timeout_exit_label_played(app.i18n_text("timeout_exit_label_isPlayed").into());
    let played = app
        .setting
        .get("player.timeoutExitPlayed")
        .map(js_truthy)
        .unwrap_or(true);
    ui.set_timeout_exit_played(played);
}

fn mylist_row_values(app: &AppController, search: bool) -> Vec<SongRow> {
    let selected = &app.mylist_ui.selected;
    if search {
        app.mylist_search_indices
            .iter()
            .filter_map(|idx| app.mylist_songs.get(*idx).map(|music| (*idx, music)))
            .map(|(idx, music)| SongRow {
                cover: slint::Image::default(),
                title: row_title(music).into(),
                artist: row_artist_raw(music).into(),
                duration: row_duration(music).into(),
                source: music.get("source").and_then(Value::as_str).unwrap_or("").into(),
                source_label: String::new().into(),
                album: row_album(music).into(),
                quality: String::new().into(),
                selected: false,
                idx: idx as i32,
            })
            .collect()
    } else {
        app.mylist_songs
            .iter()
            .enumerate()
            .map(|(idx, music)| SongRow {
                cover: slint::Image::default(),
                title: row_title(music).into(),
                artist: row_artist_raw(music).into(),
                duration: row_duration(music).into(),
                source: music.get("source").and_then(Value::as_str).unwrap_or("").into(),
                source_label: String::new().into(),
                album: row_album(music).into(),
                quality: String::new().into(),
                selected: selected.contains(&idx),
                idx: idx as i32,
            })
            .collect()
    }
}

fn sync_mylist_multi_ui(ui: &MainWindow, app: &AppController) {
    let state = &app.mylist_ui;
    ui.set_mylist_multi_mode(state.multi_mode);
    ui.set_mylist_select_all(state.select_all);
    ui.set_mylist_select_mode(state.select_mode.clone().into());
}

fn push_mylist_rows(ui: &MainWindow, app: &AppController) {
    ui.set_mylist_songs(ModelRc::new(VecModel::from(mylist_row_values(app, false))));
    ui.set_mylist_search_results(ModelRc::new(VecModel::from(mylist_row_values(app, true))));
    ui.set_mylist_play_index(app.mylist_play_index());
    sync_mylist_multi_ui(ui, app);
}

fn push_mylist(ui: &MainWindow, app: &mut AppController) {
    let drawer_items: Vec<ListDrawerItem> = app
        .list_tabs()
        .into_iter()
        .enumerate()
        .map(|(idx, info)| {
            let id = info.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            let name = info.get("name").and_then(Value::as_str).unwrap_or(&id).to_string();
            let fetching = app
                .list
                .state
                .fetching_list_status
                .get(&id)
                .copied()
                .unwrap_or(false);
            ListDrawerItem {
                id: id.clone().into(),
                label: name.into(),
                idx: idx as i32,
                active: id == app.mylist_id,
                fetching,
            }
        })
        .collect();
    ui.set_mylist_drawer_items(ModelRc::new(VecModel::from(drawer_items)));
    ui.set_mylist_active_id(app.mylist_id.clone().into());
    let current_name = app
        .list_tabs()
        .into_iter()
        .find(|info| info.get("id").and_then(Value::as_str) == Some(app.mylist_id.as_str()))
        .and_then(|info| info.get("name").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_else(|| app.mylist_id.clone());
    ui.set_mylist_active_name(current_name.into());
    ui.set_mylist_fetching(app.mylist_fetching());
    ui.set_mylist_drawer_left(
        app.setting
            .get("common.drawerLayoutPosition")
            .and_then(Value::as_str)
            .unwrap_or("left")
            == "left",
    );
    sync_mylist_display_settings(ui, app);
    let songs = app.refresh_mylist();
    let _ = songs;
    push_mylist_rows(ui, app);
}


fn push_choose_path(ui: &MainWindow, app: &AppController) {
    let rows: Vec<ChoosePathRow> = app
        .choose_path_items
        .iter()
        .enumerate()
        .map(|(idx, item)| ChoosePathRow {
            name: item.name.clone().into(),
            path: item.path.clone().into(),
            desc: item.desc.clone().into(),
            size_text: item.size_text.clone().into(),
            is_dir: item.is_dir,
            disabled: item.disabled,
            idx: idx as i32,
        })
        .collect();
    ui.set_choose_path_title(app.choose_path_title.clone().into());
    ui.set_choose_path_cwd(app.choose_path_cwd.clone().into());
    ui.set_choose_path_dir_only(app.choose_path_dir_only);
    ui.set_choose_path_items(ModelRc::new(VecModel::from(rows)));
    let roots_src = app.choose_path_storage_roots();
    let multi_root = roots_src.len() > 1;
    let roots: Vec<SharedString> = roots_src.into_iter().map(SharedString::from).collect();
    ui.set_choose_path_storage_roots(ModelRc::new(VecModel::from(roots)));
    let storage_title = if multi_root {
        app.i18n_text("open_storage_title")
    } else {
        app.i18n_text("open_storage_not_found_title")
    };
    ui.set_choose_path_storage_title(storage_title.into());
}

fn show_import_tip(ui: &MainWindow, app: &AppController, file_type: &str) {
    let message = match file_type {
        "defautlList" | "playList" | "playList_v2" => app.i18n_text("list_import_tip__playlist"),
        "setting" | "setting_v2" => app.i18n_text("list_import_tip__setting"),
        "allData" | "allData_v2" => app.i18n_text("list_import_tip__alldata"),
        "playListPart" | "playListPart_v2" => app.i18n_text("list_import_tip__playlist_part"),
        _ => app.i18n_text("list_import_tip__unknown"),
    };
    ui.set_tip_dialog_title(app.i18n_text("list_import_tip__failed").into());
    ui.set_tip_dialog_message(message.into());
    ui.set_tip_dialog_open(true);
}

fn now_ms_i64() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn show_storage_permission_dialog(ui: &MainWindow, app: &mut AppController) {
    app.permission_wait_ticks = 0;
    if crate::plugins::permissions::sdk_int() >= 30 {
        ui.set_simple_confirm_message(
            format!("{}\n\n{}", app.i18n_text("dl_alert_all_files_title"), app.i18n_text("dl_alert_all_files_msg")).into(),
        );
        ui.set_simple_confirm_confirm_text(app.i18n_text("agree_go").into());
        ui.set_simple_confirm_cancel_text(app.i18n_text("cancel").into());
    } else if crate::plugins::permissions::poll_legacy_storage_permission() == 4 {
        ui.set_simple_confirm_message(app.i18n_text("storage_permission_tip_disagree_ask_again").into());
        ui.set_simple_confirm_confirm_text(app.i18n_text("agree_to").into());
        ui.set_simple_confirm_cancel_text(app.i18n_text("disagree").into());
    } else {
        ui.set_simple_confirm_message(app.i18n_text("storage_permission_tip_request").into());
        ui.set_simple_confirm_confirm_text(app.i18n_text("agree_go").into());
        ui.set_simple_confirm_cancel_text(app.i18n_text("disagree").into());
    }
    ui.set_simple_confirm_bg_close(false);
    ui.set_simple_confirm_open(true);
}

/// Android<30 首次启动存储权限说明（对应原版 requestStartupPermissions，写入 @startup_permission_tip）。
fn maybe_request_startup_storage_permission(ui: &MainWindow, app: &mut AppController) {
    let sdk = crate::plugins::permissions::sdk_int();
    if sdk <= 0 || sdk >= 30 {
        return;
    }
    if app.startup_permission_tip_shown() || crate::plugins::permissions::check_storage_permissions() {
        return;
    }
    app.pending_startup_permission_prompt = true;
    app.permission_wait_ticks = 0;
    ui.set_simple_confirm_message(
        format!("{}\n\n{}", app.i18n_text("permission_storage_title"), app.i18n_text("permission_storage_msg")).into(),
    );
    ui.set_simple_confirm_confirm_text(app.i18n_text("agree_go").into());
    ui.set_simple_confirm_cancel_text(app.i18n_text("permission_not_now").into());
    ui.set_simple_confirm_bg_close(false);
    ui.set_simple_confirm_open(true);
}

/// 系统文件选择器失败后的回退确认（对应原版 ConfirmAlert）。
fn show_system_picker_fallback_dialog(ui: &MainWindow, app: &mut AppController) {
    app.pending_system_picker_fallback = true;
    ui.set_simple_confirm_message(app.i18n_text("storage_file_no_select_file_failed_tip").into());
    ui.set_simple_confirm_confirm_text(app.i18n_text("confirm_button_text").into());
    ui.set_simple_confirm_cancel_text(app.i18n_text("list_import_part_button_cancel").into());
    ui.set_simple_confirm_bg_close(false);
    ui.set_simple_confirm_open(true);
}

fn begin_choose_path_flow(
    ui: &MainWindow,
    app: &mut AppController,
    title: &str,
    dir_only: bool,
    filter: Vec<String>,
    purpose: ChoosePathPurpose,
) {
    app.choose_path_title = title.to_string();
    app.choose_path_dir_only = dir_only;
    app.choose_path_filter = filter.clone();
    app.choose_path_purpose = Some(purpose);
    // 原版 ChoosePath：开启系统文件选择器且非目录选择时走 SAF（不需要存储权限，内容复制到缓存临时文件）。
    let use_system_selector = app
        .setting
        .get("common.useSystemFileSelector")
        .map(js_truthy)
        .unwrap_or(true);
    if use_system_selector
        && !dir_only
        && crate::plugins::permissions::sdk_int() > 0
    {
        let exts = filter.join(",");
        if crate::plugins::permissions::start_document_picker(&exts) {
            app.pending_system_pick = true;
            return;
        }
    }
    if !crate::plugins::permissions::check_storage_permissions() {
        app.pending_storage_resume = Some("choose_path".to_string());
        show_storage_permission_dialog(ui, app);
        return;
    }
    match app.choose_path_open(
        title,
        dir_only,
        filter,
        app.choose_path_purpose.clone(),
    ) {
        Ok(_) => {
            push_choose_path(ui, app);
            ui.set_choose_path_open(true);
        }
        Err(err) => {
            app.status_text = tr_with(app, "choose_path_read_dir_failed", &[("msg", &err)]);
            push_status(ui, app);
        }
    }
}

fn start_scan_download_dir(ui: &MainWindow, app: &mut AppController, tx: &Sender<WorkerJob>) {
    let configured = app
        .setting_value("download.dir")
        .as_str()
        .unwrap_or("")
        .trim()
        .to_string();
    let dir = if configured.is_empty() {
        default_download_music_dir()
    } else if configured.starts_with('/') {
        configured
    } else {
        format!("{}/{}", download_directory_path(), configured.trim_matches('/'))
    };
    if !std::path::Path::new(&dir).exists() {
        app.status_text = app.i18n_text("toast_download_dir_not_exist");
        push_status(ui, app);
        return;
    }
    let list_id = match app.ensure_local_music_list(now_ms_i64()) {
        Ok(id) => id,
        Err(_) => {
            app.status_text = app.i18n_text("toast_scan_local_failed");
            push_status(ui, app);
            return;
        }
    };
    let default_list_name = app.i18n_text("list_local_music");
    let list_name = app
        .list
        .state
        .user_list
        .iter()
        .find(|info| info.get("id").and_then(Value::as_str) == Some(list_id.as_str()))
        .and_then(|info| info.get("name").and_then(Value::as_str))
        .map(str::to_string)
        .unwrap_or(default_list_name);
    app.list.set_fetching_list_status(&list_id, true);
    if tx
        .send(WorkerJob::ScanLocalMusic {
            list_id: list_id.clone(),
            list_name,
            dir,
        })
        .is_err()
    {
        app.list.set_fetching_list_status(&list_id, false);
        app.status_text = app.i18n_text("list_import_tip__failed");
    }
    push_mylist(ui, app);
    push_status(ui, app);
}

fn request_scan_download_dir(ui: &MainWindow, app: &mut AppController, tx: &Sender<WorkerJob>) {
    let configured = app
        .setting_value("download.dir")
        .as_str()
        .unwrap_or("")
        .trim()
        .to_string();
    let dir = if configured.is_empty() {
        default_download_music_dir()
    } else if configured.starts_with('/') {
        configured
    } else {
        format!("{}/{}", download_directory_path(), configured.trim_matches('/'))
    };
    if !crate::plugins::permissions::check_storage_permissions()
        && dir.starts_with("/storage/")
    {
        app.pending_storage_resume = Some("scan_download_dir".to_string());
        show_storage_permission_dialog(ui, app);
        return;
    }
    start_scan_download_dir(ui, app, tx);
}

fn handle_import_path(ui: &MainWindow, app: &mut AppController, path: &str, position: usize) {
    ui.set_status_text(app.i18n_text("setting_backup_part_import_list_tip_unzip").into());
    match app.import_list_path(path, position, now_ms_i64()) {
        ImportListOutcome::UnsupportedType(file_type) => {
            ui.set_status_text("".into());
            show_import_tip(ui, app, &file_type);
        }
        ImportListOutcome::Failed(_) => {
            ui.set_status_text(app.i18n_text("setting_backup_part_import_list_tip_error").into());
        }
        ImportListOutcome::Conflict {
            payload,
            position,
            import_name,
            local_name,
        } => {
            ui.set_status_text("".into());
            app.pending_mylist_confirm = Some(MylistConfirmAction::ImportConflict {
                payload,
                position,
            });
            ui.set_simple_confirm_message(
                tr_with(
                    app,
                    "list_import_part_confirm",
                    &[("importName", import_name.as_str()), ("localName", local_name.as_str())],
                )
                .into(),
            );
            ui.set_simple_confirm_confirm_text(app.i18n_text("list_import_part_button_confirm").into());
            ui.set_simple_confirm_cancel_text(app.i18n_text("list_import_part_button_cancel").into());
            ui.set_simple_confirm_bg_close(false);
            ui.set_simple_confirm_open(true);
        }
        ImportListOutcome::Created { .. } => {
            ui.set_status_text(app.i18n_text("setting_backup_part_import_list_tip_success").into());
            push_mylist(ui, app);
        }
    }
    push_status(ui, app);
}

fn handle_export_list(
    ui: &MainWindow,
    app: &mut AppController,
    list_id: &str,
    list_name: &str,
    dir: &str,
) {
    app.status_text = app.i18n_text("setting_backup_part_export_list_tip_zip");
    push_status(ui, app);
    match app.export_user_list_to_dir(list_id, list_name, dir) {
        Ok(_) => app.status_text = app.i18n_text("setting_backup_part_export_list_tip_success"),
        Err(err) => app.status_text = tr_with(app, "c_songlist_export_failed", &[("error", &err)]),
    }
    push_status(ui, app);
}

fn dispatch_choose_path_result(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
    path: &str,
) {
    let Some(purpose) = app.choose_path_purpose.take() else { return };
    match purpose {
        ChoosePathPurpose::Import { position } => {
            handle_import_path(ui, app, path, position);
        }
        ChoosePathPurpose::Export {
            list_id,
            list_name,
        } => {
            handle_export_list(ui, app, &list_id, &list_name, path);
        }
        ChoosePathPurpose::SelectMetadataPic => {
            app.metadata_update_field("pic", path);
            sync_metadata_edit_ui(ui, app);
        }
        ChoosePathPurpose::DownloadDir => {
            match app.download_apply_dir(path) {
                Ok(()) => app.status_text = app.i18n_text("dl_toast_dir_updated"),
                Err(err) => app.status_text = err,
            }
            push_download(&ui, app);
            push_status(&ui, app);
        }
        ChoosePathPurpose::ImportSource => {
            match std::fs::read_to_string(path)
                .map_err(|e| tr_with(&app, "c_read_script_failed", &[("error", &e.to_string())]))
                .and_then(|script| app.import_source_script(&script).map(|_| ()))
            {
                Ok(()) => {}
                Err(err) => app.status_text = err,
            }
            push_sources(ui, app);
            push_status(ui, app);
        }
        ChoosePathPurpose::SelectLocalFile {
            list_id,
            list_name,
        } => {
            app.list.set_fetching_list_status(&list_id, true);
            if tx
                .send(WorkerJob::ScanLocalMusic {
                    list_id: list_id.clone(),
                    list_name,
                    dir: path.to_string(),
                })
                .is_err()
            {
                app.list.set_fetching_list_status(&list_id, false);
                app.status_text = app.i18n_text("list_import_tip__failed");
            }
            push_mylist(ui, app);
            push_status(ui, app);
        }
    }
}

fn local_media_cache_dir() -> String {
    APP_FILES_DIR
        .get()
        .cloned()
        .unwrap_or_else(|| std::env::temp_dir().join("lx-music-mobile-rs"))
        .join("local-media-metadata")
        .to_string_lossy()
        .to_string()
}

/// 把 MetadataEditModal 当前状态同步到 Slint。
fn sync_metadata_edit_ui(ui: &MainWindow, app: &AppController) {
    let form = &app.metadata_edit_form;
    ui.set_metadata_edit_open(app.metadata_edit_open);
    ui.set_metadata_edit_processing(app.metadata_edit_processing);
    ui.set_metadata_edit_file_name(app.metadata_edit_file_name.clone().into());
    ui.set_metadata_edit_interval(form.interval.clone().into());
    ui.set_metadata_edit_name(form.name.clone().into());
    ui.set_metadata_edit_singer(form.singer.clone().into());
    ui.set_metadata_edit_album(form.album_name.clone().into());
    ui.set_metadata_edit_pic(form.pic.clone().into());
    let pic_image = if form.pic.is_empty() {
        slint::Image::default()
    } else {
        slint::Image::load_from_path(std::path::Path::new(&form.pic)).unwrap_or_default()
    };
    ui.set_metadata_edit_pic_image(pic_image);
    ui.set_metadata_edit_lyric(form.lyric.clone().into());
}

/// 把 MusicToggleModal 当前状态同步到 Slint（源标签、候选列表、已选详情、确认可用态）。
fn sync_toggle_source_ui(ui: &MainWindow, app: &AppController) {
    ui.set_toggle_source_open(app.toggle_source_open);
    ui.set_toggle_source_loading(app.toggle_source_loading);
    ui.set_toggle_source_error(app.toggle_source_error);
    let tabs: Vec<ChipItem> = app
        .toggle_source_sources
        .iter()
        .map(|source| ChipItem {
            id: source.clone().into(),
            label: search_source_label_for(app, source).into(),
        })
        .collect();
    ui.set_toggle_source_tabs(ModelRc::new(VecModel::from(tabs)));
    ui.set_toggle_source_active(app.toggle_source_active.clone().into());
    let songs = app.toggle_source_songs();
    let selected_id = app
        .toggle_source_selected
        .as_ref()
        .map(|m| js_string(m.get("id")));
    let selected_index = selected_id
        .as_ref()
        .and_then(|id| songs.iter().position(|m| js_string(m.get("id")) == *id))
        .map(|i| i as i32)
        .unwrap_or(-1);
    let rows: Vec<SongRow> = songs
        .iter()
        .enumerate()
        .map(|(idx, music)| SongRow {
            cover: slint::Image::default(),
            title: row_title(music).into(),
            artist: row_artist_raw(music).into(),
            duration: row_duration(music).into(),
            source: row_source(music).into(),
            source_label: search_source_label_for(
                app,
                music.get("source").and_then(Value::as_str).unwrap_or(""),
            )
            .into(),
            album: row_album(music).into(),
            quality: String::new().into(),
            selected: idx as i32 == selected_index,
            idx: idx as i32,
        })
        .collect();
    ui.set_toggle_source_results(ModelRc::new(VecModel::from(rows)));
    ui.set_toggle_source_selected_index(selected_index);
    ui.set_toggle_source_confirm_enabled(app.toggle_source_confirm_enabled());
    let original = &app.toggle_source_original;
    ui.set_toggle_source_original_title(row_title(original).into());
    ui.set_toggle_source_original_artist(row_artist_raw(original).into());
    ui.set_toggle_source_original_album(row_album(original).into());
    ui.set_toggle_source_original_source(row_source(original).into());
    ui.set_toggle_source_original_interval(row_duration(original).into());
    let selected = app.toggle_source_selected.clone().unwrap_or(Value::Null);
    ui.set_toggle_source_selected_title(row_title(&selected).into());
    ui.set_toggle_source_selected_artist(row_artist_raw(&selected).into());
    ui.set_toggle_source_selected_album(row_album(&selected).into());
    ui.set_toggle_source_selected_source(row_source(&selected).into());
    ui.set_toggle_source_selected_interval(row_duration(&selected).into());
}

fn sync_mylist_display_settings(ui: &MainWindow, app: &AppController) {
    let show_album = app
        .setting
        .get("list.isShowAlbumName")
        .map(js_truthy)
        .unwrap_or(true);
    let show_interval = app
        .setting
        .get("list.isShowInterval")
        .map(js_truthy)
        .unwrap_or(true);
    ui.set_mylist_show_album(show_album);
    ui.set_mylist_show_interval(show_interval);
}

fn duplicate_row_values(app: &AppController) -> Vec<DuplicateMusicRow> {
    app.duplicate_items
        .iter()
        .enumerate()
        .map(|(idx, item)| {
            let music = &item.music_info;
            DuplicateMusicRow {
                title: row_title(music).into(),
                artist: row_artist_raw(music).into(),
                album: row_album(music).into(),
                source: music.get("source").and_then(Value::as_str).unwrap_or("").into(),
                duration: row_duration(music).into(),
                selected: app.duplicate_is_selected(item),
                idx: idx as i32,
            }
        })
        .collect()
}

fn push_duplicate_music(ui: &MainWindow, app: &AppController) {
    ui.set_mylist_duplicate_title(app.duplicate_list_name.clone().into());
    ui.set_mylist_duplicate_items(ModelRc::new(VecModel::from(duplicate_row_values(app))));
}

fn truncate_utf16_100(text: &str) -> String {
    let mut units = 0usize;
    let mut out = String::new();
    for ch in text.chars() {
        let width = ch.len_utf16();
        if units + width > 100 {
            break;
        }
        out.push(ch);
        units += width;
    }
    out
}

fn push_setting_home_status(ui: &MainWindow, app: &AppController) {
    ui.set_setting_version_title(app.version_section_title().into());
    ui.set_setting_version_latest(
        app.version_check_latest
            .clone()
            .unwrap_or_default()
            .into(),
    );
    ui.set_setting_version_current(crate::app_controller::APP_VERSION.into());
    ui.set_setting_official_line(app.official_version_line().into());
    ui.set_setting_version_tip(app.version_section_tip().into());
    ui.set_setting_play_count_text(app.play_count_summary_text().into());
}

fn push_settings_main(ui: &MainWindow, app: &AppController) {
    let rows: Vec<SettingRow> = setting_categories(app)
        .into_iter()
        .map(|(id, title, summary)| SettingRow {
            title: title.into(),
            summary: summary.into(),
            value: "›".into(),
            key: id.into(),
            option: "".into(),
            heading: "".into(),
            kind: 0,
            checked: false,
            number_value: 0.0,
            min_value: 0.0,
            max_value: 0.0,
            step: 0.0,
            tile_color: crate::core::theme::parse_color("#00000000"),
        })
        .collect();
    ui.set_setting_categories(make_setting_rows(rows));
    push_setting_home_status(ui, app);
}

fn refresh_setting_detail(ui: &MainWindow, app: &AppController, category: &str) {
    let (rows, _) = build_setting_detail(app, category);
    ui.set_setting_detail_items(make_setting_rows(rows));
    ui.set_setting_detail_title(app.i18n_text(&format!("setting_{category}")).into());
}

const THEME_BG_CHINA_INK: &[u8] = include_bytes!("../assets/theme/china_ink.jpg");
const THEME_BG_JQBG: &[u8] = include_bytes!("../assets/theme/jqbg.jpg");
const THEME_BG_LANDING_MOON: &[u8] = include_bytes!("../assets/theme/landingMoon2.png");
const THEME_BG_MYZCBG: &[u8] = include_bytes!("../assets/theme/myzcbg.jpg");
const THEME_BG_XNKL: &[u8] = include_bytes!("../assets/theme/xnkl.png");

thread_local! {
    static THEME_BG_CACHE: std::cell::RefCell<std::collections::HashMap<&'static str, slint::Image>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// 对应原版 `BG_IMAGES`：按 `extInfo['bg-image']` 加载内置主题图（landingMoon.png 实际打包文件为 landingMoon2.png）。
fn load_theme_bg_image(name: &str) -> slint::Image {
    let (key, bytes, format) = match name {
        "china_ink.jpg" => ("china_ink.jpg", THEME_BG_CHINA_INK, "jpg"),
        "jqbg.jpg" => ("jqbg.jpg", THEME_BG_JQBG, "jpg"),
        "landingMoon.png" => ("landingMoon.png", THEME_BG_LANDING_MOON, "png"),
        "myzcbg.jpg" => ("myzcbg.jpg", THEME_BG_MYZCBG, "jpg"),
        "xnkl.png" => ("xnkl.png", THEME_BG_XNKL, "png"),
        _ => return slint::Image::default(),
    };
    THEME_BG_CACHE.with(|cache| {
        cache
            .borrow_mut()
            .entry(key)
            .or_insert_with(|| slint::Image::load_from_data(bytes, Some(format)).unwrap_or_default())
            .clone()
    })
}

fn dynamic_bg_cache_key(path: &std::path::Path) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hasher);
    if let Ok(meta) = std::fs::metadata(path) {
        meta.len().hash(&mut hasher);
        if let Ok(modified) = meta.modified() {
            if let Ok(duration) = modified.duration_since(std::time::UNIX_EPOCH) {
                duration.as_nanos().hash(&mut hasher);
            }
        }
    }
    hasher.finish()
}

/// 生成当前封面模糊图缓存（对应原版 PageContent blurRadius = max(scaleSizeAbsH(18), 10)）。
/// 下采样到 720 宽再按比例做高斯模糊，缓存到 `app_dir/dynamic_bg`。
fn prepare_dynamic_bg(path: &std::path::Path, cache_dir: &std::path::Path) -> Option<std::path::PathBuf> {
    if !path.is_file() {
        return None;
    }
    let key = dynamic_bg_cache_key(path);
    let out = cache_dir.join(format!("{key:016x}_v1.jpg"));
    if out.is_file() {
        return Some(out);
    }
    let img = image::open(path).ok()?;
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return None;
    }
    let (tw, th) = if w > 720 {
        (720, ((h as u64 * 720 / w as u64).max(1)) as u32)
    } else {
        (w, h)
    };
    let resized = if (tw, th) != (w, h) {
        image::DynamicImage::ImageRgba8(image::imageops::resize(&img.to_rgba8(), tw, th, image::imageops::FilterType::Triangle))
    } else {
        img
    };
    let sigma = (18.0 * tw as f32 / 1080.0).clamp(2.0, 18.0);
    let blurred = image::DynamicImage::ImageRgb8(
        image::imageops::blur(&resized.to_rgb8(), sigma),
    );
    std::fs::create_dir_all(cache_dir).ok()?;
    let tmp = cache_dir.join(format!("{key:016x}_v1.tmp.jpg"));
    blurred.save_with_format(&tmp, image::ImageFormat::Jpeg).ok()?;
    if std::fs::rename(&tmp, &out).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return out.is_file().then_some(out);
    }
    Some(out)
}

/// 加载 PageContent 动态封面背景（原版 `theme.dynamicBg` + `getPicPath()`）。
fn load_dynamic_bg_image(app: &AppController) -> Option<slint::Image> {
    if !setting_bool_val(app, "theme.dynamicBg", false) {
        return None;
    }
    app.current_pic
        .as_deref()
        .filter(|p| !p.is_empty())
        .and_then(|p| prepare_dynamic_bg(std::path::Path::new(p), &app.app_dir.join("dynamic_bg")))
        .and_then(|p| slint::Image::load_from_path(&p).ok())
}

#[cfg(test)]
mod dynamic_bg_tests {
    use super::*;

    #[test]
    fn dynamic_bg_blur_cache_generates_jpeg_and_reuses_it() {
        let dir = std::env::temp_dir().join(format!(
            "lx-dynamic-bg-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("cover.png");
        image::RgbImage::from_fn(64, 48, |x, y| image::Rgb([(x * 4) as u8, (y * 5) as u8, 128])).save(&src).unwrap();
        let cache = dir.join("cache");
        let first = prepare_dynamic_bg(&src, &cache).expect("blur cache generated");
        assert!(first.is_file());
        let meta_len = std::fs::metadata(&first).unwrap().len();
        assert!(meta_len > 0);
        let second = prepare_dynamic_bg(&src, &cache).expect("cache reused");
        assert_eq!(first, second);
        assert_eq!(std::fs::metadata(&second).unwrap().len(), meta_len);
        assert!(prepare_dynamic_bg(&dir.join("missing.png"), &cache).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn theme_bg_assets_match_embedded_names() {
        for name in ["china_ink.jpg", "jqbg.jpg", "landingMoon.png", "myzcbg.jpg", "xnkl.png"] {
            assert!(load_theme_bg_image(name).size().width > 0, "missing theme image {name}");
        }
        assert_eq!(load_theme_bg_image("none.jpg").size().width, 0);
    }
}

fn apply_theme(ui: &MainWindow, app: &AppController) {
    let palette = app.theme_palette();
    let global = ui.global::<ThemeColors>();
    let parse = |value: &str, fallback: slint::Color| {
        let trimmed = value.trim();
        // 注意 rgba(...,0) 是合法的全透明主题色，不能按 alpha==0 判成解析失败。
        if !(trimmed.starts_with("rgb(") || trimmed.starts_with("rgba(") || trimmed.starts_with('#')) {
            return fallback;
        }
        let parsed = crate::core::theme::parse_color(value);
        if parsed.alpha() == 0 && !trimmed.contains(", 0)") && !trimmed.contains(",0)") { fallback } else { parsed }
    };
    global.set_primary(parse(palette.primary, global.get_primary()));
    // 原版 PageContent：c-content-background 作根底色，内容层使用 c-main-background（带主题 alpha）。
    let content_bg = parse(palette.content_background(), global.get_content_background());
    global.set_content_background(content_bg);
    let main_bg = parse(palette.main_background(), global.get_background());
    global.set_surface(parse(palette.surface, global.get_surface()));
    global.set_surface_alt(parse(palette.surface_alt, global.get_surface_alt()));
    global.set_text(parse(palette.text, global.get_text()));
    global.set_muted(parse(palette.muted, global.get_muted()));
    global.set_border(parse(palette.border, global.get_border()));
    global.set_primary_soft(parse(palette.primary_soft, global.get_primary_soft()));
    global.set_danger(parse(palette.danger, global.get_danger()));
    global.set_primary_light_100_alpha_100(parse(palette.primary_light_100_alpha_100, global.get_primary_light_100_alpha_100()));
    global.set_primary_alpha_900(parse(palette.primary_alpha_900, global.get_primary_alpha_900()));
    global.set_primary_alpha_800(parse(palette.primary_alpha_800, global.get_primary_alpha_800()));
    global.set_primary_alpha_600(parse(palette.primary_alpha_600, global.get_primary_alpha_600()));
    global.set_primary_alpha_100(parse(palette.primary_alpha_100, global.get_primary_alpha_100()));
    global.set_button_background(parse(palette.button_background, global.get_button_background()));
    global.set_button_font(parse(palette.button_font, global.get_button_font()));
    global.set_border_background(parse(palette.border_background, global.get_border_background()));
    global.set_primary_font_active(parse(palette.primary_font_active, global.get_primary_font_active()));
    global.set_primary_alpha_300(parse(palette.primary_alpha_300, global.get_primary_alpha_300()));
    global.set_primary_alpha_700(parse(palette.primary_alpha_700, global.get_primary_alpha_700()));
    global.set_primary_light_100(parse(palette.primary_light_100, global.get_primary_light_100()));
    global.set_primary_light_100_alpha_800(parse(palette.primary_light_100_alpha_800, global.get_primary_light_100_alpha_800()));
    global.set_primary_light_200_alpha_900(parse(palette.primary_light_200_alpha_900, global.get_primary_light_200_alpha_900()));
    global.set_primary_light_300_alpha_800(parse(palette.primary_light_300_alpha_800, global.get_primary_light_300_alpha_800()));
    global.set_primary_light_400_alpha_200(parse(palette.primary_light_400_alpha_200, global.get_primary_light_400_alpha_200()));
    global.set_primary_light_600_alpha_900(parse(palette.primary_light_600_alpha_900, global.get_primary_light_600_alpha_900()));
    global.set_primary_light_700_alpha_500(parse(palette.primary_light_700_alpha_500, global.get_primary_light_700_alpha_500()));
    global.set_primary_light_900_alpha_200(parse(palette.primary_light_900_alpha_200, global.get_primary_light_900_alpha_200()));
    global.set_primary_light_1000(parse(palette.primary_light_1000, global.get_primary_light_1000()));
    global.set_primary_dark_100_alpha_300(parse(palette.primary_dark_100_alpha_300, global.get_primary_dark_100_alpha_300()));
    global.set_primary_dark_100_alpha_500(parse(palette.primary_dark_100_500, global.get_primary_dark_100_alpha_500()));
    global.set_primary_dark_100_alpha_600(parse(palette.primary_dark_100_600, global.get_primary_dark_100_alpha_600()));
    global.set_font_500(parse(palette.font_500, global.get_font_500()));
    global.set_font_300(parse(palette.font_300, global.get_font_300()));
    global.set_font_label(parse(palette.font_label, global.get_font_label()));
    global.set_font_250(parse(palette.font_250, global.get_font_250()));
    global.set_font_350(parse(palette.font_350, global.get_font_350()));
    global.set_primary_background_hover(parse(palette.primary_background_hover, global.get_primary_background_hover()));
    global.set_badge_primary(parse(palette.badge_primary, global.get_badge_primary()));
    global.set_badge_secondary(parse(palette.badge_secondary, global.get_badge_secondary()));
    global.set_badge_tertiary(parse(palette.badge_tertiary, global.get_badge_tertiary()));
    global.set_font_scale(app.common.state.font_size as f32);
    global.set_is_dark(palette.is_dark);
    ui.set_home_drawer_left(
        app.setting
            .get("common.drawerLayoutPosition")
            .and_then(Value::as_str)
            .unwrap_or("left")
            == "left",
    );
    let font_shadow = setting_bool_val(app, "theme.fontShadow", false);
    let primary_color = parse(palette.primary, global.get_primary());
    global.set_font_shadow_color(slint::Color::from_argb_u8(51, primary_color.red(), primary_color.green(), primary_color.blue()));
    global.set_font_shadow(font_shadow);
    let show_theme_bg = !(palette.is_dark && setting_bool_val(app, "theme.hideBgDark", false));
    let theme_bg = if show_theme_bg { load_theme_bg_image(palette.bg_image) } else { slint::Image::default() };
    let has_theme_bg = show_theme_bg && !palette.bg_image.is_empty() && theme_bg.size().width > 0;
    let dynamic_bg = load_dynamic_bg_image(app);
    let dynamic_active = dynamic_bg.is_some();
    global.set_dynamic_bg(dynamic_bg.unwrap_or_default());
    let transparent = slint::Color::from_argb_u8(0, 0, 0, 0);
    if dynamic_active {
        // 动态封面：根层为 content-background + 模糊图 + 0.76 遮罩，内容层透明。
        global.set_theme_bg(slint::Image::default());
        global.set_theme_bg_base(content_bg);
        global.set_theme_bg_opacity(0.0);
        global.set_background(transparent);
    } else if has_theme_bg {
        // 主题背景图：主背景实色底 + 图片按 (1 - mainBackgroundAlpha) 叠加，等价原版图片上覆盖半透明 c-main-background。
        global.set_theme_bg(theme_bg);
        global.set_theme_bg_base(slint::Color::from_rgb_u8(main_bg.red(), main_bg.green(), main_bg.blue()));
        global.set_theme_bg_opacity(1.0 - main_bg.alpha() as f32 / 255.0);
        global.set_background(transparent);
    } else {
        global.set_theme_bg(slint::Image::default());
        global.set_theme_bg_base(content_bg);
        global.set_theme_bg_opacity(0.0);
        global.set_background(main_bg);
    }
    ui.set_allow_progress_bar_seek(setting_bool_val(app, "common.allowProgressBarSeek", false));
}

fn push_sources(ui: &MainWindow, app: &AppController) {
    ui.set_source_rows(make_source_rows(app));
    ui.set_source_online_open(app.source_online_open);
    ui.set_source_online_url(app.source_online_url.clone().into());
    ui.set_source_online_loading(app.source_online_loading);
    ui.set_source_update_panel(app.source_update_panel_text().into());
    ui.set_source_update_doing(app.source_update_doing);
    ui.set_source_update_confirm_open(app.source_update_confirm_open);
    ui.set_source_update_confirm_title(app.source_update_confirm_title.clone().into());
    ui.set_source_update_confirm_message(app.source_update_confirm_message.clone().into());
    ui.set_source_update_confirm_cancel_text(app.i18n_text("cancel").into());
    ui.set_source_update_confirm_confirm_text(app.i18n_text("source_update_confirm").into());
    push_download(ui, app);
    ui.set_health_text(format!(
        "{}\n\n{}",
        source_summary_text(app),
        app.health_lines.join("\n")
    ).into());
    ui.set_health_digest_token(app.health_digest_token.clone().into());
    ui.set_health_digest_status(app.health_digest_status.clone().into());
}


fn push_health_ui(ui: &MainWindow, app: &AppController) {
    let rows: Vec<HealthSourceRow> = app
        .health_sources
        .iter()
        .map(|row| HealthSourceRow {
            id: row.get("id").and_then(Value::as_str).unwrap_or("").into(),
            name: row.get("name").and_then(Value::as_str).unwrap_or("").into(),
            quality: row.get("quality").and_then(Value::as_str).unwrap_or("").into(),
            rate: row.get("rate").and_then(Value::as_str).unwrap_or("").into(),
            rate_tone: row.get("rateTone").and_then(Value::as_str).unwrap_or("").into(),
            time: row.get("time").and_then(Value::as_str).unwrap_or("").into(),
            state: row.get("state").and_then(Value::as_str).unwrap_or("").into(),
            state_tone: row.get("stateTone").and_then(Value::as_str).unwrap_or("").into(),
            reason: row.get("reason").and_then(Value::as_str).unwrap_or("").into(),
            score: row.get("score").and_then(Value::as_str).unwrap_or("").into(),
            score_tone: row.get("scoreTone").and_then(Value::as_str).unwrap_or("").into(),
            enabled: row.get("enabled").and_then(Value::as_bool).unwrap_or(false),
            short_qualities: row.get("shortQualities").and_then(Value::as_str).unwrap_or("").into(),
            blocked: row.get("blocked").and_then(Value::as_str).unwrap_or("").into(),
            eta: row.get("eta").and_then(Value::as_str).unwrap_or("").into(),
            binding: row.get("binding").and_then(Value::as_str).unwrap_or("").into(),
            expanded: row.get("expanded").and_then(Value::as_bool).unwrap_or(false),
            short_actions: row
                .get("shortActions")
                .and_then(Value::as_array)
                .map(|arr| {
                    let items: Vec<HealthShortAction> = arr
                        .iter()
                        .map(|a| HealthShortAction {
                            quality: a.get("quality").and_then(Value::as_str).unwrap_or("").into(),
                            label: a.get("label").and_then(Value::as_str).unwrap_or("").into(),
                        })
                        .collect();
                    ModelRc::new(VecModel::from(items))
                })
                .unwrap_or_else(|| ModelRc::new(VecModel::from(Vec::<HealthShortAction>::new()))),
            matrix: row
                .get("matrix")
                .and_then(Value::as_array)
                .map(|arr| {
                    let items: Vec<HealthMatrixRow> = arr
                        .iter()
                        .map(|m| HealthMatrixRow {
                            text: m.get("text").and_then(Value::as_str).unwrap_or("").into(),
                            tone: m.get("tone").and_then(Value::as_str).unwrap_or("").into(),
                        })
                        .collect();
                    ModelRc::new(VecModel::from(items))
                })
                .unwrap_or_else(|| ModelRc::new(VecModel::from(Vec::<HealthMatrixRow>::new()))),
        })
        .collect();
    ui.set_health_sources(ModelRc::new(VecModel::from(rows)));
    ui.set_health_summary_available(app.health_summary.available as i32);
    ui.set_health_summary_degraded(app.health_summary.degraded as i32);
    ui.set_health_summary_paused(app.health_summary.paused as i32);
    ui.set_health_summary_off(app.health_summary.off as i32);
    ui.set_health_banners(app.health_banners.clone().into());
    ui.set_health_banner_risk(app.health_banner_risk.clone().into());
    ui.set_health_banner_decline(app.health_banner_decline.clone().into());
    ui.set_health_diag_has(app.health_diag_has);
    ui.set_health_diag_open(app.health_diag_open);
    ui.set_health_diag_collapsed(app.health_diag_collapsed.clone().into());
    ui.set_health_diag_coverage(app.health_diag_coverage.clone().into());
    ui.set_health_diag_coverage_full(app.health_diag_coverage_full);
    ui.set_health_diag_detail(app.health_diag_detail.clone().into());
    ui.set_health_footnote(app.i18n_text("health_footnote").into());
    ui.set_health_no_source_text(app.i18n_text("health_no_source").into());
    ui.set_health_desc_text(app.i18n_text("health_desc").into());
    ui.set_health_export_hint(app.i18n_text("health_export_hint").into());
    ui.set_health_page_error(app.health_page_error.clone().into());
    ui.set_health_probe_info(app.health_probe_info.clone().into());
    ui.set_health_config_visible(app.health_config_open);
    ui.set_health_config_error(app.health_config_error.clone().into());

    let mut numeric_rows = Vec::new();
    let mut bool_rows = Vec::new();
    let mut secret_rows = Vec::new();
    if let Some(data) = app.health_config_data.as_ref().and_then(Value::as_object) {
        let err_text = |key: &str| -> String {
            app.health_config_errors
                .get(key)
                .and_then(Value::as_str)
                .map(|c| app.health_config_error_text_i18n(c))
                .unwrap_or_default()
        };
        for key in crate::core::source_config::NUMERIC_CONFIG_KEYS {
            if !data.contains_key(*key) {
                continue;
            }
            let Some(spec) = crate::core::source_config::numeric_config_spec(key) else {
                continue;
            };
            let Some(value) = app.health_config_inputs.get(*key) else {
                continue;
            };
            let label = {
                let t = app.i18n_text(&crate::core::source_config::config_label_key(key));
                if t.is_empty() { (*key).to_string() } else { t }
            };
            let desc = app.i18n_text(&crate::core::source_config::config_desc_key(key));
            let unit = app.i18n_text(spec.unit);
            let current = value.as_str();
            let preset_items: Vec<HealthConfigPreset> = spec
                .presets
                .iter()
                .map(|p| {
                    let val = crate::app_controller::AppController::format_config_num(*p);
                    let active = current == val;
                    HealthConfigPreset {
                        value: val.clone().into(),
                        label: format!("{val}{unit}").into(),
                        active,
                    }
                })
                .collect();
            let presets = ModelRc::new(VecModel::from(preset_items));
            numeric_rows.push(HealthConfigNumRow {
                key: (*key).into(),
                label: label.into(),
                desc: desc.into(),
                value: current.into(),
                unit: unit.into(),
                error: err_text(key).into(),
                presets,
            });
        }
        for key in crate::core::source_config::BOOL_CONFIG_KEYS {
            if !data.contains_key(*key) {
                continue;
            }
            let checked = app
                .health_config_bools
                .get(*key)
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let label = {
                let t = app.i18n_text(&crate::core::source_config::config_label_key(key));
                if t.is_empty() { (*key).to_string() } else { t }
            };
            bool_rows.push(HealthConfigBoolRow {
                key: (*key).into(),
                label: label.into(),
                checked,
            });
        }
        for key in crate::core::source_config::SECRET_CONFIG_KEYS {
            if !data.contains_key(*key) {
                continue;
            }
            let configured = data.get(*key).and_then(Value::as_str) == Some(crate::core::source_config::SECRET_MASK);
            let value = app.health_config_secrets.get(*key).cloned().unwrap_or_default();
            let cleared = app.health_config_secret_dirty.contains(*key) && value.is_empty();
            let label = {
                let t = app.i18n_text(&crate::core::source_config::config_label_key(key));
                if t.is_empty() { (*key).to_string() } else { t }
            };
            let desc = app.i18n_text(&crate::core::source_config::config_desc_key(key));
            let placeholder = if cleared {
                app.i18n_text("health_credentials_clear_placeholder")
            } else if configured {
                app.i18n_text("health_credentials_set_placeholder")
            } else {
                app.i18n_text("health_credentials_empty_placeholder")
            };
            secret_rows.push(HealthConfigSecretRow {
                key: (*key).into(),
                label: label.into(),
                desc: desc.into(),
                value: value.into(),
                placeholder: placeholder.into(),
                configured,
                cleared,
                error: err_text(key).into(),
            });
        }
    }
    ui.set_health_config_numeric(ModelRc::new(VecModel::from(numeric_rows)));
    ui.set_health_config_bools(ModelRc::new(VecModel::from(bool_rows)));
    ui.set_health_config_secrets(ModelRc::new(VecModel::from(secret_rows)));
}

fn send_play(tx: &Sender<WorkerJob>, request: Option<PlayRequest>) -> bool {
    let Some(req) = request else { return false };
    tx.send(WorkerJob::Play {
        seq: req.seq,
        music_info: req.music_info,
    })
    .is_ok()
}

fn show_permission_prompt_ui(ui: &MainWindow, app: &AppController) {
    ui.set_permission_prompt_title(app.permission_prompt_title.clone().into());
    ui.set_permission_prompt_message(app.permission_prompt_message.clone().into());
    if let Some(texts) = &app.permission_prompt_texts {
        ui.set_permission_prompt_never_text(texts.never_show.clone().into());
        ui.set_permission_prompt_disagree_text(texts.disagree.clone().into());
        ui.set_permission_prompt_agree_text(texts.agree.clone().into());
    }
    ui.set_permission_prompt_open(true);
}

/// 对应 `DesktopLyricEnable`：开启桌面歌词无悬浮窗权限时的两按钮确认框。
fn show_overlay_permission_dialog(ui: &MainWindow, app: &mut AppController) {
    app.pending_overlay_permission_prompt = true;
    let locale = app
        .setting
        .get("common.langId")
        .and_then(Value::as_str)
        .unwrap_or("zh_cn");
    let texts = crate::core::player::permission_prompt::overlay_permission_texts(
        &crate::lang::create_i18n(locale),
    );
    ui.set_simple_confirm_message(texts.message.into());
    ui.set_simple_confirm_confirm_text(texts.agree.into());
    ui.set_simple_confirm_cancel_text(texts.disagree.into());
    ui.set_simple_confirm_bg_close(false);
    ui.set_simple_confirm_open(true);
}

/// 首次播放权限门禁包装：未检查过时先走原版 handlePlay 的通知/电池优化提醒。
/// 通知提醒期间暂存首次播放请求，用户处理完（或从系统设置返回复查）后再派发 Worker。
fn dispatch_play(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
    request: Option<PlayRequest>,
) -> bool {
    let Some(req) = request else { return false };
    app.timeout_exit_reset_played_stop();
    if app.check_first_play_permission_gate() {
        app.pending_first_play_request = Some(req);
        show_permission_prompt_ui(ui, app);
        return true;
    }
    if app.permission_prompt_kind.is_some() {
        show_permission_prompt_ui(ui, app);
    }
    send_play(tx, Some(req))
}

/// 真正执行一次切歌动作（对应原版 `playNextImpl`/`playPrevImpl` 的同步展开部分）。
/// 切歌淡出已结束时，新曲 Play 结果回来后再调用 `finish_track_switch_fade_in` 淡入。
fn dispatch_track_action_now(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
    action: crate::app_controller::PendingTrackAction,
) {
    use crate::app_controller::PendingTrackAction;
    let request = match action {
        PendingTrackAction::Next { manual } => app.next_or_prev(1, manual),
        PendingTrackAction::Prev { manual } => app.next_or_prev(-1, manual),
    };
    let Some(request) = request else {
        // 无下一首/上一首（或已是边界）：原版 playNextImpl 直接返回，仍要完成淡入。
        app.finish_track_switch_fade_in();
        push_status(ui, app);
        return;
    };
    apply_playback_started(ui, app);
    if !dispatch_play(ui, app, tx, Some(request)) {
        push_status(ui, app);
        app.finish_track_switch_fade_in();
    } else if app.pending_first_play_request.is_some() || app.permission_prompt_kind.is_some() {
        // 首次播放权限提示会暂缓 Worker 取链，先完成淡入避免音量停在 0。
        app.finish_track_switch_fade_in();
    }
}

/// 对应原版 `playNext`/`playPrev`：开启切歌淡入淡出时先淡出，淡出完成由主循环再切歌；
/// 关闭或播放器未就绪时保持原同步派发行为。
fn request_track_action(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
    action: crate::app_controller::PendingTrackAction,
) {
    use crate::app_controller::TrackFadeStart;
    match app.begin_track_change(action) {
        TrackFadeStart::Immediate => dispatch_track_action_now(ui, app, tx, action),
        TrackFadeStart::Started | TrackFadeStart::Ignored => {}
    }
}

fn finish_notification_permission_gate(
    ui: &MainWindow,
    app: &mut AppController,
    tx: &Sender<WorkerJob>,
) {
    if let Some(req) = app.resolve_notification_permission_gate() {
        if !send_play(tx, Some(req)) {
            ui.set_status_text(app.custom_text("c_bg_task_unavailable").into());
        }
    }
    if app.permission_prompt_kind.is_some() {
        show_permission_prompt_ui(ui, app);
    }
    push_status(ui, app);
}

/// B27 Title.tsx / getPlayQualityLabel（实现已抽到 ui_model::player_bar）。
fn player_bar_title(app: &AppController, music: &Value) -> String {
    crate::ui_model::player_bar::title(
        app.setting.get("download.fileName").and_then(Value::as_str),
        music,
    )
}

fn play_quality_label(quality: &str, low_bitrate: bool, low_bitrate_label: &str) -> String {
    crate::ui_model::player_bar::quality_label(quality, low_bitrate, low_bitrate_label)
}

fn apply_playback_started(ui: &MainWindow, app: &mut AppController) {
    if let Some(music) = app.current_music.clone() {
        ui.set_track_title(player_bar_title(app, &music).into());
        ui.set_track_artist(row_artist(&music).into());
        ui.set_duration_text(format_time(interval_to_ms(music.get("interval")) as f64).into());
    }
    let low_label = app.i18n_text("quality_low_bitrate");
    ui.set_player_quality_label(play_quality_label(&app.current_quality, app.current_low_bitrate, &low_label).into());
    ui.set_player_bar_status(if app.loading_url { app.player_status_text.clone() } else { String::new() }.into());
    ui.set_track_pic(slint::Image::default());
    ui.set_is_playing(true);
    ui.set_mylist_play_index(app.mylist_play_index());
    let locale = app.current_i18n().locale;
    ui.set_lyric_prev("".into());
    ui.set_lyric_line(crate::ui_i18n::custom_text(&locale, "c_loading_lyrics").into());
    ui.set_lyric_next("".into());
    push_status(ui, app);
}

/// 启动当前 Slint 根窗口（桌面开发入口与 Android 入口共用）。
pub fn run_ui() -> Result<(), slint::PlatformError> {
    use slint::ComponentHandle;

    crate::ui_fonts::ensure_bundled_ui_fonts();
    crate::core::startup_diag::trace("run_ui", "creating MainWindow");
    let ui = match MainWindow::new() {
        Ok(ui) => ui,
        Err(err) => {
            crate::core::startup_diag::record_fatal("run_ui", &format!("MainWindow::new failed: {err}"));
            return Err(err);
        }
    };
    crate::core::startup_diag::trace("run_ui", "MainWindow ready");
    // B27 pixelRatio.ts：原版所有 scaleSizeW/H 由屏幕物理像素与 density 推出基础缩放，
    // 再乘 common.fontSize 得到最终 dp；状态栏高度优先取 Slint safe-area-insets，JNI 作兜底。
    let (base_scale, status_bar_dp) = crate::plugins::permissions::ui_metrics()
        .map(|(w, h, density, status_px)| {
            let (sw, sh) = if w <= h { (w, h) } else { (h, w) };
            let scale = (sw / 375.0).min(sh / 667.0).min(3.1);
            let base = if density > 0.0 && scale > 0.0 { scale / density } else { 1.0 };
            let status = if density > 0.0 { status_px / density } else { 0.0 };
            (base as f32, status as f32)
        })
        .unwrap_or((1.0, 0.0));
    {
        let globals = ui.global::<ThemeColors>();
        globals.set_base_scale(base_scale);
        globals.set_status_bar_height_dp(status_bar_dp);
    }
    let Some(storage) = app_storage().cloned() else {
        crate::core::startup_diag::record_fatal("run_ui", "storage not initialized");
        ui.set_status_text("存储尚未初始化".into());
        let _ = ui.run();
        return Ok(());
    };
    let files_dir = APP_FILES_DIR
        .get()
        .cloned()
        .unwrap_or_else(|| std::env::temp_dir().join("lx-music-mobile-rs"));
    crate::core::startup_diag::trace("run_ui", "creating AppController");
    let controller = match AppController::new(storage, files_dir.clone()) {
        Ok(c) => Rc::new(RefCell::new(c)),
        Err(err) => {
            crate::core::startup_diag::record_fatal("run_ui", &format!("AppController::new failed: {err}"));
            ui.set_status_text(format!("应用初始化失败：{err}").into());
            let _ = ui.run();
            return Ok(());
        }
    };
    crate::core::startup_diag::trace("run_ui", "AppController ready");
    let lyric_playline_state = Rc::new(RefCell::new(
        crate::core::player::lyric_playline::LyricPlayLineState::default(),
    ));
    apply_theme(&ui, &controller.borrow());
    apply_ui_language(&ui, &controller.borrow());
    let (job_tx, res_rx) = {
        let app = controller.borrow();
        crate::core::startup_diag::trace("run_ui", "spawning app worker");
        app_worker::spawn_worker(app.online.clone(), app.sdk_http.clone(), files_dir.join("downloads"), app.runtime_log.clone())
    };
    crate::core::startup_diag::trace("run_ui", "app worker ready");

    controller.borrow_mut().load_health_digest_config();
    // 初始 UI 数据
    {
        let app = controller.borrow();
        ui.set_search_sources(search_source_chips(&app));
    }
    ui.set_search_show_blank(true);
    ui.set_search_footer_text("".into());
    {
        let app = controller.borrow();
        push_settings_main(&ui, &app);
    }
    {
        let mut app = controller.borrow_mut();
        sync_search_static(&ui, &app);
        sync_songlist_static(&ui, &app);
        sync_leaderboard_static(&ui, &app);
        push_mylist(&ui, &mut app);
        push_sources(&ui, &app);
        let restored_downloads = app.restore_downloads_on_launch();
        for (music, quality) in restored_downloads {
            dispatch_download_attempt(&ui, &mut app, &job_tx, music, quality);
        }
        push_download(&ui, &app);
        push_license(&ui, &app);
        push_health_ui(&ui, &app);
        let agreed = app.setting.get("common.isAgreePact").map(js_truthy).unwrap_or(false);
        if !agreed {
            ui.set_pact_modal_open(true);
        } else {
            let (_device, _status, activated, _revoked) = app.license_summary();
            if !activated {
                ui.set_license_modal_open(true);
            }
        }
        push_player_settings(&ui, &app);
        ui.set_home_page_scroll(setting_bool_val(&app, "common.homePageScroll", true));
        push_lyric_ui(&ui, &app);
        sync_timeout_exit_ui(&ui, &mut app);
        ui.set_search_results(make_song_rows(&app.search_songs));
        ui.set_health_text(format!(
            "{}\n\n{}",
            source_summary_text(&app),
            app.health_lines.join("\n")
        ).into());
        ui.set_play_mode_text(play_mode_label(&app, &app.repeat_mode).into());
        ui.set_quality_text(format!(
            "音质：{} · 音源：{}",
            if app.current_quality.is_empty() { "-" } else { &app.current_quality },
            if app.current_source_label.is_empty() { "-" } else { &app.current_source_label }
        ).into());
        // 热搜仅在用户开启「显示热门搜索」时拉取（原版 HotSearch 组件按开关挂载）；
        // 排行榜在首次进入榜单页时再按原版 Leaderboard/Vertical useEffect 加载。
        if app.search_hot_search_enabled() {
            let _ = job_tx.send(WorkerJob::HotSearch {
                source: app.search_source.clone(),
            });
        }
    }

    maybe_request_startup_storage_permission(&ui, &mut controller.borrow_mut());
    // 对应原版 core/init/player/playInfo.ts：启动恢复上次播放列表与进度；
    // 仅在已同意协议且已授权时恢复，避免协议/授权弹窗未确认就开始取链。
    {
        let (agreed, activated) = {
            let app = controller.borrow();
            let agreed = app.setting.get("common.isAgreePact").map(js_truthy).unwrap_or(false);
            let (_device, _status, activated, _revoked) = app.license_summary();
            (agreed, activated)
        };
        if agreed && activated {
            let restore_req = controller.borrow_mut().restore_playback_at_startup();
            if let Some(req) = restore_req {
                let _ = send_play(&job_tx, Some(req));
            }
        }
    }
    let _detail_keys: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let current_setting_category: Rc<RefCell<String>> = Rc::new(RefCell::new("player".into()));

    // ===== 搜索（对应原版 Search/index.tsx + HeaderBar/SearchInput/TipList/List/BlankView） =====
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_search_submit(move |text: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            start_search(&ui, &mut app, &tx, &text);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_search_type_changed(move |kind: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let search_type = if kind == 1 { "songlist" } else { "music" };
            app.set_search_type(search_type);
            sync_search_static(&ui, &app);
            load_search_page(&ui, &mut app, &tx, 1, true);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_search_source_changed(move |source: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let source = source.to_string();
            let mut app = controller.borrow_mut();
            app.set_search_source(&source);
            ui.set_search_source_menu_open(false);
            sync_search_static(&ui, &app);
            if app.search_query.is_empty() {
                // BlankView.show(source) -> HotSearch.show(source)
                if app.search_hot_search_enabled() {
                    let _ = tx.send(WorkerJob::HotSearch {
                        source: app.search_source.clone(),
                    });
                }
                return;
            }
            load_search_page(&ui, &mut app, &tx, 1, true);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_search_text_edited(move |text: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let query = text.trim().to_string();
            let mut app = controller.borrow_mut();
            app.search_query = query.clone();
            ui.set_search_tips_visible(false);
            if query.is_empty() {
                app.search_tips_allowed = false;
                ui.set_search_tips(make_chips(Vec::new()));
                return;
            }
            app.search_tips_allowed = true;
            // B24 searchState.temp_source 固定为 'kw'（Search/TipList.tsx 使用该值请求联想）。
            let _ = tx.send(WorkerJob::SearchTips {
                query,
                source: "kw".into(),
            });
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_search_text_cleared(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            ui.set_search_tips(make_chips(Vec::new()));
            show_search_home(&ui, &mut app, &tx, true);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_search_tip_clicked(move |text: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            start_search(&ui, &mut app, &tx, &text);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_search_hide_tips(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.search_tips_allowed = false;
            ui.set_search_tips_visible(false);
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_search_source_menu_toggled(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_search_source_menu_open(!ui.get_search_source_menu_open());
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_search_history_remove(move |index: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            if index >= 0 {
                app.remove_search_history(index as usize);
            }
            sync_search_static(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_search_history_clear(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.clear_search_history();
            sync_search_static(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_search_load_more(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            // 原版：滚动到底仅 idle 触发；Footer error 点击直接重试（loading 中不重复请求）。
            if app.search_status != "idle" && app.search_status != "error" {
                return;
            }
            if app.search_query.is_empty() {
                return;
            }
            let list_empty = if app.search_type == "songlist" {
                app.search_songlists.is_empty()
            } else {
                app.search_songs.is_empty()
            };
            let page = if list_empty || app.search_page == 0 { 1 } else { app.search_page + 1 };
            load_search_page(&ui, &mut app, &tx, page, false);
        });
    }
    {
        // 兼容旧 UI 回调（新搜索页热点/历史直接复用 search-submit）。
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_open_hot_search(move |text: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_current_tab(0);
            let mut app = controller.borrow_mut();
            start_search(&ui, &mut app, &tx, &text);
        });
    }
    // ===== 歌单广场（对应原版 SongList/Content.tsx + HeaderBar/* + TagList/* + Songlist/*） =====
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_songlist_sort_changed(move |sort_id: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.set_songlist_sort(&sort_id);
            sync_songlist_static(&ui, &app);
            load_songlist_page(&ui, &mut app, &tx, 1, true);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_songlist_tag_changed(move |id: SharedString, name: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.set_songlist_tag(&name, &id);
            ui.set_songlist_tag_panel_open(false);
            sync_songlist_static(&ui, &app);
            load_songlist_page(&ui, &mut app, &tx, 1, true);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_songlist_source_changed(move |source: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            ui.set_songlist_source_menu_open(false);
            ui.set_songlist_tag_panel_open(false);
            // A05-007：首个排序项缺失时整体不动，避免头部与列表状态不一致。
            if !app.set_songlist_source(&source) {
                return;
            }
            sync_songlist_static(&ui, &app);
            load_songlist_page(&ui, &mut app, &tx, 1, true);
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_songlist_source_menu_toggled(move || {
            if let Some(ui) = weak.upgrade() {
                let open = !ui.get_songlist_source_menu_open();
                if open {
                    ui.set_songlist_tag_panel_open(false);
                }
                ui.set_songlist_source_menu_open(open);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_songlist_tag_panel_toggle(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let open = !ui.get_songlist_tag_panel_open();
            ui.set_songlist_tag_panel_open(open);
            if !open {
                return;
            }
            ui.set_songlist_source_menu_open(false);
            // TagList.loadTag：源未成功加载过则重置为默认分组并拉取 getTags(source)。
            if app.songlist_tags_source != app.songlist_source {
                ui.set_songlist_tag_groups(default_tag_groups(&app));
                ui.set_songlist_tags_loading(true);
                app.songlist_tags_loading = true;
                app.songlist_tags_seq = app.songlist_tags_seq.wrapping_add(1);
                let seq = app.songlist_tags_seq;
                let _ = tx.send(WorkerJob::SonglistTags {
                    seq,
                    source: app.songlist_source.clone(),
                });
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_songlist_load_more(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            // 原版：滚动到底仅 idle 触发；Footer error 点击直接重试（loading 中不重复请求）。
            if app.songlist_status != "idle" && app.songlist_status != "error" {
                return;
            }
            let page = if app.songlist_list.is_empty() {
                1
            } else {
                app.songlist_page + 1
            };
            load_songlist_page(&ui, &mut app, &tx, page, false);
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_songlist_open_dialog_toggle(move || {
            if let Some(ui) = weak.upgrade() {
                let open = !ui.get_songlist_open_dialog_open();
                ui.set_songlist_open_dialog_open(open);
                if open {
                    ui.set_songlist_open_input("".into());
                    ui.set_songlist_source_menu_open(false);
                    ui.set_songlist_tag_panel_open(false);
                    ui.set_songlist_open_focus_pending(true);
                } else {
                    ui.set_songlist_open_focus_pending(false);
                }
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_songlist_open_confirm(move |text: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return;
            }
            let id = js_substring_utf16(trimmed, 500);
            let mut app = controller.borrow_mut();
            ui.set_songlist_open_dialog_open(false);
            ui.set_songlist_open_focus_pending(false);
            let source = app.songlist_source.clone();
            open_songlist_detail(&ui, &mut app, &tx, &source, &id, json!({}));
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_open_songlist_result(move |index: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            // 歌单广场网格使用 app.songlist_list；搜索「歌单」类型使用 app.search_songlists。
            let source_list = if ui.get_current_tab() == 1 {
                &app.songlist_list
            } else {
                &app.search_songlists
            };
            let Some(item) = source_list.get(index.max(0) as usize).cloned() else {
                return;
            };
            let id = item
                .get("id")
                .or_else(|| item.get("bangid"))
                .map(|v| js_string(Some(v)))
                .unwrap_or_default();
            let source = item
                .get("source")
                .and_then(Value::as_str)
                .unwrap_or("kw")
                .to_string();
            let route = songlist_detail_route_from_item(&item);
            open_songlist_detail(&ui, &mut app, &tx, &source, &id, route);
        });
    }
    // ===== 歌单详情操作（对应 SonglistDetail/Header ActionBar + MusicList + listAction.ts） =====
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_songlist_detail_play_all(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            // ActionBar.handlePlayAll：详情 info.name 为空（尚未加载成功）时直接返回。
            let has_name = app
                .songlist_detail_info
                .get("name")
                .map(|v| !v.is_null() && crate::utils::js::js_truthy(v))
                .unwrap_or(false);
            if !has_name {
                return;
            }
            start_songlist_play(&ui, &mut app, &tx, 0);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_songlist_detail_collect(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            request_songlist_collect(&ui, &mut app, &tx);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_songlist_detail_load_more(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            if app.songlist_detail_status != "idle" && app.songlist_detail_status != "error" {
                return;
            }
            let page = if app.songlist_detail_songs.is_empty() || app.songlist_detail_page == 0 {
                1
            } else {
                app.songlist_detail_page + 1
            };
            load_songlist_detail_page(&ui, &mut app, &tx, page, false, false);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_close_songlist_detail(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            // 原版 index.tsx unmount：isUnmountedRef=true 丢弃在途结果。
            app.songlist_detail_seq = app.songlist_detail_seq.wrapping_add(1);
            app.pending_collect_update = None;
            app.songlist_collect_pending = false;
            // OnlineList/MultipleModeBar 随页面卸载，重新打开时恢复默认状态。
            app.reset_online_ui("songlist_detail");
            sync_online_multi_ui(&ui, &app, "songlist_detail");
            ui.set_songlist_detail_pull_accum(0.0);
            ui.set_duplicate_collect_dialog_open(false);
            ui.set_show_songlist_detail(false);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_duplicate_collect_cancel(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.pending_collect_update = None;
            ui.set_duplicate_collect_dialog_open(false);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_duplicate_collect_confirm(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            ui.set_duplicate_collect_dialog_open(false);
            let Some(pending) = app.pending_collect_update.take() else { return };
            let user_list_id = pending.get("user_list_id").map(|v| js_string(Some(v))).unwrap_or_default();
            let list_name = pending.get("list_name").map(|v| js_string(Some(v))).unwrap_or_default();
            let source = pending.get("source").map(|v| js_string(Some(v))).unwrap_or_default();
            let source_list_id = pending.get("source_list_id").map(|v| js_string(Some(v))).unwrap_or_default();
            // 对应 syncSourceList 开头：!source || !sourceListId 直接 return。
            if source.is_empty() || source_list_id.is_empty() || user_list_id.is_empty() {
                return;
            }
            app.list.set_fetching_list_status(&user_list_id, true);
            if source_list_id.starts_with("board__") {
                // syncSourceList：/^board__/ 时取去掉前缀的原始榜单 id（如 kw__16），
                // 走 getBoardListAll(id, true)；空 id 时走 catch 提示更新失败。
                let board_id = source_list_id
                    .strip_prefix("board__")
                    .unwrap_or("")
                    .to_string();
                if board_id.is_empty() {
                    app.list.set_fetching_list_status(&user_list_id, false);
                    app.status_text = tr_with(&app, "list_update_error", &[("name", list_name.as_str())]);
                    push_status(&ui, &app);
                    return;
                }
                let _ = tx.send(WorkerJob::LeaderboardAll {
                    purpose: crate::app_worker::LeaderboardAllPurpose::SyncList {
                        user_list_id,
                        list_name,
                    },
                    id: board_id,
                    is_refresh: true,
                });
            } else {
                let _ = tx.send(WorkerJob::SonglistAll {
                    purpose: crate::app_worker::SonglistAllPurpose::SyncList {
                        user_list_id,
                        list_name,
                    },
                    source,
                    id: source_list_id,
                    is_refresh: true,
                });
            }
        });
    }

    // ===== 列表点击（播放/添加/删除/打开榜单） =====
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_play_row(move |scope: SharedString, index: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let index = index.max(0) as usize;
            let scope = scope.to_string();
            let mut app = controller.borrow_mut();
            if scope == "songlist_detail" {
                let app = &mut *app;
                // 对应 OnlineList/List.tsx handlePress：list.isClickPlayList 为真时走详情 onPlayList
                // （handlePlay 整列表）；为假时单曲写 single__${Date.now()} 临时列表并播放第 0 首。
                let is_click_play_list =
                    crate::utils::js::js_truthy(&app.setting_value("list.isClickPlayList"));
                if is_click_play_list {
                    start_songlist_play(&ui, app, &tx, index);
                    return;
                }
                let Some(music) = app.songlist_detail_songs.get(index).cloned() else {
                    return;
                };
                let now_ms = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                let list_id = format!("single__{now_ms}");
                if app
                    .list
                    .set_temp_list(&app.data, &list_id, &[music.clone()])
                    .is_err()
                {
                    app.status_text = app.i18n_text("list_edit_action_tip_move_failed");
                    push_status(&ui, app);
                    return;
                }
                let request = app.prepare_play_from_list(
                    vec![music],
                    0,
                    Some(crate::config::constant::LIST_IDS_TEMP),
                );
                ui.set_is_loved(app.is_current_loved());
                apply_playback_started(&ui, app);
                if !dispatch_play(&ui, app, &tx, request) {
                    app.status_text = app.i18n_text("list_edit_action_tip_move_failed");
                    push_status(&ui, app);
                }
                return;
            }
            if scope == "leaderboard" {
                let app = &mut *app;
                // 对应 OnlineList/List.tsx handlePress：isClickPlayList 真值走 MusicList onPlayList
                // （handlePlay(listDetailInfo.id, listDetailInfo.list, index)）；假值单曲临时列表播放第 0 首。
                let is_click_play_list =
                    crate::utils::js::js_truthy(&app.setting_value("list.isClickPlayList"));
                if is_click_play_list {
                    let detail_id = app
                        .leaderboard_detail_info
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    if !detail_id.is_empty() {
                        start_leaderboard_play(&ui, app, &tx, &detail_id, index);
                    }
                    return;
                }
                let Some(music) = app.leaderboard_songs.get(index).cloned() else {
                    return;
                };
                let now_ms = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                let list_id = format!("single__{now_ms}");
                if app
                    .list
                    .set_temp_list(&app.data, &list_id, &[music.clone()])
                    .is_err()
                {
                    app.status_text = app.i18n_text("list_edit_action_tip_move_failed");
                    push_status(&ui, app);
                    return;
                }
                let request = app.prepare_play_from_list(
                    vec![music],
                    0,
                    Some(crate::config::constant::LIST_IDS_TEMP),
                );
                ui.set_is_loved(app.is_current_loved());
                apply_playback_started(&ui, app);
                if !dispatch_play(&ui, app, &tx, request) {
                    app.status_text = app.i18n_text("list_edit_action_tip_move_failed");
                    push_status(&ui, app);
                }
                return;
            }
            if scope == "search" {
                // B27 Search/MusicList.tsx：isClickPlayList 真值走 handlePlayList——把当前搜索结果
                // 写入 `search__${source}__${text}` 临时播放列表并 playList(TEMP,index)；假值走
                // OnlineList/listAction.handlePlay 单曲 `single__${Date.now()}` 临时列表。
                let app = &mut *app;
                let is_click_play_list =
                    crate::utils::js::js_truthy(&app.setting_value("list.isClickPlayList"));
                if is_click_play_list {
                    let list = app.search_songs.clone();
                    if list.is_empty() || index >= list.len() {
                        return;
                    }
                    let list_id = format!("search__{}__{}", app.search_source, app.search_query);
                    if app.list.set_temp_list(&app.data, &list_id, &list).is_err() {
                        app.status_text = app.i18n_text("songlist_action_failed");
                        push_status(&ui, app);
                        return;
                    }
                    let request = app.prepare_play_from_list(
                        list,
                        index,
                        Some(crate::config::constant::LIST_IDS_TEMP),
                    );
                    ui.set_is_loved(app.is_current_loved());
                    apply_playback_started(&ui, app);
                    if !dispatch_play(&ui, app, &tx, request) {
                        ui.set_status_text(app.custom_text("c_bg_task_unavailable").into());
                    }
                    return;
                }
                let Some(music) = app.search_songs.get(index).cloned() else {
                    return;
                };
                let now_ms = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                let list_id = format!("single__{now_ms}");
                if app
                    .list
                    .set_temp_list(&app.data, &list_id, &[music.clone()])
                    .is_err()
                {
                    app.status_text = app.i18n_text("list_edit_action_tip_move_failed");
                    push_status(&ui, app);
                    return;
                }
                let request = app.prepare_play_from_list(
                    vec![music],
                    0,
                    Some(crate::config::constant::LIST_IDS_TEMP),
                );
                ui.set_is_loved(app.is_current_loved());
                apply_playback_started(&ui, app);
                if !dispatch_play(&ui, app, &tx, request) {
                    app.status_text = app.i18n_text("list_edit_action_tip_move_failed");
                    push_status(&ui, app);
                }
                return;
            }
            let (list, list_id): (Vec<Value>, Option<String>) = match scope.as_str() {
                "mylist" => {
                    let id = app.mylist_id.clone();
                    (app.mylist_songs.clone(), Some(id))
                }
                _ => (Vec::new(), None),
            };
            if list.is_empty() || index >= list.len() {
                return;
            }
            let request = app.prepare_play_from_list(list, index, list_id.as_deref());
            ui.set_is_loved(app.is_current_loved());
            apply_playback_started(&ui, &mut app);
            if !dispatch_play(&ui, &mut app, &tx, request) {
                ui.set_status_text(app.custom_text("c_bg_task_unavailable").into());
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_remove_mylist_row(move |index: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.remove_from_mylist(index.max(0) as usize);
            push_mylist(&ui, &mut app);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        // 对应 BoardsList/ListItem onPress -> Vertical.onBoundChange(id)：
        // 更新 active id / 标题名（缓存的 boards 列表查找，缺失回退 Unknown）→ loadList + 保存设置。
        ui.on_leaderboard_board_selected(move |index: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let Some(board) = app.leaderboard_boards.get(index.max(0) as usize).cloned() else {
                return;
            };
            let id = board
                .get("id")
                .map(|v| js_string(Some(v)))
                .unwrap_or_default();
            if id.is_empty() {
                return;
            }
            let name = board
                .get("name")
                .map(|v| js_string(Some(v)))
                .unwrap_or_default();
            let name = if name.is_empty() { "Unknown".to_string() } else { name };
            app.leaderboard_board_id = id.clone();
            app.leaderboard_active_board_id = id.clone();
            app.leaderboard_board_name = name;
            // 对应 Vertical.onBoundChange 的 `const seq0 = ++reqSeq.current`：作废尚未返回的
            // 切源/目录请求，避免旧响应晚到覆盖刚选中的榜单。
            let _ = app.next_leaderboard_boards_seq();
            let source = app.leaderboard_source.clone();
            app.save_leaderboard_setting(&source, &id);
            load_board_list(&ui, &mut app, &tx, &source, &id);
            sync_leaderboard_static(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        // 对应 Drawer BoardsList/ListMenu onPlay：boundInfo.id = id; handlePlay(id, listDetailInfo.list)。
        ui.on_leaderboard_menu_play(move |index: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let Some(board) = app.leaderboard_boards.get(index.max(0) as usize).cloned() else {
                return;
            };
            let id = board
                .get("id")
                .map(|v| js_string(Some(v)))
                .unwrap_or_default();
            if id.is_empty() {
                return;
            }
            start_leaderboard_play(&ui, &mut app, &tx, &id, 0);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        // 对应 Drawer BoardsList/ListMenu onCollect：boundInfo.id = id; handleCollect(id, name, source)。
        ui.on_leaderboard_menu_collect(move |index: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let Some(board) = app.leaderboard_boards.get(index.max(0) as usize).cloned() else {
                return;
            };
            let id = board
                .get("id")
                .map(|v| js_string(Some(v)))
                .unwrap_or_default();
            if id.is_empty() {
                return;
            }
            let name = board
                .get("name")
                .map(|v| js_string(Some(v)))
                .unwrap_or_default();
            let source = app.leaderboard_source.clone();
            request_leaderboard_collect(&ui, &mut app, &tx, &id, &name, &source);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        // 对应 Leaderboard/MusicList.tsx handleLoadMore（Footer error 与滚动到底共用）：
        // status 允许 idle（滚动触底）/error（点击重试）；page = list.length ? page+1 : 1。
        ui.on_leaderboard_load_more(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            if app.leaderboard_detail_status != "idle" && app.leaderboard_detail_status != "error" {
                return;
            }
            let info = &app.leaderboard_detail_info;
            let id = info.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            let current_page = info.get("page").and_then(Value::as_u64).unwrap_or(1) as u32;
            let has_list = info
                .get("list")
                .and_then(Value::as_array)
                .map(|list| !list.is_empty())
                .unwrap_or(false);
            let page = if has_list { current_page + 1 } else { 1 };
            app.leaderboard_detail_status = "loading".to_string();
            apply_leaderboard_footer(&ui, &app, "loading");
            let seq = app.leaderboard_detail_seq;
            let source = app.leaderboard_source.clone();
            let _ = tx.send(WorkerJob::LeaderboardDetail {
                seq,
                source,
                id,
                page,
                reset_detail: false,
                is_refresh: false,
            });
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        // OnlineList RefreshControl onRefresh / MusicList.handleRefresh。
        ui.on_leaderboard_refresh(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            leaderboard_refresh(&ui, &mut app, &tx);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_songlist_detail_refresh(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            refresh_songlist_detail(&ui, &mut app, &tx);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_search_refresh(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            refresh_search(&ui, &mut app, &tx);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        // OnlineList.handlePress：非多选走 onPlayList / handlePlay；多选走单点/连选。
        ui.on_online_row_clicked(move |scope: SharedString, index: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            online_row_clicked(&ui, &mut app, &tx, &scope, index.max(-1) as usize);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        // OnlineList.handleLongPress：非多选时长按进入多选并选中该项；多选中忽略。
        ui.on_online_row_long_pressed(move |scope: SharedString, index: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let idx = index.max(-1) as usize;
            if idx >= app.online_songs(&scope).len() || app.online_ui(&scope).multi_mode {
                return;
            }
            app.online_enter_multi(&scope, idx);
            push_online_rows(&ui, &app, &scope);
            sync_online_multi_ui(&ui, &app, &scope);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        // ListItem moreButton → OnlineList.showMenu：记录当前行，菜单由 Slint 浮层展示。
        ui.on_online_row_more(move |scope: SharedString, index: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let idx = index.max(-1) as usize;
            if idx >= app.online_songs(&scope).len() {
                return;
            }
            app.online_scope = scope.to_string();
            app.online_ui_mut(&scope).menu_index = Some(idx);
            ui.set_leaderboard_row_menu_open(true);
            ui.set_leaderboard_row_menu_index(idx as i32);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_online_row_menu_dismiss(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.leaderboard_ui.menu_index = None;
            app.search_ui.menu_index = None;
            app.songlist_detail_ui.menu_index = None;
            ui.set_leaderboard_row_menu_open(false);
            ui.set_leaderboard_row_menu_index(-1);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        // ListMenu onPlay：handlePlay(musicInfo) 单曲写 single__<now> 临时列表并播放。
        ui.on_online_row_menu_play(move |scope: SharedString, index: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            start_online_single_play(&ui, &mut app, &tx, &scope, index.max(-1) as usize);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        // ListMenu onDownload → QualitySelect.show(musicInfo)：列出实际可用音质并默认最高。
        ui.on_online_row_menu_download(move |scope: SharedString, index: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let idx = index.max(-1) as usize;
            let Some(music) = app.online_songs(&scope).get(idx).cloned() else { return };
            let available = app.music_available_qualitys(&music);
            let items: Vec<(String, String)> = available
                .iter()
                .map(|q| {
                    let label = match q.as_str() {
                        "flac24bit" => "Hi-Res 无损",
                        "flac" => "无损",
                        "320k" => "320K",
                        "128k" => "128K",
                        "192k" => "192K",
                        "ape" => "APE",
                        "wav" => "WAV",
                        other => other,
                    };
                    (q.clone(), label.to_string())
                })
                .collect();
            app.online_scope = scope.to_string();
            {
                let state = app.online_ui_mut(&scope);
                state.menu_index = None;
                state.quality_index = Some(idx);
                state.quality_selected = available
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "128k".to_string());
            }
            let quality_selected = app.online_ui(&scope).quality_selected.clone();
            ui.set_leaderboard_row_menu_open(false);
            ui.set_leaderboard_row_menu_index(-1);
            ui.set_leaderboard_quality_items(make_chips(items));
            ui.set_leaderboard_quality_selected(quality_selected.into());
            ui.set_leaderboard_quality_modal_open(true);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        // ListMenu onAdd：已有多选列表非空则批量添加，否则单曲添加；准备 MusicAddModal 数据。
        ui.on_online_row_menu_add(move |scope: SharedString, index: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let idx = index.max(-1) as usize;
            let songs = app.online_songs(&scope);
            if idx >= songs.len() {
                return;
            }
            app.online_scope = scope.to_string();
            let selected = app.online_selected_musics(&scope);
            let title = if !selected.is_empty() {
                let state = app.online_ui_mut(&scope);
                state.add_multi = true;
                state.add_single_index = None;
                format!("添加已选的 {} 首歌曲到...", selected.len())
            } else {
                {
                    let state = app.online_ui_mut(&scope);
                    state.add_multi = false;
                    state.add_single_index = Some(idx);
                }
                format!("添加 {} 到...", row_title(&songs[idx]))
            };
            app.online_ui_mut(&scope).menu_index = None;
            refresh_online_add_items(&ui, &app);
            ui.set_leaderboard_row_menu_open(false);
            ui.set_leaderboard_row_menu_index(-1);
            ui.set_leaderboard_add_title(title.into());
            ui.set_leaderboard_add_new_editing(false);
            ui.set_leaderboard_add_focus_pending(false);
            ui.set_leaderboard_add_new_name("".into());
            ui.set_leaderboard_add_modal_open(true);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        // ListMenu onCopyName → shareMusic(common.shareType, download.fileName, musicInfo)。
        ui.on_online_row_menu_share(move |scope: SharedString, index: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let idx = index.max(-1) as usize;
            app.online_ui_mut(&scope).menu_index = None;
            if let Some(music) = app.online_songs(&scope).get(idx).cloned() {
                share_online_music(&ui, &app, &music);
            }
            ui.set_leaderboard_row_menu_open(false);
            ui.set_leaderboard_row_menu_index(-1);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_online_multi_mode_changed(move |scope: SharedString, mode: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.online_switch_select_mode(&scope, &mode);
            sync_online_multi_ui(&ui, &app, &scope);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_online_select_all_toggled(move |scope: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let total = app.online_songs(&scope).len();
            app.online_toggle_select_all(&scope, total);
            push_online_rows(&ui, &app, &scope);
            sync_online_multi_ui(&ui, &app, &scope);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_online_multi_download(move |scope: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            download_online_selected(&ui, &mut app, &tx, &scope);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_online_multi_exit(move |scope: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.online_exit_multi(&scope);
            push_online_rows(&ui, &app, &scope);
            sync_online_multi_ui(&ui, &app, &scope);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_leaderboard_quality_select(move |quality: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let scope = app.online_scope.clone();
            app.online_ui_mut(&scope).quality_selected = quality.to_string();
            ui.set_leaderboard_quality_selected(quality);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_leaderboard_quality_confirm(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            confirm_online_quality(&ui, &mut app, &tx);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_leaderboard_quality_cancel(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let scope = app.online_scope.clone();
            app.online_ui_mut(&scope).quality_index = None;
            ui.set_leaderboard_quality_modal_open(false);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_leaderboard_add_select(move |list_id: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            online_add_to_list(&ui, &mut app, &list_id);
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_leaderboard_add_new_open(move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_leaderboard_add_new_name("".into());
            ui.set_leaderboard_add_new_editing(true);
            ui.set_leaderboard_add_focus_pending(true);
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_leaderboard_add_new_cancel(move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_leaderboard_add_new_name("".into());
            ui.set_leaderboard_add_new_editing(false);
            ui.set_leaderboard_add_focus_pending(false);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        // CreateUserList.handleSubmitEditing：一次性提交；同名弹确认框；成功创建后刷新列表项。
        ui.on_leaderboard_add_new_confirm(move |name: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let name = name.trim().to_string();
            ui.set_leaderboard_add_new_name("".into());
            ui.set_leaderboard_add_new_editing(false);
            ui.set_leaderboard_add_focus_pending(false);
            if name.is_empty() {
                return;
            }
            // 原版只与 listState.userList 比同名（不含默认/收藏列表）。
            let duplicate = app.list.state.user_list.iter().any(|info| {
                info.get("name").and_then(Value::as_str) == Some(name.as_str())
            });
            if duplicate {
                app.pending_new_list_name = Some(name);
                app.pending_new_list_position = None;
                ui.set_simple_confirm_message(app.i18n_text("list_duplicate_tip").into());
                ui.set_simple_confirm_confirm_text(app.i18n_text("dialog_confirm").into());
                ui.set_simple_confirm_cancel_text(app.i18n_text("dialog_cancel").into());
                ui.set_simple_confirm_open(true);
                return;
            }
            create_user_list_from_name(&ui, &mut app, &name);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_leaderboard_add_cancel(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let scope = app.online_scope.clone();
            if scope == "playdetail" {
                app.play_detail_add_music = None;
            } else {
                let state = app.online_ui_mut(&scope);
                state.add_multi = false;
                state.add_single_index = None;
            }
            ui.set_leaderboard_add_modal_open(false);
            ui.set_leaderboard_add_new_editing(false);
            ui.set_leaderboard_add_focus_pending(false);
            ui.set_leaderboard_add_new_name("".into());
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_simple_confirm_cancel(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            ui.set_simple_confirm_open(false);
            ui.set_simple_confirm_bg_close(true);
            if app.pending_overlay_permission_prompt {
                app.cancel_overlay_permission_prompt();
                push_status(&ui, &app);
                return;
            }
            if app.pending_cache_action.take().is_some() {
                return;
            }
            if app.pending_update_install_permission {
                app.pending_update_install_permission = false;
                return;
            }
            if app.pending_health_probe_id.take().is_some() {
                app.pending_health_probe_outcome.clear();
                return;
            }
            if app.pending_health_probe_all {
                app.pending_health_probe_all = false;
                return;
            }
            if app.pending_system_picker_fallback {
                app.pending_system_picker_fallback = false;
                app.choose_path_purpose = None;
                app.status_text = app.i18n_text("disagree_tip");
                push_status(&ui, &app);
                return;
            }
            if app.pending_startup_permission_prompt {
                app.pending_startup_permission_prompt = false;
                app.mark_startup_permission_tip_shown();
                push_status(&ui, &app);
                return;
            }
            if app.pending_permission_settings_dialog {
                app.pending_permission_settings_dialog = false;
                return;
            }
            // 存储权限确认取消：清除等待并提示原版 disagree_tip。
            if app.pending_storage_resume.take().is_some() {
                app.permission_wait_ticks = 0;
                ui.set_permission_wait_active(false);
                ui.set_status_text(app.i18n_text("disagree_tip").into());
                return;
            }
            if let Some(MylistConfirmAction::ToggleSourceDuplicate) = app.pending_mylist_confirm.take() {
                app.toggle_source_duplicate_pending = false;
                return;
            }
            // 单列表导入冲突取消「不要啊」：不覆盖，改 ID 后缀创建为新列表。
            if let Some(MylistConfirmAction::ImportConflict { payload, position }) =
                app.pending_mylist_confirm.take()
            {
                let now = now_ms_i64();
                match app.create_conflicting_import_as_new(payload, position, now) {
                    Ok(_) => ui.set_status_text("导入成功🎉".into()),
                    Err(_) => ui.set_status_text(app.i18n_text("setting_backup_part_import_list_tip_error").into()),
                }
                push_mylist(&ui, &mut app);
                push_status(&ui, &app);
                return;
            }
            app.pending_new_list_name = None;
            app.pending_new_list_position = None;
            app.pending_mylist_confirm = None;
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        let current_setting_category = current_setting_category.clone();
        ui.on_simple_confirm_confirm(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            ui.set_simple_confirm_open(false);
            ui.set_simple_confirm_bg_close(true);
            if app.pending_overlay_permission_prompt {
                app.confirm_overlay_permission_prompt();
                let _ = crate::plugins::permissions::consume_activity_resumed();
                if !crate::plugins::permissions::open_overlay_settings() {
                    ui.set_status_text(app.custom_text("c_open_overlay_settings_failed").into());
                }
                push_status(&ui, &app);
                return;
            }
            if let Some(action) = app.pending_cache_action.take() {
                app.apply_cache_action(&action);
                let cat = current_setting_category.borrow().clone();
                refresh_setting_detail(&ui, &app, &cat);
                push_status(&ui, &app);
                return;
            }
            if app.pending_update_install_permission {
                app.pending_update_install_permission = false;
                let _ = crate::plugins::permissions::consume_activity_resumed();
                if !crate::plugins::permissions::open_unknown_app_sources_settings() {
                    crate::plugins::permissions::open_app_details_settings();
                }
                app.pending_update_install_wait = true;
                return;
            }
            if let Some(id) = app.pending_health_probe_id.take() {
                match app.probe_health_source(&id, true) {
                    Ok(info) => app.status_text = info,
                    Err(err) => app.status_text = tr_with(&app, "c_health_probe_failed_detail", &[("error", &err)]),
                }
                push_health_ui(&ui, &app);
                push_status(&ui, &app);
                return;
            }
            if app.pending_health_probe_all {
                app.pending_health_probe_all = false;
                match app.probe_all_health() {
                    Ok(info) => app.status_text = info,
                    Err(err) => app.status_text = err,
                }
                push_health_ui(&ui, &app);
                push_status(&ui, &app);
                return;
            }
            if app.pending_system_picker_fallback {
                app.pending_system_picker_fallback = false;
                let _ = app.commit_setting_bool("common.useSystemFileSelector", false);
                let title = app.choose_path_title.clone();
                let dir_only = app.choose_path_dir_only;
                let filter = app.choose_path_filter.clone();
                if let Some(purpose) = app.choose_path_purpose.clone() {
                    begin_choose_path_flow(&ui, &mut app, &title, dir_only, filter, purpose);
                }
                return;
            }
            if app.pending_startup_permission_prompt {
                app.pending_startup_permission_prompt = false;
                app.mark_startup_permission_tip_shown();
                app.pending_storage_resume = Some("startup".to_string());
                app.permission_wait_ticks = 0;
                crate::plugins::permissions::request_legacy_storage_permission();
                ui.set_permission_wait_active(true);
                return;
            }
            if app.pending_permission_settings_dialog {
                app.pending_permission_settings_dialog = false;
                crate::plugins::permissions::open_app_details_settings();
                return;
            }
            // 存储权限二次确认：Android 11+ 直达所有文件访问页，旧系统动态申请/永久拒绝去设置；
            // 返回后由权限检测 Timer 自动继续原操作（对应原版 AppState active 回查）。
            if app.pending_storage_resume.is_some() {
                app.permission_wait_ticks = 0;
                let sdk = crate::plugins::permissions::sdk_int();
                if sdk >= 30 {
                    crate::plugins::permissions::open_all_files_permission_settings();
                } else if sdk > 0 && crate::plugins::permissions::poll_legacy_storage_permission() == 4 {
                    crate::plugins::permissions::open_app_details_settings();
                } else {
                    crate::plugins::permissions::request_legacy_storage_permission();
                }
                ui.set_permission_wait_active(true);
                return;
            }
            if let Some(name) = app.pending_new_list_name.take() {
                let position = app.pending_new_list_position.take();
                if let Some(position) = position {
                    let now = now_ms_i64();
                    if app.create_user_list_at(position, &name, now).is_ok() {
                        refresh_online_add_items(&ui, &mut app);
                        push_mylist(&ui, &mut app);
                    } else {
                        ui.set_status_text(app.i18n_text("list_edit_action_tip_add_failed").into());
                    }
                } else {
                    create_user_list_from_name(&ui, &mut app, &name);
                }
                return;
            }
            match app.pending_mylist_confirm.take() {
                Some(MylistConfirmAction::ToggleSourceDuplicate) => {
                    app.toggle_source_duplicate_pending = true;
                    match app.confirm_toggle_source(true) {
                        crate::app_controller::ToggleSourceOutcome::Done => {
                            sync_toggle_source_ui(&ui, &app);
                            push_mylist(&ui, &mut app);
                        }
                        crate::app_controller::ToggleSourceOutcome::NeedPlay { list_id, music_id } => {
                            sync_toggle_source_ui(&ui, &app);
                            push_mylist(&ui, &mut app);
                            let songs = {
                        let AppController { list, data, .. } = &mut *app;
                        list.get_list_musics(data, &list_id)
                    };
                            if let Some(pos) = songs.iter().position(|m| js_string(m.get("id")) == music_id) {
                                let request = app.prepare_play_from_list(songs, pos, Some(&list_id));
                                apply_playback_started(&ui, &mut app);
                                if !dispatch_play(&ui, &mut app, &tx, request) {
                                    push_status(&ui, &app);
                                }
                            }
                        }
                        _ => {
                            app.status_text = app.i18n_text("toggle_source_failed");
                            sync_toggle_source_ui(&ui, &app);
                            push_status(&ui, &app);
                        }
                    }
                }
                Some(MylistConfirmAction::Remove { list_id, ids, exit_multi }) => {
                    // 原版 removeListMusics 后立即 onCancelSelect()；无论移除请求结果如何都先退出/清空选择。
                    if exit_multi {
                        app.mylist_exit_multi();
                    } else {
                        app.mylist_clear_selection();
                    }
                    let removed = {
                        let AppController { list, data, .. } = &mut *app;
                        list.list_music_remove(data, &list_id, &ids).is_ok()
                    };
                    if removed {
                        app.refresh_mylist();
                        push_mylist(&ui, &mut app);
                    } else {
                        push_mylist_rows(&ui, &app);
                    }
                }
                Some(MylistConfirmAction::Dislike { music }) => {
                    if app.add_dislike_music(&music).is_ok() {
                        ui.set_status_text(app.i18n_text("lists_dislike_music_add_tip").into());
                        if app.current_music_disliked() {
                            ui.set_is_loved(app.is_current_loved());
                            request_track_action(
                                &ui,
                                &mut app,
                                &tx,
                                crate::app_controller::PendingTrackAction::Next { manual: true },
                            );
                        }
                    }
                }
                Some(MylistConfirmAction::RemoveList { list_id }) => {
                    let was_active = app.mylist_id == list_id;
                    if app.remove_user_list(&list_id).is_ok() {
                        if was_active {
                            app.mylist_search_active = false;
                            ui.set_mylist_search_active(false);
                            ui.set_mylist_search_keyword("".into());
                            ui.set_mylist_search_debounce_pending(false);
                            ui.set_mylist_search_focus_pending(false);
                            ui.set_mylist_search_results(ModelRc::new(VecModel::from(Vec::<SongRow>::new())));
                        }
                        push_mylist(&ui, &mut app);
                        if was_active {
                            ui.set_mylist_content_y(-app.mylist_saved_position() as f32);
                        }
                    }
                }
                Some(MylistConfirmAction::DuplicateRemove { list_id, ids }) => {
                    let removed = {
                        let AppController { list, data, .. } = &mut *app;
                        list.list_music_remove(data, &list_id, &ids).is_ok()
                    };
                    app.duplicate_cleanup_after_bulk();
                    if app.mylist_id == list_id {
                        app.refresh_mylist();
                    }
                    push_duplicate_music(&ui, &app);
                    if removed && app.mylist_id == list_id {
                        push_mylist(&ui, &mut app);
                    } else {
                        push_mylist_rows(&ui, &app);
                    }
                }
                Some(MylistConfirmAction::SyncList {
                    list_id,
                    list_name,
                    source,
                    source_list_id,
                }) => {
                    app.list.set_fetching_list_status(&list_id, true);
                    let is_board = source_list_id.starts_with("board__");
                    let sent = if is_board {
                        let board_id = source_list_id.trim_start_matches("board__").to_string();
                        if board_id.is_empty() {
                            false
                        } else {
                            tx.send(WorkerJob::LeaderboardAll {
                                purpose: crate::app_worker::LeaderboardAllPurpose::SyncList {
                                    user_list_id: list_id.clone(),
                                    list_name: list_name.clone(),
                                },
                                id: board_id,
                                is_refresh: true,
                            })
                            .is_ok()
                        }
                    } else {
                        tx.send(WorkerJob::SonglistAll {
                            purpose: crate::app_worker::SonglistAllPurpose::SyncList {
                                user_list_id: list_id.clone(),
                                list_name: list_name.clone(),
                            },
                            source,
                            id: source_list_id,
                            is_refresh: true,
                        })
                        .is_ok()
                    };
                    if !sent {
                        app.list.set_fetching_list_status(&list_id, false);
                        app.status_text = tr_with(&app, "list_update_error", &[("name", list_name.as_str())]);
                    }
                    push_mylist(&ui, &mut app);
                    push_status(&ui, &app);
                }
                Some(MylistConfirmAction::ImportConflict { payload, .. }) => {
                    match app.overwrite_imported_list(payload) {
                        Ok(_) => {
                            ui.set_status_text(app.i18n_text("setting_backup_part_import_list_tip_success").into());
                            push_mylist(&ui, &mut app);
                        }
                        Err(_) => {
                            ui.set_status_text(app.i18n_text("setting_backup_part_import_list_tip_error").into());
                        }
                    }
                    push_status(&ui, &app);
                }
                Some(MylistConfirmAction::RemoveSource { id, .. }) => {
                    // 对应 UserApiEditModal.handleRemove：失败/成功后移除激活源回退内置源。
                    app.remove_source_by_id(&id);
                    push_sources(&ui, &app);
                    push_status(&ui, &app);
                }
                Some(MylistConfirmAction::DeepLinkImportList { path }) => {
                    handle_import_path(&ui, &mut app, &path, 0);
                }
                Some(MylistConfirmAction::DeepLinkImportSource { path }) => {
                    match std::fs::read_to_string(&path)
                        .map_err(|e| tr_with(&app, "c_read_script_failed", &[("error", &e.to_string())]))
                        .and_then(|script| app.import_source_script(&script).map(|_| ()))
                    {
                        Ok(()) => {}
                        Err(err) => app.status_text = err,
                    }
                    push_sources(&ui, &app);
                    push_status(&ui, &app);
                }
                None => {}
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        // 对应 HeaderBar SourceSelector onSourceChange + Vertical.onSourceChange：
        // boundInfo.source = source → getBoardsList(source) → 非空取首项 id/name → setBound →
        // handleBoundChange(source, id)（loadList + saveLeaderboardSetting）。
        ui.on_leaderboard_source_changed(move |source: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let source = source.to_string();
            let mut app = controller.borrow_mut();
            if !app.leaderboard_sources().iter().any(|s| s == &source) {
                return;
            }
            app.leaderboard_source = source.clone();
            let seq = app.next_leaderboard_boards_seq();
            sync_leaderboard_static(&ui, &app);
            let _ = tx.send(WorkerJob::LeaderboardBoards {
                seq,
                source,
                select_mode: "source_first".to_string(),
            });
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        // Mylist Drawer 列表选择：切换当前列表并恢复上次滚动位置。
        ui.on_mylist_list_open(move |id: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let id = id.to_string();
            if !app.list_tabs().iter().any(|info| info.get("id").and_then(Value::as_str) == Some(id.as_str())) {
                return;
            }
            app.mylist_exit_multi();
            app.mylist_search_active = false;
            app.set_mylist_search_keyword("");
            ui.set_mylist_search_active(false);
            ui.set_mylist_search_keyword("".into());
            ui.set_mylist_search_debounce_pending(false);
                    ui.set_mylist_search_focus_pending(false);
            ui.set_mylist_search_results(ModelRc::new(VecModel::from(Vec::<SongRow>::new())));
            ui.set_mylist_drawer_open(false);
            ui.set_mylist_drawer_menu_open(false);
            ui.set_mylist_drawer_menu_index(-1);
            app.mylist_drawer_menu_index = None;
            ui.set_mylist_menu_open(false);
            ui.set_mylist_menu_index(-1);
            app.switch_mylist(&id);
            push_mylist(&ui, &mut app);
            let pos = app.mylist_saved_position();
            ui.set_mylist_content_y(-pos as f32);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_drawer_close(move || {
            let Some(ui) = weak.upgrade() else { return };
            controller.borrow_mut().mylist_drawer_menu_index = None;
            ui.set_mylist_drawer_menu_open(false);
            ui.set_mylist_drawer_menu_index(-1);
            ui.set_mylist_drawer_open(false);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_drawer_open_requested(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let position = app.mylist_list_saved_position();
            app.mylist_drawer_menu_index = None;
            ui.set_mylist_drawer_menu_open(false);
            ui.set_mylist_drawer_menu_index(-1);
            ui.set_mylist_drawer_content_y(-position as f32);
            ui.set_mylist_drawer_open(true);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_drawer_scroll_changed(move |position: f32| {
            if weak.upgrade().is_none() {
                return;
            }
            controller.borrow().save_mylist_list_position(position as f64);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_drawer_item_more(move |index: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let idx = index.max(-1) as usize;
            if idx >= app.list_tabs().len() {
                return;
            }
            let state = app.mylist_list_menu_state(idx);
            app.mylist_drawer_menu_index = Some(idx);
            ui.set_mylist_drawer_menu_index(idx as i32);
            ui.set_mylist_drawer_menu_rename_enabled(state.rename_enabled);
            ui.set_mylist_drawer_menu_sync_enabled(state.sync_enabled);
            ui.set_mylist_drawer_menu_local_file_enabled(state.local_file_enabled);
            ui.set_mylist_drawer_menu_remove_enabled(state.remove_enabled);
            ui.set_mylist_drawer_menu_open(true);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_drawer_menu_dismiss(move || {
            let Some(ui) = weak.upgrade() else { return };
            controller.borrow_mut().mylist_drawer_menu_index = None;
            ui.set_mylist_drawer_menu_open(false);
            ui.set_mylist_drawer_menu_index(-1);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_drawer_menu_new(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let Some(index) = app.mylist_drawer_menu_index.take() else { return };
            ui.set_mylist_drawer_menu_open(false);
            ui.set_mylist_drawer_menu_index(-1);
            app.mylist_name_edit_position = index.saturating_sub(1);
            app.mylist_name_edit_rename = None;
            ui.set_mylist_name_edit_title("新建列表".into());
            ui.set_mylist_name_edit_input("".into());
            ui.set_mylist_name_edit_placeholder("你想起啥名...".into());
            ui.set_mylist_name_edit_open(true);
            ui.set_mylist_name_edit_focus_pending(true);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_drawer_menu_rename(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let Some(index) = app.mylist_drawer_menu_index.take() else { return };
            ui.set_mylist_drawer_menu_open(false);
            ui.set_mylist_drawer_menu_index(-1);
            let Some(info) = app.list_tabs().get(index).cloned() else { return };
            let id = info.get("id").and_then(Value::as_str).unwrap_or("");
            if id.is_empty() || id == "love" {
                return;
            }
            let name = info.get("name").and_then(Value::as_str).unwrap_or("").to_string();
            app.mylist_name_edit_rename = Some(info);
            ui.set_mylist_name_edit_title("重命名列表".into());
            ui.set_mylist_name_edit_input(name.clone().into());
            ui.set_mylist_name_edit_placeholder(name.into());
            ui.set_mylist_name_edit_open(true);
            ui.set_mylist_name_edit_focus_pending(true);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_name_edit_cancel(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.mylist_name_edit_rename = None;
            ui.set_mylist_name_edit_open(false);
            ui.set_mylist_name_edit_input("".into());
            ui.set_mylist_name_edit_focus_pending(false);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_name_edit_confirm(move |input: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let trimmed = input.trim();
            if trimmed.is_empty() {
                return;
            }
            let name = truncate_utf16_100(trimmed);
            if !name.is_empty() {
                if let Some(info) = app.mylist_name_edit_rename.take() {
                    let id = info.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                    ui.set_mylist_name_edit_open(false);
                    ui.set_mylist_name_edit_input("".into());
                    ui.set_mylist_name_edit_focus_pending(false);
                    if !id.is_empty() && app.rename_user_list(&id, &name).is_ok() {
                        push_mylist(&ui, &mut app);
                    }
                    return;
                }
            }
            let position = app.mylist_name_edit_position;
            ui.set_mylist_name_edit_open(false);
            ui.set_mylist_name_edit_input("".into());
            ui.set_mylist_name_edit_focus_pending(false);
            if name.is_empty() {
                return;
            }
            let duplicate = app.list.state.user_list.iter().any(|info| {
                info.get("name").and_then(Value::as_str) == Some(name.as_str())
            });
            if duplicate {
                app.pending_new_list_name = Some(name);
                app.pending_new_list_position = Some(position);
                ui.set_simple_confirm_message(app.i18n_text("list_duplicate_tip").into());
                ui.set_simple_confirm_confirm_text(app.i18n_text("dialog_confirm").into());
                ui.set_simple_confirm_cancel_text(app.i18n_text("dialog_cancel").into());
                ui.set_simple_confirm_open(true);
                return;
            }
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            if app.create_user_list_at(position, &name, now).is_ok() {
                refresh_online_add_items(&ui, &mut app);
                push_mylist(&ui, &mut app);
            } else {
                ui.set_status_text(app.i18n_text("list_edit_action_tip_add_failed").into());
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_drawer_menu_sort(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let Some(index) = app.mylist_drawer_menu_index.take() else { return };
            ui.set_mylist_drawer_menu_open(false);
            ui.set_mylist_drawer_menu_index(-1);
            let Some(info) = app.list_tabs().get(index).cloned() else { return };
            let id = info.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            let name = info.get("name").and_then(Value::as_str).unwrap_or(&id).to_string();
            if id.is_empty() {
                return;
            }
            app.mylist_sort_target_id = Some(id);
            ui.set_mylist_sort_title(name.into());
            ui.set_mylist_sort_open(true);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_sort_cancel(move || {
            let Some(ui) = weak.upgrade() else { return };
            controller.borrow_mut().mylist_sort_target_id = None;
            ui.set_mylist_sort_open(false);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_sort_confirm(move |field_name: SharedString, sort_type: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let field_name = field_name.to_string();
            let sort_type = sort_type.to_string();
            if sort_type.is_empty() || (sort_type != "random" && field_name.is_empty()) {
                return;
            }
            let Some(list_id) = app.mylist_sort_target_id.take() else { return };
            ui.set_mylist_sort_open(false);
            if app.sort_list_songs(&list_id, &field_name, &sort_type).is_err() {
                ui.set_status_text(app.i18n_text("list_edit_action_tip_move_failed").into());
            }
            push_mylist(&ui, &mut app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_drawer_menu_duplicate(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let Some(index) = app.mylist_drawer_menu_index.take() else { return };
            ui.set_mylist_drawer_menu_open(false);
            ui.set_mylist_drawer_menu_index(-1);
            let Some(info) = app.list_tabs().get(index).cloned() else { return };
            let id = info.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            let name = info.get("name").and_then(Value::as_str).unwrap_or(&id).to_string();
            if id.is_empty() {
                return;
            }
            app.open_duplicate_music(&id, &name);
            push_duplicate_music(&ui, &app);
            ui.set_mylist_duplicate_open(true);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_duplicate_close(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.close_duplicate_music();
            ui.set_mylist_duplicate_open(false);
            ui.set_mylist_duplicate_title("".into());
            ui.set_mylist_duplicate_items(ModelRc::new(VecModel::from(Vec::<DuplicateMusicRow>::new())));
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_duplicate_toggle(move |index: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let idx = index.max(-1) as usize;
            if idx >= app.duplicate_items.len() {
                return;
            }
            app.duplicate_toggle(idx);
            push_duplicate_music(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_mylist_duplicate_play(move |index: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let idx = index.max(-1) as usize;
            if idx >= app.duplicate_items.len() {
                return;
            }
            let Some((list_id, list, pos)) = app.duplicate_play_target(idx) else { return };
            let Some(request) = app.prepare_play_from_list(list, pos, Some(&list_id)) else { return };
            ui.set_is_loved(app.is_current_loved());
            apply_playback_started(&ui, &mut app);
            if !dispatch_play(&ui, &mut app, &tx, Some(request)) {
                ui.set_status_text(app.custom_text("c_bg_task_unavailable").into());
            }
            push_mylist_rows(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_duplicate_remove(move |index: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let idx = index.max(-1) as usize;
            if idx >= app.duplicate_items.len() {
                return;
            }
            if !app.duplicate_selected.is_empty() {
                let num = app.duplicate_selected.len();
                let ids = app.duplicate_selected_ids();
                let list_id = app.duplicate_list_id.clone();
                app.pending_mylist_confirm = Some(MylistConfirmAction::DuplicateRemove { list_id, ids });
                ui.set_simple_confirm_message(
                    format!("你真的想要移除所选的 {num} 首歌曲吗？").into(),
                );
                ui.set_simple_confirm_confirm_text(app.i18n_text("list_remove_tip_button").into());
                ui.set_simple_confirm_cancel_text(app.i18n_text("dialog_cancel").into());
                ui.set_simple_confirm_open(true);
                return;
            }
            let list_id = app.duplicate_list_id.clone();
            let removed = app.duplicate_remove_single_local(idx);
            let ids: Vec<String> = removed
                .iter()
                .map(|item| js_string(item.music_info.get("id")))
                .filter(|id| !id.is_empty())
                .collect();
            let result = if ids.is_empty() {
                Ok(())
            } else {
                let AppController { list, data, .. } = &mut *app;
                list.list_music_remove(data, &list_id, &ids)
                    .map(|_| ())
                    .map_err(|err| err.to_string())
            };
            if result.is_err() {
                ui.set_status_text(app.i18n_text("list_edit_action_tip_move_failed").into());
            }
            if result.is_ok() && app.mylist_id == list_id {
                app.refresh_mylist();
            }
            push_duplicate_music(&ui, &app);
            if result.is_ok() && app.mylist_id == list_id {
                push_mylist(&ui, &mut app);
            } else {
                push_mylist_rows(&ui, &app);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_mylist_drawer_menu_scan_local(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.mylist_drawer_menu_index = None;
            ui.set_mylist_drawer_menu_open(false);
            ui.set_mylist_drawer_menu_index(-1);
            request_scan_download_dir(&ui, &mut app, &tx);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_drawer_menu_import(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let Some(index) = app.mylist_drawer_menu_index.take() else { return };
            ui.set_mylist_drawer_menu_open(false);
            ui.set_mylist_drawer_menu_index(-1);
            let filter = vec!["json".to_string(), "lxmc".to_string(), "bin".to_string()];
            begin_choose_path_flow(
                &ui,
                &mut app,
                "选择列表文件",
                false,
                filter,
                ChoosePathPurpose::Import { position: index },
            );
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_drawer_menu_export(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let Some(index) = app.mylist_drawer_menu_index.take() else { return };
            ui.set_mylist_drawer_menu_open(false);
            ui.set_mylist_drawer_menu_index(-1);
            let Some(info) = app.list_tabs().get(index).cloned() else { return };
            let id = info.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            let name = info.get("name").and_then(Value::as_str).unwrap_or(&id).to_string();
            if id.is_empty() {
                return;
            }
            let filter = vec!["json".to_string(), "lxmc".to_string(), "bin".to_string()];
            begin_choose_path_flow(
                &ui,
                &mut app,
                "选择列表文件保存位置",
                true,
                filter,
                ChoosePathPurpose::Export {
                    list_id: id,
                    list_name: name,
                },
            );
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_drawer_menu_local_file(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let Some(index) = app.mylist_drawer_menu_index.take() else { return };
            ui.set_mylist_drawer_menu_open(false);
            ui.set_mylist_drawer_menu_index(-1);
            let Some(info) = app.list_tabs().get(index).cloned() else { return };
            let id = info.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            let name = info.get("name").and_then(Value::as_str).unwrap_or(&id).to_string();
            if id.is_empty() {
                return;
            }
            begin_choose_path_flow(
                &ui,
                &mut app,
                "选择本地歌曲文件夹",
                true,
                Vec::new(),
                ChoosePathPurpose::SelectLocalFile {
                    list_id: id,
                    list_name: name,
                },
            );
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_drawer_menu_sync(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let Some(index) = app.mylist_drawer_menu_index.take() else { return };
            ui.set_mylist_drawer_menu_open(false);
            ui.set_mylist_drawer_menu_index(-1);
            let Some((list_id, list_name, source, source_list_id)) = app.mylist_sync_target(index) else {
                return;
            };
            app.pending_mylist_confirm = Some(MylistConfirmAction::SyncList {
                list_id,
                list_name: list_name.clone(),
                source,
                source_list_id,
            });
            ui.set_simple_confirm_message(
                format!("这将会把「{list_name}」内的歌曲替换成在线列表的歌曲，你确认要更新吗？").into(),
            );
            ui.set_simple_confirm_confirm_text(app.i18n_text("list_remove_tip_button").into());
            ui.set_simple_confirm_cancel_text(app.i18n_text("cancel").into());
            ui.set_simple_confirm_bg_close(true);
            ui.set_simple_confirm_open(true);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_drawer_menu_remove(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let Some(index) = app.mylist_drawer_menu_index.take() else { return };
            ui.set_mylist_drawer_menu_open(false);
            ui.set_mylist_drawer_menu_index(-1);
            let Some(info) = app.list_tabs().get(index).cloned() else { return };
            let id = info.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            if id.is_empty() || id == "love" {
                return;
            }
            let name = info.get("name").and_then(Value::as_str).unwrap_or(&id).to_string();
            app.pending_mylist_confirm = Some(MylistConfirmAction::RemoveList { list_id: id });
            ui.set_simple_confirm_message(format!("你真的想要移除「{name}」吗？").into());
            ui.set_simple_confirm_confirm_text(app.i18n_text("list_remove_tip_button").into());
            ui.set_simple_confirm_cancel_text(app.i18n_text("dialog_cancel").into());
            ui.set_simple_confirm_open(true);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_header_long_pressed(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_mylist_content_y(0.0);
                controller.borrow().save_mylist_position(0.0);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_scroll_changed(move |position: f32| {
            if weak.upgrade().is_none() {
                return;
            }
            let app = controller.borrow();
            app.save_mylist_position(position as f64);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_mylist_row_clicked(move |index: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let idx = index.max(-1) as usize;
            let total = app.mylist_songs.len();
            if idx >= total {
                return;
            }
            if app.mylist_ui.multi_mode {
                app.mylist_select_row(idx, total);
                push_mylist_rows(&ui, &app);
                return;
            }
            let _ = start_mylist_play(&ui, &mut app, &tx, idx);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_row_long_pressed(move |index: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let idx = index.max(-1) as usize;
            if idx >= app.mylist_songs.len() || app.mylist_ui.multi_mode {
                return;
            }
            app.mylist_enter_multi(idx);
            push_mylist_rows(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_row_more(move |index: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let idx = index.max(-1) as usize;
            if idx >= app.mylist_songs.len() {
                return;
            }
            open_mylist_row_menu(&ui, &mut app, idx);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_menu_dismiss(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.mylist_ui.menu_index = None;
            ui.set_mylist_menu_open(false);
            ui.set_mylist_menu_index(-1);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_mylist_menu_play(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let Some(idx) = app.mylist_ui.menu_index else { return };
            app.mylist_ui.menu_index = None;
            ui.set_mylist_menu_open(false);
            ui.set_mylist_menu_index(-1);
            let _ = start_mylist_play(&ui, &mut app, &tx, idx);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_menu_play_later(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let Some(idx) = app.mylist_ui.menu_index else { return };
            let Some(clicked) = app.mylist_songs.get(idx).cloned() else { return };
            app.mylist_ui.menu_index = None;
            ui.set_mylist_menu_open(false);
            ui.set_mylist_menu_index(-1);
            let selected = app.mylist_selected_musics();
            let had_multi = !selected.is_empty();
            let musics = if had_multi { selected } else { vec![clicked] };
            let list_id = app.mylist_id.clone();
            // 原版 addTempPlayList 只入稍后播放队列，不改变当前播放状态。
            let _ = app.add_play_later(&list_id, &musics);
            if had_multi {
                app.mylist_exit_multi();
            }
            push_mylist_rows(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_menu_add(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let Some(idx) = app.mylist_ui.menu_index else { return };
            open_mylist_add_modal(&ui, &mut app, false, idx);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_menu_move(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let Some(idx) = app.mylist_ui.menu_index else { return };
            open_mylist_add_modal(&ui, &mut app, true, idx);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_menu_change_position(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let Some(idx) = app.mylist_ui.menu_index else { return };
            let Some(music) = app.mylist_songs.get(idx).cloned() else { return };
            let selected = app.mylist_selected_musics();
            let title = if !selected.is_empty() {
                format!("将已选的 {} 首歌曲的位置调整到", selected.len())
            } else {
                format!("将「{}」的位置调整到", row_title(&music))
            };
            app.mylist_position_target = Some(idx);
            app.mylist_ui.menu_index = None;
            ui.set_mylist_menu_open(false);
            ui.set_mylist_menu_index(-1);
            ui.set_mylist_position_title(title.into());
            ui.set_mylist_position_input("".into());
            ui.set_mylist_position_open(true);
            ui.set_mylist_position_focus_pending(true);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_mylist_menu_edit_metadata(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let Some(idx) = app.mylist_ui.menu_index.take() else { return };
            ui.set_mylist_menu_open(false);
            ui.set_mylist_menu_index(-1);
            let Some((seq, path)) = app.open_local_metadata_edit(idx) else { return };
            sync_metadata_edit_ui(&ui, &app);
            if tx
                .send(WorkerJob::OpenLocalMetadata {
                    seq,
                    file_path: path,
                    cache_dir: local_media_cache_dir(),
                })
                .is_err()
            {
                app.metadata_edit_open = false;
                sync_metadata_edit_ui(&ui, &app);
                app.status_text = app.i18n_text("list_edit_action_tip_move_failed");
                push_status(&ui, &app);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_mylist_menu_toggle_source(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let Some(idx) = app.mylist_ui.menu_index.take() else { return };
            ui.set_mylist_menu_open(false);
            ui.set_mylist_menu_index(-1);
            let Some((seq, name, singer)) = app.open_toggle_source(idx) else { return };
            if tx
                .send(WorkerJob::ToggleSourceSearch { seq, name, singer })
                .is_err()
            {
                app.toggle_source_open = false;
                sync_toggle_source_ui(&ui, &app);
                return;
            }
            sync_toggle_source_ui(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_menu_share(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let Some(idx) = app.mylist_ui.menu_index else { return };
            app.mylist_ui.menu_index = None;
            ui.set_mylist_menu_open(false);
            ui.set_mylist_menu_index(-1);
            if let Some(music) = app.mylist_songs.get(idx).cloned() {
                share_online_music(&ui, &app, &music);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_menu_source_detail(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let Some(idx) = app.mylist_ui.menu_index else { return };
            app.mylist_ui.menu_index = None;
            ui.set_mylist_menu_open(false);
            ui.set_mylist_menu_index(-1);
            if let Some(music) = app.mylist_songs.get(idx).cloned() {
                let source = music.get("source").and_then(Value::as_str).unwrap_or("");
                if source != "local" {
                    let old = crate::utils::music_info::to_old_music_info(&music);
                    if let Ok(url) = crate::utils::music_sdk::platform::get_music_detail_page_url(source, &old) {
                        if !url.is_empty() {
                            let _ = crate::plugins::permissions::open_url(&url);
                        }
                    }
                }
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_menu_remove_cache(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let Some(idx) = app.mylist_ui.menu_index else { return };
            app.mylist_ui.menu_index = None;
            ui.set_mylist_menu_open(false);
            ui.set_mylist_menu_index(-1);
            if let Some(music) = app.mylist_songs.get(idx).cloned() {
                match app.clear_music_url_cache(&music) {
                    Ok(_) => ui.set_status_text("清理完成".into()),
                    Err(err) => ui.set_status_text(format!("清理失败：{err}").into()),
                }
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_menu_dislike(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let Some(idx) = app.mylist_ui.menu_index else { return };
            let Some(music) = app.mylist_songs.get(idx).cloned() else { return };
            app.mylist_ui.menu_index = None;
            ui.set_mylist_menu_open(false);
            ui.set_mylist_menu_index(-1);
            if app.music_disliked(&music) {
                return;
            }
            let name = row_title(&music);
            let singer = row_artist_raw(&music);
            let message = if singer.is_empty() {
                format!("你真的不喜欢「{name}」吗？")
            } else {
                format!("你真的不喜欢「{singer}」的「{name}」吗？")
            };
            app.pending_mylist_confirm = Some(MylistConfirmAction::Dislike { music });
            ui.set_simple_confirm_message(message.into());
            ui.set_simple_confirm_confirm_text("确定".into());
            ui.set_simple_confirm_cancel_text(app.i18n_text("cancel").into());
            ui.set_simple_confirm_open(true);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_menu_remove(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let Some(idx) = app.mylist_ui.menu_index else { return };
            let Some(music) = app.mylist_songs.get(idx).cloned() else { return };
            app.mylist_ui.menu_index = None;
            ui.set_mylist_menu_open(false);
            ui.set_mylist_menu_index(-1);
            let selected_ids = mylist_selected_ids(&app);
            if !selected_ids.is_empty() {
                let num = selected_ids.len();
                let list_id = app.mylist_id.clone();
                app.pending_mylist_confirm = Some(MylistConfirmAction::Remove {
                    list_id,
                    ids: selected_ids,
                    exit_multi: true,
                });
                ui.set_simple_confirm_message(
                    format!("你真的想要移除所选的 {num} 首歌曲吗？").into(),
                );
                ui.set_simple_confirm_confirm_text(app.i18n_text("list_remove_tip_button").into());
                ui.set_simple_confirm_cancel_text(app.i18n_text("dialog_cancel").into());
                ui.set_simple_confirm_open(true);
            } else {
                let id = js_string(music.get("id"));
                if id.is_empty() {
                    return;
                }
                let list_id = app.mylist_id.clone();
                let removed = {
                    let AppController { list, data, .. } = &mut *app;
                    list.list_music_remove(data, &list_id, &[id]).is_ok()
                };
                if removed {
                    app.refresh_mylist();
                    app.mylist_clear_selection();
                    push_mylist(&ui, &mut app);
                }
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_search_open(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.mylist_search_active = true;
            app.set_mylist_search_keyword("");
            ui.set_mylist_search_active(true);
            ui.set_mylist_search_keyword("".into());
            ui.set_mylist_search_debounce_pending(false);
            ui.set_mylist_search_focus_pending(true);
            ui.set_mylist_search_results(ModelRc::new(VecModel::from(Vec::<SongRow>::new())));
            ui.set_mylist_menu_open(false);
            ui.set_mylist_drawer_open(false);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_search_cancel(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.mylist_search_active = false;
            app.set_mylist_search_keyword("");
            ui.set_mylist_search_active(false);
            ui.set_mylist_search_keyword("".into());
            ui.set_mylist_search_debounce_pending(false);
                    ui.set_mylist_search_focus_pending(false);
            ui.set_mylist_search_results(ModelRc::new(VecModel::from(Vec::<SongRow>::new())));
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_search_run(move |keyword: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.set_mylist_search_keyword(keyword.trim());
            ui.set_mylist_search_results(ModelRc::new(VecModel::from(mylist_row_values(&app, true))));
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_search_result_clicked(move |index: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let idx = index.max(-1) as usize;
            if idx >= app.mylist_songs.len() {
                return;
            }
            app.mylist_search_active = false;
            app.set_mylist_search_keyword("");
            ui.set_mylist_search_active(false);
            ui.set_mylist_search_keyword("".into());
            ui.set_mylist_search_debounce_pending(false);
            ui.set_mylist_search_focus_pending(false);
            ui.set_mylist_search_results(ModelRc::new(VecModel::from(Vec::<SongRow>::new())));
            let offset = (idx as f32 * 54.0 - 160.0).max(0.0);
            ui.set_mylist_content_y(-offset);
            app.save_mylist_position(offset as f64);
            push_mylist_rows(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_multi_mode_changed(move |mode: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.mylist_switch_select_mode(&mode);
            sync_mylist_multi_ui(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_select_all_toggled(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let all = !app.mylist_ui.select_all;
            app.mylist_select_all(all);
            push_mylist_rows(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_multi_cancel(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.mylist_exit_multi();
            push_mylist_rows(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_position_cancel(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.mylist_position_target = None;
            ui.set_mylist_position_open(false);
            ui.set_mylist_position_input("".into());
            ui.set_mylist_position_focus_pending(false);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_mylist_position_confirm(move |input: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let trimmed = input.trim();
            let mut digits = String::new();
            let mut chars = trimmed.chars();
            if let Some(first) = chars.next() {
                if ('1'..='9').contains(&first) {
                    digits.push(first);
                    for ch in chars {
                        if ch.is_ascii_digit() {
                            digits.push(ch);
                        } else {
                            break;
                        }
                    }
                }
            }
            ui.set_mylist_position_input(digits.clone().into());
            if digits.is_empty() {
                return;
            }
            let Some(target) = app.mylist_position_target.take() else { return };
            let position = digits.parse::<usize>().unwrap_or(1).saturating_sub(1);
            ui.set_mylist_position_open(false);
            ui.set_mylist_position_input("".into());
            ui.set_mylist_position_focus_pending(false);
            let selected = app.mylist_selected_musics();
            let had_multi = !selected.is_empty();
            let ids: Vec<String> = if had_multi {
                selected
                    .iter()
                    .map(|m| js_string(m.get("id")))
                    .filter(|id| !id.is_empty())
                    .collect()
            } else {
                app.mylist_songs
                    .get(target)
                    .map(|m| js_string(m.get("id")))
                    .filter(|id| !id.is_empty())
                    .into_iter()
                    .collect()
            };
            if ids.is_empty() {
                return;
            }
            if app.update_mylist_position(position, &ids).is_err() {
                ui.set_status_text(app.i18n_text("list_edit_action_tip_move_failed").into());
            }
            if had_multi {
                app.mylist_exit_multi();
            }
            push_mylist(&ui, &mut app);
        });
    }

    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_permission_prompt_never(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            ui.set_permission_prompt_open(false);
            let kind = app.on_permission_prompt_never_show();
            if kind == Some(PermissionPromptKind::Notification) {
                finish_notification_permission_gate(&ui, &mut app, &tx);
            } else {
                push_status(&ui, &app);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_permission_prompt_disagree(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            ui.set_permission_prompt_open(false);
            let kind = app.on_permission_prompt_disagree();
            if kind == Some(PermissionPromptKind::Notification) {
                finish_notification_permission_gate(&ui, &mut app, &tx);
            } else {
                push_status(&ui, &app);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_permission_prompt_agree(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            ui.set_permission_prompt_open(false);
            match app.on_permission_prompt_agree() {
                Some(PermissionPromptKind::Notification) => {
                    if crate::plugins::permissions::open_notification_permission_activity() {
                        app.permission_awaiting_resume = Some(PermissionPromptKind::Notification);
                        push_status(&ui, &app);
                    } else {
                        app.status_text = app.i18n_text("disagree_tip");
                        finish_notification_permission_gate(&ui, &mut app, &tx);
                    }
                }
                Some(PermissionPromptKind::BatteryOptimization) => {
                    if crate::plugins::permissions::request_ignore_battery_optimization() {
                        app.permission_awaiting_resume =
                            Some(PermissionPromptKind::BatteryOptimization);
                    } else {
                        app.status_text = app.i18n_text("disagree_tip");
                    }
                    push_status(&ui, &app);
                }
                None => {}
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_tip_dialog_close(move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_tip_dialog_open(false);
            ui.set_tip_dialog_title("".into());
            ui.set_tip_dialog_message("".into());
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_permission_check_tick(move || {
            let Some(ui) = weak.upgrade() else { return };
            if !ui.get_permission_wait_active() {
                return;
            }
            let mut app = controller.borrow_mut();
            let Some(resume) = app.pending_storage_resume.clone() else {
                ui.set_permission_wait_active(false);
                return;
            };
            if crate::plugins::permissions::check_storage_permissions() {
                app.pending_storage_resume = None;
                app.permission_wait_ticks = 0;
                ui.set_permission_wait_active(false);
                if resume == "choose_path" {
                    let title = app.choose_path_title.clone();
                    let dir_only = app.choose_path_dir_only;
                    let filter = app.choose_path_filter.clone();
                    let purpose = app.choose_path_purpose.clone();
                    match app.choose_path_open(&title, dir_only, filter, purpose) {
                        Ok(_) => {
                            push_choose_path(&ui, &app);
                            ui.set_choose_path_open(true);
                        }
                        Err(err) => {
                            ui.set_status_text(format!("打开失败：{err}").into());
                        }
                    }
                } else if resume == "scan_download_dir" {
                    start_scan_download_dir(&ui, &mut app, &tx);
                }
                return;
            }
            let legacy_state = crate::plugins::permissions::poll_legacy_storage_permission();
            if resume == "startup" && legacy_state == 4 {
                app.pending_storage_resume = None;
                app.permission_wait_ticks = 0;
                ui.set_permission_wait_active(false);
                app.pending_permission_settings_dialog = true;
                ui.set_simple_confirm_message("请到系统设置中为本应用开启对应权限，开启后返回应用会自动继续。".into());
                ui.set_simple_confirm_confirm_text("去开启".into());
                ui.set_simple_confirm_cancel_text(app.i18n_text("cancel").into());
                ui.set_simple_confirm_bg_close(false);
                ui.set_simple_confirm_open(true);
                return;
            }
            app.permission_wait_ticks = app.permission_wait_ticks.saturating_add(1);
            if app.permission_wait_ticks > 120 {
                app.pending_storage_resume = None;
                app.permission_wait_ticks = 0;
                ui.set_permission_wait_active(false);
                if resume == "startup" {
                    app.status_text = "".into();
                    push_status(&ui, &app);
                } else {
                    ui.set_status_text("你个骗纸，刚刚问你，你都说同意的，最后又拒绝，哼 🥺".into());
                }
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_choose_path_dismiss(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.choose_path_purpose = None;
            app.choose_path_parent_stack.clear();
            ui.set_choose_path_open(false);
            ui.set_choose_path_storage_open(false);
            ui.set_choose_path_new_folder_open(false);
            ui.set_choose_path_new_folder_focus_pending(false);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_choose_path_refresh(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            match app.choose_path_refresh() {
                Ok(_) => push_choose_path(&ui, &app),
                Err(err) => {
                    ui.set_status_text(format!("读取目录失败：{err}").into());
                    push_status(&ui, &app);
                }
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_choose_path_go_up(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            match app.choose_path_go_up() {
                Ok(_) => push_choose_path(&ui, &app),
                Err("choose_path_permission_denied") => {
                    ui.set_status_text("没有访问权限".into());
                    push_status(&ui, &app);
                }
                Err(_) => {
                    ui.set_status_text("读取目录失败".into());
                    push_status(&ui, &app);
                }
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_choose_path_item_clicked(move |index: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let idx = index.max(-1) as usize;
            let Some(item) = app.choose_path_items.get(idx).cloned() else { return };
            if item.is_dir {
                match app.choose_path_enter(&item.path) {
                    Ok(_) => push_choose_path(&ui, &app),
                    Err(err) => {
                        ui.set_status_text(format!("读取目录失败：{err}").into());
                        push_status(&ui, &app);
                    }
                }
            } else if !app.choose_path_dir_only && !item.disabled {
                ui.set_choose_path_open(false);
                ui.set_choose_path_storage_open(false);
                ui.set_choose_path_new_folder_open(false);
                app.choose_path_parent_stack.clear();
                dispatch_choose_path_result(&ui, &mut app, &tx, &item.path);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_choose_path_confirm(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            if !app.choose_path_dir_only {
                return;
            }
            let path = app.choose_path_cwd.clone();
            if path.is_empty() {
                return;
            }
            ui.set_choose_path_open(false);
            app.choose_path_parent_stack.clear();
            dispatch_choose_path_result(&ui, &mut app, &tx, &path);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_choose_path_storage_open_requested(move || {
            let Some(ui) = weak.upgrade() else { return };
            let app = controller.borrow();
            let saved = app.data.get_open_storage_path().unwrap_or_default();
            ui.set_choose_path_storage_input(saved.into());
            push_choose_path(&ui, &app);
            ui.set_choose_path_storage_open(true);
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_choose_path_storage_dismiss(move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_choose_path_storage_open(false);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_choose_path_storage_confirm(move |input: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let text = input.trim().to_string();
            if text.is_empty() {
                ui.set_choose_path_storage_open(false);
                return;
            }
            match app.choose_path_open_storage_input(&text) {
                Ok(_) => {
                    ui.set_choose_path_storage_open(false);
                    push_choose_path(&ui, &app);
                }
                Err(err) if err == "open_storage_error_tip" => {
                    ui.set_status_text("输入的路径不合法".into());
                    push_status(&ui, &app);
                }
                Err(err) if err == "choose_path_permission_denied" => {
                    ui.set_status_text("没有访问权限".into());
                    push_status(&ui, &app);
                }
                Err(err) => {
                    ui.set_status_text(format!("打开失败：{err}").into());
                    push_status(&ui, &app);
                }
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_choose_path_new_folder_requested(move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_choose_path_new_folder_input("".into());
            ui.set_choose_path_new_folder_open(true);
            ui.set_choose_path_new_folder_focus_pending(true);
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_choose_path_new_folder_cancel(move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_choose_path_new_folder_open(false);
            ui.set_choose_path_new_folder_input("".into());
            ui.set_choose_path_new_folder_focus_pending(false);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_choose_path_new_folder_confirm(move |input: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let text = input.trim().to_string();
            if text.is_empty() {
                return;
            }
            match app.choose_path_new_folder(&text) {
                Ok(_) => {
                    ui.set_choose_path_new_folder_open(false);
                    ui.set_choose_path_new_folder_input("".into());
                    ui.set_choose_path_new_folder_focus_pending(false);
                    push_choose_path(&ui, &app);
                }
                Err(err) if err == "create_new_folder_error_tip" => {
                    ui.set_status_text("输入的名称不合法".into());
                    push_status(&ui, &app);
                }
                Err(err) => {
                    ui.set_status_text(err.into());
                    push_status(&ui, &app);
                }
            }
        });
    }

    // ===== 导航 =====
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_metadata_edit_cancel(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            if app.metadata_edit_processing {
                return;
            }
            app.metadata_edit_open = false;
            app.metadata_edit_matching_pic = false;
            app.metadata_edit_matching_lyric = false;
            app.metadata_edit_seq = app.metadata_edit_seq.wrapping_add(1);
            sync_metadata_edit_ui(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_metadata_edit_confirm(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            if !app.metadata_edit_open || app.metadata_edit_processing {
                return;
            }
            let payload = match app.metadata_build_save_payload() {
                Ok(p) => p,
                Err(_) => {
                    app.status_text = "歌曲名不能为空".to_string();
                    push_status(&ui, &app);
                    return;
                }
            };
            app.metadata_edit_processing = true;
            sync_metadata_edit_ui(&ui, &app);
            if tx
                .send(WorkerJob::SaveLocalMetadata {
                    seq: app.metadata_edit_seq,
                    file_path: app.metadata_edit_file_path.clone(),
                    payload,
                })
                .is_err()
            {
                app.metadata_edit_processing = false;
                app.status_text = "保存失败，详情可查看错误日志".to_string();
                sync_metadata_edit_ui(&ui, &app);
                push_status(&ui, &app);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_metadata_edit_name_changed(move |text: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.metadata_update_field("name", &text);
            ui.set_metadata_edit_name(app.metadata_edit_form.name.clone().into());
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_metadata_edit_singer_changed(move |text: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.metadata_update_field("singer", &text);
            ui.set_metadata_edit_singer(app.metadata_edit_form.singer.clone().into());
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_metadata_edit_album_changed(move |text: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.metadata_update_field("albumName", &text);
            ui.set_metadata_edit_album(app.metadata_edit_form.album_name.clone().into());
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_metadata_edit_lyric_changed(move |text: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.metadata_update_field("lyric", &text);
            ui.set_metadata_edit_lyric(app.metadata_edit_form.lyric.clone().into());
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_metadata_edit_parse_name_singer(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.metadata_parse_file_name(false);
            sync_metadata_edit_ui(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_metadata_edit_parse_singer_name(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.metadata_parse_file_name(true);
            sync_metadata_edit_ui(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_metadata_edit_remove_pic(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.metadata_update_field("pic", "");
            sync_metadata_edit_ui(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_metadata_edit_match_pic(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let Some((seq, music_info)) = app.metadata_match_pic_start() else { return };
            if tx
                .send(WorkerJob::MatchLocalMetadataPic {
                    seq,
                    music_info,
                    cache_dir: local_media_cache_dir(),
                })
                .is_err()
            {
                app.metadata_edit_matching_pic = false;
                app.status_text = "在线匹配封面失败".to_string();
                push_status(&ui, &app);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_metadata_edit_select_pic(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            begin_choose_path_flow(
                &ui,
                &mut app,
                "选择歌曲专辑封面图片",
                false,
                vec!["jpg".to_string(), "jpeg".to_string(), "png".to_string()],
                ChoosePathPurpose::SelectMetadataPic,
            );
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_metadata_edit_remove_lyric(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.metadata_update_field("lyric", "");
            sync_metadata_edit_ui(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_metadata_edit_match_lyric(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let Some((seq, music_info)) = app.metadata_match_lyric_start() else { return };
            let show_translation = app.setting.get("player.isShowLyricTranslation").map(js_truthy).unwrap_or(false);
            let show_roma = app.setting.get("player.isShowLyricRoma").map(js_truthy).unwrap_or(false);
            if tx
                .send(WorkerJob::MatchLocalMetadataLyric {
                    seq,
                    music_info,
                    show_translation,
                    show_roma,
                })
                .is_err()
            {
                app.metadata_edit_matching_lyric = false;
                app.status_text = "在线歌词匹配失败".to_string();
                push_status(&ui, &app);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_toggle_source_dismiss(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.toggle_source_open = false;
            app.toggle_source_seq = app.toggle_source_seq.wrapping_add(1);
            app.toggle_source_duplicate_pending = false;
            sync_toggle_source_ui(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_toggle_source_tab(move |source: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            if app.toggle_source_sources.iter().any(|s| s == source.as_str()) {
                app.toggle_source_active = source.to_string();
                sync_toggle_source_ui(&ui, &app);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_toggle_source_play(move |index: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let idx = index.max(-1) as usize;
            let was_playing = ui.get_is_playing();
            if app.toggle_source_select_play(idx).is_some() {
                sync_toggle_source_ui(&ui, &app);
                if was_playing {
                    let request = app.next_or_prev(1, true);
                    apply_playback_started(&ui, &mut app);
                    if !dispatch_play(&ui, &mut app, &tx, request) {
                        push_status(&ui, &app);
                    }
                }
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_toggle_source_detail(move |index: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let app = controller.borrow();
            let idx = index.max(-1) as usize;
            if let Some(music) = app.toggle_source_songs().get(idx).cloned() {
                let source = music.get("source").and_then(Value::as_str).unwrap_or("");
                let old = crate::utils::music_info::to_old_music_info(&music);
                if let Ok(url) = crate::utils::music_sdk::platform::get_music_detail_page_url(source, &old) {
                    if !url.is_empty() {
                        let _ = crate::plugins::permissions::open_url(&url);
                    }
                }
            }
            let _ = ui;
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_toggle_source_confirm(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            if !app.toggle_source_confirm_enabled() {
                return;
            }
            let duplicate_confirmed = app.toggle_source_duplicate_pending;
            match app.confirm_toggle_source(duplicate_confirmed) {
                crate::app_controller::ToggleSourceOutcome::Done => {
                    sync_toggle_source_ui(&ui, &app);
                    push_mylist(&ui, &mut app);
                }
                crate::app_controller::ToggleSourceOutcome::NeedDuplicateConfirm => {
                    app.pending_mylist_confirm = Some(crate::app_controller::MylistConfirmAction::ToggleSourceDuplicate);
                    ui.set_simple_confirm_message("列表中已存在相同的歌曲，是否将其移除并继续？".into());
                    ui.set_simple_confirm_confirm_text("确认".into());
                    ui.set_simple_confirm_cancel_text(app.i18n_text("cancel").into());
                    ui.set_simple_confirm_bg_close(true);
                    ui.set_simple_confirm_open(true);
                }
                crate::app_controller::ToggleSourceOutcome::NeedPlay { list_id, music_id } => {
                    sync_toggle_source_ui(&ui, &app);
                    push_mylist(&ui, &mut app);
                    let songs = {
                        let AppController { list, data, .. } = &mut *app;
                        list.get_list_musics(data, &list_id)
                    };
                    if let Some(pos) = songs.iter().position(|m| js_string(m.get("id")) == music_id) {
                        let request = app.prepare_play_from_list(songs, pos, Some(&list_id));
                        apply_playback_started(&ui, &mut app);
                        if !dispatch_play(&ui, &mut app, &tx, request) {
                            push_status(&ui, &app);
                        }
                    }
                }
                crate::app_controller::ToggleSourceOutcome::Error(_) => {
                    app.status_text = app.i18n_text("toggle_source_failed");
                    sync_toggle_source_ui(&ui, &app);
                    push_status(&ui, &app);
                }
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_toggle_source_reload(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            if !app.toggle_source_open {
                return;
            }
            let name = js_string(app.toggle_source_original.get("name"));
            let singer = js_string(app.toggle_source_original.get("singer"));
            app.toggle_source_loading = true;
            app.toggle_source_error = false;
            app.toggle_source_sources.clear();
            app.toggle_source_lists.clear();
            app.toggle_source_selected = None;
            app.toggle_source_seq = app.toggle_source_seq.wrapping_add(1);
            let seq = app.toggle_source_seq;
            let _ = tx.send(WorkerJob::ToggleSourceSearch { seq, name, singer });
            sync_toggle_source_ui(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_nav_changed(move |tab: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            match tab {
                0 => {
                    sync_search_static(&ui, &app);
                    if app.search_query.is_empty() && app.search_hot_search_enabled() {
                        let _ = tx.send(WorkerJob::HotSearch {
                            source: app.search_source.clone(),
                        });
                    }
                }
                1 => {
                    sync_songlist_static(&ui, &app);
                    if app.songlist_status == "idle" && app.songlist_list.is_empty() {
                        load_songlist_page(&ui, &mut app, &tx, 1, true);
                    }
                }
                2 => {
                    if app.leaderboard_boards.is_empty()
                        && app.leaderboard_detail_status != "loading"
                    {
                        init_leaderboard(&ui, &mut app, &tx);
                    } else {
                        sync_leaderboard_static(&ui, &app);
                    }
                }
                3 => {
                    app.mylist_search_active = false;
                    app.set_mylist_search_keyword("");
                    ui.set_mylist_search_active(false);
                    ui.set_mylist_search_keyword("".into());
                    ui.set_mylist_search_debounce_pending(false);
                    ui.set_mylist_search_focus_pending(false);
                    ui.set_mylist_search_results(ModelRc::new(VecModel::from(Vec::<SongRow>::new())));
                    ui.set_mylist_drawer_open(false);
                    ui.set_mylist_drawer_menu_open(false);
                    ui.set_mylist_drawer_menu_index(-1);
                    app.mylist_drawer_menu_index = None;
                    ui.set_mylist_menu_open(false);
                    ui.set_mylist_menu_index(-1);
                    ui.set_mylist_position_open(false);
                    push_mylist(&ui, &mut app);
                    ui.set_mylist_content_y(-app.mylist_saved_position() as f32);
                }
                4 => {
                    ui.set_download_songs(make_download_rows(&app));
                }
                5 => {
                    push_settings_main(&ui, &app);
                    ui.set_setting_detail_open(false);
                    if app.begin_official_version_check() {
                        let _ = tx.send(WorkerJob::CheckOfficialVersion {
                            show_modal_if_new: false,
                        });
                    }
                }
                6 => {
                    let _ = app.refresh_health_snapshot();
                    let report = app.refresh_health_report();
                    ui.set_health_text(report.into());
                    push_health_ui(&ui, &app);
                }
                7 => {
                    app.refresh_runtime();
                    push_sources(&ui, &app);
                }
                _ => {}
            }
        });
    }

    // ===== 播放控制 =====
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_play_pause(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            toggle_play_action(&ui, &mut app, &tx);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_next_track(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            request_track_action(
                &ui,
                &mut app,
                &tx,
                crate::app_controller::PendingTrackAction::Next { manual: true },
            );
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_prev_track(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            request_track_action(
                &ui,
                &mut app,
                &tx,
                crate::app_controller::PendingTrackAction::Prev { manual: true },
            );
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_seek(move |fraction: f32| {
            if weak.upgrade().is_none() {
                return;
            }
            let text = plugins::android_player::get_state_json();
            if let Ok(state) = serde_json::from_str::<Value>(&text) {
                let duration = state.get("duration").and_then(Value::as_f64).unwrap_or(0.0);
                if duration > 0.0 {
                    plugins::android_player::seek_to((duration * (fraction.clamp(0.0, 1.0) as f64)) as i64);
                }
            }
        });
    }
    {
        let state = lyric_playline_state.clone();
        ui.on_lyric_row_metrics(move |idx: i32, y: f32, h: f32| {
            if idx >= 0 && y.is_finite() && h.is_finite() {
                state.borrow_mut().set_row_metrics(idx as usize, y, h);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let state = lyric_playline_state.clone();
        ui.on_lyric_user_scrolled(move |content_y: f32, viewport_h: f32| {
            let Some(ui) = weak.upgrade() else { return };
            let times: Vec<f64> = {
                let app = controller.borrow();
                app.lyric_lines.iter().map(|line| line.time_ms).collect()
            };
            let progress_enabled = ui.get_ps_lyric_progress();
            let now_ms = chrono::Utc::now().timestamp_millis();
            let mut st = state.borrow_mut();
            st.on_user_scroll(now_ms, content_y, viewport_h, &times, progress_enabled);
            ui.set_lyric_playline_visible(st.visible);
            ui.set_lyric_playline_time(
                crate::core::player::lyric_playline::format_play_line_time(
                    st.target_ms as f64 / 1000.0,
                )
                .into(),
            );
            ui.set_lyric_scroll_paused(st.is_scroll_paused());
        });
    }
    {
        let weak = ui.as_weak();
        let state = lyric_playline_state.clone();
        ui.on_lyric_playline_clicked(move || {
            let Some(ui) = weak.upgrade() else { return };
            let target_ms = state.borrow_mut().on_playline_click();
            ui.set_lyric_playline_visible(false);
            plugins::android_player::seek_to(target_ms);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_toggle_love(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.toggle_love_current();
            ui.set_is_loved(app.is_current_loved());
            push_status(&ui, &app);
            if app.mylist_id == "love" {
                let songs = app.refresh_mylist();
                ui.set_mylist_songs(make_song_rows(&songs));
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_open_desktop_lyric(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let enabled = app
                .setting_value("desktopLyric.enable")
                .as_bool()
                .unwrap_or(false);
            if enabled {
                app.set_desktop_lyric_enabled(false);
                app.status_text = "已关闭桌面歌词".into();
            } else if app.set_desktop_lyric_enabled(true) {
                app.status_text = "已开启桌面歌词".into();
            } else {
                show_overlay_permission_dialog(&ui, &mut app);
            }
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_cycle_play_mode(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let mode = app.cycle_play_mode();
            ui.set_play_mode_text(play_mode_label(&app, &mode).into());
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_open_player_detail(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_detail_page(0);
                ui.set_player_detail_open(true);
                sync_player_keep_screen(&ui);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_player_detail_add_list(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let Some(title) = app.begin_play_detail_add_list() else {
                app.status_text = "当前没有正在播放的歌曲".into();
                push_status(&ui, &app);
                return;
            };
            refresh_online_add_items(&ui, &app);
            ui.set_leaderboard_add_title(title.into());
            ui.set_leaderboard_add_new_editing(false);
            ui.set_leaderboard_add_focus_pending(false);
            ui.set_leaderboard_add_new_name("".into());
            ui.set_leaderboard_add_modal_open(true);
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_hide_player_detail(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_player_detail_open(false);
                sync_player_keep_screen(&ui);
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_player_detail_page_changed(move |_page: i32| {
            if let Some(ui) = weak.upgrade() {
                sync_player_keep_screen(&ui);
            }
        });
    }

    // ===== 设置（按原版 Setting 控件回调）=====
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let current_setting_category = current_setting_category.clone();
        ui.on_open_setting_category(move |index: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let app = controller.borrow();
            let cats = setting_categories(&app);
            let Some((id, title, _)) = cats.get(index.max(0) as usize) else { return };
            *current_setting_category.borrow_mut() = id.clone();
            ui.set_setting_detail_title(title.clone().into());
            refresh_setting_detail(&ui, &app, id);
            ui.set_setting_detail_open(true);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let job_tx = job_tx.clone();
        ui.on_setting_open_version(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            if app.version_new.is_none() && !app.version_checking && app.version_status == "checking" {
                if app.begin_version_check() {
                    let _ = job_tx.send(WorkerJob::CheckVersion);
                }
            }
            open_update_modal(&ui, &app);
            push_status(&ui, &app);
        });
    }
    // 兼容旧回调：新模板不再用它做循环切换，保留空实现避免清理遗漏时误行为。
    {
        let weak = ui.as_weak();
        ui.on_toggle_setting_row(move |_index: i32| {
            let _ = weak.upgrade();
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let current_setting_category = current_setting_category.clone();
        let job_tx = job_tx.clone();
        ui.on_commit_setting_bool(move |key: SharedString, value: bool| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let _ = app.commit_setting_bool(&key, value);
            apply_theme(&ui, &app);
            ui.set_home_page_scroll(setting_bool_val(&app, "common.homePageScroll", true));
            if key == "download.autoStartOnLaunch" {
                dispatch_waiting_downloads(&ui, &mut app, &job_tx);
            }
            if key.starts_with("player.isShowLyric") {
                push_lyric_ui(&ui, &app);
            }
            let cat = current_setting_category.borrow().clone();
            refresh_setting_detail(&ui, &app, &cat);
            sync_list_display_settings(&ui, &app);
            push_status(&ui, &app);
            if app.pending_overlay_permission_prompt {
                show_overlay_permission_dialog(&ui, &mut app);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let current_setting_category = current_setting_category.clone();
        ui.on_commit_setting_option(move |key: SharedString, option: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let _ = app.commit_setting_option(&key, &option);
            apply_theme(&ui, &app);
            if key == "common.langId" {
                apply_ui_language(&ui, &app);
                push_settings_main(&ui, &app);
            }
            if key.starts_with("playDetail.") {
                push_player_settings(&ui, &app);
                push_lyric_ui(&ui, &app);
            }
            let cat = current_setting_category.borrow().clone();
            refresh_setting_detail(&ui, &app, &cat);
            sync_list_display_settings(&ui, &app);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let current_setting_category = current_setting_category.clone();
        ui.on_commit_setting_input(move |key: SharedString, value: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let _ = app.commit_setting_input(&key, &value);
            let cat = current_setting_category.borrow().clone();
            refresh_setting_detail(&ui, &app, &cat);
            sync_list_display_settings(&ui, &app);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let current_setting_category = current_setting_category.clone();
        let job_tx = job_tx.clone();
        ui.on_commit_setting_number(move |key: SharedString, value: f32| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let _ = app.commit_setting_number(&key, value as f64);
            apply_theme(&ui, &app);
            if key == "download.maxTask" {
                dispatch_waiting_downloads(&ui, &mut app, &job_tx);
            }
            if key.starts_with("playDetail.") {
                push_player_settings(&ui, &app);
                push_lyric_ui(&ui, &app);
            }
            let cat = current_setting_category.borrow().clone();
            refresh_setting_detail(&ui, &app, &cat);
            sync_list_display_settings(&ui, &app);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let current_setting_category = current_setting_category.clone();
        let job_tx = job_tx.clone();
        ui.on_trigger_setting_action(move |action: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            if crate::app_controller::AppController::cache_action_needs_confirm(action.as_str()) {
                app.pending_cache_action = Some(action.to_string());
                ui.set_simple_confirm_message(app.i18n_text("confirm_tip").into());
                ui.set_simple_confirm_confirm_text(app.i18n_text("list_remove_tip_button").into());
                ui.set_simple_confirm_cancel_text(app.i18n_text("cancel").into());
                ui.set_simple_confirm_bg_close(true);
                ui.set_simple_confirm_open(true);
                return;
            }
            app.perform_setting_action(&action);
            if action.as_str() == "about_update" {
                app.status_text = app.custom_text("c_checking_update");
                if app.begin_version_check() {
                    let _ = job_tx.send(WorkerJob::CheckVersion);
                }
            }
            if action.as_str() == "about_license" {
                ui.set_license_input("".into());
                app.license_camera_denied = false;
                app.license_error.clear();
            app.license_message.clear();
                push_license(&ui, &app);
                ui.set_license_modal_open(true);
            }
            apply_theme(&ui, &app);
            let cat = current_setting_category.borrow().clone();
            refresh_setting_detail(&ui, &app, &cat);
            sync_list_display_settings(&ui, &app);
            let log_open = app.log_modal_open;
            if log_open {
                ui.set_log_modal_title(app.log_modal_title.clone().into());
                ui.set_log_modal_text(app.log_text.clone().into());
                ui.set_log_modal_has_text(app.log_modal_has_text);
            }
            ui.set_log_modal_open(log_open);
            push_download(&ui, &app);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_close_setting_detail(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_setting_detail_open(false);
            }
        });
    }

    // ===== 音源管理/健康/下载 =====
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_switch_source(move |index: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let _ = app.switch_source(index.max(0) as usize);
            push_sources(&ui, &app);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_reload_source_list(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.refresh_runtime();
            app.load_health_lines();
            push_sources(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_download_current(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let Some(music) = app.current_music.clone() else {
                app.status_text = app.custom_text("c_play_before_download");
                push_status(&ui, &app);
                return;
            };
            let quality = app
                .setting_value("player.playQuality")
                .as_str()
                .unwrap_or("320k")
                .to_string();
            if dispatch_download_attempt(&ui, &mut app, &tx, music, quality) {
                app.status_text = app.custom_text("c_downloading_now");
            }
            push_download(&ui, &app);
            push_status(&ui, &app);
        });
    }

    // ===== 第一步页面交互：下载任务、日志弹窗、音源管理、授权、播放列表 =====
    {
        let weak = ui.as_weak();
        ui.on_download_settings_toggle(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_download_settings_open(!ui.get_download_settings_open());
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let job_tx = job_tx.clone();
        ui.on_download_task_action(move |id: SharedString, action: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            match action.as_str() {
                "play" => match app.download_task_for_play(&id) {
                    Ok(task) => {
                        let request = app.prepare_play_from_list(
                            vec![task],
                            0,
                            Some(crate::config::constant::LIST_IDS_DOWNLOAD),
                        );
                        apply_playback_started(&ui, &mut app);
                        if !dispatch_play(&ui, &mut app, &job_tx, request) {
                            app.status_text = app.custom_text("c_bg_task_unavailable");
                        }
                    }
                    Err(msg) => app.status_text = msg,
                },
                "pause" => {
                    let ok = app.download_pause_task(&id);
                    app.status_text = if ok { app.custom_text("c_download_paused") } else { app.custom_text("c_download_task_pause_unsupported") };
                }
                "resume" => {
                    if let Some((_id, music, quality)) = app.download_prepare_resume(&id, false) {
                        send_download_job(&ui, &mut app, &job_tx, music, quality);
                    } else {
                        app.status_text = app.custom_text("c_download_task_resume_unsupported");
                    }
                }
                "retry" => {
                    if let Some((_id, music, quality)) = app.download_prepare_resume(&id, true) {
                        app.status_text = app.i18n_text("toast_retrying_download");
                        send_download_job(&ui, &mut app, &job_tx, music, quality);
                    } else {
                        app.status_text = app.custom_text("c_download_task_retry_unsupported");
                    }
                }
                "remove" => {
                    let ok = app.download_remove_task(&id);
                    app.status_text = if ok { app.custom_text("c_download_task_deleted") } else { app.custom_text("c_download_task_not_found") };
                }
                "open" => {
                    match app.download_completed_file_for_action(&id) {
                        Ok((path, _)) => {
                            app.status_text = if plugins::permissions::open_file(&path) {
                                app.custom_text("c_open_file_success")
                            } else {
                                app.i18n_text("toast_cannot_open_file")
                            };
                        }
                        Err(msg) => app.status_text = msg,
                    }
                }
                "share" => {
                    match app.download_completed_file_for_action(&id) {
                        Ok((path, name)) => {
                            let ok = plugins::permissions::share_file(&path, &app.i18n_text("dl_share_title"), &name);
                            app.status_text = if ok { app.custom_text("c_share_file_success") } else { app.i18n_text("toast_share_failed") };
                        }
                        Err(msg) => app.status_text = msg,
                    }
                }
                _ => {}
            }
            push_download(&ui, &app);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_download_move(move |id: SharedString, direction: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.download_move_task(&id, direction.as_str());
            push_download(&ui, &app);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_download_pause_all(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.download_pause_all();
            push_download(&ui, &app);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let job_tx = job_tx.clone();
        ui.on_download_resume_all(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let tasks = app.download_prepare_resume_all();
            if tasks.is_empty() {
                app.status_text = app.custom_text("c_no_paused_task");
            } else {
                for (_id, music, quality) in tasks {
                    send_download_job(&ui, &mut app, &job_tx, music, quality);
                }
            }
            push_download(&ui, &app);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_download_clear_completed(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.download_clear_completed();
            push_download(&ui, &app);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_download_dir_pick(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let select_download_dir = app.custom_text("c_select_download_dir");
            if let Err(err) = app.choose_path_open(
                &select_download_dir,
                true,
                Vec::new(),
                Some(ChoosePathPurpose::DownloadDir),
            ) {
                app.status_text = err;
                push_status(&ui, &app);
                return;
            }
            push_choose_path(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_download_dir_reset(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            if let Err(err) = app.download_apply_dir("") {
                app.status_text = err;
            }
            push_download(&ui, &app);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_health_refresh(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let _ = app.refresh_health_snapshot();
            let text = app.refresh_health_report();
            ui.set_health_text(text.into());
            push_health_ui(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_health_refresh_snapshot(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let _ = app.refresh_health_snapshot();
            let text = app.refresh_health_report();
            ui.set_health_text(text.into());
            push_health_ui(&ui, &app);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_health_toggle_expanded(move |id: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.toggle_health_expanded(&id);
            push_health_ui(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_health_diag_toggle(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.toggle_health_diag();
            push_health_ui(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_health_toggle_source(move |id: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            match app.toggle_health_source(&id) {
                Ok(msg) => app.status_text = msg,
                Err(err) => app.status_text = tr_with(&app, "c_toggle_failed_detail", &[("error", &err)]),
            }
            push_health_ui(&ui, &app);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_health_probe_source(move |id: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            match app.probe_health_source(&id, false) {
                Ok(info) => {
                    app.pending_health_probe_id = Some(id.to_string());
                    app.pending_health_probe_outcome = info.clone();
                    ui.set_simple_confirm_message(
                        tr_with(&app, "health_probe_apply_tip", &[("outcome", &info)]).into(),
                    );
                    ui.set_simple_confirm_confirm_text(app.i18n_text("health_probe_apply_button").into());
                    ui.set_simple_confirm_cancel_text(app.i18n_text("cancel").into());
                    ui.set_simple_confirm_bg_close(false);
                    ui.set_simple_confirm_open(true);
                }
                Err(err) => app.status_text = tr_with(&app, "c_health_probe_failed_detail", &[("error", &err)]),
            }
            push_health_ui(&ui, &app);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_health_probe_all(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.pending_health_probe_all = true;
            ui.set_simple_confirm_message(app.i18n_text("health_probe_all_apply_tip").into());
            ui.set_simple_confirm_confirm_text(app.i18n_text("health_probe").into());
            ui.set_simple_confirm_cancel_text(app.i18n_text("cancel").into());
            ui.set_simple_confirm_bg_close(false);
            ui.set_simple_confirm_open(true);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_health_force_quality(move |id: SharedString, qualities: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let quality = qualities.to_lowercase();
            if quality.is_empty() {
                return;
            }
            let mut app = controller.borrow_mut();
            match app.force_health_quality_probe(&id, &quality) {
                Ok(info) => app.status_text = info,
                Err(err) => app.status_text = err,
            }
            push_health_ui(&ui, &app);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_health_config_open(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            if let Err(err) = app.open_health_config() {
                app.status_text = err;
            }
            push_health_ui(&ui, &app);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_health_config_close(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.health_config_open = false;
            push_health_ui(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_health_config_num_edit(move |key: SharedString, value: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.health_config_set_input(&key, &value);
            push_health_ui(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_health_config_preset(move |key: SharedString, value: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.health_config_set_preset(&key, &value);
            push_health_ui(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_health_config_restore(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.health_config_restore_defaults();
            push_health_ui(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_health_config_bool_toggle(move |key: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.health_config_toggle_bool(&key);
            push_health_ui(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_health_config_secret_edit(move |key: SharedString, value: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.health_config_set_secret(&key, &value);
            push_health_ui(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_health_config_secret_clear(move |key: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.health_config_clear_secret(&key);
            push_health_ui(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_health_config_save(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.save_health_config();
            let info = app.health_probe_info.clone();
            ui.set_status_text(info.into());
            push_health_ui(&ui, &app);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_health_copy_report(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let report = if app.health_report_json.is_empty() {
                let _ = app.refresh_health_report();
                app.health_report_json.clone()
            } else {
                app.health_report_json.clone()
            };
            let ok = crate::plugins::permissions::copy_text(&report);
            app.status_text = if ok { "诊断报告已复制".into() } else { "复制失败".into() };
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_health_export_diagnostics(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            match app.export_health_diagnostics() {
                Ok(path) => app.status_text = format!("诊断包已导出：{path}"),
                Err(err) => app.status_text = err,
            }
            ui.set_health_digest_status(app.health_digest_status.clone().into());
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_health_digest_save(move |token| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.save_health_digest_token(token.as_str());
            ui.set_health_digest_token(app.health_digest_token.clone().into());
            ui.set_health_digest_status(app.health_digest_status.clone().into());
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_health_digest_clear(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.save_health_digest_token("");
            ui.set_health_digest_token(app.health_digest_token.clone().into());
            ui.set_health_digest_status(app.health_digest_status.clone().into());
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_health_digest_upload(move || {
            let Some(ui) = weak.upgrade() else { return };
            let prepared = {
                let mut app = controller.borrow_mut();
                let r = app.prepare_health_digest_upload();
                ui.set_health_digest_status(app.health_digest_status.clone().into());
                r
            };
            match prepared {
                Ok((token, digest)) => {
                    let _ = tx.send(WorkerJob::UploadHealthDigest {
                        url: "https://api.github.com/repos/luanmuc/lx-telemetry/issues".to_string(),
                        token,
                        digest,
                    });
                }
                Err(err) => {
                    let mut app = controller.borrow_mut();
                    app.health_digest_status = err;
                    ui.set_health_digest_status(app.health_digest_status.clone().into());
                    push_status(&ui, &app);
                }
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_update_modal_close(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_update_modal_open(false);
            }
            let _ = controller;
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_update_modal_ignore(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.toggle_version_ignore();
            refresh_update_modal(&ui, &app);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let job_tx = job_tx.clone();
        ui.on_update_modal_confirm(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let (_, action) = app.version_modal_view();
            match action {
                crate::core::version::VersionConfirmAction::Recheck => {
                    if app.begin_version_check() {
                        app.status_text = app.custom_text("c_checking_update");
                        let _ = job_tx.send(WorkerJob::CheckVersion);
                    }
                    refresh_update_modal(&ui, &app);
                    push_status(&ui, &app);
                }
                crate::core::version::VersionConfirmAction::Download => {
                    if app.begin_update_download() {
                        if let Some((version, urls, save_paths)) = app.update_download_plan() {
                            app.status_text = app.custom_text("c_downloading_update");
                            let _ = job_tx.send(WorkerJob::DownloadUpdate {
                                version,
                                urls,
                                save_paths,
                            });
                        } else {
                            app.version_status = "error".to_string();
                        }
                    }
                    refresh_update_modal(&ui, &app);
                    push_status(&ui, &app);
                }
                crate::core::version::VersionConfirmAction::Install => {
                    try_install_update(&ui, &mut app);
                    push_status(&ui, &app);
                }
                crate::core::version::VersionConfirmAction::None => {}
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_pact_accept(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let _ = app.commit_setting_bool("common.isAgreePact", true);
            ui.set_pact_modal_open(false);
            let (_device, _status, activated, _revoked) = app.license_summary();
            if !activated {
                ui.set_license_input("".into());
                app.license_camera_denied = false;
                app.license_error.clear();
            app.license_message.clear();
                push_license(&ui, &app);
                ui.set_license_modal_open(true);
            } else {
                maybe_request_startup_storage_permission(&ui, &mut app);
            }
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_pact_reject(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_pact_modal_open(false);
            }
            plugins::permissions::exit_app();
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_log_modal_close(move || {
            if let Some(ui) = weak.upgrade() {
                controller.borrow_mut().close_log_modal();
                ui.set_log_modal_open(false);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_log_clear(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.clear_log_modal_category();
            ui.set_log_modal_text(app.log_text.clone().into());
            ui.set_log_modal_title(app.log_modal_title.clone().into());
            ui.set_log_modal_has_text(app.log_modal_has_text);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_license_open_modal(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.perform_setting_action("about_license");
            ui.set_license_input("".into());
            app.license_camera_denied = false;
            app.license_busy = false;
            app.license_error.clear();
            app.license_message.clear();
            push_license(&ui, &app);
            ui.set_license_modal_open(true);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_license_copy_device(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let (device, _status, _activated, _revoked) = app.license_summary();
            if device.is_empty() {
                app.license_error = "设备码还在读取中，请稍后再试".into();
                app.license_message.clear();
            } else if crate::plugins::permissions::copy_text(&device) {
                app.license_error.clear();
                app.license_message = "设备码已复制，发给发布者换激活码".into();
            } else {
                app.license_error = "复制失败，请长按设备码手动复制".into();
                app.license_message.clear();
            }
            push_license(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_license_modal_close(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_license_modal_open(false);
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_license_input_changed(move |text: SharedString| {
            if let Some(ui) = weak.upgrade() {
                ui.set_license_input(text);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let current_setting_category = current_setting_category.clone();
        ui.on_license_submit(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let input = ui.get_license_input().to_string();
            app.license_camera_denied = false;
            let normalized = crate::core::license::normalize_license_scan_text(&input);
            if normalized.is_empty() {
                app.status_text = "先把激活码整段粘进来".into();
                app.license_error = app.status_text.clone();
                app.license_message.clear();
                push_license(&ui, &app);
            } else if !crate::core::license::is_license_code_text(&normalized) {
                app.status_text = "激活码格式不对（应为完整的 LXLIC1.xxxxx.yyyyy）".into();
                app.license_error = app.status_text.clone();
                app.license_message.clear();
                push_license(&ui, &app);
            } else {
                let mut activated_now = false;
                match app.activate_license_text(&normalized) {
                    Ok(()) => {
                        app.status_text = "激活成功，正在加载音源…".into();
                        app.license_message = app.status_text.clone();
                        activated_now = true;
                    }
                    Err(err) => {
                        app.license_error = err.clone();
                        app.status_text = err;
                    }
                }
                push_license(&ui, &app);
                let cat = current_setting_category.borrow().clone();
                refresh_setting_detail(&ui, &app, &cat);
                if activated_now {
                    maybe_request_startup_storage_permission(&ui, &mut app);
                }
            }
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_license_scan(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.license_camera_denied = false;
            app.license_error.clear();
            app.license_message.clear();
            if plugins::permissions::start_qr_scan() {
                app.license_busy = true;
                app.status_text = "请扫描激活码二维码…".into();
            } else {
                app.license_busy = false;
                app.status_text = "当前平台不支持扫码，请继续粘贴激活码".into();
                app.license_error = app.status_text.clone();
            }
            push_license(&ui, &app);
            push_status(&ui, &app);
            let _ = &controller;
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_license_open_camera_settings(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            if !plugins::permissions::open_app_details_settings() {
                app.status_text = "无法打开系统设置，请手动在系统设置中授予相机权限".into();
            } else {
                app.status_text = "请在系统设置中开启相机权限后返回重试".into();
            }
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let current_setting_category = current_setting_category.clone();
        let current_setting_category = current_setting_category.clone();
        ui.on_license_deactivate(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            match app.deactivate_license() {
                Ok(()) => {
                    app.status_text = "本机授权已清除（音源要重启 App 后才会断开）".into();
                    app.license_error.clear();
                    app.license_message = app.status_text.clone();
                }
                Err(err) => {
                    app.license_error = err.clone();
                    app.status_text = err;
                }
            }
            push_license(&ui, &app);
            let cat = current_setting_category.borrow().clone();
            refresh_setting_detail(&ui, &app, &cat);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_source_remove(move |id: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let name = app
                .source_list()
                .into_iter()
                .find(|s| s.get("id").and_then(Value::as_str) == Some(id.as_str()))
                .and_then(|s| s.get("name").and_then(Value::as_str).map(str::to_string))
                .unwrap_or_else(|| "音源".into());
            app.pending_mylist_confirm = Some(MylistConfirmAction::RemoveSource {
                id: id.to_string(),
                name: name.clone(),
            });
            ui.set_simple_confirm_message(format!("你真的要移除「{name}」吗？").into());
            ui.set_simple_confirm_confirm_text("是的".into());
            ui.set_simple_confirm_cancel_text("不不不，点错了".into());
            ui.set_simple_confirm_bg_close(false);
            ui.set_simple_confirm_open(true);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_source_update_alert(move |id: SharedString, enabled: bool| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.set_source_update_alert(&id, enabled);
            push_sources(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_source_import_file(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            if !app.can_open_source_import() {
                push_status(&ui, &app);
                return;
            }
            if let Err(err) = app.choose_path_open(
                "导入自定义源脚本",
                false,
                vec!["js".into()],
                Some(ChoosePathPurpose::ImportSource),
            ) {
                app.status_text = err;
                push_status(&ui, &app);
                return;
            }
            push_choose_path(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_source_online_import(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.open_source_online_import();
            push_sources(&ui, &app);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_source_online_url_changed(move |url: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.set_source_online_url(&url);
            push_sources(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_source_online_cancel(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.close_source_online_import();
            push_sources(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_source_online_confirm(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            if app.source_online_loading {
                return;
            }
            if let Some(url) = app.begin_source_online_fetch() {
                if tx.send(WorkerJob::FetchSourceScript { url }).is_err() {
                    app.source_online_loading = false;
                    app.source_online_pending_url.clear();
                    app.status_text = app.custom_text("c_bg_task_unavailable");
                }
            }
            push_sources(&ui, &app);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_source_update_check(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            if app.begin_source_update_check() {
                if tx.send(WorkerJob::CheckSourceUpdate).is_err() {
                    app.source_update_doing = false;
                    app.status_text = app.custom_text("c_bg_task_unavailable");
                }
            }
            push_sources(&ui, &app);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_source_update_cancel(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.cancel_source_update_confirm();
            push_sources(&ui, &app);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let tx = job_tx.clone();
        ui.on_source_update_confirm(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            if let Some(waiter) = app.confirm_source_update() {
                if tx.send(WorkerJob::WaitSourceReload { waiter }).is_err() {
                    app.on_source_reload_result(Some(false));
                }
            }
            push_sources(&ui, &app);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_play_queue_toggle(move || {
            let Some(ui) = weak.upgrade() else { return };
            let app = controller.borrow();
            let open = !ui.get_play_queue_open();
            if open {
                push_play_queue(&ui, &app);
            }
            ui.set_play_queue_open(open);
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_play_queue_close(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_play_queue_open(false);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let job_tx = job_tx.clone();
        ui.on_play_queue_select(move |idx: i32| {
            let Some(ui) = weak.upgrade() else { return };
            let request = {
                let mut app = controller.borrow_mut();
                app.play_at(idx.max(0) as usize)
            };
            ui.set_play_queue_open(false);
            if let Some(request) = request {
                let mut app = controller.borrow_mut();
                dispatch_play(&ui, &mut app, &job_tx, Some(request));
            }
        });
    }

    // ===== 定时关闭编辑弹窗 + 抽屉菜单（对应 B27 TimeoutExitEditModal / DrawerNav / Aside） =====
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_timeout_exit_open(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.timeout_exit_open_modal();
            sync_timeout_exit_ui(&ui, &mut app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_timeout_exit_close(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.timeout_exit_close_modal();
            sync_timeout_exit_ui(&ui, &mut app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_timeout_exit_input_changed(move |text: SharedString| {
            if weak.upgrade().is_none() {
                return;
            }
            controller.borrow_mut().timeout_exit_input = text.to_string();
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_timeout_exit_cancel(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.timeout_exit_cancel_action();
            sync_timeout_exit_ui(&ui, &mut app);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_timeout_exit_confirm(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            app.timeout_exit_confirm_action();
            sync_timeout_exit_ui(&ui, &mut app);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_drawer_back_home(move || {
            if weak.upgrade().is_none() {
                return;
            }
            controller.borrow_mut().back_to_home();
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_drawer_exit(move || {
            if weak.upgrade().is_none() {
                return;
            }
            controller.borrow_mut().exit_app_now("Exit Btn");
        });
    }

    // ===== 播放详情 SettingPopup 回调（B27 PlayDetail/components/SettingPopup） =====
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_player_settings_toggle(move || {
            let Some(ui) = weak.upgrade() else { return };
            let open = !ui.get_player_settings_open();
            if open {
                let app = controller.borrow();
                push_player_settings(&ui, &app);
            }
            ui.set_player_settings_open(open);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let current_setting_category = current_setting_category.clone();
        ui.on_player_setting_bool(move |key: SharedString, value: bool| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let _ = app.commit_setting_bool(&key, value);
            push_player_settings(&ui, &app);
            let cat = current_setting_category.borrow().clone();
            refresh_setting_detail(&ui, &app, &cat);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let current_setting_category = current_setting_category.clone();
        ui.on_player_setting_number(move |key: SharedString, value: f32| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let v = value as f64;
            let result = match key.as_str() {
                "__reset_rate" => app.commit_setting_number("player.playbackRate", 1.0),
                "__reset_pitch" => app.commit_setting_number("player.playbackPitch", 1.0),
                "player.volume" => app.commit_setting_number("player.volume", (v / 100.0).clamp(0.0, 1.0)),
                "player.playbackRate" => app.commit_setting_number("player.playbackRate", (v / 100.0).clamp(0.6, 2.0)),
                "player.playbackPitch" => app.commit_setting_number("player.playbackPitch", (v / 100.0).clamp(0.5, 2.0)),
                "player.fadeDurationMs" => app.commit_setting_number("player.fadeDurationMs", v.round()),
                "playDetail.vertical.style.lrcFontSize" => app.commit_setting_number("playDetail.vertical.style.lrcFontSize", v.round()),
                _ => app.commit_setting_number(&key, v),
            };
            let _ = result;
            push_player_settings(&ui, &app);
            push_lyric_ui(&ui, &app);
            let cat = current_setting_category.borrow().clone();
            refresh_setting_detail(&ui, &app, &cat);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        let current_setting_category = current_setting_category.clone();
        ui.on_player_setting_string(move |key: SharedString, value: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let _ = app.commit_setting_option(&key, &value);
            push_player_settings(&ui, &app);
            push_lyric_ui(&ui, &app);
            let cat = current_setting_category.borrow().clone();
            refresh_setting_detail(&ui, &app, &cat);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_player_setting_eq_band(move |index: i32, value: f32| {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let current = app
                .setting
                .get("player.equalizer.bands")
                .and_then(Value::as_str)
                .map(str::to_string);
            let mut bands = crate::core::player::equalizer_bands::parse_bands(current.as_deref());
            let idx = index.max(0) as usize;
            if idx >= bands.len() {
                return;
            }
            bands[idx] = value.round() as i32;
            let csv = bands.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(",");
            let _ = app.commit_setting_option("player.equalizer.bands", &csv);
            push_player_settings(&ui, &app);
            push_status(&ui, &app);
        });
    }
    {
        let weak = ui.as_weak();
        let controller = controller.clone();
        ui.on_player_setting_eq_reset(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut app = controller.borrow_mut();
            let _ = app.commit_setting_option("player.equalizer.bands", "0,0,0,0,0");
            push_player_settings(&ui, &app);
            push_status(&ui, &app);
        });
    }

    // ===== 定时轮询：后台结果 + Media3 状态 + 歌词 + 健康日志 =====
    let weak = ui.as_weak();
    let controller = controller.clone();
    let poll_state = Rc::new(RefCell::new((0u64, false, false, false, false))); // (tick, ended_handled, revoke_checked, update_checked, official_checked)
    let last_handled_temp_id = Rc::new(RefCell::new(String::new()));
    let poll_tx = job_tx.clone();
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::Repeated,
        std::time::Duration::from_millis(120),
        move || {
            let Some(ui) = weak.upgrade() else { return };
            {
                let sz = ui.window().size();
                ui.set_wide_layout(sz.width as f32 > sz.height as f32 * 1.2);
            }
            {
                let mut app = controller.borrow_mut();
                app.drain_user_api_runtime_logs();
                let resumed_now = crate::plugins::permissions::consume_activity_resumed();
                if let Some(link) = crate::plugins::permissions::consume_pending_deeplink() {
                    run_deep_link_action(&ui, &mut app, &poll_tx, &link);
                }
                if crate::plugins::permissions::consume_back_pressed() {
                    if ui.get_setting_detail_open() {
                        ui.set_setting_detail_open(false);
                    } else {
                        crate::plugins::permissions::exit_app();
                    }
                }
                let keyboard_visible = crate::plugins::permissions::is_keyboard_visible();
                let hide_play_bar = keyboard_visible
                    && setting_bool_val(&app, "common.autoHidePlayBar", true);
                if ui.get_hide_play_bar() != hide_play_bar {
                    ui.set_hide_play_bar(hide_play_bar);
                }
                if app.pending_update_install_wait {
                    if crate::plugins::permissions::can_request_package_installs() {
                        app.pending_update_install_wait = false;
                        if let Some(path) = app.version_downloaded_path.clone() {
                            if std::path::Path::new(&path).exists()
                                && crate::plugins::permissions::install_apk(&path)
                            {
                                app.status_text = app.custom_text("c_installer_starting");
                            } else {
                                app.status_text = app.custom_text("c_install_file_missing");
                            }
                        } else {
                            app.status_text = app.custom_text("c_install_path_missing");
                        }
                        push_status(&ui, &app);
                    } else if resumed_now {
                        app.pending_update_install_wait = false;
                        app.status_text = "未获得安装未知应用权限，无法安装更新包".into();
                        push_status(&ui, &app);
                    }
                }
                if resumed_now {
                    app.on_permission_resume_event(std::time::Instant::now());
                }
                if let Some(kind) = app.poll_permission_resume(std::time::Instant::now()) {
                    if kind == PermissionPromptKind::Notification {
                        finish_notification_permission_gate(&ui, &mut app, &poll_tx);
                    } else {
                        push_status(&ui, &app);
                    }
                }
            }
            {
                let mut st = poll_state.borrow_mut();
                if !st.2 && st.0 > 5 {
                    st.2 = true;
                    let _ = poll_tx.send(WorkerJob::RefreshLicenseRevoke {
                        url: crate::core::license::pubkey::REVOKE_LIST_URL.to_string(),
                    });
                }
                let agreed = controller.borrow().setting.get("common.isAgreePact").and_then(Value::as_bool).unwrap_or(false);
                if !st.3 && st.0 > 8 && agreed {
                    st.3 = true;
                    let can_check = {
                        let mut app = controller.borrow_mut();
                        app.begin_version_check()
                    };
                    if can_check {
                        let _ = poll_tx.send(WorkerJob::CheckVersion);
                    }
                }
                if !st.4 && st.0 > 8 && agreed {
                    let should_check = {
                        let mut app = controller.borrow_mut();
                        app.begin_official_version_check()
                    };
                    if should_check {
                        st.4 = true;
                        let _ = poll_tx.send(WorkerJob::CheckOfficialVersion {
                            show_modal_if_new: true,
                        });
                    }
                }
            }
            // 扫码结果轮询（相机 Activity 返回后自动填入并激活）
            if let Some(scan_result) = plugins::permissions::poll_qr_scan() {
                let mut app = controller.borrow_mut();
                app.license_busy = false;
                match scan_result {
                    Ok(raw) => {
                        app.license_camera_denied = false;
                        let text = crate::core::license::normalize_license_scan_text(&raw);
                        if !crate::core::license::is_license_code_text(&text) {
                            app.status_text = "扫到的不是激活码二维码（内容应以 LXLIC1. 开头）".into();
                            app.license_error = app.status_text.clone();
                        } else {
                            ui.set_license_input(text.clone().into());
                            match app.activate_license_text(&text) {
                                Ok(()) => {
                                    app.status_text = "激活成功，正在加载音源…".into();
                                    app.license_message = app.status_text.clone();
                                }
                                Err(err) => {
                                    app.license_error = err.clone();
                                    app.status_text = err;
                                }
                            }
                            push_license(&ui, &app);
                            let cat = current_setting_category.borrow().clone();
                            refresh_setting_detail(&ui, &app, &cat);
                            if app.license_summary().2 {
                                maybe_request_startup_storage_permission(&ui, &mut app);
                            }
                        }
                    }
                    Err(code) if code == "CANCEL" => {
                        app.status_text = "已取消扫码".into();
                        app.license_camera_denied = false;
                        app.license_message = "已取消扫码".into();
                    }
                    Err(code) if code == "PERMISSION_DENIED" => {
                        app.status_text = "没有相机权限，无法扫码；可点下方按钮去系统设置授权相机，或直接粘贴激活码".into();
                        app.license_camera_denied = true;
                        app.license_error = app.status_text.clone();
                    }
                    Err(code) if code == "UNSUPPORTED" => {
                        app.status_text = "当前平台不支持扫码，请继续粘贴激活码".into();
                        app.license_camera_denied = false;
                        app.license_error = app.status_text.clone();
                    }
                    Err(_) => {
                        app.status_text = "扫码失败，请重试或直接粘贴激活码".into();
                        app.license_camera_denied = false;
                        app.license_error = app.status_text.clone();
                    }
                }
                push_license(&ui, &app);
                push_status(&ui, &app);
            }
            // 系统 SAF 文件选择器结果轮询
            {
                let mut app = controller.borrow_mut();
                if app.pending_system_pick {
                    if let Some(pick_result) = plugins::permissions::poll_document_picker() {
                        app.pending_system_pick = false;
                        match pick_result {
                            Ok(path) => {
                                let filter = app.choose_path_filter.clone();
                                let matched = filter.is_empty()
                                    || filter.iter().any(|ext| {
                                        path.to_lowercase().ends_with(&format!(".{}", ext.to_lowercase()))
                                    });
                                if !matched {
                                    let _ = std::fs::remove_file(&path);
                                    app.choose_path_purpose = None;
                                    app.status_text = "选择的文件不符合要求！".into();
                                    push_status(&ui, &app);
                                } else {
                                    dispatch_choose_path_result(&ui, &mut app, &poll_tx, &path);
                                }
                            }
                            Err(code) if code == "CANCEL" => {}
                            Err(_) => {
                                show_system_picker_fallback_dialog(&ui, &mut app);
                            }
                        }
                    }
                }
            }
            // 1) 处理后台结果
            while let Ok(result) = res_rx.try_recv() {
                let mut app = controller.borrow_mut();
                match result {
                    WorkerResult::SearchSongs {
                        seq,
                        query: _,
                        source: _,
                        page,
                        has_more,
                        result,
                    } => {
                        // 对应原版 reqSeq：旧请求晚到不得覆盖当前词/源/类型。
                        if seq != app.search_seq {
                            continue;
                        }
                        let was_refreshing = app.search_status == "refreshing";
                        ui.set_searching(false);
                        match result {
                            Ok(list) => {
                                app.search_page = page;
                                app.search_has_more = has_more;
                                // OnlineList.setList(list, page > 1)：page 1 替换并清已选，
                                // 追加页保留已选；每次都会复位 selectAll。
                                app.online_after_list_update("search", page > 1);
                                app.search_songs = list;
                                push_online_rows(&ui, &app, "search");
                                sync_online_multi_ui(&ui, &app, "search");
                                app.search_status = if has_more { "idle" } else { "end" }.to_string();
                            }
                            Err(_) => {
                                // 原版 core/search `if (list.length && page == 1) clearListInfo()`：
                                // page1 失败清 store（页标记归 0），但刷新失败时 UI 已显示行保留；
                                // loadMore 失败不清 store，Footer 重试仍请求同一页。
                                if page == 1 {
                                    app.search_page = 0;
                                    if !was_refreshing {
                                        app.online_after_list_update("search", false);
                                        app.search_songs.clear();
                                        push_online_rows(&ui, &app, "search");
                                        sync_online_multi_ui(&ui, &app, "search");
                                    }
                                }
                                app.search_status = "error".to_string();
                            }
                        }
                        if app.search_type == "music" {
                            apply_search_footer(&ui, &app, &app.search_status);
                        }
                    }
                    WorkerResult::SearchSonglists {
                        seq,
                        query: _,
                        source: _,
                        page,
                        has_more,
                        result,
                    } => {
                        if seq != app.search_seq {
                            continue;
                        }
                        let was_refreshing = app.search_status == "refreshing";
                        ui.set_searching(false);
                        match result {
                            Ok(list) => {
                                app.search_page = page;
                                app.search_has_more = has_more;
                                app.search_songlists = list;
                                ui.set_songlist_results(make_songlist_rows(&app, &app.search_songlists));
                                let covers = songlist_item_urls(&app.search_songlists);
                                request_songlist_covers(&job_tx, &mut app, covers);
                                app.search_status = if has_more { "idle" } else { "end" }.to_string();
                            }
                            Err(_) => {
                                if page == 1 {
                                    app.search_page = 0;
                                    if !was_refreshing {
                                        app.search_songlists.clear();
                                        ui.set_songlist_results(make_songlist_rows(&app, &app.search_songlists));
                                    }
                                }
                                app.search_status = "error".to_string();
                            }
                        }
                        if app.search_type == "songlist" && ui.get_current_tab() == 0 {
                            apply_search_footer(&ui, &app, &app.search_status);
                        }
                    }
                    WorkerResult::HotSearch { source, list } => {
                        if app.search_source == source {
                            app.hot_search = list.clone();
                            // 原版 store 仅截前 20 条；BlankView 逐条渲染。
                            let chips: Vec<(String, String)> = list
                                .into_iter()
                                .take(20)
                                .map(|t| (t.clone(), t))
                                .collect();
                            ui.set_hot_search(make_chips(chips));
                        }
                    }
                    WorkerResult::SearchTips { query, source: _, list } => {
                        let current = ui.get_search_text().trim().to_string();
                        if app.search_tips_allowed && current == query {
                            let empty = list.is_empty();
                            let chips: Vec<(String, String)> = list
                                .into_iter()
                                .map(|t| (t.clone(), t))
                                .collect();
                            ui.set_search_tips(make_chips(chips));
                            ui.set_search_tips_visible(!empty);
                        }
                    }
                    WorkerResult::SonglistTags { seq, source, result } => {
                        if seq != app.songlist_tags_seq || source != app.songlist_source {
                            continue;
                        }
                        app.songlist_tags_loading = false;
                        ui.set_songlist_tags_loading(false);
                        match result {
                            Ok(info) => {
                                app.songlist_tags_source = source.clone();
                                ui.set_songlist_tag_groups(make_tag_groups(&app, &info, &source));
                            }
                            Err(_) => {
                                // 原版 TagList `void getTags(source).then(...).catch(() => {})`：
                                // 失败保持 [默认分组] + 加载中占位，不弹错误。
                            }
                        }
                    }
                    WorkerResult::SonglistList {
                        seq,
                        source,
                        sort_id,
                        tag_id,
                        page,
                        has_more,
                        result,
                    } => {
                        if seq != app.songlist_seq {
                            continue;
                        }
                        if app.songlist_source != source
                            || app.songlist_sort_id != sort_id
                            || app.songlist_tag_id != tag_id
                        {
                            continue;
                        }
                        match result {
                            Ok(list) => {
                                app.songlist_list = list;
                                app.songlist_store_source = source.clone();
                                app.songlist_store_sort_id = sort_id.clone();
                                app.songlist_store_tag_id = tag_id.clone();
                                ui.set_songlist_items(make_songlist_rows(&app, &app.songlist_list));
                                let covers = songlist_item_urls(&app.songlist_list);
                                request_songlist_covers(&job_tx, &mut app, covers);
                                app.songlist_page = page;
                                app.songlist_has_more = has_more;
                                app.songlist_status = if has_more { "idle" } else { "end" }.to_string();
                            }
                            Err(_) => {
                                if page == 1 {
                                    app.songlist_list.clear();
                                    ui.set_songlist_items(make_songlist_rows(&app, &app.songlist_list));
                                }
                                app.songlist_status = "error".to_string();
                            }
                        }
                        apply_songlist_footer(&ui, &app, &app.songlist_status);
                    }
                    WorkerResult::LeaderboardBoards {
                        seq,
                        source,
                        select_mode,
                        result,
                    } => {
                        // 对应 Vertical reqSeq：旧请求/非当前源丢弃。
                        if seq != app.leaderboard_boards_seq || source != app.leaderboard_source {
                            continue;
                        }
                        if let Ok(list) = result {
                            if select_mode == "source_first" {
                                // 原版 onSourceChange：接口返回空列表时直接跳过，避免 list[0] 越界。
                                let Some(first) = list.first().cloned() else {
                                    continue;
                                };
                                let id = first
                                    .get("id")
                                    .map(|v| js_string(Some(v)))
                                    .unwrap_or_default();
                                if id.is_empty() {
                                    continue;
                                }
                                let raw_name = first
                                    .get("name")
                                    .map(|v| js_string(Some(v)))
                                    .unwrap_or_default();
                                let name = if raw_name.is_empty() {
                                    "Unknown".to_string()
                                } else {
                                    raw_name
                                };
                                app.leaderboard_boards = list;
                                app.leaderboard_board_id = id.clone();
                                app.leaderboard_active_board_id = id.clone();
                                app.leaderboard_board_name = name;
                                app.save_leaderboard_setting(&source, &id);
                                load_board_list(&ui, &mut app, &poll_tx, &source, &id);
                                sync_leaderboard_static(&ui, &app);
                            } else {
                                // 首次挂载：boardsList.setList(list, setting.boardId) +
                                // headerBar.setBound(source, boardId, bound?.name ?? 'Unknown')。
                                app.leaderboard_boards = list;
                                let board_id = app.leaderboard_board_id.clone();
                                let found = app
                                    .leaderboard_boards
                                    .iter()
                                    .find(|b| {
                                        b.get("id").and_then(Value::as_str)
                                            == Some(board_id.as_str())
                                    })
                                    .and_then(|b| b.get("name"))
                                    .map(|v| js_string(Some(v)))
                                    .unwrap_or_default();
                                app.leaderboard_active_board_id = board_id;
                                app.leaderboard_board_name = if found.is_empty() {
                                    "Unknown".to_string()
                                } else {
                                    found
                                };
                                sync_leaderboard_static(&ui, &app);
                            }
                        }
                        // Err：原版 getBoardsList().then(...) 无 catch，不更新 UI/不弹 toast。
                    }
                    WorkerResult::LeaderboardDetail {
                        seq,
                        source: _,
                        id,
                        page,
                        result,
                    } => {
                        let current_id = app
                            .leaderboard_detail_info
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        if seq != app.leaderboard_detail_seq || id != current_id {
                            continue;
                        }
                        match result {
                            Ok(detail) => {
                                // OnlineList.setList(result.list, page > 1)：page 1 清空已选，
                                // 追加页保留已选；两种都会把 selectAll 复位为 false。
                                app.leaderboard_after_list_update(page > 1);
                                let info = app.apply_leaderboard_detail(&detail, &id, page);
                                let max_page = info
                                    .get("maxPage")
                                    .and_then(Value::as_f64)
                                    .unwrap_or(f64::NAN);
                                app.leaderboard_detail_status = if max_page <= page as f64 {
                                    "end".to_string()
                                } else {
                                    "idle".to_string()
                                };
                                push_leaderboard_rows(&ui, &app);
                                ui.set_leaderboard_multi_mode(app.leaderboard_ui.multi_mode);
                                ui.set_leaderboard_select_all(app.leaderboard_ui.select_all);
                                apply_leaderboard_footer(&ui, &app, &app.leaderboard_detail_status);
                            }
                            Err(_) => {
                                // 原版 catch：store 列表非空且 page==1 才 clearListDetail；
                                // OnlineList 已显示的行不在这里重设（失败仅 Footer 变 error）。
                                let has_list = app
                                    .leaderboard_detail_info
                                    .get("list")
                                    .and_then(Value::as_array)
                                    .map(|items| !items.is_empty())
                                    .unwrap_or(false);
                                if has_list && page == 1 {
                                    app.clear_leaderboard_detail();
                                }
                                app.leaderboard_detail_status = "error".to_string();
                                apply_leaderboard_footer(&ui, &app, "error");
                            }
                        }
                    }
                    WorkerResult::LeaderboardPlayFirst {
                        id,
                        list_id,
                        index,
                        result,
                    } => match result {
                        Ok(list) if !list.is_empty() => {
                            // handlePlay：初始列表为空 → getListDetail(id,1) 成功后写 temp 并起播，
                            // 置 isPlayingList=true 后继续 await getListDetailAll(id)。
                            let app = &mut *app;
                            if start_leaderboard_temp_play(
                                &ui, app, &poll_tx, &list_id, &list, index,
                            ) {
                                let _ = poll_tx.send(WorkerJob::LeaderboardAll {
                                    purpose: crate::app_worker::LeaderboardAllPurpose::PlayAll {
                                        list_id,
                                        started: true,
                                        index,
                                    },
                                    id,
                                    is_refresh: false,
                                });
                            }
                        }
                        Ok(_) => {
                            // 第 1 页为空：原版仍继续 getListDetailAll(id)，拿到全量后再兜底起播。
                            let _ = poll_tx.send(WorkerJob::LeaderboardAll {
                                purpose: crate::app_worker::LeaderboardAllPurpose::PlayAll {
                                    list_id,
                                    started: false,
                                    index,
                                },
                                id,
                                is_refresh: false,
                            });
                        }
                        Err(_) => {
                            // await getListDetail 失败会让原版 handlePlay 直接 reject（无 catch）。
                        }
                    },
                    WorkerResult::LeaderboardAll { purpose, result } => {
                        use crate::app_worker::LeaderboardAllPurpose;
                        match purpose {
                            LeaderboardAllPurpose::PlayAll {
                                list_id,
                                started,
                                index,
                            } => {
                                if let Ok(full) = result {
                                    if full.is_empty() {
                                        continue;
                                    }
                                    if started {
                                        // 仅当 tempListMeta.id 仍等于本次 listId 才回填全量列表；
                                        // 原版不会替换当前正在播放的队列。
                                        let is_current_temp = app
                                            .list
                                            .state
                                            .temp_list_meta
                                            .get("id")
                                            .and_then(Value::as_str)
                                            == Some(list_id.as_str());
                                        if is_current_temp {
                                            let data = app.data.clone();
                                            let _ = app.list.set_temp_list(&data, &list_id, &full);
                                        }
                                    } else {
                                        // 无初始可播放列表：全量列表写 temp 并 playList(TEMP, index)。
                                        let app = &mut *app;
                                        let _ = start_leaderboard_temp_play(
                                            &ui, app, &poll_tx, &list_id, &full, index,
                                        );
                                    }
                                }
                            }
                            LeaderboardAllPurpose::CollectNew {
                                source,
                                board_id,
                                name,
                            } => {
                                app.leaderboard_collect_pending = false;
                                if let Ok(list) = result {
                                    let now_ms = SystemTime::now()
                                        .duration_since(UNIX_EPOCH)
                                        .map(|d| d.as_millis() as i64)
                                        .unwrap_or(0);
                                    let params = AppController::leaderboard_collect_params(
                                        &source, &board_id, &name, list,
                                    );
                                    let _ = app.songlist_collect_new(&params, now_ms);
                                    push_mylist(&ui, &mut app);
                                    push_status(&ui, &app);
                                }
                                // Err：原版 handleCollect 无 try/catch，不额外弹错误提示。
                            }
                            LeaderboardAllPurpose::SyncList {
                                user_list_id,
                                list_name,
                            } => {
                                match result {
                                    Ok(list) => {
                                        app.songlist_collect_sync_apply(
                                            &user_list_id,
                                            &list_name,
                                            list,
                                        );
                                        push_mylist(&ui, &mut app);
                                    }
                                    Err(_) => {
                                        app.list
                                            .set_fetching_list_status(&user_list_id, false);
                                        app.status_text = tr_with(&app, "list_update_error", &[("name", list_name.as_str())]);
                                    }
                                }
                                push_status(&ui, &app);
                            }
                        }
                    }
                    WorkerResult::SonglistDetail {
                        seq,
                        source,
                        id,
                        page,
                        has_more,
                        result,
                    } => {
                        if seq != app.songlist_detail_seq
                            || source != app.songlist_detail_source
                            || id != app.songlist_detail_id
                        {
                            continue;
                        }
                        match result {
                            Ok((songs, info)) => {
                                app.online_after_list_update("songlist_detail", page > 1);
                                app.songlist_detail_info = info;
                                app.songlist_detail_songs = songs;
                                app.songlist_detail_page = page;
                                app.songlist_detail_max_page = if has_more { page.saturating_add(1) } else { page };
                                push_online_rows(&ui, &app, "songlist_detail");
                                sync_online_multi_ui(&ui, &app, "songlist_detail");
                                apply_songlist_detail_header(&ui, &app);
                                app.songlist_detail_status = if has_more { "idle" } else { "end" }.to_string();
                            }
                            Err(_) => {
                                // 原版 catch：store 列表若在 page==1 已清空；UI 已显示行保留，
                                // 仅 Footer 置 error（与原版 OnlineList.setStatus('error') 一致）。
                                // page 归 0 作为 store 已清空标记，Footer 重试会从第 1 页重新请求。
                                if page == 1 {
                                    app.songlist_detail_page = 0;
                                }
                                app.songlist_detail_status = "error".to_string();
                            }
                        }
                        apply_songlist_detail_footer(&ui, &app, &app.songlist_detail_status);
                        let detail_url = app.songlist_detail_img();
                        request_songlist_covers(&job_tx, &mut app, [detail_url]);
                    }
                    WorkerResult::SonglistCovers { requested, entries } => {
                        app.on_songlist_covers(&requested, &entries);
                        ui.set_songlist_results(make_songlist_rows(&app, &app.search_songlists));
                        ui.set_songlist_items(make_songlist_rows(&app, &app.songlist_list));
                        apply_songlist_detail_header(&ui, &app);
                    }
                    WorkerResult::SonglistAll { purpose, result } => {
                        match purpose {
                            crate::app_worker::SonglistAllPurpose::PlayAll { list_id } => {
                                let app: &mut AppController = &mut app;
                                // 对应 handlePlay 后段：全量列表为空直接 return；仅当临时列表仍是本次歌单时
                                // 覆盖 tempList 供后续播放使用（原版不会替换当前正在播放的队列）。
                                match result {
                                    Ok(list) if !list.is_empty() => {
                                        let is_current_temp = app
                                            .list
                                            .state
                                            .temp_list_meta
                                            .get("id")
                                            .and_then(Value::as_str)
                                            == Some(list_id.as_str());
                                        if is_current_temp
                                            && app.list.set_temp_list(&app.data, &list_id, &list).is_err()
                                        {
                                            app.status_text = app.i18n_text("songlist_action_failed");
                                            push_status(&ui, app);
                                        }
                                    }
                                    Err(_) => {
                                        app.status_text = app.i18n_text("songlist_action_failed");
                                        push_status(&ui, app);
                                    }
                                    _ => {}
                                }
                            }
                            crate::app_worker::SonglistAllPurpose::CollectNew {
                                source,
                                list_id,
                                name,
                            } => {
                                app.songlist_collect_pending = false;
                                match result {
                                    Ok(list) => {
                                        let now_ms = SystemTime::now()
                                            .duration_since(UNIX_EPOCH)
                                            .map(|d| d.as_millis() as i64)
                                            .unwrap_or(0);
                                        let params = json!({
                                            "name": name,
                                            "id": format!("{source}_{}", crate::utils::music_sdk::to_md5(&list_id)),
                                            "list": list,
                                            "source": source,
                                            "sourceListId": list_id,
                                        });
                                        let _ = app.songlist_collect_new(&params, now_ms);
                                        push_mylist(&ui, &mut app);
                                    }
                                    Err(_) => {
                                        app.pending_collect_update = None;
                                        app.status_text = app.i18n_text("songlist_action_failed");
                                    }
                                }
                                push_status(&ui, &app);
                            }
                            crate::app_worker::SonglistAllPurpose::SyncList {
                                user_list_id,
                                list_name,
                            } => {
                                match result {
                                    Ok(list) => {
                                        app.songlist_collect_sync_apply(
                                            &user_list_id,
                                            &list_name,
                                            list,
                                        );
                                        push_mylist(&ui, &mut app);
                                    }
                                    Err(_) => {
                                        app.list.set_fetching_list_status(&user_list_id, false);
                                        app.status_text = tr_with(&app, "list_update_error", &[("name", list_name.as_str())]);
                                    }
                                }
                                push_status(&ui, &app);
                            }
                        }
                    }
                    WorkerResult::PreloadNext { seq, result: _ } => {
                        // 对应 B27 preloadNextMusicUrl finally：仅当前代次结束 loading，过期结果丢弃。
                        app.complete_preload_next(seq);
                    }
                    WorkerResult::Play { seq, music_info, result } => match result {
                        Ok(PlaySuccess { outcome, lyric, pic, pic_local }) => {
                            let notification_settings = crate::core::player::notification_metadata::NotificationSettings::from_setting(&app.setting);
                            let music_id = music_info
                                .get("id")
                                .map(|v| js_string(Some(v)))
                                .unwrap_or_default();
                            let low_bitrate_label = app.i18n_text("quality_low_bitrate");
                            let sub_source_label = if outcome.sub_source_name.is_empty() {
                                outcome.sub_source.as_str()
                            } else {
                                outcome.sub_source_name.as_str()
                            };
                            let raw_lyric = lyric
                                .as_ref()
                                .and_then(|info| info.get("lyric"))
                                .and_then(Value::as_str)
                                .unwrap_or("");
                            // 对应原版 playList.ts buildTracks：URL 轨 + default 静音占位轨（各自独立随机 token）。
                            let track_ctx = crate::core::player::plugin_track::TrackBuildContext {
                                show_notification_image: notification_settings.show_notification_image,
                                show_bluetooth_full_lyric: notification_settings.show_bluetooth_full_lyric,
                                current_music_id: music_id.clone(),
                                current_music_lrc: if raw_lyric.is_empty() { None } else { Some(raw_lyric.to_string()) },
                                play_quality: Some(outcome.quality.clone()),
                                play_low_bitrate: outcome.low_bitrate,
                                low_bitrate_label,
                                play_source: Some((sub_source_label.to_string(), outcome.fragment)),
                                default_url: plugins::media3_queue::DEFAULT_SILENCE_URL.to_string(),
                            };
                            let built_tracks = crate::core::player::plugin_track::build_tracks(
                                &track_ctx,
                                &music_info,
                                Some(outcome.url.as_str()),
                                None,
                                &plugins::media3_queue::math_random_token(),
                                &plugins::media3_queue::math_random_token(),
                            );
                            let tracks: Vec<plugins::media3_queue::Media3Track> = built_tracks
                                .iter()
                                .filter_map(plugins::media3_queue::Media3Track::from_build_track)
                                .collect();
                            let queue_json = plugins::media3_queue::build_queue_json(
                                &tracks,
                                notification_settings.show_notification_image,
                            );
                            let autoplay = app.pending_play_autoplay;
                            let start_position_ms = app.pending_play_start_position_ms;
                            let prior_state: Value = serde_json::from_str(&plugins::android_player::get_state_json())
                                .unwrap_or(Value::Null);
                            let had_tracks = prior_state
                                .get("mediaItemCount")
                                .and_then(Value::as_u64)
                                .unwrap_or(0) > 0;
                            // 原版 handlePlayMusic：先 add(tracks)，从原生队列同步镜像并按唯一轨道 id 找到新 URL 轨下标。
                            plugins::android_player::add_tracks(&queue_json);
                            let snapshot_text = plugins::android_player::get_queue_json();
                            let snapshot: Value = serde_json::from_str(&snapshot_text)
                                .unwrap_or_else(|_| Value::Array(Vec::new()));
                            let target_id = built_tracks
                                .first()
                                .and_then(|t| t.get("id"))
                                .and_then(Value::as_str)
                                .unwrap_or("");
                            let queue_len = snapshot.as_array().map(Vec::len).unwrap_or(0);
                            let track_index = snapshot
                                .as_array()
                                .and_then(|arr| {
                                    arr.iter().position(|t| {
                                        t.get("id").and_then(Value::as_str) == Some(target_id)
                                    })
                                })
                                .unwrap_or(0) as i32;
                            plugins::android_player::skip_to_index(track_index);
                            if !had_tracks {
                                // currentTrackIndex == null：非临时轨按原逻辑 seek（time 非 0 才 seek），
                                // 启动恢复（pending_play_autoplay=false）暂停等待 startupAutoPlay，否则直接播放。
                                if start_position_ms > 0 {
                                    plugins::android_player::seek_to(start_position_ms);
                                }
                                if autoplay {
                                    plugins::android_player::play();
                                } else {
                                    plugins::android_player::pause();
                                }
                            } else {
                                // currentTrackIndex != null：pause → seek(time) → play。
                                plugins::android_player::pause();
                                plugins::android_player::seek_to(start_position_ms);
                                plugins::android_player::play();
                            }
                            // 队列裁剪：保留最后 2 轨（当前 URL + default），移除更早的旧轨。
                            if queue_len > 2 {
                                plugins::android_player::remove_tracks(0, (queue_len - 2) as i32);
                            }
                            // syncListFromQueue：每次 add/remove 后整体拉回原生队列镜像。
                            let mirror_text = plugins::android_player::get_queue_json();
                            app.sync_native_queue_mirror(&mirror_text);
                            app.pending_play_autoplay = true;
                            app.pending_play_start_position_ms = 0;
                            let quality = outcome.quality.clone();
                            let source_label = if outcome.sub_source_name.is_empty() {
                                outcome.sub_source.clone()
                            } else {
                                outcome.sub_source_name.clone()
                            };
                            app.on_playback_success(seq, music_info.clone(), &outcome, lyric, pic_local.or(pic.clone()));
                            if seq == app.play_seq {
                                app.finish_track_switch_fade_in();
                                if let Some(pic_path) = app.current_pic.clone() {
                                    let image = slint::Image::load_from_path(std::path::Path::new(&pic_path)).unwrap_or_default();
                                    ui.set_track_pic(image);
                                } else {
                                    ui.set_track_pic(slint::Image::default());
                                }
                                apply_theme(&ui, &app);
                                ui.set_track_title(player_bar_title(&app, &music_info).into());
                                ui.set_track_artist(row_artist(&music_info).into());
                                let low_label = app.i18n_text("quality_low_bitrate");
                                ui.set_player_quality_label(play_quality_label(&app.current_quality, app.current_low_bitrate, &low_label).into());
                                ui.set_player_bar_status("".into());
                                let locale = app.current_i18n().locale;
                                ui.set_quality_text(
                                    crate::ui_i18n::custom_text(&locale, "c_quality_source")
                                        .replace("{quality}", if quality.is_empty() { "-" } else { &quality })
                                        .replace("{source}", if source_label.is_empty() { "-" } else { &source_label })
                                        .into(),
                                );
                                let playing_text = app.i18n_text("playing");
                                let paused_text = app.i18n_text("toast_paused");
                                ui.set_lyric_prev("".into());
                                ui.set_lyric_line(format!(
                                    "♪ {}",
                                    if autoplay { playing_text } else { paused_text }
                                ).into());
                                ui.set_lyric_next("".into());
                                ui.set_is_playing(autoplay);
                            }
                            push_status(&ui, &app);
                        }
                        Err(err) => {
                            app.on_playback_failure(seq, &err);
                            if seq == app.play_seq {
                                // 对应 withTrackChangeFade 的 finally：取链/播放失败也必须恢复音量。
                                app.finish_track_switch_fade_in();
                                ui.set_is_playing(false);
                                ui.set_player_bar_status(app.player_status_text.clone().into());
                                ui.set_lyric_line(app.i18n_text("toast_play_failed").into());
                            }
                            push_status(&ui, &app);
                        }
                    },
                    WorkerResult::SourceScript { url, result } => {
                        // 仅处理当前在线导入弹窗发起的请求。
                        if app.source_online_pending_url == url {
                            let _ = app.apply_source_online_result(result);
                            push_sources(&ui, &app);
                            push_status(&ui, &app);
                        }
                    }
                    WorkerResult::SourceUpdateChecked { result } => {
                        let next = app.on_source_update_check_result(result);
                        push_sources(&ui, &app);
                        push_status(&ui, &app);
                        if let SourceUpdateNextStep::Verify { script, version } = next {
                            if job_tx
                                .send(WorkerJob::VerifySourceUpdate { script, version })
                                .is_err()
                            {
                                app.source_update_doing = false;
                                let bad = app.i18n_text("source_update_bad_script");
                                app.status_text = app
                                    .i18n_text("source_update_check_fail")
                                    .replace("{message}", &bad);
                                push_sources(&ui, &app);
                                push_status(&ui, &app);
                            }
                        }
                    }
                    WorkerResult::SourceUpdateVerified { ok } => {
                        app.on_source_update_verify_result(ok);
                        push_sources(&ui, &app);
                        push_status(&ui, &app);
                    }
                    WorkerResult::SourceReloadDone { result } => {
                        app.on_source_reload_result(result);
                        push_sources(&ui, &app);
                        push_status(&ui, &app);
                    }
                    WorkerResult::LicenseRevoke { result } => {
                        // 网络/验签失败沿用本地缓存；仅记录诊断状态，不打扰正在进行的交互。
                        let msg = app.apply_license_revoke_result(result);
                        app.status_text = msg;
                        push_license(&ui, &app);
                        push_status(&ui, &app);
                    }
                    WorkerResult::VersionInfo { result } => {
                        handle_version_check_result(&ui, &mut app, result);
                        push_status(&ui, &app);
                    }
                    WorkerResult::UpdateDownloadProgress { current, total } => {
                        app.apply_update_download_progress(current, total);
                        if ui.get_update_modal_open() {
                            refresh_update_modal(&ui, &app);
                        }
                    }
                    WorkerResult::UpdateDownload { result } => {
                        let ok = app.apply_update_download_result(result);
                        app.status_text = if ok {
                            "安装包下载完成，点击安装即可更新".to_string()
                        } else {
                            "安装包下载失败，请重试".to_string()
                        };
                        if ui.get_update_modal_open() {
                            refresh_update_modal(&ui, &app);
                        }
                        push_status(&ui, &app);
                    }
                    WorkerResult::OfficialVersionInfo { result, show_modal_if_new } => {
                        if let Some((latest, base)) = app.apply_official_version_result(result, show_modal_if_new) {
                            ui.set_tip_dialog_title("🌟 官方上游有新版本 🌟".into());
                            ui.set_tip_dialog_message(format!("洛雪音乐原版（lyswhut/lx-music-mobile）已发布新版本 v{latest}，当前定制版底座为 v{base}。定制版将随上游迭代，详情可在「设置 → 软件更新」查看。").into());
                            ui.set_tip_dialog_open(true);
                        }
                        push_setting_home_status(&ui, &app);
                        push_status(&ui, &app);
                    }
                    WorkerResult::HealthDigestUpload { digest, ok, status, error } => {
                        app.apply_health_digest_result(&digest, ok, status, error.as_deref());
                        ui.set_health_digest_status(app.health_digest_status.clone().into());
                        if ok {
                            let text = app.refresh_health_report();
                            ui.set_health_text(text.into());
                        }
                        push_status(&ui, &app);
                    }
                    WorkerResult::DownloadProgress {
                        music_info,
                        quality,
                        attempt_id,
                        downloaded,
                        total,
                        speed,
                    } => {
                        app.record_download_progress(
                            &music_info,
                            &quality,
                            attempt_id,
                            downloaded,
                            total,
                            &speed,
                        );
                        push_download(&ui, &app);
                    }
                    WorkerResult::Download {
                        music_info,
                        quality,
                        attempt_id,
                        result,
                    } => {
                        if app.download_attempt_matches(&music_info, attempt_id) {
                            if result.as_ref().err().map(|e| e.as_str()) == Some("CANCELLED") {
                                app.finish_download_attempt(&music_info, attempt_id);
                            } else {
                                let mut scheduled_retry = false;
                                if let Err(err) = &result {
                                    scheduled_retry = app.maybe_schedule_download_retry(
                                        &music_info, &quality, err,
                                    );
                                }
                                if !scheduled_retry {
                                    let success = result.is_ok();
                                    app.record_download_result(
                                        &music_info,
                                        &quality,
                                        attempt_id,
                                        &result,
                                    );
                                    if success {
                                        let notify = app
                                            .setting
                                            .get("download.notifyComplete")
                                            .map(js_truthy)
                                            .unwrap_or(true);
                                        if notify {
                                            let unknown_song = app.custom_text("c_unknown_song");
                                            let name = music_info
                                                .get("name")
                                                .and_then(Value::as_str)
                                                .unwrap_or(unknown_song.as_str());
                                            plugins::permissions::notify_download_complete(name);
                                        }
                                    }
                                } else {
                                    app.finish_download_attempt(&music_info, attempt_id);
                                }
                            }
                        }
                        push_download(&ui, &app);
                        push_status(&ui, &app);
                    }
                    WorkerResult::LocalScanFiles { list_id, files } => {
                        let location = app
                            .setting_value("list.addMusicLocationType")
                            .as_str()
                            .unwrap_or("top")
                            .to_string();
                        if let Err(_) = app.apply_local_scan_placeholders(&list_id, &files, &location)
                        {
                            app.status_text = app.i18n_text("list_import_tip__failed");
                        } else {
                            // 对应原版 toast(list_select_local_file_temp_add_tip, { total })。
                            app.status_text = app
                                .i18n_text("list_select_local_file_temp_add_tip")
                                .replace("{total}", &files.len().to_string());
                        }
                        push_mylist(&ui, &mut app);
                        push_status(&ui, &app);
                    }
                    WorkerResult::LocalScanBatch {
                        list_id,
                        infos,
                        failed: _,
                    } => {
                        if !infos.is_empty() {
                            let _ = app.apply_local_scan_partial(&list_id, &infos);
                            push_mylist(&ui, &mut app);
                        }
                    }
                    WorkerResult::LocalScanMusic {
                        list_id,
                        list_name: _,
                        result,
                    } => {
                        app.list.set_fetching_list_status(&list_id, false);
                        match result {
                            Err(_) => {
                                app.status_text = app.i18n_text("list_import_tip__failed");
                            }
                            Ok(scan) => {
                                if scan.files.is_empty() {
                                    app.status_text = app.i18n_text("list_select_local_file_empty_tip");
                                } else {
                                    let total = scan.files.len();
                                    let failed = scan.failed.len();
                                    match app.apply_local_scan_finish(
                                        &list_id,
                                        &scan.infos,
                                        &scan.failed,
                                    ) {
                                        Ok(_) => {
                                            if failed > 0 {
                                                let success = total.saturating_sub(failed);
                                                app.status_text = app
                                                    .i18n_text("list_select_local_file_result_failed_tip")
                                                    .replace("{total}", &total.to_string())
                                                    .replace("{success}", &success.to_string())
                                                    .replace("{failed}", &failed.to_string());
                                            } else {
                                                app.status_text = app
                                                    .i18n_text("list_select_local_file_result_tip")
                                                    .replace("{total}", &total.to_string());
                                            }
                                        }
                                        Err(_) => {
                                            app.status_text = app.i18n_text("list_import_tip__failed");
                                        }
                                    }
                                }
                            }
                        }
                        push_mylist(&ui, &mut app);
                        push_status(&ui, &app);
                    }
                    WorkerResult::LocalMetadataLoaded { seq, result } => {
                        match app.apply_metadata_loaded(seq, result) {
                            Ok(_) => sync_metadata_edit_ui(&ui, &app),
                            Err(err) if err == "stale" => {}
                            Err(_) => {
                                sync_metadata_edit_ui(&ui, &app);
                                app.status_text = app.i18n_text("list_edit_action_tip_move_failed");
                                push_status(&ui, &app);
                            }
                        }
                    }
                    WorkerResult::LocalMetadataSaved { seq, result } => {
                        app.metadata_edit_processing = false;
                        if seq == app.metadata_edit_seq {
                            match result {
                                Ok(form) => {
                                    app.apply_metadata_saved(form);
                                    app.status_text = "保存成功".to_string();
                                    sync_metadata_edit_ui(&ui, &app);
                                    push_mylist(&ui, &mut app);
                                    push_status(&ui, &app);
                                }
                                Err(_) => {
                                    app.status_text = "保存失败，详情可查看错误日志".to_string();
                                    sync_metadata_edit_ui(&ui, &app);
                                    push_status(&ui, &app);
                                }
                            }
                        }
                    }
                    WorkerResult::LocalMetadataPic { seq, result } => {
                        let ok = result.is_ok();
                        app.metadata_match_pic_done(seq, result);
                        if seq == app.metadata_edit_seq {
                            sync_metadata_edit_ui(&ui, &app);
                            app.status_text = if ok { "封面匹配成功🎉" } else { "在线匹配封面失败" }.to_string();
                            push_status(&ui, &app);
                        }
                    }
                    WorkerResult::LocalMetadataLyric { seq, result } => {
                        let ok = result.is_ok();
                        app.metadata_match_lyric_done(seq, result);
                        if seq == app.metadata_edit_seq {
                            sync_metadata_edit_ui(&ui, &app);
                            app.status_text = if ok { "歌词匹配成功🎉" } else { "在线歌词匹配失败" }.to_string();
                            push_status(&ui, &app);
                        }
                    }
                    WorkerResult::ToggleSourceSearch { seq, result } => {
                        match result {
                            Ok(raw) => app.apply_toggle_source_search(seq, raw),
                            Err(_) => app.fail_toggle_source_search(seq),
                        }
                        if seq == app.toggle_source_seq {
                            sync_toggle_source_ui(&ui, &app);
                        }
                    }
                    WorkerResult::DeepLinkSearchPlay { play_later, result, .. } => {
                        if let Some(music) = result {
                            let should_next = !play_later && app.current_music.is_some();
                            app.add_deep_link_temp_music(music, !play_later);
                            if should_next {
                                deep_link_track_next(&ui, &mut app, &poll_tx);
                            }
                        }
                    }
                    WorkerResult::DeepLinkSonglist { result, .. } => {
                        let index = app.deep_link_songlist_index.take();
                        let source = app.deep_link_songlist_source.take().unwrap_or_default();
                        let link_id = app.deep_link_songlist_id.take().unwrap_or_default();
                        if let Ok((first, all)) = result {
                            let all_songs = if all.is_empty() { first.clone() } else { all };
                            let list_id = format!("{source}__{link_id}");
                            let should_first = match index {
                                None => true,
                                Some(i) => first.len() as i64 > i,
                            };
                            if should_first {
                                if !first.is_empty() {
                                    let _ = {
                                        let AppController { list, data, .. } = &mut *app;
                                        list.set_temp_list(data, &list_id, &first)
                                    };
                                    let idx = clamp_play_index(first.len(), index);
                                    if let Some(req) = app.prepare_play_from_list(first.clone(), idx, Some(crate::config::constant::LIST_IDS_TEMP)) {
                                        apply_playback_started(&ui, &mut app);
                                        let _ = dispatch_play(&ui, &mut app, &poll_tx, Some(req));
                                    }
                                }
                                let meta_matches = app.list.state.temp_list_meta.get("id").and_then(Value::as_str) == Some(list_id.as_str());
                                if meta_matches {
                                    let _ = {
                                        let AppController { list, data, .. } = &mut *app;
                                        list.set_temp_list(data, &list_id, &all_songs)
                                    };
                                }
                            } else {
                                let _ = {
                                    let AppController { list, data, .. } = &mut *app;
                                    list.set_temp_list(data, &list_id, &all_songs)
                                };
                                let idx = clamp_play_index(all_songs.len(), index);
                                if let Some(req) = app.prepare_play_from_list(all_songs, idx, Some(crate::config::constant::LIST_IDS_TEMP)) {
                                    apply_playback_started(&ui, &mut app);
                                    let _ = dispatch_play(&ui, &mut app, &poll_tx, Some(req));
                                }
                            }
                        }
                    }
                }
            }

            // 1.5) 消费通知栏自定义按钮事件（桌面歌词开关、播放模式轮换）
            {
                let actions = plugins::android_player::consume_pending_actions();
                if !actions.is_empty() {
                    let mut app = controller.borrow_mut();
                    for action in actions {
                        handle_notification_action(&ui, &mut app, action);
                    }
                }
            }

            // 2) 刷新音源运行状态
            let tick = poll_state.borrow().0 + 1;
            poll_state.borrow_mut().0 = tick;
            // 音源健康页 30s 静默自动刷新（240ms × 125 ≈ 30s，与 tick 120ms 实际约 30s）
            if tick % 250 == 0 && ui.get_current_tab() == 6 {
                let mut app = controller.borrow_mut();
                if !app.health_config_open {
                    app.auto_refresh_health_snapshot();
                    let report = app.refresh_health_report();
                    ui.set_health_text(report.into());
                    push_health_ui(&ui, &app);
                }
            }
            {
                let mut app = controller.borrow_mut();
                if tick % 5 == 0 {
                    app.refresh_runtime();
                    if ui.get_current_tab() == 6 {
                        app.load_health_lines();
                        ui.set_health_text(format!(
                            "{}\n\n{}",
                            source_summary_text(&app),
                            app.health_lines.join("\n")
                        ).into());
                    }
                }
                // 3) 轮询 Media3 状态
                let text = plugins::android_player::get_state_json();
                if let Ok(state) = serde_json::from_str::<Value>(&text) {
                    let connected = state.get("connected").and_then(Value::as_bool).unwrap_or(false);
                    let is_playing = state.get("isPlaying").and_then(Value::as_bool).unwrap_or(false);
                    let playback_state = state.get("playbackState").and_then(Value::as_i64).unwrap_or(1);
                    let current_media_id = state
                        .get("currentMediaId")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let position = state.get("position").and_then(Value::as_f64).unwrap_or(0.0);
                    let duration = state.get("duration").and_then(Value::as_f64).unwrap_or(0.0)
                        .max(interval_to_ms(app.current_music.as_ref().and_then(|m| m.get("interval"))) as f64);
                    let progress = if duration > 0.0 {
                        (position / duration).clamp(0.0, 1.0) as f32
                    } else {
                        0.0
                    };
                    ui.set_connected(connected);
                    ui.set_is_playing(is_playing);
                    if tick % 8 == 0 {
                        app.play_count_sync(is_playing, chrono::Utc::now().timestamp_millis());
                        if ui.get_current_tab() == 5 {
                            push_setting_home_status(&ui, &app);
                        }
                    }
                    app.timeout_exit_tick(is_playing);
                    // B27 PlayDetail Lyric.tsx：拖动暂停自动滚动 3 秒 + PlayLine 进度线。
                    {
                        let mut st = lyric_playline_state.borrow_mut();
                        if st.generation != app.lyric_generation {
                            st.reset_lyrics(app.lyric_lines.len(), app.lyric_generation);
                            ui.set_lyric_scroll_paused(false);
                            ui.set_lyric_playline_visible(false);
                            ui.set_lyric_playline_time("00:00".into());
                        }
                        let tick = st.tick(chrono::Utc::now().timestamp_millis());
                        let paused = st.is_scroll_paused();
                        if ui.get_lyric_scroll_paused() != paused {
                            ui.set_lyric_scroll_paused(paused);
                        }
                        if ui.get_lyric_playline_visible() != st.visible {
                            ui.set_lyric_playline_visible(st.visible);
                        }
                        if tick == crate::core::player::lyric_playline::LyricPlayLineTick::ResumeScroll
                            && is_playing
                        {
                            let token = ui.get_lyric_scroll_token().wrapping_add(1);
                            ui.set_lyric_scroll_token(token);
                        }
                    }
                    if let Some(action) = app.take_track_fade_action() {
                        dispatch_track_action_now(&ui, &mut app, &job_tx, action);
                    }
                    sync_timeout_exit_ui(&ui, &mut app);
                    app.play_progress_now_ms = position;
                    app.play_progress_max_ms = duration;
                    if !app.loading_url && app.current_music.is_some() {
                        // 对应 B27 playProgressChanged → preloadNextMusic.ts：
                        // 时长 >10s、距结尾 <10s 且尚无预加载信息时发起后台下一首预加载。
                        if let Some(req) = app.on_play_progress_changed(
                            position / 1000.0,
                            duration / 1000.0,
                        ) {
                            let _ = poll_tx.send(WorkerJob::PreloadNext {
                                seq: req.seq,
                                music_info: req.music_info,
                            });
                        }
                    }
                    if is_playing && app.current_music.is_some() && !app.loading_url {
                        let save_enabled = app
                            .setting
                            .get("player.isSavePlayTime")
                            .map(js_truthy)
                            .unwrap_or(true);
                        let is_temp = app.queue_list_id.is_none()
                            || app.queue_list_id.as_deref() == Some(crate::config::constant::LIST_IDS_TEMP);
                        if save_enabled && !is_temp {
                            let now_ms = chrono::Utc::now().timestamp_millis();
                            if now_ms - app.last_progress_save_at_ms >= 2000 {
                                app.save_play_progress(now_ms);
                            }
                        }
                    }
                    ui.set_progress(progress);
                    ui.set_position_text(format_time(position).into());
                    if duration > 0.0 {
                        ui.set_duration_text(format_time(duration).into());
                    }
                    // 歌词联动
                    if app.current_music.is_some() {
                        let (prev, cur, next) = app.lyric_at(position);
                        ui.set_lyric_prev(prev.into());
                        ui.set_lyric_line(cur.clone().into());
                        ui.set_lyric_next(next.into());
                        ui.set_player_bar_status(if is_playing { cur.clone() } else { app.player_status_text.clone() }.into());
                        if ui.get_lyric_row_count() != app.lyric_lines.len() as i32
                            || ui.get_lyric_active_index() != app.lyric_index as i32
                        {
                            push_lyric_ui(&ui, &app);
                        }
                        // 对应原版 onLyricLinePlay → updateRemoteLyric：歌词行变化时刷新通知栏/蓝牙标题。
                        if !app.lyric_lines.is_empty() {
                            let line = if cur.is_empty() && !is_playing {
                                None
                            } else {
                                Some(cur.as_str())
                            };
                            if app.last_remote_lyric.as_deref() != line {
                                app.update_remote_lyric(line);
                            }
                        }
                    }
                    // B27 PlaybackTrackChanged 进入 default 占位轨：立即 pause，触发 playerEnded → playNext(true)。
                    let mut temp_triggered = false;
                    if !current_media_id.is_empty()
                        && crate::core::player::control::is_temp_track_id(Some(current_media_id.as_str()))
                        && app.current_music.is_some()
                        && !app.loading_url
                    {
                        let mut last_temp = last_handled_temp_id.borrow_mut();
                        if *last_temp != current_media_id {
                            *last_temp = current_media_id.clone();
                            temp_triggered = true;
                            plugins::android_player::pause();
                            app.status_text = app.i18n_text("player__end");
                            ui.set_is_playing(false);
                            push_status(&ui, &app);
                            if !app.timeout_exit_is_played_stop {
                                request_track_action(
                                    &ui,
                                    &mut app,
                                    &job_tx,
                                    crate::app_controller::PendingTrackAction::Next { manual: false },
                                );
                            }
                        }
                    }
                    // 播放结束自动切下一首（尊重播放模式；单轨/异常队列的兜底路径）
                    let mut handled = poll_state.borrow().1;
                    if temp_triggered {
                        handled = true;
                    } else if is_playing || playback_state != 4 {
                        if playback_state != 4 {
                            handled = false;
                        }
                    } else if !handled && app.current_music.is_some() && !app.loading_url {
                        handled = true;
                        if app.timeout_exit_is_played_stop {
                            // B27 init/player/player.ts handleEnded：isPlayedStop 时只提示播完，不自动下一首。
                            app.status_text = app.i18n_text("player__end");
                            ui.set_is_playing(false);
                            push_status(&ui, &app);
                        } else {
                            request_track_action(
                                &ui,
                                &mut app,
                                &job_tx,
                                crate::app_controller::PendingTrackAction::Next { manual: false },
                            );
                        }
                    }
                    poll_state.borrow_mut().1 = handled;
                }
            }
            // 3) 自动重试到期任务派发（1s/3s/9s 退避）
            {
                let mut app = controller.borrow_mut();
                dispatch_due_download_retries(&ui, &mut app, &poll_tx);
            }
        },
    );
    crate::core::startup_diag::trace("run_ui", "entering Slint event loop");
    let result = ui.run();
    match &result {
        Ok(()) => crate::core::startup_diag::trace("run_ui", "Slint event loop exited normally"),
        Err(err) => crate::core::startup_diag::record_fatal("run_ui", &format!("Slint event loop failed: {err}")),
    }
    drop(timer);
    result
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub fn android_main(app: slint::android::AndroidApp) {
    crate::core::startup_diag::init_android_logging();
    crate::core::startup_diag::trace("android_main", "enter");
    let internal_data = app.internal_data_path();
    crate::core::startup_diag::trace(
        "android_main",
        if internal_data.is_some() {
            "internal_data_path ready"
        } else {
            "internal_data_path unavailable"
        },
    );
    crate::core::startup_diag::init(internal_data.as_deref());
    if let Some(files_dir) = internal_data {
        let _ = APP_FILES_DIR.set(files_dir.clone());
        match init_app_storage(files_dir.join("lx-music-storage")) {
            Ok(_) => crate::core::startup_diag::trace("android_main", "storage ready"),
            Err(err) => {
                log::error!("init storage failed: {err}");
                crate::core::startup_diag::record_fatal("android_main", &format!("init storage failed: {err}"));
            }
        }
    } else {
        log::error!("android internal_data_path unavailable; storage not initialized");
    }
    // 原版 playerInitial 只在首次初始化播放器时读取 player.cacheSize（修改后重启生效）。
    let cache_size_mb = app_storage()
        .and_then(|storage| {
            let data = crate::core::data_store::DataStore::new(storage.clone());
            let mut common = crate::core::common::CommonCore::new();
            match common.init_setting(&data) {
                Ok(_) => Some(crate::app_controller::cache_size_mb_from_value(
                    common.setting.setting.get("player.cacheSize"),
                )),
                Err(err) => {
                    log::warn!("read cache setting failed: {err}");
                    None
                }
            }
        })
        .unwrap_or(1024);
    crate::core::startup_diag::trace("android_main", &format!("cache size = {cache_size_mb} MB"));
    let player_ok = plugins::android_player::init_from_app(&app, cache_size_mb);
    let lyric_ok = plugins::desktop_lyric::init_from_app(&app);
    let permission_ok = plugins::permissions::init_from_app(&app);
    crate::core::startup_diag::trace(
        "android_main",
        &format!("jni bridges: player={player_ok} desktop_lyric={lyric_ok} permissions={permission_ok}"),
    );
    crate::core::startup_diag::trace("android_main", "calling slint::android::init");
    if let Err(err) = slint::android::init(app) {
        log::error!("slint android init failed: {err}");
        crate::core::startup_diag::record_fatal("android_main", &format!("slint android init failed: {err}"));
        return;
    }
    crate::core::startup_diag::trace("android_main", "slint android init ready; entering run_ui");
    if let Err(err) = run_ui() {
        log::error!("slint run failed: {err}");
        crate::core::startup_diag::record_fatal("android_main", &format!("run_ui failed: {err}"));
    }
    crate::core::startup_diag::trace("android_main", "exit");
}

#[cfg(test)]
mod navigation_smoke_tests {
    use crate::core::init::deeplink::{parse_link, DeepLinkAction};

    const UI: &str = include_str!("../ui/main.slint");

    /// B-01：B27 注册 8 个路由。定制版按边界移除 Comment / SyncMode，其余 6 个
    /// （Home + PlayDetail + SonglistDetail + Version/Pact/License）在 Slint 主界面
    /// 均有独立可见面；同时验证 4 类深链入口仍可解析。
    #[test]
    fn b27_route_surfaces_and_deeplink_entries_smoke() {
        assert!(UI.contains("export component MainWindow"));
        for surface in [
            "if root.player-detail-open",
            "if root.show-songlist-detail",
            "if root.update-modal-open",
            "if root.pact-modal-open",
            "if root.license-modal-open",
        ] {
            assert!(UI.contains(surface), "missing Slint route surface: {surface}");
        }
        // 定制版已移除的 Comment / SyncMode 路由不得以隐藏页面形式残留。
        for removed in ["comment-page", "sync-mode-modal", "show-comment", "show-sync"] {
            assert!(!UI.contains(removed), "removed route leaked: {removed}");
        }

        assert_eq!(
            parse_link("lxmusic://player/togglePlay").unwrap(),
            DeepLinkAction::Player("togglePlay".into())
        );
        assert!(matches!(
            parse_link("lxmusic://songlist/play/kw/https%3A%2F%2Fexample.com%2Fp/1").unwrap(),
            DeepLinkAction::SonglistPlay { .. }
        ));
        assert!(matches!(
            parse_link("lxmusic://music/searchPlay/%E5%91%A8%E6%9D%B0%E4%BC%A6%20%E6%99%B4%E5%A4%A9").unwrap(),
            DeepLinkAction::MusicSearchPlay { .. }
        ));
        assert!(matches!(
            parse_link("content://media/external/audio/1").unwrap(),
            DeepLinkAction::File(_)
        ));
        assert_eq!(
            parse_link("lxmusic://player/unknown").unwrap(),
            DeepLinkAction::Noop
        );
    }
}