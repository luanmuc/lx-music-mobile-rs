//! 将 B27 三语消息表推送到 Slint 全局 L10n（属性名 `t_<key>` 对应原版 i18n key）。

use slint::ComponentHandle;

use crate::lang::I18n;


/// 推送到 Slint 的全部 B27 i18n 键（用于完整性单测）。
pub const UI_I18N_KEYS: &[&str] = &[
    "add_to",
    "agree_go",
    "back",
    "back_home",
    "cancel",
    "change_position",
    "change_position_tip",
    "close",
    "collect_songlist",
    "confirm",
    "confirm_button_text",
    "copy_name",
    "create_new_folder",
    "create_new_folder_tip",
    "disagree",
    "dislike",
    "dl_action_delete",
    "dl_action_open",
    "dl_action_pause",
    "dl_action_pause_all",
    "dl_action_resume",
    "dl_action_resume_all",
    "dl_action_retry",
    "dl_action_share",
    "dl_auto_start_on_launch",
    "dl_dir",
    "dl_empty",
    "dl_file_name_placeholder",
    "dl_notify_complete",
    "dl_only_wifi",
    "dl_quality_empty",
    "dl_quality_select_tip",
    "dl_quality_select_title",
    "dl_quality_start",
    "dl_save",
    "dl_settings_title",
    "edit_metadata",
    "health_advanced_toggle",
    "health_advanced_warning",
    "health_config_title",
    "health_credentials_desc",
    "health_credentials_title",
    "health_digest_clear",
    "health_digest_now",
    "health_main_available",
    "health_main_degraded",
    "health_main_off",
    "health_main_paused",
    "health_probe",
    "health_probe_one",
    "health_quality_matrix_tip",
    "health_recent_anomaly",
    "health_refresh",
    "health_restore_default",
    "health_summary",
    "list_create",
    "list_create_input_placeholder",
    "list_download_selected",
    "list_export",
    "list_import",
    "list_import_part_button_cancel",
    "list_name_love",
    "list_name_temp",
    "list_remove",
    "list_remove_cache",
    "list_rename",
    "list_scan_download_dir",
    "list_select_all",
    "list_select_local_file",
    "list_select_range",
    "list_select_single",
    "list_select_unall",
    "list_sort",
    "list_sort_modal_by_down",
    "list_sort_modal_by_field",
    "list_sort_modal_by_random",
    "list_sort_modal_by_source",
    "list_sort_modal_by_time",
    "list_sort_modal_by_type",
    "list_sort_modal_by_up",
    "lists__duplicate",
    "loading",
    "metadata_edit_modal_file_name",
    "metadata_edit_modal_form_album_name",
    "metadata_edit_modal_form_lyric",
    "metadata_edit_modal_form_match_lyric",
    "metadata_edit_modal_form_name",
    "metadata_edit_modal_form_parse_name",
    "metadata_edit_modal_form_parse_name_singer",
    "metadata_edit_modal_form_parse_singer_name",
    "metadata_edit_modal_form_pic",
    "metadata_edit_modal_form_remove_pic",
    "metadata_edit_modal_form_select_pic",
    "metadata_edit_modal_form_singer",
    "metadata_edit_modal_processing",
    "metadata_edit_modal_title",
    "move_to",
    "music_source_detail",
    "nav_download",
    "nav_exit",
    "nav_health",
    "nav_love",
    "nav_search",
    "nav_setting",
    "nav_songlist",
    "nav_source",
    "nav_timeout_exit",
    "nav_top",
    "never_show",
    "no_item",
    "ok",
    "open_storage_select_path_tip",
    "play",
    "play_all",
    "play_detail_header_timer",
    "play_detail_setting_equalizer",
    "play_detail_setting_equalizer_reset",
    "play_detail_setting_lrc_align_center",
    "play_detail_setting_lrc_align_left",
    "play_detail_setting_lrc_align_right",
    "play_detail_setting_playback_rate_reset",
    "play_detail_setting_sleep_fade",
    "play_detail_setting_track_fade",
    "play_later",
    "playing",
    "search__welcome",
    "search_history_search",
    "search_hot_search",
    "search_placeholder",
    "search_type_music",
    "search_type_songlist",
    "setting_about_current_version",
    "setting_lyric_desktop",
    "setting_other_log_btn_clean",
    "setting_player",
    "setting_version",
    "setting_version_show_ver_modal",
    "songlist_open_input_placeholder",
    "songlist_open_input_tip",
    "songlist_tag_default",
    "source_real_all",
    "source_real_kw",
    "source_update_btn",
    "source_update_btn_doing",
    "source_update_confirm",
    "timeout_exit_input_tip",
    "timeout_exit_label_isPlayed",
    "timeout_exit_min",
    "toggle_source",
    "user_api_btn_import_local",
    "user_api_btn_import_online",
    "user_api_btn_import_online_input_loading",
    "user_api_btn_import_online_input_tip",
    "version_btn_ignore",
    "version_btn_new",
    "version_label_latest_ver",
    "dl_settings_collapse",
    "dl_settings_expand",
    "dl_auto_retry",
    "dl_max_task",
    "dl_action_clear_completed",
    "play_detail_setting_volume",
    "play_detail_setting_playback_rate",
    "play_detail_setting_playback_pitch",
    "play_detail_setting_lrc_font_size",
    "play_detail_setting_lrc_align",
    "play_detail_setting_show_lyric_progress_setting",
    "health_config_btn",
];


/// 定制界面自建文案：`(key, zh_cn, zh_tw, en_us)`；B27 无对应 key，不改动原版消息表。
pub const CUSTOM_I18N: &[(&str, &str, &str, &str)] = &[
    ("c_refreshing", "正在刷新...", "正在重新整理...", "Refreshing..."),
    ("c_release_refresh", "松开刷新", "放開重新整理", "Release to refresh"),
    ("c_pull_refresh", "下拉刷新", "下拉重新整理", "Pull to refresh"),
    ("c_download_current", "下载当前歌曲", "下載目前歌曲", "Download current song"),
    ("c_select_setting_category", "请选择左侧设置分类", "請選擇左側設定分類", "Select a settings category on the left"),
    ("c_refresh_diagnostics", "刷新诊断", "重新整理診斷", "Refresh diagnostics"),
    ("c_health_score_prefix", "分 ", "分 ", "Score "),
    ("c_health_success_prefix", "成功率 ", "成功率 ", "Success "),
    ("c_health_avg_prefix", "均时 ", "均時 ", "Avg "),
    ("c_health_short_prefix", "档位短路：", "檔位短路：", "Short-circuit: "),
    ("c_health_blocked_prefix", "平台受限：", "平台受限：", "Restricted: "),
    ("c_health_disable_source", "切换停用", "切換停用", "Disable"),
    ("c_health_enable_source", "恢复启用", "恢復啟用", "Enable"),
    ("c_refresh_sources", "刷新音源", "重新整理音源", "Refresh sources"),
    ("c_sources_hint", "内置音源随安装包注入，可切换/删除已导入音源", "內建音源隨安裝包注入，可切換/刪除已匯入音源", "Built-in sources ship with the app; imported sources can be switched or removed"),
    ("c_sources_empty", "暂无音源（内置音源初始化中）", "暫無音源（內建音源初始化中）", "No sources yet (initializing built-in sources)"),
    ("c_source_enabled", "已启用", "已啟用", "Enabled"),
    ("c_source_enable", "启用", "啟用", "Enable"),
    ("c_update_hint_on", "更新提示：开", "更新提示：開", "Update alerts: On"),
    ("c_update_hint_off", "更新提示：关", "更新提示：關", "Update alerts: Off"),
    ("c_play_mode_prefix", "播放模式：", "播放模式：", "Play mode: "),
    ("c_equalizer_params", "均衡器参数", "等化器參數", "Equalizer parameters"),
    ("c_storage", "存储", "儲存", "Storage"),
    ("c_new_folder", "新建", "新增", "New"),
    ("c_parent_directory", "上级目录", "上層目錄", "Parent directory"),
    ("c_enabled", "已开启", "已開啟", "On"),
    ("c_load_failed_retry", "加载失败，点击重试", "載入失敗，點擊重試", "Failed to load, tap to retry"),
    ("c_no_songs", "没有歌曲", "沒有歌曲", "No songs"),
    ("c_loading_lyrics", "正在加载歌词…", "正在載入歌詞…", "Loading lyrics…"),
    ("c_quality_source", "音质：{quality} · 音源：{source}", "音質：{quality} · 音源：{source}", "Quality: {quality} · Source: {source}"),
    ("c_bg_task_unavailable", "后台任务不可用", "後台任務不可用", "Background task unavailable"),
    ("c_unknown_song", "未知歌曲", "未知歌曲", "Unknown song"),
    ("c_unknown_quality", "未知音质", "未知音質", "Unknown quality"),
    ("c_downloaded_amount", "已下载 {size}", "已下載 {size}", "Downloaded {size}"),
    ("c_download_queue_summary_active", "{active} 个进行中 · {completed} 个已完成", "{active} 個進行中 · {completed} 個已完成", "{active} in progress · {completed} completed"),
    ("c_download_queue_summary_completed", "{completed} 个已完成", "{completed} 個已完成", "{completed} completed"),
    ("c_download_task_send_failed", "下载任务发送失败", "下載任務傳送失敗", "Failed to send download task"),
    ("c_loading_play_url", "正在获取播放链接…", "正在取得播放連結…", "Fetching playback link…"),
    ("c_now_playing_song", "正在播放：{name}", "正在播放：{name}", "Now playing: {name}"),
    ("c_play_failed_message", "播放失败：{message}", "播放失敗：{message}", "Playback failed: {message}"),
    ("c_first_song", "已经是第一首", "已經是第一首", "Already at the first song"),
    ("c_last_song", "已经是最后一首", "已經是最後一首", "Already at the last song"),
    ("c_no_lyric", "暂无歌词", "暫無歌詞", "No lyrics"),
    ("c_storage_not_ready", "存储尚未初始化", "儲存尚未初始化", "Storage not initialized"),
    ("c_init_failed", "应用初始化失败：{err}", "應用程式初始化失敗：{err}", "App initialization failed: {err}"),
    ("c_read_script_failed", "读取脚本失败：{error}", "讀取腳本失敗：{error}", "Failed to read script: {error}"),
    ("c_songlist_export_failed", "歌单导出失败: {error}", "歌單匯出失敗: {error}", "Playlist export failed: {error}"),
    ("c_download_task_not_found", "任务不存在", "任務不存在", "Task not found"),
    ("c_download_task_pause_unsupported", "当前任务无法暂停", "目前任務無法暫停", "This task cannot be paused"),
    ("c_download_task_resume_unsupported", "当前任务无法继续", "目前任務無法繼續", "This task cannot be resumed"),
    ("c_download_task_retry_unsupported", "当前任务无法重试", "目前任務無法重試", "This task cannot be retried"),
    ("c_download_task_deleted", "已删除下载任务", "已刪除下載任務", "Download task deleted"),
    ("c_no_paused_task", "没有已暂停的任务", "沒有已暫停的任務", "No paused tasks"),
    ("c_download_paused", "已暂停下载", "已暫停下載", "Download paused"),
    ("c_downloading_now", "正在下载当前歌曲…", "正在下載目前歌曲…", "Downloading current song…"),
    ("c_downloading_update", "正在下载更新…", "正在下載更新…", "Downloading update…"),
    ("c_latest_version", "当前已是最新版本 v{version}", "目前已是最新版本 v{version}", "Already on the latest version v{version}"),
    ("c_new_version", "发现新版本 v{version}", "發現新版本 v{version}", "New version v{version} available"),
    ("c_version_ignored", "当前版本已忽略该新版本", "目前版本已忽略該新版本", "This version is ignored"),
    ("c_installer_starting", "正在启动系统安装器…", "正在啟動系統安裝器…", "Starting system installer…"),
    ("c_installer_fail", "无法启动系统安装器", "無法啟動系統安裝器", "Unable to start system installer"),
    ("c_install_path_missing", "安装包路径不存在，请重新下载", "安裝包路徑不存在，請重新下載", "Installer path not found, please download again"),
    ("c_install_file_missing", "安装包文件不存在，请重新下载", "安裝包檔案不存在，請重新下載", "Installer file not found, please download again"),
    ("c_agree", "同意", "同意", "Agree"),
    ("c_open_overlay_settings_failed", "无法打开悬浮窗权限设置页", "無法開啟懸浮窗權限設定頁", "Unable to open overlay permission settings"),
    ("c_health_probe_failed_detail", "单源探测失败：{error}", "單源探測失敗：{error}", "Source probe failed: {error}"),
    ("c_checking_update", "正在检查更新…", "正在檢查更新…", "Checking for updates…"),
    ("c_play_before_download", "请先播放一首歌曲再下载", "請先播放一首歌曲再下載", "Play a song before downloading"),
    ("c_open_file_success", "已打开文件", "已開啟檔案", "File opened"),
    ("c_share_file_success", "已分享文件", "已分享檔案", "File shared"),
    ("c_select_download_dir", "选择下载目录", "選擇下載目錄", "Select download folder"),
    ("c_toggle_failed_detail", "切换失败，请重试：{error}", "切換失敗，請重試：{error}", "Switch failed, please retry: {error}"),
    ("c_download_failed_message", "下载失败：{error}", "下載失敗：{error}", "Download failed: {error}"),
    ("c_about_license_hint", "离线授权：请在启动授权入口查看设备码或输入激活码", "離線授權：請在啟動授權入口查看裝置碼或輸入啟用碼", "Offline license: view the device code or enter an activation code at the startup license entry"),
    ("c_about_update_hint", "当前版本 v{version}，检查更新需在联网环境执行", "目前版本 v{version}，檢查更新需在連網環境執行", "Current version v{version}; checking for updates requires a network connection"),
    ("c_about_pact_hint", "许可协议全文入口", "授權協議全文入口", "License agreement full text entry"),
    ("c_switching_source", "正在切换到音源：{name}", "正在切換到音源：{name}", "Switching to source: {name}"),
    ("c_source_imported", "已导入音源：{name}", "已匯入音源：{name}", "Source imported: {name}"),
    ("c_uncollected", "已取消收藏", "已取消收藏", "Removed from favorites"),
    ("c_collected", "已收藏", "已收藏", "Added to favorites"),
    ("c_removed_from_list", "已从列表移除", "已從列表移除", "Removed from list"),
    ("c_source_deleted", "已删除自定义音源", "已刪除自訂音源", "Custom source deleted"),
    ("c_license_activated", "激活成功", "啟用成功", "Activated"),
    ("c_license_logged_out", "已退出授权", "已登出授權", "Signed out of license"),
        ("c_unnamed_source", "未命名音源", "未命名音源", "Unnamed source"),
    ("c_source_summary_fmt", "音源状态：{state}　平台数：{platforms}　版本：{version}　{message}", "音源狀態：{state}　平台數：{platforms}　版本：{version}　{message}", "Source: {state} · Platforms: {platforms} · Version: {version} · {message}"),
    ("c_source_state_normal", "正常", "正常", "Normal"),
    ("c_source_state_initing", "初始化中/失败", "初始化中/失敗", "Initializing/failed"),
    ("c_source_state_not_initing", "未初始化/失败", "未初始化/失敗", "Not initialized/failed"),
    ("c_digest_token_cleared", "已清除健康摘要 Token", "已清除健康摘要 Token", "Health digest token cleared"),
    ("c_digest_token_saved", "Token 已保存到本机", "Token 已儲存到本機", "Token saved on this device"),
    ("c_digest_token_required", "请先填写并保存 GitHub Token（仅需 Issues 读写权限）", "請先填寫並儲存 GitHub Token（僅需 Issues 讀寫權限）", "Enter and save a GitHub token first (Issues read/write permission only)"),
    ("c_digest_uploading", "正在上报健康摘要…", "正在上報健康摘要…", "Uploading health digest…"),
    ("c_digest_success", "健康摘要上报成功", "健康摘要上報成功", "Health digest uploaded"),
    ("c_digest_fail_auth", "上报失败：Token 无权限或已过期（HTTP {status}），摘要已存队列", "上報失敗：Token 無權限或已過期（HTTP {status}），摘要已存佇列", "Upload failed: token unauthorized or expired (HTTP {status}); digest queued"),
    ("c_digest_fail_rate", "上报失败：GitHub 限流（HTTP 429），摘要已存队列", "上報失敗：GitHub 限流（HTTP 429），摘要已存佇列", "Upload failed: GitHub rate limited (HTTP 429); digest queued"),
    ("c_digest_fail_http", "上报失败：HTTP {code}，摘要已存队列", "上報失敗：HTTP {code}，摘要已存佇列", "Upload failed: HTTP {code}; digest queued"),
    ("c_digest_fail_other", "上报失败：{error}，摘要已存队列", "上報失敗：{error}，摘要已存佇列", "Upload failed: {error}; digest queued"),
    ("c_network_error", "网络异常", "網路異常", "Network error"),
    ("c_health_no_source", "未检测到可用音源", "未偵測到可用音源", "No available source detected"),
    ("c_health_load_failed", "健康数据加载失败", "健康資料載入失敗", "Failed to load health data"),
    ("c_health_toggle_on", "已启用", "已啟用", "Enabled"),
    ("c_health_toggle_off", "已停用", "已停用", "Disabled"),
    ("c_health_probe_applied", "{name}: {outcome} · 应用结果", "{name}: {outcome} · 套用結果", "{name}: {outcome} · applied"),
    ("c_health_probe_running", "探测正在进行中，请稍候", "探測正在進行中，請稍候", "Probe in progress, please wait"),
    ("c_health_probe_last", "上次探测完成于 {time} · {active}个源启用 · {sleeping}个源暂停（休眠）", "上次探測完成於 {time} · {active}個源啟用 · {sleeping}個源暫停（休眠）", "Last probe finished at {time} · {active} enabled · {sleeping} paused"),
    ("c_health_force_probe_ok", "{quality} 档已放行一次探路", "{quality} 檔已放行一次探路", "{quality} tier allowed one probe"),
    ("c_health_force_probe_failed", "档位强制探路失败", "檔位強制探路失敗", "Forced quality probe failed"),
    ("c_health_no_config", "音源未返回配置", "音源未回傳設定", "Source returned no config"),
    ("c_health_save_failed", "保存失败", "儲存失敗", "Save failed"),
    ("c_health_invalid_count", "有 {count} 项填写不合法，未保存", "有 {count} 項填寫不合法，未儲存", "{count} invalid fields; not saved"),
    ("c_health_no_changes", "没有修改任何参数", "沒有修改任何參數", "No parameters changed"),
    ("c_health_config_saved", "配置已保存：{count} 项已更新", "設定已儲存：{count} 項已更新", "Config saved: {count} updated"),
    ("c_diag_export_failed", "导出诊断包失败：日志目录不可写", "匯出診斷包失敗：日誌目錄不可寫", "Diagnostics export failed: log directory not writable"),
    ("c_diag_exported", "诊断包已导出：{path}", "診斷包已匯出：{path}", "Diagnostics exported: {path}"),
    ("c_health_diag_ts", "诊断生成时间戳：{ts}", "診斷產生時間戳：{ts}", "Diagnostics timestamp: {ts}"),
    ("c_health_no_summary", "暂无健康摘要", "暫無健康摘要", "No health summary"),
    ("c_health_report_24h", "近 24 小时：总请求 {total} / 成功 {ok} / 失败 {failed} / 成功率 {rate}；近 1 小时：{h1} 次", "近 24 小時：總請求 {total} / 成功 {ok} / 失敗 {failed} / 成功率 {rate}；近 1 小時：{h1} 次", "Last 24h: {total} requests / {ok} ok / {failed} failed / {rate} success; last 1h: {h1}"),
    ("c_health_report_samples", "样本事件 {count} 条；覆盖 {span}；{tail}", "樣本事件 {count} 條；覆蓋 {span}；{tail}", "{count} sample events; coverage {span}; {tail}"),
    ("c_health_log_truncated", "日志已截断", "日誌已截斷", "Log truncated"),
    ("c_health_log_complete", "日志完整", "日誌完整", "Log complete"),
    ("c_health_no_anomaly", "异常诊断：未发现异常", "異常診斷：未發現異常", "Diagnostics: no anomalies"),
    ("c_health_anomaly_count", "异常诊断：共 {count} 项", "異常診斷：共 {count} 項", "Diagnostics: {count} findings"),
    ("c_health_level_error", "严重", "嚴重", "Severe"),
    ("c_health_level_warn", "警告", "警告", "Warning"),
    ("c_health_level_info", "提示", "提示", "Info"),
    ("c_health_abnormal", "健康异常", "健康異常", "Health issue"),
    ("c_health_evidence_line", "   证据：{text}", "   證據：{text}", "   Evidence: {text}"),
    ("c_health_suggestion_line", "   建议：{text}", "   建議：{text}", "   Suggestion: {text}"),
    ("c_health_suggestion_inline", "建议：{text}", "建議：{text}", "Suggestion: {text}"),
    ("c_health_recommendations", "处理建议：", "處理建議：", "Recommended actions:"),
    ("c_health_snapshot_header", "--- 音源运行快照 ---", "--- 音源執行快照 ---", "--- Source snapshot ---"),
    ("c_health_source_status_line", "音源状态：{state}　平台数：{platforms}　版本：{version}　{message}", "音源狀態：{state}　平台數：{platforms}　版本：{version}　{message}", "Source: {state} · Platforms: {platforms} · Version: {version} · {message}"),
    ("c_health_source_platform_line", "音源状态：{state}　已注册平台：{platforms}　版本：{version}", "音源狀態：{state}　已註冊平台：{platforms}　版本：{version}", "Source: {state} · Registered platforms: {platforms} · Version: {version}"),
    ("c_health_status_message", "状态消息：{message}", "狀態訊息：{message}", "Status message: {message}"),
    ("c_health_no_logs", "暂无健康日志（播放成功或失败后自动记录）", "暫無健康日誌（播放成功或失敗後自動記錄）", "No health logs yet (recorded after playback succeeds or fails)"),
    ("c_health_event_success", "成功", "成功", "OK"),
    ("c_health_event_failure", "失败", "失敗", "Failed"),
    ("c_health_trend_prefix", "⚠ 趋势预警：", "⚠ 趨勢預警：", "⚠ Trend warning:"),
    ("c_health_trend_hint", "最近 4 次探测成功率持续下降，建议关注或手动切换源", "最近 4 次探測成功率持續下降，建議關注或手動切換源", "Probe success rate declined for 4 checks; monitor or switch source manually"),
    ("c_health_degraded_banner", "⚠ {platforms} 平台级降级", "⚠ {platforms} 平台級降級", "⚠ {platforms} platform degraded"),
    ("c_health_fallback_banner", "正在用 {platform} 平台兜底", "正在用 {platform} 平台兜底", "Using {platform} as fallback"),
    ("c_health_risk_banner", "平台风险提示：{platform}（{risk}）", "平台風險提示：{platform}（{risk}）", "Platform risk: {platform} ({risk})"),
    ("c_health_retry_quality", "重试 {quality} 档", "重試 {quality} 檔", "Retry {quality}"),
    ("c_health_probe_eta", "下次探测约 {minutes} 分钟后", "下次探測約 {minutes} 分鐘後", "Next probe in about {minutes} min"),
    ("c_health_source_binding", "绑定 API：{bound}", "綁定 API：{bound}", "Bound API: {bound}"),
    ("c_health_rate_limited", "限流", "限流", "Rate limited"),
    ("c_health_diag_collapsed", "{ok}/{total} · {rate} · {finding_count}项线索", "{ok}/{total} · {rate} · {finding_count}項線索", "{ok}/{total} · {rate} · {finding_count} findings"),
    ("c_health_diag_none", "暂无异常或线索", "暫無異常或線索", "No anomalies or findings"),
    ("c_health_diag_coverage_full", "已覆盖 7 天", "已覆蓋 7 天", "7 days covered"),
    ("c_health_diag_coverage_short", "仅覆盖最近 {span}，7 天结论不可用", "僅覆蓋最近 {span}，7 天結論不可用", "Only {span} covered; 7-day conclusion unavailable"),
    ("c_health_diag_truncated", "已达读取上限，结论可能不完整", "已達讀取上限，結論可能不完整", "Read limit reached; conclusions may be incomplete"),
    ("c_health_diag_chain", "取链", "取鏈", "URL fetch"),
    ("c_health_diag_play", "播放请求", "播放請求", "Play request"),
    ("c_health_diag_playback", "实际起播", "實際起播", "Playback start"),
    ("c_health_diag_probe", "探测", "探測", "Probe"),
    ("c_health_diag_preload", "后台预加载", "背景預先載入", "Background preload"),
    ("c_health_diag_h1_none", "最近 1 小时无记录", "最近 1 小時無記錄", "No records in the last hour"),
    ("c_health_diag_h1", "最近 1 小时 {n} 次，成功 {ok} 次", "最近 1 小時 {n} 次，成功 {ok} 次", "Last hour: {n} requests, {ok} ok"),
    ("c_health_diag_block", "{label} · 24h {total} · 成功 {ok} · {rate}", "{label} · 24h {total} · 成功 {ok} · {rate}", "{label} · 24h {total} · {ok} ok · {rate}"),
    ("c_health_diag_cache_hits", "24h 缓存命中 {n} 次（不计入取链）", "24h 快取命中 {n} 次（不計入取鏈）", "24h cache hits: {n} (excluded from URL fetch)"),
    ("c_health_diag_unweighted", "其中 {n} 条成功为升级前未加权样本，成功率仅供参考", "其中 {n} 條成功為升級前未加權樣本，成功率僅供參考", "{n} successes are pre-upgrade unweighted samples; success rate is for reference"),
    ("c_health_diag_weighted", "成功按 1/1 全量记录，数值为实测", "成功按 1/1 全量記錄，數值為實測", "Successes are fully weighted 1/1; values are measured"),
    ("c_health_diag_codes", "错误码", "錯誤碼", "Error codes"),
    ("c_health_diag_conclusions_disabled", "覆盖不足，暂不展示异常结论；先补足本地记录或等待更长时间", "覆蓋不足，暫不展示異常結論；先補足本地記錄或等待更長時間", "Insufficient coverage; anomaly conclusions hidden until more local records accumulate"),
    ("c_health_diag_other", "其他线索", "其他線索", "Other findings"),
    ("c_health_diag_chain_line", "24h 取链：总请求 {total} / 成功 {ok} / 失败 {failed} / 本地成功率 {rate}", "24h 取鏈：總請求 {total} / 成功 {ok} / 失敗 {failed} / 本地成功率 {rate}", "24h URL fetch: {total} requests / {ok} ok / {failed} failed / {rate} local success"),
    ("c_download_dir_unreachable", "无法访问目录：{error}", "無法存取目錄：{error}", "Cannot access folder: {error}"),
    ("c_download_dir_not_writable", "目录不可写：{error}", "目錄不可寫：{error}", "Folder not writable: {error}"),
    ("c_add_song_to_list", "添加 {name} 到...", "新增 {name} 到...", "Add {name} to..."),
    ("c_license_revoke_updated", "授权吊销清单已更新", "授權吊銷清單已更新", "Revocation list updated"),
    ("c_license_revoke_latest", "授权吊销清单已是最新", "授權吊銷清單已是最新", "Revocation list is up to date"),
    ("c_license_revoke_invalid", "授权吊销清单校验失败（沿用本地缓存）：{error}", "授權吊銷清單校驗失敗（沿用本地快取）：{error}", "Revocation list validation failed (using local cache): {error}"),
    ("c_license_revoke_fetch_failed", "授权吊销清单拉取失败（沿用本地缓存）：{error}", "授權吊銷清單拉取失敗（沿用本地快取）：{error}", "Failed to fetch revocation list (using local cache): {error}"),
        ("c_font_size_invalid", "字体大小无效", "字體大小無效", "Invalid font size"),
    ("c_source_not_found", "音源不存在", "音源不存在", "Source not found"),
    ("c_source_id_empty", "音源 ID 为空", "音源 ID 為空", "Source ID is empty"),
    ("c_list_not_found", "列表不存在", "列表不存在", "List not found"),
];

pub fn custom_text(locale: &str, key: &str) -> &'static str {
    let entry = CUSTOM_I18N.iter().find(|(k, _, _, _)| *k == key);
    let Some((_, zh_cn, zh_tw, en_us)) = entry else { return "" };
    match locale {
        "zh_tw" => zh_tw,
        "en_us" => en_us,
        _ => zh_cn,
    }
}

pub fn apply_ui_i18n(ui: &crate::MainWindow, i18n: &I18n) {
    let l10n = ui.global::<crate::L10n>();
    l10n.set_t_dl_settings_collapse(i18n.t("dl_settings_collapse").into());
    l10n.set_t_dl_settings_expand(i18n.t("dl_settings_expand").into());
    l10n.set_t_dl_auto_retry(i18n.t("dl_auto_retry").into());
    l10n.set_t_dl_max_task(i18n.t("dl_max_task").into());
    l10n.set_t_dl_action_clear_completed(i18n.t("dl_action_clear_completed").into());
    l10n.set_t_play_detail_setting_volume(i18n.t("play_detail_setting_volume").into());
    l10n.set_t_play_detail_setting_playback_rate(i18n.t("play_detail_setting_playback_rate").into());
    l10n.set_t_play_detail_setting_playback_pitch(i18n.t("play_detail_setting_playback_pitch").into());
    l10n.set_t_play_detail_setting_lrc_font_size(i18n.t("play_detail_setting_lrc_font_size").into());
    l10n.set_t_play_detail_setting_lrc_align(i18n.t("play_detail_setting_lrc_align").into());
    l10n.set_t_play_detail_setting_show_lyric_progress_setting(i18n.t("play_detail_setting_show_lyric_progress_setting").into());
    l10n.set_t_add_to(i18n.t("add_to").into());
    l10n.set_t_agree_go(i18n.t("agree_go").into());
    l10n.set_t_back(i18n.t("back").into());
    l10n.set_t_back_home(i18n.t("back_home").into());
    l10n.set_t_cancel(i18n.t("cancel").into());
    l10n.set_t_change_position(i18n.t("change_position").into());
    l10n.set_t_change_position_tip(i18n.t("change_position_tip").into());
    l10n.set_t_close(i18n.t("close").into());
    l10n.set_t_collect_songlist(i18n.t("collect_songlist").into());
    l10n.set_t_confirm(i18n.t("confirm").into());
    l10n.set_t_confirm_button_text(i18n.t("confirm_button_text").into());
    l10n.set_t_copy_name(i18n.t("copy_name").into());
    l10n.set_t_create_new_folder(i18n.t("create_new_folder").into());
    l10n.set_t_create_new_folder_tip(i18n.t("create_new_folder_tip").into());
    l10n.set_t_disagree(i18n.t("disagree").into());
    l10n.set_t_dislike(i18n.t("dislike").into());
    l10n.set_t_dl_action_delete(i18n.t("dl_action_delete").into());
    l10n.set_t_dl_action_open(i18n.t("dl_action_open").into());
    l10n.set_t_dl_action_pause(i18n.t("dl_action_pause").into());
    l10n.set_t_dl_action_pause_all(i18n.t("dl_action_pause_all").into());
    l10n.set_t_dl_action_resume(i18n.t("dl_action_resume").into());
    l10n.set_t_dl_action_resume_all(i18n.t("dl_action_resume_all").into());
    l10n.set_t_dl_action_retry(i18n.t("dl_action_retry").into());
    l10n.set_t_dl_action_share(i18n.t("dl_action_share").into());
    l10n.set_t_dl_auto_start_on_launch(i18n.t("dl_auto_start_on_launch").into());
    l10n.set_t_dl_dir(i18n.t("dl_dir").into());
    l10n.set_t_dl_empty(i18n.t("dl_empty").into());
    l10n.set_t_dl_file_name_placeholder(i18n.t("dl_file_name_placeholder").into());
    l10n.set_t_dl_notify_complete(i18n.t("dl_notify_complete").into());
    l10n.set_t_dl_only_wifi(i18n.t("dl_only_wifi").into());
    l10n.set_t_dl_quality_empty(i18n.t("dl_quality_empty").into());
    l10n.set_t_dl_quality_select_tip(i18n.t("dl_quality_select_tip").into());
    l10n.set_t_dl_quality_select_title(i18n.t("dl_quality_select_title").into());
    l10n.set_t_dl_quality_start(i18n.t("dl_quality_start").into());
    l10n.set_t_dl_save(i18n.t("dl_save").into());
    l10n.set_t_dl_settings_title(i18n.t("dl_settings_title").into());
    l10n.set_t_edit_metadata(i18n.t("edit_metadata").into());
    l10n.set_t_health_advanced_toggle(i18n.t("health_advanced_toggle").into());
    l10n.set_t_health_advanced_warning(i18n.t("health_advanced_warning").into());
    l10n.set_t_health_config_title(i18n.t("health_config_title").into());
    l10n.set_t_health_credentials_desc(i18n.t("health_credentials_desc").into());
    l10n.set_t_health_credentials_title(i18n.t("health_credentials_title").into());
    l10n.set_t_health_digest_clear(i18n.t("health_digest_clear").into());
    l10n.set_t_health_digest_now(i18n.t("health_digest_now").into());
    l10n.set_t_health_main_available(i18n.t("health_main_available").into());
    l10n.set_t_health_main_degraded(i18n.t("health_main_degraded").into());
    l10n.set_t_health_main_off(i18n.t("health_main_off").into());
    l10n.set_t_health_main_paused(i18n.t("health_main_paused").into());
    l10n.set_t_health_probe(i18n.t("health_probe").into());
    l10n.set_t_health_probe_one(i18n.t("health_probe_one").into());
    l10n.set_t_health_quality_matrix_tip(i18n.t("health_quality_matrix_tip").into());
    l10n.set_t_health_recent_anomaly(i18n.t("health_recent_anomaly").into());
    l10n.set_t_health_refresh(i18n.t("health_refresh").into());
    l10n.set_t_health_restore_default(i18n.t("health_restore_default").into());
    l10n.set_t_health_summary(i18n.t("health_summary").into());
    l10n.set_t_list_create(i18n.t("list_create").into());
    l10n.set_t_list_create_input_placeholder(i18n.t("list_create_input_placeholder").into());
    l10n.set_t_list_download_selected(i18n.t("list_download_selected").into());
    l10n.set_t_list_export(i18n.t("list_export").into());
    l10n.set_t_list_import(i18n.t("list_import").into());
    l10n.set_t_list_import_part_button_cancel(i18n.t("list_import_part_button_cancel").into());
    l10n.set_t_list_name_love(i18n.t("list_name_love").into());
    l10n.set_t_list_name_temp(i18n.t("list_name_temp").into());
    l10n.set_t_list_remove(i18n.t("list_remove").into());
    l10n.set_t_list_remove_cache(i18n.t("list_remove_cache").into());
    l10n.set_t_list_rename(i18n.t("list_rename").into());
    l10n.set_t_list_scan_download_dir(i18n.t("list_scan_download_dir").into());
    l10n.set_t_list_select_all(i18n.t("list_select_all").into());
    l10n.set_t_list_select_local_file(i18n.t("list_select_local_file").into());
    l10n.set_t_list_select_range(i18n.t("list_select_range").into());
    l10n.set_t_list_select_single(i18n.t("list_select_single").into());
    l10n.set_t_list_select_unall(i18n.t("list_select_unall").into());
    l10n.set_t_list_sort(i18n.t("list_sort").into());
    l10n.set_t_list_sort_modal_by_down(i18n.t("list_sort_modal_by_down").into());
    l10n.set_t_list_sort_modal_by_field(i18n.t("list_sort_modal_by_field").into());
    l10n.set_t_list_sort_modal_by_random(i18n.t("list_sort_modal_by_random").into());
    l10n.set_t_list_sort_modal_by_source(i18n.t("list_sort_modal_by_source").into());
    l10n.set_t_list_sort_modal_by_time(i18n.t("list_sort_modal_by_time").into());
    l10n.set_t_list_sort_modal_by_type(i18n.t("list_sort_modal_by_type").into());
    l10n.set_t_list_sort_modal_by_up(i18n.t("list_sort_modal_by_up").into());
    l10n.set_t_lists__duplicate(i18n.t("lists__duplicate").into());
    l10n.set_t_loading(i18n.t("loading").into());
    l10n.set_t_metadata_edit_modal_file_name(i18n.t("metadata_edit_modal_file_name").into());
    l10n.set_t_metadata_edit_modal_form_album_name(i18n.t("metadata_edit_modal_form_album_name").into());
    l10n.set_t_metadata_edit_modal_form_lyric(i18n.t("metadata_edit_modal_form_lyric").into());
    l10n.set_t_metadata_edit_modal_form_match_lyric(i18n.t("metadata_edit_modal_form_match_lyric").into());
    l10n.set_t_metadata_edit_modal_form_name(i18n.t("metadata_edit_modal_form_name").into());
    l10n.set_t_metadata_edit_modal_form_parse_name(i18n.t("metadata_edit_modal_form_parse_name").into());
    l10n.set_t_metadata_edit_modal_form_parse_name_singer(i18n.t("metadata_edit_modal_form_parse_name_singer").into());
    l10n.set_t_metadata_edit_modal_form_parse_singer_name(i18n.t("metadata_edit_modal_form_parse_singer_name").into());
    l10n.set_t_metadata_edit_modal_form_pic(i18n.t("metadata_edit_modal_form_pic").into());
    l10n.set_t_metadata_edit_modal_form_remove_pic(i18n.t("metadata_edit_modal_form_remove_pic").into());
    l10n.set_t_metadata_edit_modal_form_select_pic(i18n.t("metadata_edit_modal_form_select_pic").into());
    l10n.set_t_metadata_edit_modal_form_singer(i18n.t("metadata_edit_modal_form_singer").into());
    l10n.set_t_metadata_edit_modal_processing(i18n.t("metadata_edit_modal_processing").into());
    l10n.set_t_metadata_edit_modal_title(i18n.t("metadata_edit_modal_title").into());
    l10n.set_t_move_to(i18n.t("move_to").into());
    l10n.set_t_music_source_detail(i18n.t("music_source_detail").into());
    l10n.set_t_nav_download(i18n.t("nav_download").into());
    l10n.set_t_nav_exit(i18n.t("nav_exit").into());
    l10n.set_t_nav_health(i18n.t("nav_health").into());
    l10n.set_t_nav_love(i18n.t("nav_love").into());
    l10n.set_t_nav_search(i18n.t("nav_search").into());
    l10n.set_t_nav_setting(i18n.t("nav_setting").into());
    l10n.set_t_nav_songlist(i18n.t("nav_songlist").into());
    l10n.set_t_nav_source(i18n.t("nav_source").into());
    l10n.set_t_nav_timeout_exit(i18n.t("nav_timeout_exit").into());
    l10n.set_t_nav_top(i18n.t("nav_top").into());
    l10n.set_t_never_show(i18n.t("never_show").into());
    l10n.set_t_no_item(i18n.t("no_item").into());
    l10n.set_t_ok(i18n.t("ok").into());
    l10n.set_t_open_storage_select_path_tip(i18n.t("open_storage_select_path_tip").into());
    l10n.set_t_play(i18n.t("play").into());
    l10n.set_t_play_all(i18n.t("play_all").into());
    l10n.set_t_play_detail_header_timer(i18n.t("play_detail_header_timer").into());
    l10n.set_t_play_detail_setting_equalizer(i18n.t("play_detail_setting_equalizer").into());
    l10n.set_t_play_detail_setting_equalizer_reset(i18n.t("play_detail_setting_equalizer_reset").into());
    l10n.set_t_play_detail_setting_lrc_align_center(i18n.t("play_detail_setting_lrc_align_center").into());
    l10n.set_t_play_detail_setting_lrc_align_left(i18n.t("play_detail_setting_lrc_align_left").into());
    l10n.set_t_play_detail_setting_lrc_align_right(i18n.t("play_detail_setting_lrc_align_right").into());
    l10n.set_t_play_detail_setting_playback_rate_reset(i18n.t("play_detail_setting_playback_rate_reset").into());
    l10n.set_t_play_detail_setting_sleep_fade(i18n.t("play_detail_setting_sleep_fade").into());
    l10n.set_t_play_detail_setting_track_fade(i18n.t("play_detail_setting_track_fade").into());
    l10n.set_t_play_later(i18n.t("play_later").into());
    l10n.set_t_playing(i18n.t("playing").into());
    l10n.set_t_search__welcome(i18n.t("search__welcome").into());
    l10n.set_t_search_history_search(i18n.t("search_history_search").into());
    l10n.set_t_search_hot_search(i18n.t("search_hot_search").into());
    l10n.set_t_search_placeholder(i18n.t("search_placeholder").into());
    l10n.set_t_search_type_music(i18n.t("search_type_music").into());
    l10n.set_t_search_type_songlist(i18n.t("search_type_songlist").into());
    l10n.set_t_setting_about_current_version(i18n.t("setting_about_current_version").into());
    l10n.set_t_setting_lyric_desktop(i18n.t("setting_lyric_desktop").into());
    l10n.set_t_setting_other_log_btn_clean(i18n.t("setting_other_log_btn_clean").into());
    l10n.set_t_setting_player(i18n.t("setting_player").into());
    l10n.set_t_setting_version(i18n.t("setting_version").into());
    l10n.set_t_setting_version_show_ver_modal(i18n.t("setting_version_show_ver_modal").into());
    l10n.set_t_songlist_open_input_placeholder(i18n.t("songlist_open_input_placeholder").into());
    l10n.set_t_songlist_open_input_tip(i18n.t("songlist_open_input_tip").into());
    l10n.set_t_songlist_tag_default(i18n.t("songlist_tag_default").into());
    l10n.set_t_source_real_all(i18n.t("source_real_all").into());
    l10n.set_t_source_real_kw(i18n.t("source_real_kw").into());
    l10n.set_t_source_update_btn(i18n.t("source_update_btn").into());
    l10n.set_t_source_update_btn_doing(i18n.t("source_update_btn_doing").into());
    l10n.set_t_source_update_confirm(i18n.t("source_update_confirm").into());
    l10n.set_t_timeout_exit_input_tip(i18n.t("timeout_exit_input_tip").into());
    l10n.set_t_timeout_exit_label_isPlayed(i18n.t("timeout_exit_label_isPlayed").into());
    l10n.set_t_timeout_exit_min(i18n.t("timeout_exit_min").into());
    l10n.set_t_toggle_source(i18n.t("toggle_source").into());
    l10n.set_t_user_api_btn_import_local(i18n.t("user_api_btn_import_local").into());
    l10n.set_t_user_api_btn_import_online(i18n.t("user_api_btn_import_online").into());
    l10n.set_t_user_api_btn_import_online_input_loading(i18n.t("user_api_btn_import_online_input_loading").into());
    l10n.set_t_user_api_btn_import_online_input_tip(i18n.t("user_api_btn_import_online_input_tip").into());
    l10n.set_t_version_btn_ignore(i18n.t("version_btn_ignore").into());
    l10n.set_t_version_btn_new(i18n.t("version_btn_new").into());
    l10n.set_t_version_label_latest_ver(i18n.t("version_label_latest_ver").into());
    l10n.set_t_health_config_btn(i18n.t("health_config_btn").into());
    l10n.set_c_refreshing(custom_text(&i18n.locale, "c_refreshing").into());
    l10n.set_c_release_refresh(custom_text(&i18n.locale, "c_release_refresh").into());
    l10n.set_c_pull_refresh(custom_text(&i18n.locale, "c_pull_refresh").into());
    l10n.set_c_download_current(custom_text(&i18n.locale, "c_download_current").into());
    l10n.set_c_select_setting_category(custom_text(&i18n.locale, "c_select_setting_category").into());
    l10n.set_c_refresh_diagnostics(custom_text(&i18n.locale, "c_refresh_diagnostics").into());
    l10n.set_c_health_score_prefix(custom_text(&i18n.locale, "c_health_score_prefix").into());
    l10n.set_c_health_success_prefix(custom_text(&i18n.locale, "c_health_success_prefix").into());
    l10n.set_c_health_avg_prefix(custom_text(&i18n.locale, "c_health_avg_prefix").into());
    l10n.set_c_health_short_prefix(custom_text(&i18n.locale, "c_health_short_prefix").into());
    l10n.set_c_health_blocked_prefix(custom_text(&i18n.locale, "c_health_blocked_prefix").into());
    l10n.set_c_health_disable_source(custom_text(&i18n.locale, "c_health_disable_source").into());
    l10n.set_c_health_enable_source(custom_text(&i18n.locale, "c_health_enable_source").into());
    l10n.set_c_refresh_sources(custom_text(&i18n.locale, "c_refresh_sources").into());
    l10n.set_c_sources_hint(custom_text(&i18n.locale, "c_sources_hint").into());
    l10n.set_c_sources_empty(custom_text(&i18n.locale, "c_sources_empty").into());
    l10n.set_c_source_enabled(custom_text(&i18n.locale, "c_source_enabled").into());
    l10n.set_c_source_enable(custom_text(&i18n.locale, "c_source_enable").into());
    l10n.set_c_update_hint_on(custom_text(&i18n.locale, "c_update_hint_on").into());
    l10n.set_c_update_hint_off(custom_text(&i18n.locale, "c_update_hint_off").into());
    l10n.set_c_play_mode_prefix(custom_text(&i18n.locale, "c_play_mode_prefix").into());
    l10n.set_c_equalizer_params(custom_text(&i18n.locale, "c_equalizer_params").into());
    l10n.set_c_storage(custom_text(&i18n.locale, "c_storage").into());
    l10n.set_c_new_folder(custom_text(&i18n.locale, "c_new_folder").into());
    l10n.set_c_parent_directory(custom_text(&i18n.locale, "c_parent_directory").into());
    l10n.set_c_enabled(custom_text(&i18n.locale, "c_enabled").into());
    l10n.set_c_load_failed_retry(custom_text(&i18n.locale, "c_load_failed_retry").into());
    l10n.set_c_no_songs(custom_text(&i18n.locale, "c_no_songs").into());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::get_messages;

    #[test]
    fn custom_i18n_entries_complete_and_unique() {
        let mut keys = std::collections::HashSet::new();
        for (key, zh_cn, zh_tw, en_us) in CUSTOM_I18N {
            assert!(keys.insert(*key), "duplicate custom key {key}");
            assert!(!zh_cn.is_empty() && !zh_tw.is_empty() && !en_us.is_empty(), "{key}");
            assert_eq!(custom_text("zh_cn", key), *zh_cn);
            assert_eq!(custom_text("zh_tw", key), *zh_tw);
            assert_eq!(custom_text("en_us", key), *en_us);
        }
        assert_eq!(CUSTOM_I18N.len(), 178);
    }

    #[test]
    fn every_pushed_key_exists_in_all_locales() {
        assert!(UI_I18N_KEYS.len() > 100);
        for key in UI_I18N_KEYS {
            for locale in crate::lang::AVAILABLE_LOCALES {
                let table = get_messages(locale).expect("locale table");
                let value = table.get(*key).and_then(|v| v.as_str()).unwrap_or("");
                assert!(!value.is_empty(), "{locale} missing/empty {key}");
            }
        }
    }
}
