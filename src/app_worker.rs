//! 后台工作线程：把搜索、榜单、歌单详情、在线取链/歌词/封面等阻塞操作
//! 移出 Slint UI 线程，结果经通道回主线程应用（对应原版异步 Promise 到商店的更新）。

use std::fs;
use std::path::PathBuf;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};

use crate::core::hot_search::HotSearchCore;
use crate::core::leaderboard::LeaderboardCore;
use crate::core::music::local::{get_lyric_info, get_pic_url, FsLocalMediaProvider};
use crate::core::music::online::{
    MusicUrlOutcome, OnlineCallbacks, OnlineMusicService,
};
use crate::core::runtime_log::RuntimeLog;
use crate::core::api_source::ApiInitPromiseWaiter;
use crate::core::builtin_source::parse_source_version;
use crate::core::source_update::{
    body_parses_to_non_string_json, evaluate_source_integrity, parse_source_manifest,
    select_latest_candidate, source_update_manifest_urls, SourceIntegrityOutcome, SourceManifest,
    SourceUpdateFetchError, SOURCE_SWITCH_INIT_TIMEOUT_MS, SOURCE_UPDATE_MAX_SIZE,
    SOURCE_UPDATE_MIN_SIZE, SOURCE_UPDATE_TIMEOUT_MS, SOURCE_UPDATE_URLS,
};
use crate::core::local_media::{format_play_time_for_metadata, read_metadata};
use crate::core::local_media_tags::{
    read_lyric_tag, read_pic_to_cache, write_lyric_tag, write_metadata_tags, write_pic_tag,
};
use crate::utils::lrc_tools::{build_lyrics, LyricInfo};
use crate::core::search::music::SearchMusicCore;
use crate::core::search::songlist::SearchSonglistCore;
use crate::core::songlist::SonglistCore;
use crate::utils::music_sdk::{tip_search, SdkHttp};

pub enum WorkerJob {
    SearchSongs {
        seq: u64,
        query: String,
        source: String,
        page: u32,
    },
    SearchSonglists {
        seq: u64,
        query: String,
        source: String,
        page: u32,
    },
    HotSearch {
        source: String,
    },
    /// 搜索框联想词：后台线程按原版 `debounceTipSearch` 防抖 200ms 后请求当前源。
    SearchTips {
        query: String,
        source: String,
    },
    /// 歌单广场标签列表（对应原 `getTags(source)`）。
    SonglistTags {
        seq: u64,
        source: String,
    },
    /// 歌单广场列表（对应原 `SongList/List.tsx` loadList/handleLoadMore/handleRefresh）。
    SonglistList {
        seq: u64,
        source: String,
        sort_id: String,
        tag_id: String,
        page: u32,
        reset_info: bool,
        is_refresh: bool,
    },
    /// 对应 `Leaderboard/Vertical` getBoardsList / SourceSelector 切源 / 切换榜单查名称。
    LeaderboardBoards {
        seq: u64,
        source: String,
        select_mode: String,
    },
    /// 对应 `Leaderboard/MusicList.tsx` loadList / handleLoadMore / handleRefresh 分页加载。
    LeaderboardDetail {
        seq: u64,
        source: String,
        id: String,
        page: u32,
        reset_detail: bool,
        is_refresh: bool,
    },
    /// 对应 `Leaderboard/listAction.ts` getListDetailAll（播放全部 / 新建收藏 / 更新收藏）。
    LeaderboardAll {
        purpose: LeaderboardAllPurpose,
        id: String,
        is_refresh: bool,
    },
    /// 对应 `handlePlay` 中初始列表为空时的 `await getListDetail(id, 1)`。
    LeaderboardPlayFirst {
        id: String,
        list_id: String,
        index: usize,
    },
    /// 歌单详情分页加载（对应原 `SonglistDetail/MusicList.tsx` loadList/handleLoadMore）。
    SonglistDetail {
        seq: u64,
        source: String,
        id: String,
        page: u32,
        reset_detail: bool,
        is_refresh: bool,
    },
    /// 歌单详情相关的全量拉取：播放全部补全临时列表 / 收藏新歌单 / 更新已收藏歌单。
    SonglistAll {
        purpose: SonglistAllPurpose,
        source: String,
        id: String,
        is_refresh: bool,
    },
    /// 歌单封面：对应原版 <Image source={{ uri: item.img }} /> 的远程图片加载（按 URL 下载缓存到本地）。
    FetchSonglistCovers {
        urls: Vec<String>,
    },
    Play {
        seq: u64,
        music_info: Value,
    },
    /// B27 preloadNextMusic.ts 后台取链/缓存校验/刷新（独立线程，不阻塞播放队列）。
    PreloadNext {
        seq: u64,
        music_info: Value,
    },
    Download {
        music_info: Value,
        quality: String,
        dir: String,
        file_name_template: String,
        max_task: usize,
        attempt_id: u64,
        cancel: Arc<AtomicBool>,
    },
    /// 列表菜单「添加本地歌曲」/「扫描下载目录」：扫描目录并解析本地音频元数据。
    ScanLocalMusic {
        list_id: String,
        list_name: String,
        dir: String,
    },
    /// MetadataEditModal.show：读取本地音频标签/封面/歌词。
    OpenLocalMetadata {
        seq: u64,
        file_path: String,
        cache_dir: String,
    },
    /// MetadataEditModal.handleUpdate：按差异写回标签/封面/歌词。
    SaveLocalMetadata {
        seq: u64,
        file_path: String,
        payload: Value,
    },
    /// MetadataForm.handleOnlineMatchPic。
    MatchLocalMetadataPic {
        seq: u64,
        music_info: Value,
        cache_dir: String,
    },
    /// MetadataForm.handleOnlineMatchLyric。
    MatchLocalMetadataLyric {
        seq: u64,
        music_info: Value,
        show_translation: bool,
        show_roma: bool,
    },
    /// MusicToggleModal.show：跨源按歌名/歌手搜索可替换候选。
    ToggleSourceSearch {
        seq: u64,
        name: String,
        singer: String,
    },
    /// 深链 `music/searchPlay`：按歌名/歌手跨源搜索（对应 getOtherSource）。
    DeepLinkSearchPlay {
        seq: u64,
        music_info: Value,
        play_later: bool,
    },
    /// 深链 `songlist/play`：并发/串行拉取歌单首页与全部歌曲。
    DeepLinkSonglist {
        seq: u64,
        source: String,
        id: String,
    },
    /// UserApiEditModal → ScriptImportOnline：在线获取自定义源脚本。
    FetchSourceScript {
        url: String,
    },
    /// 对应 Source.tsx「更新音源」：并发拉取 4 个脚本镜像并择优。
    CheckSourceUpdate,
    /// 确认升级前的同版本 manifest 完整性校验（并发 4 个 manifest 镜像）。
    VerifySourceUpdate {
        script: String,
        version: String,
    },
    /// 切源后等待 init 事件（上限 8 秒），由独立线程等待避免阻塞后台任务队列。
    WaitSourceReload {
        waiter: ApiInitPromiseWaiter,
    },
    /// 授权吊销清单联网刷新（对应原版 license 启动/打开时拉取 revoked.json）。
    RefreshLicenseRevoke {
        url: String,
    },
    /// 检查更新：并发/顺序探测版本源并选出最新版本信息。
    CheckVersion,
    /// 定制版：探测官方上游版本（4 源并行取最高）；show_modal_if_new 对应启动检测/设置页静默刷新。
    CheckOfficialVersion {
        show_modal_if_new: bool,
    },
    /// 在线更新：按镜像列表与保存路径列表下载 APK（>=5MiB 完整性校验，清理旧包）。
    DownloadUpdate {
        version: String,
        urls: Vec<String>,
        save_paths: Vec<String>,
    },
    /// 健康摘要上报：GitHub Issues 开 issue（对应原版 healthDigestUpload.doUpload/postIssue）。
    UploadHealthDigest {
        url: String,
        token: String,
        digest: crate::core::health_digest::HealthDigest,
    },
}

#[derive(Debug, Clone, Default)]
pub struct LocalScanSuccess {
    pub files: Vec<String>,
    pub infos: Vec<Value>,
    pub failed: Vec<String>,
}

#[derive(Debug, Clone)]
pub enum SonglistAllPurpose {
    PlayAll { list_id: String },
    CollectNew { source: String, list_id: String, name: String },
    SyncList { user_list_id: String, list_name: String },
}

#[derive(Debug, Clone)]
pub enum LeaderboardAllPurpose {
    PlayAll {
        list_id: String,
        started: bool,
        index: usize,
    },
    CollectNew {
        source: String,
        board_id: String,
        name: String,
    },
    SyncList {
        user_list_id: String,
        list_name: String,
    },
}

pub struct PlaySuccess {
    pub outcome: MusicUrlOutcome,
    pub lyric: Option<Value>,
    pub pic: Option<String>,
    pub pic_local: Option<String>,
}

pub enum WorkerResult {
    SearchSongs {
        seq: u64,
        query: String,
        source: String,
        page: u32,
        has_more: bool,
        result: Result<Vec<Value>, String>,
    },
    SearchSonglists {
        seq: u64,
        query: String,
        source: String,
        page: u32,
        has_more: bool,
        result: Result<Vec<Value>, String>,
    },
    HotSearch {
        source: String,
        list: Vec<String>,
    },
    SearchTips {
        query: String,
        source: String,
        list: Vec<String>,
    },
    SonglistTags {
        seq: u64,
        source: String,
        result: Result<Value, String>,
    },
    SonglistList {
        seq: u64,
        source: String,
        sort_id: String,
        tag_id: String,
        page: u32,
        has_more: bool,
        result: Result<Vec<Value>, String>,
    },
    LeaderboardBoards {
        seq: u64,
        source: String,
        select_mode: String,
        result: Result<Vec<Value>, String>,
    },
    LeaderboardDetail {
        seq: u64,
        source: String,
        id: String,
        page: u32,
        result: Result<Value, String>,
    },
    LeaderboardAll {
        purpose: LeaderboardAllPurpose,
        result: Result<Vec<Value>, String>,
    },
    LeaderboardPlayFirst {
        id: String,
        list_id: String,
        index: usize,
        result: Result<Vec<Value>, String>,
    },
    SonglistDetail {
        seq: u64,
        source: String,
        id: String,
        page: u32,
        has_more: bool,
        result: Result<(Vec<Value>, Value), String>,
    },
    SonglistAll {
        purpose: SonglistAllPurpose,
        result: Result<Vec<Value>, String>,
    },
    /// 歌单封面下载结果：url -> 本地缓存文件路径（失败项不返回，保留占位）。
    SonglistCovers {
        requested: Vec<String>,
        entries: Vec<(String, String)>,
    },
    Play {
        seq: u64,
        music_info: Value,
        result: Result<PlaySuccess, String>,
    },
    PreloadNext {
        seq: u64,
        result: Result<String, String>,
    },
    SourceScript {
        url: String,
        result: Result<String, String>,
    },
    SourceUpdateChecked {
        result: Result<(String, String), SourceUpdateFetchError>,
    },
    SourceUpdateVerified {
        ok: bool,
    },
    /// None = 8 秒超时未等到 init；Some(false) = 明确加载失败；Some(true) = 就绪。
    SourceReloadDone {
        result: Option<bool>,
    },
    LicenseRevoke {
        result: Result<String, String>,
    },
    VersionInfo {
        result: Result<Option<Value>, String>,
    },
    OfficialVersionInfo {
        result: Result<String, String>,
        show_modal_if_new: bool,
    },
    UpdateDownloadProgress {
        current: f64,
        total: f64,
    },
    UpdateDownload {
        result: Result<String, String>,
    },
    HealthDigestUpload {
        digest: crate::core::health_digest::HealthDigest,
        ok: bool,
        status: Option<u16>,
        error: Option<String>,
    },
    DownloadProgress {
        music_info: Value,
        quality: String,
        attempt_id: u64,
        downloaded: f64,
        total: f64,
        speed: String,
    },
    Download {
        music_info: Value,
        quality: String,
        attempt_id: u64,
        result: Result<String, String>,
    },
    LocalScanMusic {
        list_id: String,
        list_name: String,
        result: Result<LocalScanSuccess, String>,
    },
    /// 本地扫描阶段 1：已拿到待扫描文件列表，UI 先插入占位歌曲并 toast 临时添加提示。
    LocalScanFiles {
        list_id: String,
        files: Vec<String>,
    },
    /// 本地扫描阶段 2：每 10 个文件一批解析元数据后回传，UI 渐进替换占位信息。
    LocalScanBatch {
        list_id: String,
        infos: Vec<Value>,
        failed: Vec<String>,
    },
    LocalMetadataLoaded {
        seq: u64,
        result: Result<Value, String>,
    },
    LocalMetadataSaved {
        seq: u64,
        result: Result<Value, String>,
    },
    LocalMetadataPic {
        seq: u64,
        result: Result<String, String>,
    },
    LocalMetadataLyric {
        seq: u64,
        result: Result<String, String>,
    },
    ToggleSourceSearch {
        seq: u64,
        result: Result<Vec<Value>, String>,
    },
    DeepLinkSearchPlay {
        seq: u64,
        play_later: bool,
        result: Option<Value>,
    },
    DeepLinkSonglist {
        seq: u64,
        result: Result<(Vec<Value>, Vec<Value>), String>,
    },
}

pub fn spawn_worker(
    online: Arc<OnlineMusicService>,
    http: Arc<dyn SdkHttp>,
    download_dir: PathBuf,
    runtime_log: RuntimeLog,
) -> (Sender<WorkerJob>, Receiver<WorkerResult>) {
    let (job_tx, job_rx) = mpsc::channel::<WorkerJob>();
    let (res_tx, res_rx) = mpsc::channel::<WorkerResult>();
    let _ = thread::Builder::new()
        .name("lx-app-worker".to_string())
        .spawn(move || worker_loop(job_rx, res_tx, online, http, download_dir, runtime_log));
    (job_tx, res_rx)
}

/// 把取链/歌词/封面等在线调用中的播放诊断写入 diagnose.log（对应原版 log.diagnose）。
struct WorkerOnlineCallbacks<'a> {
    runtime_log: &'a RuntimeLog,
}

impl OnlineCallbacks for WorkerOnlineCallbacks<'_> {
    fn on_diagnose(&self, message: &str) {
        self.runtime_log.diagnose(message);
    }
}

async fn fetch_source_update_candidate(
    client: &reqwest::Client,
    url: &'static str,
) -> Result<String, SourceUpdateFetchError> {
    let response = client.get(url).send().await.map_err(|e| {
        if e.is_timeout() {
            SourceUpdateFetchError::Timeout
        } else {
            SourceUpdateFetchError::Other(format!("网络请求失败：{e}"))
        }
    })?;
    if response.status() != reqwest::StatusCode::OK {
        return Err(SourceUpdateFetchError::Http(response.status().as_u16()));
    }
    let body = response.text().await.map_err(|e| {
        if e.is_timeout() {
            SourceUpdateFetchError::Timeout
        } else {
            SourceUpdateFetchError::Other(format!("读取响应失败：{e}"))
        }
    })?;
    // 对应 httpFetch：响应若被解析成 JSON 非字符串对象，body 不再是 string。
    if body_parses_to_non_string_json(&body) {
        return Err(SourceUpdateFetchError::NotManifest);
    }
    // 原版用 response.body.length（UTF-16 码元数）判断上下限。
    let units = body.encode_utf16().count();
    if units > SOURCE_UPDATE_MAX_SIZE {
        return Err(SourceUpdateFetchError::TooLarge);
    }
    if units < SOURCE_UPDATE_MIN_SIZE || parse_source_version(&body).is_empty() {
        return Err(SourceUpdateFetchError::BadScript);
    }
    Ok(body)
}

/// 并发拉取 4 个脚本镜像；任一失败只记录，全部结束后按版本取最高脚本。
fn run_check_source_update() -> Result<(String, String), SourceUpdateFetchError> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| SourceUpdateFetchError::Other(format!("初始化网络请求失败：{e}")))?;
    rt.block_on(async {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_millis(SOURCE_UPDATE_TIMEOUT_MS))
            .build()
            .map_err(|e| SourceUpdateFetchError::Other(format!("初始化网络请求失败：{e}")))?;
        let mut handles = Vec::new();
        for url in SOURCE_UPDATE_URLS {
            let client = client.clone();
            handles.push(tokio::spawn(async move {
                fetch_source_update_candidate(&client, url).await
            }));
        }
        let mut candidates = Vec::new();
        let mut failures = Vec::new();
        for handle in handles {
            match handle.await {
                Ok(Ok(script)) => candidates.push(script),
                Ok(Err(err)) => failures.push(err),
                Err(err) => failures.push(SourceUpdateFetchError::Other(err.to_string())),
            }
        }
        if let Some(best) = select_latest_candidate(&candidates) {
            return Ok(best);
        }
        Err(failures
            .last()
            .cloned()
            .unwrap_or(SourceUpdateFetchError::BadScript))
    })
}

async fn fetch_source_update_manifest(
    client: &reqwest::Client,
    url: String,
) -> Option<SourceManifest> {
    let response = client.get(&url).send().await.ok()?;
    if response.status() != reqwest::StatusCode::OK {
        return None;
    }
    let body = response.text().await.ok()?;
    parse_source_manifest(&body)
}

/// 对应 verifySourceIntegrity：manifest 拉取失败/非 200/解析失败全部跳过（fail-open）；
/// 只要拿到同版本 manifest，就必须 size 与 sha256 全一致（fail-closed）。
fn run_verify_source_update(script: String, version: String) -> bool {
    let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else {
        return true;
    };
    rt.block_on(async move {
        let Ok(client) = reqwest::Client::builder()
            .timeout(Duration::from_millis(SOURCE_UPDATE_TIMEOUT_MS))
            .build()
        else {
            return true;
        };
        let mut handles = Vec::new();
        for url in source_update_manifest_urls() {
            let client = client.clone();
            handles.push(tokio::spawn(async move {
                fetch_source_update_manifest(&client, url).await
            }));
        }
        let mut manifests = Vec::new();
        for handle in handles {
            if let Ok(Some(manifest)) = handle.await {
                manifests.push(manifest);
            }
        }
        !matches!(
            evaluate_source_integrity(&script, &version, &manifests),
            SourceIntegrityOutcome::Failed
        )
    })
}

/// 预加载取链：对应原版 `getMusicUrl({ musicInfo, isRefresh, recordPlay: false })`，
/// 失败由调用方按 `.catch(() => '')` 处理为空 URL。
fn preload_fetch_url(
    online: &Arc<OnlineMusicService>,
    music_info: &Value,
    download_dir: &PathBuf,
    runtime_log: &RuntimeLog,
    is_refresh: bool,
) -> Result<String, String> {
    let cb = WorkerOnlineCallbacks { runtime_log };
    let is_download_item = music_info.get("progress").is_some()
        || music_info.pointer("/metadata/filePath").is_some();
    let is_local_music = music_info.get("source").and_then(Value::as_str) == Some("local");
    if is_download_item || is_local_music {
        let media = FsLocalMediaProvider {
            pic_cache_dir: download_dir.join("pic_cache").to_string_lossy().to_string(),
        };
        let files = crate::core::music::index::MediaFileProvider;
        crate::core::music::index::get_music_url(
            online,
            &media,
            &files,
            music_info,
            None,
            is_refresh,
            true,
            false,
            &cb,
        )
        .map_err(|err| err.message)
    } else {
        // context 传 None 且 recordPlay=false：健康统计自动归入 "preload" 上下文。
        online
            .get_music_url(music_info, None, is_refresh, true, false, None, &cb)
            .map(|outcome| outcome.url)
            .map_err(|err| err.message)
    }
}

/// 对应 B27 `preloadNextMusicUrl` 的取链、URL 缓存/HEAD 可用性校验与失活刷新。
/// 返回最终 URL（刷新分支返回刷新结果；空字符串表示无 URL/刷新失败）。
fn run_preload_next(
    online: &Arc<OnlineMusicService>,
    music_info: &Value,
    download_dir: &PathBuf,
    runtime_log: &RuntimeLog,
) -> Result<String, String> {
    runtime_log.debug(
        crate::utils::logger::LogLevel::Info,
        "Player",
        "preload next music url",
    );
    let url = preload_fetch_url(online, music_info, download_dir, runtime_log, false)
        .unwrap_or_default();
    if url.is_empty() {
        return Ok(String::new());
    }
    runtime_log.debug(
        crate::utils::logger::LogLevel::Info,
        "Player",
        &format!("preload url: {url}"),
    );
    let cached = crate::plugins::android_player::is_cached(&url);
    let available = matches!(
        crate::core::http_client::block_on(crate::core::http_client::check_url(
            &url,
            &json!({}),
            crate::app_controller::APP_VERSION,
        )),
        Ok(Ok(()))
    );
    if !cached && !available {
        let refreshed = preload_fetch_url(online, music_info, download_dir, runtime_log, true)
            .unwrap_or_default();
        runtime_log.debug(
            crate::utils::logger::LogLevel::Info,
            "Player",
            &format!("preload url refresh: {refreshed}"),
        );
        return Ok(refreshed);
    }
    Ok(url)
}

fn worker_loop(
    job_rx: Receiver<WorkerJob>,
    res_tx: Sender<WorkerResult>,
    online: Arc<OnlineMusicService>,
    http: Arc<dyn SdkHttp>,
    download_dir: PathBuf,
    runtime_log: RuntimeLog,
) {
    // 对应原版模块级单例状态（searchMusicState/searchSonglistState/hotSearchState），
    // 分页缓存、all 源 maxPages 与热搜缓存跨任务保留。
    let mut search_music_core = SearchMusicCore::new();
    let mut search_songlist_core = SearchSonglistCore::new();
    let mut hot_search_core = HotSearchCore::new();
    // 对应原版 core/songlist.ts 模块级缓存与 store/songlist/state：跨标签/排序/分页保留。
    let mut songlist_core = SonglistCore::new();
    // 对应原版 core/leaderboard.ts 模块级缓存与 store/leaderboard/state：跨源/榜单/分页保留。
    let mut leaderboard_core = LeaderboardCore::new();
    // 下载任务独立线程并发执行，主循环只负责排队/派发，避免阻塞播放与界面请求。
    let active_downloads = Arc::new(AtomicUsize::new(0));
    let mut pending_downloads: VecDeque<WorkerJob> = VecDeque::new();
    loop {
        // 按每个任务携带的 download.maxTask 上限启动排队中的下载。
        loop {
            let Some(WorkerJob::Download { max_task, .. }) = pending_downloads.front() else {
                break;
            };
            let limit = (*max_task).max(1);
            if active_downloads.load(Ordering::SeqCst) >= limit {
                break;
            }
            let Some(WorkerJob::Download {
                music_info,
                quality,
                dir,
                file_name_template,
                attempt_id,
                cancel,
                ..
            }) = pending_downloads.pop_front()
            else {
                break;
            };
            if cancel.load(Ordering::SeqCst) {
                // 排队期间已被暂停/删除：直接回传取消结果，UI 侧会按代次过滤。
                let _ = res_tx.send(WorkerResult::Download {
                    music_info,
                    quality,
                    attempt_id,
                    result: Err("CANCELLED".to_string()),
                });
                continue;
            }
            active_downloads.fetch_add(1, Ordering::SeqCst);
            let online = online.clone();
            let res_tx = res_tx.clone();
            let download_dir = download_dir.clone();
            let active = active_downloads.clone();
            let runtime_log = runtime_log.clone();
            thread::spawn(move || {
                let cb = WorkerOnlineCallbacks { runtime_log: &runtime_log };
                let target_dir = if dir.trim().is_empty() {
                    download_dir.clone()
                } else {
                    PathBuf::from(dir.trim())
                };
                let result = if cancel.load(Ordering::SeqCst) {
                    Err("CANCELLED".to_string())
                } else {
                    match online.get_music_url(
                        &music_info,
                        Some(&quality),
                        false,
                        true,
                        false,
                        Some("download"),
                        &cb,
                    ) {
                        Ok(_outcome) if cancel.load(Ordering::SeqCst) => Err("CANCELLED".to_string()),
                        Ok(outcome) => download_to_file(
                            &outcome.url,
                            &music_info,
                            &quality,
                            &target_dir,
                            &file_name_template,
                            &res_tx,
                            attempt_id,
                            cancel.clone(),
                        ),
                        Err(err) => Err(err.message),
                    }
                };
                let _ = res_tx.send(WorkerResult::Download {
                    music_info,
                    quality,
                    attempt_id,
                    result,
                });
                active.fetch_sub(1, Ordering::SeqCst);
            });
        }
        let job = match job_rx.recv_timeout(Duration::from_millis(40)) {
            Ok(job) => job,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        if matches!(job, WorkerJob::Download { .. }) {
            pending_downloads.push_back(job);
            continue;
        }
        if let WorkerJob::DownloadUpdate { version, urls, save_paths } = job {
            let res_tx = res_tx.clone();
            thread::spawn(move || {
                let result = download_new_version(&version, &urls, &save_paths, &res_tx);
                let _ = res_tx.send(WorkerResult::UpdateDownload { result });
            });
            continue;
        }
        let job = match job {
            WorkerJob::WaitSourceReload { waiter } => {
                let res_tx = res_tx.clone();
                thread::spawn(move || {
                    let result = waiter.wait_timeout(Duration::from_millis(
                        SOURCE_SWITCH_INIT_TIMEOUT_MS,
                    ));
                    let _ = res_tx.send(WorkerResult::SourceReloadDone { result });
                });
                continue;
            }
            WorkerJob::CheckSourceUpdate => {
                let res_tx = res_tx.clone();
                thread::spawn(move || {
                    let result = run_check_source_update();
                    let _ = res_tx.send(WorkerResult::SourceUpdateChecked { result });
                });
                continue;
            }
            WorkerJob::VerifySourceUpdate { script, version } => {
                let res_tx = res_tx.clone();
                thread::spawn(move || {
                    let ok = run_verify_source_update(script, version);
                    let _ = res_tx.send(WorkerResult::SourceUpdateVerified { ok });
                });
                continue;
            }
            WorkerJob::PreloadNext { seq, music_info } => {
                let res_tx = res_tx.clone();
                let online = online.clone();
                let download_dir = download_dir.clone();
                let runtime_log = runtime_log.clone();
                thread::spawn(move || {
                    let result = run_preload_next(&online, &music_info, &download_dir, &runtime_log);
                    let _ = res_tx.send(WorkerResult::PreloadNext { seq, result });
                });
                continue;
            }
            other => other,
        };
        let result = match job {
            WorkerJob::SearchSongs { seq, query, source, page } => {
                let result = search_music_core.search(http.as_ref(), &query, page, &source);
                // 对应原版 MusicList：`maxPage <= page` 置 end，否则 idle。
                let active_source = search_music_core.state.source.clone();
                let max_page = search_music_core
                    .state
                    .list_infos
                    .get(&active_source)
                    .and_then(|info| info.get("maxPage"))
                    .and_then(Value::as_f64)
                    .unwrap_or(f64::NAN);
                let has_more = !(max_page <= page as f64);
                WorkerResult::SearchSongs {
                    seq,
                    query,
                    source,
                    page,
                    has_more,
                    result,
                }
            }
            WorkerJob::SearchSonglists { seq, query, source, page } => {
                let result = search_songlist_core
                    .search(http.as_ref(), &query, page, &source)
                    .map_err(|err| err.to_string());
                // 对应原版 SonglistList：`maxPages[source] == page` 置 end，否则 idle。
                let active_source = search_songlist_core.state.source.clone();
                let max_page = search_songlist_core
                    .state
                    .max_pages
                    .get(&active_source)
                    .and_then(Value::as_f64)
                    .unwrap_or(f64::NAN);
                let has_more = max_page != page as f64;
                WorkerResult::SearchSonglists {
                    seq,
                    query,
                    source,
                    page,
                    has_more,
                    result,
                }
            }
            WorkerJob::HotSearch { source } => {
                let list = hot_search_core.get_list(http.as_ref(), &source);
                WorkerResult::HotSearch { source, list }
            }
            WorkerJob::SearchTips { query, source } => {
                // 原版 `debounceTipSearch` 200ms 尾随防抖；独立线程以免阻塞后续搜索/播放任务。
                let tx = res_tx.clone();
                let http = http.clone();
                let query_for_task = query.clone();
                let source_for_task = source.clone();
                let _ = thread::Builder::new()
                    .name("lx-search-tips".to_string())
                    .spawn(move || {
                        thread::sleep(Duration::from_millis(200));
                        let list = tip_search::search(
                            http.as_ref(),
                            &source_for_task,
                            &query_for_task,
                        )
                        .unwrap_or_default();
                        let _ = tx.send(WorkerResult::SearchTips {
                            query: query_for_task,
                            source: source_for_task,
                            list,
                        });
                    });
                continue;
            }
            WorkerJob::SonglistTags { seq, source } => {
                let result = songlist_core
                    .get_tags(http.as_ref(), &source)
                    .map_err(|err| err.to_string());
                WorkerResult::SonglistTags { seq, source, result }
            }
            WorkerJob::SonglistList {
                seq,
                source,
                sort_id,
                tag_id,
                page,
                reset_info,
                is_refresh,
            } => {
                // 原版 SongList/List.tsx：仅 loadList（切源/排序/标签/首次）先 setListInfo(clearList)，
                // handleLoadMore 与 handleRefresh 都不重置 listInfo。
                if reset_info {
                    songlist_core.set_list_info(&source, &tag_id, &sort_id);
                }
                let result = songlist_core
                    .get_list(http.as_ref(), &source, &tag_id, &sort_id, page, is_refresh)
                    .and_then(|info| {
                        let list_info = songlist_core.set_list(&info, &tag_id, &sort_id, page);
                        let max_page = list_info
                            .get("maxPage")
                            .and_then(Value::as_f64)
                            .unwrap_or(f64::NAN);
                        let has_more = max_page > page as f64;
                        Ok((extract_list(&list_info), has_more))
                    });
                match result {
                    Ok((list, has_more)) => WorkerResult::SonglistList {
                        seq,
                        source,
                        sort_id,
                        tag_id,
                        page,
                        has_more,
                        result: Ok(list),
                    },
                    Err(err) => {
                        // 原版 catch：若 `listInfo.list.length && page == 1` 则 clearList()。
                        // loadList 前 setListInfo 已清空 list，因此仅 refresh 失败会命中；翻页失败保留已加载列表。
                        let has_list = songlist_core
                            .state
                            .list_info
                            .get("list")
                            .and_then(Value::as_array)
                            .map(|items| !items.is_empty())
                            .unwrap_or(false);
                        if has_list && page == 1 {
                            songlist_core.clear_list();
                        }
                        WorkerResult::SonglistList {
                            seq,
                            source,
                            sort_id,
                            tag_id,
                            page,
                            has_more: false,
                            result: Err(err.to_string()),
                        }
                    }
                }
            }
            WorkerJob::LeaderboardBoards {
                seq,
                source,
                select_mode,
            } => {
                let result = leaderboard_core
                    .get_boards_list(&source)
                    .map(|value| extract_list(&value))
                    .map_err(|err| err.message);
                WorkerResult::LeaderboardBoards {
                    seq,
                    source,
                    select_mode,
                    result,
                }
            }
            WorkerJob::LeaderboardDetail {
                seq,
                source,
                id,
                page,
                reset_detail,
                is_refresh,
            } => {
                // 原版 MusicList.loadList：未命中 store 缓存时先 setListDetailInfo(id)（内部 clear）。
                if reset_detail {
                    leaderboard_core.set_list_detail_info(&id);
                }
                let result = leaderboard_core
                    .get_list_detail(http.as_ref(), &id, page, is_refresh)
                    .and_then(|detail| {
                        // 同步维护 worker 侧 store 状态（分页累加/失败清理判定与页面一致）。
                        leaderboard_core.set_list_detail(&detail, &id, page);
                        Ok(detail)
                    });
                match result {
                    Ok(detail) => WorkerResult::LeaderboardDetail {
                        seq,
                        source,
                        id,
                        page,
                        result: Ok(detail),
                    },
                    Err(err) => {
                        // 原版 catch：`if (listDetailInfo.list.length && page == 1) clearListDetail()`。
                        let has_list = leaderboard_core
                            .state
                            .list_detail_info
                            .get("list")
                            .and_then(Value::as_array)
                            .map(|items| !items.is_empty())
                            .unwrap_or(false);
                        if has_list && page == 1 {
                            leaderboard_core.clear_list_detail();
                        }
                        WorkerResult::LeaderboardDetail {
                            seq,
                            source,
                            id,
                            page,
                            result: Err(err.message),
                        }
                    }
                }
            }
            WorkerJob::LeaderboardAll {
                purpose,
                id,
                is_refresh,
            } => {
                let result = leaderboard_core
                    .get_list_detail_all(http.as_ref(), &id, is_refresh)
                    .map(|value| extract_list(&value))
                    .map_err(|err| err.message);
                WorkerResult::LeaderboardAll { purpose, result }
            }
            WorkerJob::LeaderboardPlayFirst {
                id,
                list_id,
                index,
            } => {
                let result = leaderboard_core
                    .get_list_detail(http.as_ref(), &id, 1, false)
                    .map(|detail| extract_list(&detail))
                    .map_err(|err| err.message);
                WorkerResult::LeaderboardPlayFirst {
                    id,
                    list_id,
                    index,
                    result,
                }
            }
            WorkerJob::SonglistDetail {
                seq,
                source,
                id,
                page,
                reset_detail,
                is_refresh,
            } => {
                // 原版 MusicList.loadList：先 clearListDetail() + setListDetailInfo(source,id)。
                if reset_detail {
                    songlist_core.set_list_detail_info(&source, &id);
                }
                let result = songlist_core
                    .get_list_detail(http.as_ref(), &id, &source, page, is_refresh)
                    .and_then(|detail| {
                        let list_info = songlist_core.set_list_detail(&detail, &id, page);
                        let max_page = list_info
                            .get("maxPage")
                            .and_then(Value::as_f64)
                            .unwrap_or(f64::NAN);
                        let has_more = max_page > page as f64;
                        let info = list_info
                            .get("info")
                            .cloned()
                            .unwrap_or_else(|| json!({}));
                        Ok((extract_list(&list_info), info, has_more))
                    });
                match result {
                    Ok((list, info, has_more)) => WorkerResult::SonglistDetail {
                        seq,
                        source,
                        id,
                        page,
                        has_more,
                        result: Ok((list, info)),
                    },
                    Err(err) => {
                        // 原版 catch：`if (songlistState.listDetailInfo.list.length && page == 1) clearListDetail()`。
                        let has_list = songlist_core
                            .state
                            .list_detail_info
                            .get("list")
                            .and_then(Value::as_array)
                            .map(|items| !items.is_empty())
                            .unwrap_or(false);
                        if has_list && page == 1 {
                            songlist_core.clear_list_detail();
                        }
                        WorkerResult::SonglistDetail {
                            seq,
                            source,
                            id,
                            page,
                            has_more: false,
                            result: Err(err.to_string()),
                        }
                    }
                }
            }
            WorkerJob::SonglistAll {
                purpose,
                source,
                id,
                is_refresh,
            } => {
                let result = songlist_core
                    .get_list_detail_all(http.as_ref(), &source, &id, is_refresh)
                    .map(|value| extract_list(&value))
                    .map_err(|err| err.to_string());
                WorkerResult::SonglistAll { purpose, result }
            }
            WorkerJob::FetchSonglistCovers { urls } => {
                let res_tx = res_tx.clone();
                let download_dir = download_dir.clone();
                thread::spawn(move || {
                    // 对应原版远程 Image 资源加载：同一 URL 复用本地缓存，失败项不写空占位。
                    let mut entries = Vec::new();
                    for url in &urls {
                        if let Ok(path) = cache_songlist_pic(url, &download_dir) {
                            entries.push((url.clone(), path));
                        }
                    }
                    // 无论成功与否都回传 requested，主线程据此释放 requesting 标记，失败项下次列表刷新可重试。
                    let _ = res_tx.send(WorkerResult::SonglistCovers { requested: urls, entries });
                });
                continue;
            }
            WorkerJob::Play { seq, music_info } => {
                let cb = WorkerOnlineCallbacks { runtime_log: &runtime_log };
                let is_download_item = music_info.get("progress").is_some()
                    || music_info.pointer("/metadata/filePath").is_some();
                let is_local_music = music_info.get("source").and_then(Value::as_str) == Some("local");
                let result = if is_download_item || is_local_music {
                    // 对应原版 core/music/download.ts / local.ts：下载项与本地歌曲直接用本地文件 URI 起播。
                    let media = FsLocalMediaProvider {
                        pic_cache_dir: download_dir.join("pic_cache").to_string_lossy().to_string(),
                    };
                    let files = crate::core::music::index::MediaFileProvider;
                    match crate::core::music::index::get_music_url(
                        &online,
                        &media,
                        &files,
                        &music_info,
                        None,
                        false,
                        true,
                        true,
                        &cb,
                    ) {
                        Ok(url) => {
                            let quality = music_info
                                .pointer("/metadata/quality")
                                .and_then(Value::as_str)
                                .or_else(|| music_info.pointer("/meta/quality").and_then(Value::as_str))
                                .unwrap_or("本地")
                                .to_string();
                            let lyric = get_lyric_info(&online, &media, &music_info, false, true, &cb)
                                .ok()
                                .map(|info| online.build_lyric_info_with_setting(&info));
                            let pic = get_pic_url(&online, &media, &music_info, None, false, true, &cb)
                                .ok()
                                .filter(|p| !p.is_empty());
                            let pic_local = pic.as_deref().and_then(|p| {
                                if let Some(path) = p.strip_prefix("file://") {
                                    Some(path.to_string())
                                } else {
                                    cache_play_pic(p, &music_info, &download_dir).ok()
                                }
                            });
                            let outcome = MusicUrlOutcome {
                                url,
                                music_info: music_info.clone(),
                                quality,
                                is_from_cache: false,
                                sub_source: String::new(),
                                sub_source_name: if is_download_item { "下载".to_string() } else { "本地".to_string() },
                                source_platform: if is_download_item { "download".to_string() } else { "local".to_string() },
                                fragment: false,
                                low_bitrate: false,
                                quality_confidence: "exact".to_string(),
                                quality_ceiling_applied: false,
                                requested_quality: String::new(),
                                attempts: Vec::new(),
                            };
                            Ok(PlaySuccess { outcome, lyric, pic, pic_local })
                        }
                        Err(err) => Err(err.message),
                    }
                } else {
                    let url_result = online.get_music_url(
                        &music_info,
                        None,
                        false,
                        true,
                        true,
                        Some("ui"),
                        &cb,
                    );
                    match url_result {
                        Ok(outcome) => {
                            let lyric = online
                                .get_lyric_info(&music_info, false, true, &cb)
                                .ok()
                                .map(|info| {
                                    online.save_cached_lyric(&music_info, &info);
                                    online.build_lyric_info_with_setting(&info)
                                });
                            let pic = online
                                .get_pic_url(&music_info, None, false, true, &cb)
                                .ok()
                                .filter(|p| !p.is_empty());
                            let pic_local = pic
                                .as_deref()
                                .and_then(|url| cache_play_pic(url, &music_info, &download_dir).ok());
                            Ok(PlaySuccess {
                                outcome,
                                lyric,
                                pic,
                                pic_local,
                            })
                        }
                        Err(err) => Err(err.message),
                    }
                };
                WorkerResult::Play {
                    seq,
                    music_info,
                    result,
                }
            }
            WorkerJob::ScanLocalMusic {
                list_id,
                list_name,
                dir,
            } => {
                let result = crate::core::local_media::scan_audio_files(&dir).map(|files| {
                    if !files.is_empty() {
                        let _ = res_tx.send(WorkerResult::LocalScanFiles {
                            list_id: list_id.clone(),
                            files: files.clone(),
                        });
                    }
                    let mut infos = Vec::new();
                    let mut failed = Vec::new();
                    // 对应原版 handleUpdateMusics：每批 10 个读取标签后节流回写，先占位再渐进替换。
                    for chunk in files.chunks(10) {
                        let mut batch_infos = Vec::new();
                        let mut batch_failed = Vec::new();
                        for path in chunk {
                            match crate::core::local_media::read_metadata(path) {
                                Some(meta) => batch_infos
                                    .push(crate::core::local_media::build_local_music_info(path, &meta)),
                                None => batch_failed.push(path.clone()),
                            }
                        }
                        if !batch_infos.is_empty() || !batch_failed.is_empty() {
                            let _ = res_tx.send(WorkerResult::LocalScanBatch {
                                list_id: list_id.clone(),
                                infos: batch_infos.clone(),
                                failed: batch_failed.clone(),
                            });
                        }
                        infos.extend(batch_infos);
                        failed.extend(batch_failed);
                    }
                    LocalScanSuccess {
                        files,
                        infos,
                        failed,
                    }
                });
                WorkerResult::LocalScanMusic {
                    list_id,
                    list_name,
                    result,
                }
            }
            WorkerJob::OpenLocalMetadata { seq, file_path, cache_dir } => {
                let result = (|| -> Result<Value, String> {
                    let meta = read_metadata(&file_path).ok_or_else(|| "read metadata failed".to_string())?;
                    let pic = read_pic_to_cache(&file_path, &cache_dir).unwrap_or_default();
                    let lyric = read_lyric_tag(&file_path);
                    let file_name = std::path::Path::new(&file_path)
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    Ok(json!({
                        "name": meta.name,
                        "singer": meta.singer,
                        "albumName": meta.album_name,
                        "pic": pic,
                        "lyric": lyric,
                        "interval": format_play_time_for_metadata(meta.interval),
                        "fileName": file_name,
                    }))
                })();
                WorkerResult::LocalMetadataLoaded { seq, result }
            }
            WorkerJob::SaveLocalMetadata { seq, file_path, payload } => {
                let result = (|| -> Result<Value, String> {
                    let orig = payload.get("original").cloned().unwrap_or(Value::Null);
                    let form = payload.get("form").cloned().unwrap_or(Value::Null);
                    let changed_text = payload.get("changedText").and_then(Value::as_bool).unwrap_or(false);
                    let changed_pic = payload.get("changedPic").and_then(Value::as_bool).unwrap_or(false);
                    let changed_lyric = payload.get("changedLyric").and_then(Value::as_bool).unwrap_or(false);
                    let name = form.get("name").and_then(Value::as_str).unwrap_or("");
                    let singer = form.get("singer").and_then(Value::as_str).unwrap_or("");
                    let album = form.get("albumName").and_then(Value::as_str).unwrap_or("");
                    let pic = form.get("pic").and_then(Value::as_str).unwrap_or("");
                    let lyric = form.get("lyric").and_then(Value::as_str).unwrap_or("");
                    if changed_text {
                        write_metadata_tags(&file_path, name, singer, album)?;
                    }
                    if changed_pic {
                        write_pic_tag(&file_path, pic)?;
                        let orig_pic = orig.get("pic").and_then(Value::as_str).unwrap_or("");
                        if !orig_pic.is_empty() && orig_pic != pic {
                            let _ = fs::remove_file(orig_pic);
                        }
                    }
                    if changed_lyric {
                        write_lyric_tag(&file_path, lyric)?;
                    }
                    Ok(form)
                })();
                WorkerResult::LocalMetadataSaved { seq, result }
            }
            WorkerJob::MatchLocalMetadataPic { seq, music_info, cache_dir } => {
                let result = (|| -> Result<String, String> {
                    let media = FsLocalMediaProvider { pic_cache_dir: cache_dir.clone() };
                    let cb = WorkerOnlineCallbacks { runtime_log: &runtime_log };
                    let url = get_pic_url(&online, &media, &music_info, None, false, true, &cb)
                        .map_err(|e| e.message)?;
                    fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;
                    let clean = url.split('?').next().unwrap_or(&url);
                    let mut ext = clean.rsplit('.').next().unwrap_or("jpeg").to_string();
                    if ext.len() > 5 || ext.contains('/') {
                        ext = "jpeg".to_string();
                    }
                    let out_path = std::path::Path::new(&cache_dir).join(format!(
                        "match_{}_{}.{}",
                        seq,
                        std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_nanos())
                            .unwrap_or(0),
                        ext
                    ));
                    let bytes = download_bytes(&url)?;
                    fs::write(&out_path, bytes).map_err(|e| e.to_string())?;
                    Ok(out_path.to_string_lossy().to_string())
                })();
                WorkerResult::LocalMetadataPic { seq, result }
            }
            WorkerJob::MatchLocalMetadataLyric { seq, music_info, show_translation, show_roma } => {
                let result = (|| -> Result<String, String> {
                    let cache_dir = download_dir.join("local-media-metadata").to_string_lossy().to_string();
                    let media = FsLocalMediaProvider { pic_cache_dir: cache_dir };
                    let cb = WorkerOnlineCallbacks { runtime_log: &runtime_log };
                    let info = get_lyric_info(&online, &media, &music_info, false, true, &cb)
                        .map_err(|e| e.message)?;
                    let lyric_info = LyricInfo {
                        lyric: info.get("lyric").and_then(Value::as_str).unwrap_or("").to_string(),
                        tlyric: info.get("tlyric").and_then(Value::as_str).map(str::to_string),
                        rlyric: info.get("rlyric").and_then(Value::as_str).map(str::to_string),
                        lxlyric: info.get("lxlyric").and_then(Value::as_str).map(str::to_string),
                    };
                    Ok(build_lyrics(&lyric_info, true, show_translation, show_roma))
                })();
                WorkerResult::LocalMetadataLyric { seq, result }
            }
            WorkerJob::ToggleSourceSearch { seq, name, singer } => {
                let raw = crate::utils::music_sdk::search_music(
                    &http,
                    &name,
                    if singer.is_empty() { None } else { Some(singer.as_str()) },
                    Some(""),
                    Some(25),
                );
                WorkerResult::ToggleSourceSearch { seq, result: Ok(raw) }
            }
            WorkerJob::DeepLinkSearchPlay { seq, music_info, play_later } => {
                let res_tx = res_tx.clone();
                let online = online.clone();
                thread::spawn(move || {
                    let result = online
                        .get_other_source_for_local(&music_info, false)
                        .ok()
                        .and_then(|list| list.into_iter().next());
                    let _ = res_tx.send(WorkerResult::DeepLinkSearchPlay { seq, play_later, result });
                });
                continue;
            }
            WorkerJob::DeepLinkSonglist { seq, source, id } => {
                let first = songlist_core
                    .get_list_detail(http.as_ref(), &id, &source, 1, false)
                    .map(|detail| extract_list(&detail));
                let all = songlist_core
                    .get_list_detail_all(http.as_ref(), &source, &id, false)
                    .map(|detail| extract_list(&detail));
                let result = match (first, all) {
                    (Ok(first), Ok(all)) => Ok((first, all)),
                    (Err(e), _) | (_, Err(e)) => Err(e.to_string()),
                };
                WorkerResult::DeepLinkSonglist { seq, result }
            }
            WorkerJob::FetchSourceScript { url } => {
                // 对应 httpFetch(url).promise => resp.body；脚本上限 9,000,000 字符由控制器判定。
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|e| format!("初始化网络请求失败：{e}"));
                let result = match rt {
                    Ok(rt) => rt.block_on(async {
                        let client = reqwest::Client::builder()
                            .timeout(std::time::Duration::from_secs(30))
                            .build()
                            .map_err(|e| format!("网络请求失败：{e}"))?;
                        let response = client
                            .get(&url)
                            .send()
                            .await
                            .map_err(|e| format!("网络请求失败：{e}"))?;
                        if !response.status().is_success() {
                            return Err(format!("HTTP {}", response.status()));
                        }
                        response.text().await.map_err(|e| format!("读取响应失败：{e}"))
                    }),
                    Err(err) => Err(err),
                };
                WorkerResult::SourceScript { url, result }
            }
            WorkerJob::RefreshLicenseRevoke { url } => {
                let result = crate::app_worker::fetch_text_url(&url, 15);
                WorkerResult::LicenseRevoke { result }
            }
            WorkerJob::CheckVersion => {
                use crate::core::version::{
                    parse_direct_version_info, parse_npm_version_info, pick_best_version_info,
                    version_info_sources, VersionSourceKind,
                };
                let mut results = Vec::new();
                for (url, kind) in version_info_sources() {
                    let Ok(body) = fetch_text_url(&url, 5) else { continue };
                    let info = match kind {
                        VersionSourceKind::Direct => parse_direct_version_info(&body),
                        VersionSourceKind::Npm => parse_npm_version_info(&body),
                    };
                    if let Some(info) = info {
                        results.push(info);
                    }
                }
                let result = if results.is_empty() {
                    Err("检查更新失败，请检查网络后重试".to_string())
                } else {
                    Ok(pick_best_version_info(results))
                };
                WorkerResult::VersionInfo { result }
            }
            WorkerJob::CheckOfficialVersion { show_modal_if_new } => {
                use crate::core::version::{
                    parse_official_version, pick_official_from_sources, OFFICIAL_VERSION_ADDRESSES,
                };
                let parsed: Vec<Option<String>> = std::thread::scope(|scope| {
                    let handles: Vec<_> = OFFICIAL_VERSION_ADDRESSES
                        .iter()
                        .map(|url| {
                            let url = url.to_string();
                            scope.spawn(move || {
                                fetch_text_url(&url, 5)
                                    .ok()
                                    .and_then(|body| parse_official_version(&body))
                            })
                        })
                        .collect();
                    handles
                        .into_iter()
                        .map(|h| h.join().ok().flatten())
                        .collect()
                });
                let result = pick_official_from_sources(parsed);
                WorkerResult::OfficialVersionInfo {
                    result,
                    show_modal_if_new,
                }
            }
            WorkerJob::UploadHealthDigest { url, token, digest } => {
                let title = crate::core::health_digest::digest_issue_title(&digest);
                let body = crate::core::health_digest::digest_issue_body(&digest);
                let payload = serde_json::json!({ "title": title, "body": body });
                let result = post_github_issue(&url, &token, &payload);
                match result {
                    Ok(status) => WorkerResult::HealthDigestUpload {
                        digest,
                        ok: status >= 200 && status < 300,
                        status: Some(status),
                        error: None,
                    },
                    Err(err) => WorkerResult::HealthDigestUpload {
                        digest,
                        ok: false,
                        status: None,
                        error: Some(err),
                    },
                }
            }
            WorkerJob::Download { .. }
            | WorkerJob::DownloadUpdate { .. }
            | WorkerJob::WaitSourceReload { .. }
            | WorkerJob::CheckSourceUpdate
            | WorkerJob::VerifySourceUpdate { .. }
            | WorkerJob::PreloadNext { .. } => unreachable!(),

        };
        if res_tx.send(result).is_err() {
            break;
        }
    }
}

fn extract_list(value: &Value) -> Vec<Value> {
    match value {
        Value::Array(items) => items.clone(),
        Value::Object(obj) => obj
            .get("list")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}


fn cache_play_pic(url: &str, music_info: &Value, download_dir: &PathBuf) -> Result<String, String> {
    let dir = download_dir.join("pic_cache");
    fs::create_dir_all(&dir).map_err(|e| format!("创建封面缓存目录失败：{e}"))?;
    let key = format!(
        "{}|{}",
        music_info.get("source").and_then(Value::as_str).unwrap_or(""),
        music_info.get("id").map(|v| match v {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        }).unwrap_or_default()
    );
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in key.as_bytes().iter().chain(url.as_bytes()) {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    let path = dir.join(format!("{hash:016x}.pic"));
    if path.exists() {
        return Ok(path.to_string_lossy().into_owned());
    }
    let bytes = download_bytes(url)?;
    if bytes.is_empty() {
        return Err("封面内容为空".to_string());
    }
    fs::write(&path, &bytes).map_err(|e| format!("写入封面缓存失败：{e}"))?;
    Ok(path.to_string_lossy().into_owned())
}

/// 歌单封面缓存：原版歌单组件 `<Image source={{ uri: img }} />` 的本地落盘等价实现。
/// 只用完整 URL 做键，缓存目录与播放封面分开，避免和 `pic_cache` 生命周期耦合。
fn cache_songlist_pic(url: &str, download_dir: &PathBuf) -> Result<String, String> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("非远程封面地址".to_string());
    }
    let dir = download_dir.join("songlist_pic_cache");
    fs::create_dir_all(&dir).map_err(|e| format!("创建歌单封面缓存目录失败：{e}"))?;
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in url.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    let path = dir.join(format!("{hash:016x}.pic"));
    if path.exists() {
        return Ok(path.to_string_lossy().into_owned());
    }
    let bytes = download_bytes(url)?;
    if bytes.is_empty() {
        return Err("歌单封面内容为空".to_string());
    }
    fs::write(&path, &bytes).map_err(|e| format!("写入歌单封面缓存失败：{e}"))?;
    Ok(path.to_string_lossy().into_owned())
}

fn fetch_text_url(url: &str, timeout_sec: u64) -> Result<String, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("初始化网络请求失败：{e}"))?;
    rt.block_on(async {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(timeout_sec))
            .build()
            .map_err(|e| format!("网络请求失败：{e}"))?;
        let response = client
            .get(url)
            .send()
            .await
            .map_err(|e| format!("网络请求失败：{e}"))?;
        if !response.status().is_success() {
            return Err(format!("HTTP {}", response.status()));
        }
        response.text().await.map_err(|e| format!("读取响应失败：{e}"))
    })
}

fn post_github_issue(url: &str, token: &str, payload: &Value) -> Result<u16, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("初始化网络请求失败：{e}"))?;
    rt.block_on(async {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(20))
            .build()
            .map_err(|e| format!("网络请求失败：{e}"))?;
        let response = client
            .post(url)
            .header("Authorization", format!("Bearer {token}"))
            .header("Accept", "application/vnd.github+json")
            .json(payload)
            .send()
            .await
            .map_err(|e| format!("网络请求失败：{e}"))?;
        Ok(response.status().as_u16())
    })
}

fn download_bytes(url: &str) -> Result<Vec<u8>, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("初始化下载运行时失败：{e}"))?;
    rt.block_on(async {
        let response = reqwest::get(url).await.map_err(|e| format!("网络请求失败：{e}"))?;
        if !response.status().is_success() {
            return Err(format!("下载失败：HTTP {}", response.status()));
        }
        response.bytes().await.map(|b| b.to_vec()).map_err(|e| format!("读取下载数据失败：{e}"))
    })
}

fn cleanup_old_update_apks(dir: &std::path::Path, keep_name: &str) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let lower = name.to_lowercase();
        if lower.starts_with("mobile-app-") && lower.ends_with(".apk") && name != keep_name {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn download_update_to_file(
    url: &str,
    save_path: &std::path::Path,
    res_tx: &std::sync::mpsc::Sender<WorkerResult>,
) -> Result<u64, String> {
    use std::io::Write;
    use std::time::Instant;
    if let Some(parent) = save_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建更新缓存目录失败：{e}"))?;
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("初始化下载运行时失败：{e}"))?;
    let downloaded = rt.block_on(async {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .build()
            .map_err(|e| format!("初始化下载客户端失败：{e}"))?;
        let mut response = client
            .get(url)
            .send()
            .await
            .map_err(|e| format!("网络请求失败：{e}"))?;
        if !response.status().is_success() {
            return Err(format!("下载失败：HTTP {}", response.status()));
        }
        let total = response.content_length().unwrap_or(0);
        let mut file = fs::File::create(save_path).map_err(|e| format!("创建安装包文件失败：{e}"))?;
        let mut downloaded = 0u64;
        let mut last_sent = Instant::now() - Duration::from_secs(1);
        let _ = res_tx.send(WorkerResult::UpdateDownloadProgress {
            current: 0.0,
            total: total as f64,
        });
        while let Some(chunk) = response.chunk().await.map_err(|e| format!("读取下载数据失败：{e}"))? {
            file.write_all(&chunk).map_err(|e| format!("写入安装包失败：{e}"))?;
            downloaded += chunk.len() as u64;
            if last_sent.elapsed() >= Duration::from_millis(500) {
                last_sent = Instant::now();
                let _ = res_tx.send(WorkerResult::UpdateDownloadProgress {
                    current: downloaded as f64,
                    total: if total > 0 { total as f64 } else { downloaded as f64 },
                });
            }
        }
        let _ = res_tx.send(WorkerResult::UpdateDownloadProgress {
            current: downloaded as f64,
            total: if total > 0 { total as f64 } else { downloaded as f64 },
        });
        Ok(downloaded)
    })?;
    if downloaded < 5 * 1024 * 1024 {
        let _ = fs::remove_file(save_path);
        return Err(format!("apk file too small: {downloaded}"));
    }
    Ok(downloaded)
}

fn download_new_version(
    version: &str,
    urls: &[String],
    save_paths: &[String],
    res_tx: &std::sync::mpsc::Sender<WorkerResult>,
) -> Result<String, String> {
    let apk_file_name = format!("mobile-app-v{version}.apk");
    let mut cleaned_dirs = Vec::new();
    for save_path in save_paths {
        let path = std::path::PathBuf::from(save_path);
        if let Some(dir) = path.parent() {
            if !cleaned_dirs.iter().any(|d: &String| d == &dir.to_string_lossy().to_string()) {
                cleaned_dirs.push(dir.to_string_lossy().to_string());
                cleanup_old_update_apks(dir, &apk_file_name);
            }
        }
    }
    let mut last_err: Option<String> = None;
    for save_path in save_paths {
        let path = std::path::PathBuf::from(save_path);
        for url in urls {
            match download_update_to_file(url, &path, res_tx) {
                Ok(_) => return Ok(save_path.clone()),
                Err(err) => {
                    let _ = fs::remove_file(&path);
                    last_err = Some(err);
                }
            }
        }
    }
    Err(last_err.unwrap_or_else(|| "apk download failed".to_string()))
}

fn format_download_template(template: &str, music_info: &Value) -> String {
    let raw = if template.trim().is_empty() {
        "{title} - {artist}"
    } else {
        template.trim()
    };
    let title = music_info.get("name").and_then(Value::as_str).unwrap_or("untitled");
    let artist = music_info.get("singer").and_then(Value::as_str).unwrap_or("");
    let id = music_info
        .get("id")
        .map(|v| match v {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        })
        .unwrap_or_default();
    let replaced = raw
        .replace("{title}", title)
        .replace("{artist}", artist)
        .replace("{id}", &id);
    let filtered: String = replaced
        .chars()
        .map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '_' } else { c })
        .collect();
    let cleaned = filtered.trim().trim_matches('.').to_string();
    if cleaned.is_empty() {
        "untitled".to_string()
    } else {
        cleaned.chars().take(100).collect()
    }
}

fn format_speed(bytes_per_sec: f64) -> String {
    if !bytes_per_sec.is_finite() || bytes_per_sec <= 0.0 {
        return String::new();
    }
    if bytes_per_sec >= 1024.0 * 1024.0 {
        format!("{:.1} MB/s", bytes_per_sec / 1024.0 / 1024.0)
    } else if bytes_per_sec >= 1024.0 {
        format!("{:.1} KB/s", bytes_per_sec / 1024.0)
    } else {
        format!("{:.0} B/s", bytes_per_sec)
    }
}

async fn wait_download_cancel(cancel: Arc<AtomicBool>) {
    loop {
        if cancel.load(Ordering::SeqCst) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn download_to_file(
    url: &str,
    music_info: &Value,
    quality: &str,
    download_dir: &PathBuf,
    file_name_template: &str,
    res_tx: &std::sync::mpsc::Sender<WorkerResult>,
    attempt_id: u64,
    cancel: Arc<AtomicBool>,
) -> Result<String, String> {
    use std::time::{Duration, Instant};

    if cancel.load(Ordering::SeqCst) {
        return Err("CANCELLED".to_string());
    }
    fs::create_dir_all(download_dir).map_err(|e| format!("创建下载目录失败：{e}"))?;
    let ext = if quality.starts_with("flac") {
        "flac"
    } else if url.contains(".flac") || url.contains("format=flac") {
        "flac"
    } else {
        "mp3"
    };
    let file_name = format!("{}.{}", format_download_template(file_name_template, music_info), ext);
    let path = download_dir.join(file_name);
    let part_path = download_dir.join(format!("{}.part", path.file_name().and_then(|n| n.to_str()).unwrap_or("download")));
    let existing_len = fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("初始化下载运行时失败：{e}"))?;
    let result = rt.block_on(async {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .build()
            .map_err(|e| format!("初始化下载客户端失败：{e}"))?;
        let mut request = client.get(url);
        if existing_len > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={}-", existing_len));
        }
        let mut response = tokio::select! {
            biased;
            _ = wait_download_cancel(cancel.clone()) => return Err("CANCELLED".to_string()),
            res = request.send() => res.map_err(|e| format!("网络请求失败：{e}"))?,
        };
        if cancel.load(Ordering::SeqCst) {
            return Err("CANCELLED".to_string());
        }
        let status = response.status();
        let append = existing_len > 0 && status == reqwest::StatusCode::PARTIAL_CONTENT;
        if !status.is_success() {
            return Err(format!("下载失败：HTTP {}", status));
        }
        let total = if append {
            existing_len as f64 + response.content_length().unwrap_or(0) as f64
        } else {
            response.content_length().unwrap_or(0) as f64
        };
        let mut file = if append {
            fs::OpenOptions::new()
                .append(true)
                .open(&part_path)
                .map_err(|e| format!("打开临时文件失败：{e}"))?
        } else {
            if existing_len > 0 {
                let _ = fs::remove_file(&part_path);
            }
            fs::File::create(&part_path).map_err(|e| format!("创建临时文件失败：{e}"))?
        };
        use std::io::Write;
        let mut downloaded = if append { existing_len as f64 } else { 0.0 };
        let mut last_report = Instant::now();
        let mut last_bytes = downloaded;
        let mut last_sent = Instant::now() - Duration::from_secs(1);
        let _ = res_tx.send(WorkerResult::DownloadProgress {
            music_info: music_info.clone(),
            quality: quality.to_string(),
            attempt_id,
            downloaded,
            total,
            speed: String::new(),
        });
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err("CANCELLED".to_string());
            }
            let next_chunk = tokio::select! {
                biased;
                _ = wait_download_cancel(cancel.clone()) => return Err("CANCELLED".to_string()),
                chunk = response.chunk() => chunk.map_err(|e| format!("读取下载数据失败：{e}"))?,
            };
            let Some(chunk) = next_chunk else { break };
            if cancel.load(Ordering::SeqCst) {
                return Err("CANCELLED".to_string());
            }
            file.write_all(&chunk).map_err(|e| format!("写入文件失败：{e}"))?;
            downloaded += chunk.len() as f64;
            if last_report.elapsed() >= Duration::from_millis(200) {
                let elapsed = last_report.elapsed().as_secs_f64().max(0.001);
                let speed = format_speed((downloaded - last_bytes) / elapsed);
                last_report = Instant::now();
                last_bytes = downloaded;
                if last_sent.elapsed() >= Duration::from_millis(180) {
                    last_sent = Instant::now();
                    let total_now = if total > 0.0 { total } else { downloaded };
                    let _ = res_tx.send(WorkerResult::DownloadProgress {
                        music_info: music_info.clone(),
                        quality: quality.to_string(),
                        attempt_id,
                        downloaded,
                        total: total_now,
                        speed,
                    });
                }
            }
        }
        if cancel.load(Ordering::SeqCst) {
            return Err("CANCELLED".to_string());
        }
        file.flush().map_err(|e| format!("刷新文件失败：{e}"))?;
        drop(file);
        if downloaded <= 0.0 {
            let _ = fs::remove_file(&part_path);
            return Err("下载内容为空".to_string());
        }
        // 校验 HTTP 返回的最终长度（有 Content-Length 且非分片追加时）。
        if !append && total > 0.0 && (downloaded - total).abs() > 1.0 {
            return Err(format!("下载不完整（{downloaded:.0}/{total:.0}）"));
        }
        if cancel.load(Ordering::SeqCst) {
            return Err("CANCELLED".to_string());
        }
        let _ = res_tx.send(WorkerResult::DownloadProgress {
            music_info: music_info.clone(),
            quality: quality.to_string(),
            attempt_id,
            downloaded,
            total: if total > 0.0 { total } else { downloaded },
            speed: String::new(),
        });
        fs::rename(&part_path, &path).map_err(|e| format!("保存下载文件失败：{e}"))?;
        Ok(path.to_string_lossy().into_owned())
    });
    result
}


#[cfg(test)]
mod download_helper_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn download_template_matches_b27_file_name_rules() {
        let music = json!({"name": "晴天", "singer": "周杰伦", "id": "abc"});
        assert_eq!(format_download_template("{title} - {artist}", &music), "晴天 - 周杰伦");
        // 旧中文模板同样可用，且非法字符替换为下划线
        assert_eq!(format_download_template("歌名/歌手", &music), "歌名_歌手");
        assert_eq!(format_download_template("{title}:{artist}", &json!({"name":"a/b","singer":"c*"})), "a_b_c_");
        assert_eq!(format_download_template("{title}", &json!({"name": "   "})), "untitled");
    }

    #[test]
    fn download_speed_is_human_readable() {
        assert_eq!(format_speed(512.0), "512 B/s");
        assert_eq!(format_speed(1536.0), "1.5 KB/s");
        assert_eq!(format_speed(2.0 * 1024.0 * 1024.0), "2.0 MB/s");
        assert_eq!(format_speed(0.0), "");
    }

    #[test]
    fn download_to_file_cancel_interrupts_stream_and_keeps_part_file() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::atomic::AtomicBool;
        use std::time::Instant;

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind local server");
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut req = [0u8; 1024];
                let _ = stream.read(&mut req);
                let _ = stream.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nContent-Length: 1000000\r\n\r\n",
                );
                let _ = stream.write_all(&vec![b'x'; 4096]);
                let _ = stream.flush();
                // 保持连接不结束，模拟慢速传输中用户取消。
                thread::sleep(Duration::from_millis(1200));
            }
        });
        let dir = std::env::temp_dir().join(format!(
            "lx-dl-stream-cancel-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let music = json!({"id": "slow", "name": "慢歌", "singer": "测试"});
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_worker = cancel.clone();
        let res_tx_clone = {
            let (tx, rx) = mpsc::channel();
            (tx, rx)
        };
        let (res_tx, res_rx) = res_tx_clone;
        let dir_worker = dir.clone();
        let url = format!("http://{addr}/slow.mp3");
        let handle = thread::spawn(move || {
            download_to_file(
                &url,
                &music,
                "320k",
                &dir_worker,
                "{title}",
                &res_tx,
                7,
                cancel_worker,
            )
        });
        // 等待下载开始并收到至少一条进度（含代次 7）。
        let first = res_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("first download progress");
        match first {
            WorkerResult::DownloadProgress { attempt_id, .. } => assert_eq!(attempt_id, 7),
            _ => panic!("expected download progress"),
        }
        thread::sleep(Duration::from_millis(120));
        let t0 = Instant::now();
        cancel.store(true, Ordering::SeqCst);
        let result = handle.join().expect("download thread join");
        let elapsed = t0.elapsed();
        assert_eq!(result, Err("CANCELLED".to_string()));
        assert!(elapsed < Duration::from_millis(800), "cancel took {:?}", elapsed);
        let part = dir.join("慢歌.mp3.part");
        let final_file = dir.join("慢歌.mp3");
        assert!(part.exists(), "partial file should be preserved for resume");
        assert!(std::fs::metadata(&part).unwrap().len() >= 4096);
        assert!(!final_file.exists(), "cancelled download must not be finalized");
        let _ = server.join();
        let _ = std::fs::remove_dir_all(&dir);
    }

}
