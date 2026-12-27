#!/usr/bin/env python3
"""Generate docs/SOURCE_MAP.md from the read-only B27 baseline.

Baseline files are read strictly through `git show <commit>:<path>` (never from
the baseline working tree).  Every non-removed destination path is checked for
existence in the rewrite repository before the table is written.
"""

from __future__ import annotations

import argparse
import hashlib
import subprocess
import sys
from pathlib import Path

DEFAULT_COMMIT = "7035d65cbf0c1ff6fa56dedd73b1439a8bacbc46"


def git_show(repo: str, commit: str, path: str) -> bytes:
    return subprocess.check_output(["git", "-C", repo, "show", f"{commit}:{path}"])


def git_list(repo: str, commit: str, prefix: str) -> list[str]:
    out = subprocess.check_output(
        ["git", "-C", repo, "ls-tree", "-r", "--name-only", commit, prefix]
    )
    return out.decode("utf-8").splitlines()


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


UI = "ui/main.slint"
LIB = "src/lib.rs"
CTRL = "src/app_controller.rs"
WORKER = "src/app_worker.rs"
SETTING = "src/setting_defs.rs"
UI_I18N = "src/ui_i18n.rs"
MUSIC_SDK = "src/utils/music_sdk"

# (strategy, targets, note)
REMOVED_SYNC = (
    "定制版移除",
    [],
    "定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项",
)
REMOVED_COMMENT = (
    "定制版移除",
    [],
    "定制版已无评论页入口（B-11）；评论 UI/适配器不纳入必需还原项",
)
REMOVED_BACKUP = (
    "定制版移除",
    [],
    "定制版已移除备份/恢复设置页（B-08）；不纳入必需还原项",
)
REMOVED_OTHER = (
    "定制版移除",
    [],
    "定制版已移除「其他」设置页（B-08）；底层不喜欢规则保留在 core/dislike_list.rs",
)
REMOVED_ALBUM_SINGER = (
    "定制版移除",
    [],
    "定制版无歌手/专辑详情入口（REWRITE_BOUNDARY），KG/MG 专辑与歌手适配器不纳入",
)
B27_DISABLED = (
    "B27 未启用",
    [f"{MUSIC_SDK}/mod.rs"],
    "B27 的 index.js 已注释 bd，不在 allSources 中；未支持源沿用统一错误语义",
)

# Explicit mappings for files whose Rust destination is not the same path.
OVERRIDES: dict[str, tuple[str, list[str], str]] = {
    # config
    "config/buildNumber.ts": ("Rust 等价实现", ["src/config/build_number.rs"], "对应本地无 buildNumber 时显示 1.9.4 的口径"),
    "config/index.js": ("Rust 等价实现", ["src/app_controller.rs", "src/plugins/media3_queue.rs"], "默认占位音频/常量由控制器与 Media3 队列承载"),
    "config/globalData.ts": ("Rust 等价实现", ["src/lib.rs", "src/app_controller.rs"], "全局只读上下文合入 Slint 主循环与控制器"),
    "config/migrate.ts": ("Rust 等价实现", ["src/config/migrate_setting.rs"], "旧配置迁移规则"),
    "config/migrateSetting.ts": ("Rust 等价实现", ["src/config/migrate_setting.rs"], "设置版本迁移"),
    # core
    "core/apiSource.ts": ("Rust 等价实现", ["src/core/api_source.rs"], "自定义源切换与请求入口"),
    "core/common.ts": ("Rust 等价实现", ["src/core/common.rs"], "公共弹窗/协议/通用动作"),
    "core/desktopLyric.ts": ("Rust 等价实现", ["src/plugins/desktop_lyric.rs", "src/lib.rs"], "桌面歌词状态与窗口同步"),
    "core/dislikeList.ts": ("Rust 等价实现", ["src/core/dislike_list.rs", "src/utils/dislike_manage.rs"], "不喜欢列表规则与持久化"),
    "core/download/downloadErrors.ts": ("Rust 等价实现", ["src/core/download_fs.rs", "src/core/download.rs"], "下载错误分类"),
    "core/download/downloadFs.ts": ("Rust 等价实现", ["src/core/download_fs.rs"], "下载文件系统抽象与命名"),
    "core/download/downloadStorage.ts": ("Rust 等价实现", ["src/core/download_fs.rs", "src/plugins/storage.rs"], "下载列表存储接入"),
    "core/download/downloadUiActions.ts": ("Rust 等价实现", ["src/core/download_ui.rs", "src/app_controller.rs"], "下载页动作"),
    "core/downloadManager.ts": ("Rust 等价实现", ["src/core/download_manager.rs", "src/app_controller.rs", "src/app_worker.rs"], "下载任务调度由控制器/worker 承载，保留恢复辅助"),
    "core/healthDiagnostics.ts": ("Rust 等价实现", ["src/core/health_diagnostics.rs"], "健康诊断数据与导出"),
    "core/healthDiagnosticsView.ts": ("Rust 等价实现", ["src/core/health_diagnostics.rs", "src/app_controller.rs"], "健康诊断视图模型"),
    "core/healthDigest.ts": ("Rust 等价实现", ["src/core/health_digest.rs"], "健康摘要"),
    "core/healthDigestUpload.ts": ("Rust 等价实现", ["src/core/health_digest.rs", "src/app_worker.rs"], "健康摘要上传任务"),
    "core/healthLog.ts": ("Rust 等价实现", ["src/core/health_log.rs", "src/core/health_log_runtime.rs"], "健康日志"),
    "core/healthSourceBinding.ts": ("Rust 等价实现", ["src/core/health_source_binding.rs"], "源健康绑定"),
    "core/healthStatus.ts": ("Rust 等价实现", ["src/core/health_status.rs"], "健康状态聚合"),
    "core/hotSearch.ts": ("Rust 等价实现", ["src/core/hot_search.rs"], "热词缓存与拉取"),
    "core/init/common.ts": ("Rust 等价实现", ["src/lib.rs", "src/app_controller.rs"], "初始化公共步骤合入主循环/控制器"),
    "core/init/dataInit.ts": ("Rust 等价实现", ["src/app_controller.rs", "src/lib.rs"], "数据初始化与迁移在控制器启动路径执行"),
    "core/init/index.ts": ("Rust 等价实现", ["src/core/init/mod.rs", "src/app_controller.rs", "src/lib.rs"], "初始化顺序编排"),
    "core/init/sync.ts": REMOVED_SYNC,
    "core/init/theme.ts": ("Rust 等价实现", ["src/core/theme.rs"], "主题初始化"),
    "core/init/i18n.ts": ("Rust 等价实现", ["src/core/init/i18n.rs"], "语言初始化"),
    "core/init/player/equalizer.ts": ("Rust 等价实现", ["src/core/player/equalizer.rs"], "均衡器状态"),
    "core/init/player/index.ts": ("Rust 等价实现", ["src/core/player/init_events.rs", "src/app_controller.rs"], "播放器初始化事件"),
    "core/init/player/lyric.ts": ("Rust 等价实现", ["src/core/player/lyric_playline.rs", "src/lib.rs", "src/plugins/desktop_lyric.rs"], "歌词行与桌面歌词同步"),
    "core/init/player/playInfo.ts": ("Rust 等价实现", ["src/app_controller.rs", "src/core/player/plugin_track.rs"], "播放信息同步"),
    "core/init/player/playProgress.ts": ("Rust 等价实现", ["src/app_controller.rs", "src/lib.rs", "src/core/player/play_count.rs"], "进度与播放计数"),
    "core/init/player/playStatus.ts": ("Rust 等价实现", ["src/core/player/init_events.rs", "src/core/player/control.rs"], "播放状态事件"),
    "core/init/player/player.ts": ("Rust 等价实现", ["src/core/player/init_events.rs", "src/core/player/control.rs", "src/app_controller.rs"], "播放器初始化与事件接线"),
    "core/init/player/playerEvent.ts": ("Rust 等价实现", ["src/core/player/init_events.rs", "src/core/player/playback_error.rs", "src/core/player/url_request.rs"], "播放事件/错误/取链请求"),
    "core/init/player/preloadNextMusic.ts": ("Rust 等价实现", ["src/core/player/init_events.rs", "src/app_worker.rs"], "下一曲预取"),
    "core/init/player/watchList.ts": ("Rust 等价实现", ["src/core/player/init_events.rs", "src/core/player/queue_filter.rs"], "列表变化监听"),
    "core/init/deeplink/index.ts": ("Rust 等价实现", ["src/core/init/deeplink.rs", "src/app_controller.rs"], "lxmusic:// 深链入口"),
    "core/init/userApi/builtinSource.ts": ("Rust 等价实现", ["src/core/user_api_init.rs", "src/core/builtin_source.rs"], "内置聚合源装载"),
    "core/init/userApi/index.ts": ("Rust 等价实现", ["src/core/user_api_init.rs", "src/app_controller.rs"], "自定义源初始化"),
    "core/init/userApi/mediaBody.ts": ("Rust 等价实现", ["src/core/user_api_media.rs"], "自定义源媒体请求体"),
    "core/init/userApi/request.ts": ("Rust 等价实现", ["src/core/http_request.rs", "src/plugins/user_api_js.rs"], "自定义源网络桥"),
    "core/init/userApi/sourceContract.ts": ("Rust 等价实现", ["src/core/source_contract.rs", "src/plugins/user_api_js.rs"], "源脚本契约校验"),
    "core/leaderboard.ts": ("Rust 等价实现", ["src/core/leaderboard.rs"], "榜单查询与会话"),
    "core/license/index.ts": ("Rust 等价实现", ["src/core/license/mod.rs"], "离线授权主服务"),
    "core/list.ts": ("Rust 等价实现", ["src/core/list.rs", "src/core/list_manager.rs"], "列表读写与状态"),
    "core/lyric.ts": ("Rust 等价实现", ["src/utils/lrc_tools.rs", "src/core/player/lyric_playline.rs"], "歌词解析/播放行"),
    "core/music/download.ts": ("Rust 等价实现", ["src/core/music/download.rs"], "在线下载取链"),
    "core/music/index.ts": ("Rust 等价实现", ["src/core/music/index.rs"], "音乐聚合入口"),
    "core/music/local.ts": ("Rust 等价实现", ["src/core/music/local.rs"], "本地音乐读取"),
    "core/music/online.ts": ("Rust 等价实现", ["src/core/music/online.rs"], "在线音乐取链"),
    "core/music/otherSourceCache.ts": ("Rust 等价实现", ["src/core/music/other_source_cache.rs"], "跨源缓存"),
    "core/music/playbackBudget.ts": ("Rust 等价实现", ["src/core/music/playback_budget.rs"], "播放预算"),
    "core/music/playbackGuard.ts": ("Rust 等价实现", ["src/core/music/playback_guard.rs"], "播放守卫"),
    "core/music/sourceLabel.ts": ("Rust 等价实现", ["src/core/music/source_label.rs"], "音源标签"),
    "core/music/timeout.ts": ("Rust 等价实现", ["src/core/music/playback_budget.rs", "src/core/music/online.rs"], "取链超时与预算"),
    "core/music/utils.ts": ("Rust 等价实现", ["src/core/music/sdk_utils.rs", "src/core/music/find_music.rs", "src/core/music/user_api_sdk.rs"], "跨源查找/工具"),
    "core/officialVersion.ts": ("Rust 等价实现", ["src/core/version.rs", "src/app_worker.rs"], "官方版本检查"),
    "core/player/equalizer.ts": ("Rust 等价实现", ["src/core/player/equalizer.rs"], "均衡器控制"),
    "core/player/equalizerBands.ts": ("Rust 等价实现", ["src/core/player/equalizer_bands.rs"], "均衡器频段表"),
    "core/player/pitch.ts": ("Rust 等价实现", ["src/core/player/pitch.rs"], "音调"),
    "core/player/playCount.ts": ("Rust 等价实现", ["src/core/player/play_count.rs"], "播放计数"),
    "core/player/playInfo.ts": ("Rust 等价实现", ["src/core/player/plugin_track.rs", "src/app_controller.rs"], "播放信息状态"),
    "core/player/playStatus.ts": ("Rust 等价实现", ["src/core/player/control.rs", "src/core/player/init_events.rs"], "播放状态"),
    "core/player/playedList.ts": ("Rust 等价实现", ["src/core/player/control.rs", "src/core/player/queue_filter.rs"], "已播列表与队列过滤"),
    "core/player/player.ts": ("Rust 等价实现", ["src/core/player/init_events.rs", "src/core/player/control.rs", "src/core/player/plugin_track.rs", "src/app_controller.rs"], "播放器控制"),
    "core/player/progress.ts": ("Rust 等价实现", ["src/core/player/init_events.rs", "src/app_controller.rs"], "进度推进"),
    "core/player/repeatMode.ts": ("Rust 等价实现", ["src/core/player/repeat_mode.rs"], "循环模式"),
    "core/player/tempPlayList.ts": ("Rust 等价实现", ["src/core/player/control.rs", "src/core/player/queue_filter.rs", "src/app_controller.rs"], "临时播放列表"),
    "core/player/timeoutExit.ts": ("Rust 等价实现", ["src/core/player/timeout_exit.rs"], "定时退出"),
    "core/player/utils.ts": ("Rust 等价实现", ["src/core/player/plugin_track.rs", "src/core/player/playback_error.rs"], "播放器辅助"),
    "core/player/volumeFade.ts": ("Rust 等价实现", ["src/core/player/volume_fade.rs"], "音量淡入淡出"),
    "core/player/volumeFadeCurve.ts": ("Rust 等价实现", ["src/core/player/volume_fade_curve.rs"], "淡化曲线"),
    "core/search/search.ts": ("Rust 等价实现", ["src/core/search/mod.rs"], "搜索调度"),
    "core/sourceConfig.ts": ("Rust 等价实现", ["src/core/source_config.rs"], "源配置"),
    "core/sourceHealthPersistence.ts": ("Rust 等价实现", ["src/core/source_health_persistence.rs"], "源健康持久化"),
    "core/sync.ts": REMOVED_SYNC,
    "core/syncSourceList.ts": ("Rust 等价实现", ["src/app_controller.rs", "src/core/list.rs"], "列表源同步合并逻辑保留；同步服务已移除"),
    "core/userApi.ts": ("Rust 等价实现", ["src/core/user_api.rs", "src/core/user_api_service.rs"], "自定义源管理服务"),
    "core/version.ts": ("Rust 等价实现", ["src/core/version.rs"], "版本比较与更新状态"),
    # event (all)
    "event/Event.ts": ("Rust 事件通道合入", ["src/app_controller.rs", "src/app_worker.rs", "src/lib.rs"], "事件总线由控制器/worker 通道及 Slint 属性替代"),
    "event/EventProvider.ts": ("Rust 事件通道合入", ["src/app_controller.rs", "src/app_worker.rs", "src/lib.rs"], "事件总线由控制器/worker 通道及 Slint 属性替代"),
    "event/EventTypes.ts": ("Rust 事件通道合入", ["src/app_controller.rs", "src/app_worker.rs", "src/lib.rs"], "事件类型合入控制器/worker 消息"),
    "event/Names.ts": ("Rust 事件通道合入", ["src/app_controller.rs", "src/app_worker.rs", "src/lib.rs"], "事件名称合入控制器/worker"),
    # navigation
    "navigation/components/LicenseModal.tsx": ("Slint 合并实现", [UI, "src/core/license/mod.rs", CTRL], "离线授权弹窗"),
    "navigation/components/PactModal.tsx": ("Slint 合并实现", [UI, CTRL, LIB], "许可协议弹窗（B27 中文法律全文保留）"),
    "navigation/components/SyncModeModal.tsx": REMOVED_SYNC,
    "navigation/components/VersionModal.tsx": ("Slint 合并实现", [UI, "src/core/version.rs", WORKER, CTRL], "版本更新弹窗"),
    "navigation/components/ModalContent.tsx": ("Slint 合并实现", [UI, CTRL], "弹窗通用容器"),
    # plugins
    "plugins/equalizer.ts": ("Rust 等价实现", ["src/core/player/equalizer.rs", "src/plugins/android_player.rs", "android/app/src/main/java/cn/toside/music/mobile/player/PlayerBridge.java"], "均衡器 JNI 薄层"),
    "plugins/lyric.ts": ("Rust 等价实现", ["src/plugins/desktop_lyric.rs", "android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java", UI], "桌面歌词窗口"),
    "plugins/player/hook.ts": ("Rust 等价实现", ["src/plugins/android_player.rs", CTRL], "播放器事件钩子"),
    "plugins/player/index.ts": ("Rust 等价实现", ["src/plugins/android_player.rs", "android/app/src/main/java/cn/toside/music/mobile/player/Media3PlaybackService.java", "src/core/player/play_transitions.rs"], "Media3 播放服务桥"),
    "plugins/player/playList.ts": ("Rust 等价实现", ["src/plugins/media3_queue.rs", "src/core/player/plugin_track.rs", CTRL], "Media3 队列镜像"),
    "plugins/player/service.ts": ("Rust 等价实现", ["src/plugins/android_player.rs", "android/app/src/main/java/cn/toside/music/mobile/player/Media3PlaybackService.java", "src/core/player/init_events.rs"], "播放前台服务"),
    "plugins/player/utils.ts": ("Rust 等价实现", ["src/core/player/plugin_track.rs", "src/core/player/notification_metadata.rs", "src/core/player/notification_actions.rs"], "通知元数据/动作"),
    "plugins/storage.ts": ("Rust 等价实现", ["src/plugins/storage.rs", "src/plugins/file_storage.rs"], "文件存储桥"),
    # utils
    "utils/bootLog.ts": ("Rust 等价实现", ["src/app_controller.rs", "src/core/runtime_log.rs"], "启动日志已合入运行时日志"),
    "utils/dislikeManage.ts": ("Rust 等价实现", ["src/utils/dislike_manage.rs"], "不喜欢列表管理"),
    "utils/errorHandle.ts": ("Rust 等价实现", ["src/utils/js.rs", LIB], "错误处理与 JS 语义辅助"),
    "utils/fileNameTemplate.ts": ("Rust 等价实现", ["src/utils/file_name_template.rs"], "文件命名模板"),
    "utils/fs.ts": ("Rust 等价实现", ["src/core/local_media.rs", "src/core/download_fs.rs", "src/plugins/storage.rs"], "文件系统操作"),
    "utils/index.ts": ("Rust 等价实现", ["src/utils/mod.rs"], "工具导出面"),
    "utils/listManage.ts": ("Rust 等价实现", ["src/core/list_manager.rs", "src/core/list.rs"], "列表管理"),
    "utils/localMediaMetadata.ts": ("Rust 等价实现", ["src/core/local_media.rs", "src/core/local_media_tags.rs", "src/core/local_media_extended.rs"], "本地媒体元数据"),
    "utils/log.ts": ("Rust 等价实现", ["src/core/runtime_log.rs", "src/utils/logger.rs"], "日志"),
    "utils/logger.ts": ("Rust 等价实现", ["src/core/runtime_log.rs", "src/utils/logger.rs"], "日志"),
    "utils/lrcTools.ts": ("Rust 等价实现", ["src/utils/lrc_tools.rs", "src/core/player/lyric_playline.rs"], "歌词工具"),
    "utils/message.ts": ("Rust 等价实现", [LIB, UI_I18N], "提示消息"),
    "utils/music.ts": ("Rust 等价实现", ["src/utils/music.rs"], "音乐辅助"),
    "utils/nativeModules/cache.ts": ("Rust 等价实现", ["src/plugins/permissions.rs", "android/app/src/main/java/cn/toside/music/mobile/player/PermissionBridge.java", "src/core/runtime_log.rs"], "缓存大小/清理薄层"),
    "utils/nativeModules/crypto.ts": ("Rust 等价实现", ["src/plugins/user_api_crypto.rs", "src/core/license/codec.rs"], "AES/RSA 与授权编码"),
    "utils/nativeModules/lyricDesktop.ts": ("Rust 等价实现", ["src/plugins/desktop_lyric.rs", "android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java"], "桌面歌词原生桥"),
    "utils/nativeModules/userApi.ts": ("Rust 等价实现", ["src/plugins/user_api_js.rs", "src/plugins/user_api_runtime.rs"], "QuickJS 宿主（Rust 侧替代 Java QuickJS）"),
    "utils/nativeModules/utils.ts": ("Rust 等价实现", ["src/plugins/permissions.rs", "android/app/src/main/java/cn/toside/music/mobile/player/PermissionBridge.java", CTRL], "权限/设备工具薄层"),
    "utils/officialVersion.ts": ("Rust 等价实现", ["src/core/version.rs"], "官方版本检查入口"),
    "utils/pixelRatio.ts": ("Slint 合并实现", [UI, "src/utils/common.rs"], "Slint 逻辑缩放替代"),
    "utils/request.js": ("Rust 等价实现", ["src/core/http_client.rs", "src/core/http_request.rs"], "HTTP 请求封装"),
    "utils/scroll.ts": ("Slint 合并实现", [UI, LIB], "滚动控制由 Slint 列表/回调承载"),
    "utils/sha256.ts": ("Rust 等价实现", ["src/utils/sha256.rs", "src/core/source_update.rs"], "SHA-256"),
    "utils/simplify-chinese-main/chinese.js": ("Rust 等价实现", ["src/utils/simplify_chinese.rs", "src/utils/simplify_chinese_data.txt"], "繁简转换表"),
    "utils/simplify-chinese-main/index.js": ("Rust 等价实现", ["src/utils/simplify_chinese.rs"], "繁简转换 API"),
    "utils/simplify-chinese-main/index.d.ts": ("Rust 等价实现", ["src/utils/simplify_chinese.rs"], "类型面由 Rust 模块替代"),
    "utils/simplify-chinese-main/.gitignore": ("基线文档留档", ["docs/baseline/utils/simplify-chinese-main/.gitignore"], "原样留档"),
    "utils/simplify-chinese-main/LICENSE.md": ("基线文档留档", ["docs/baseline/utils/simplify-chinese-main/LICENSE.md"], "原样留档"),
    "utils/simplify-chinese-main/README.md": ("基线文档留档", ["docs/baseline/utils/simplify-chinese-main/README.md"], "原样留档"),
    "utils/simplify-chinese-main/package.json": ("基线文档留档", ["docs/baseline/utils/simplify-chinese-main/package.json"], "原样留档"),
    "utils/tools.ts": ("Rust 等价实现", ["src/utils/common.rs", CTRL, LIB, "src/core/path_browser.rs"], "通用工具/路径与外部动作"),
    "utils/version.js": ("Rust 等价实现", ["src/utils/version.rs", "src/core/version.rs"], "版本辅助"),
    "utils/windowSizeTools.ts": ("Slint 合并实现", [UI, LIB], "窗口尺寸由 Slint 根属性驱动"),
    # utils/musicSdk aggregator
    "utils/musicSdk/api-source-info.ts": ("Rust 等价实现", [f"{MUSIC_SDK}/platform.rs", "src/config/source_availability.rs"], "音源能力信息"),
    "utils/musicSdk/api-source.js": ("Rust 等价实现", ["src/core/api_source.rs", f"{MUSIC_SDK}/platform.rs"], "自定义源/平台源聚合"),
    "utils/musicSdk/index.js": ("Rust 等价实现", [f"{MUSIC_SDK}/mod.rs", f"{MUSIC_SDK}/platform.rs"], "平台目录聚合"),
    "utils/musicSdk/options.js": ("Rust 等价实现", ["src/core/http_request.rs", f"{MUSIC_SDK}/http.rs"], "平台请求选项/头"),
    "utils/musicSdk/utils.js": ("Rust 等价实现", [f"{MUSIC_SDK}/mod.rs", f"{MUSIC_SDK}/songlist_utils.rs"], "平台通用工具"),
    "utils/musicSdk/versionChars.ts": ("Rust 等价实现", [f"{MUSIC_SDK}/mod.rs", f"{MUSIC_SDK}/platform.rs"], "版本特性判断"),
    "utils/musicSdk/xm.js": ("边界等价（占位）", [f"{MUSIC_SDK}/platform.rs", f"{MUSIC_SDK}/mod.rs"], "B27 的 xm 仅 reject 占位且不在 allSources；未支持源错误语义覆盖"),
    # musicSdk platforms
    "utils/musicSdk/au/hotSearch.js": ("Rust 等价实现", [f"{MUSIC_SDK}/hot_search.rs", f"{MUSIC_SDK}/au.rs"], "Audius 热词"),
    "utils/musicSdk/au/index.js": ("Rust 等价实现", [f"{MUSIC_SDK}/au.rs", f"{MUSIC_SDK}/platform.rs"], "Audius 平台入口"),
    "utils/musicSdk/au/leaderboard.js": ("Rust 等价实现", [f"{MUSIC_SDK}/leaderboard.rs", f"{MUSIC_SDK}/au.rs"], "Audius 榜单"),
    "utils/musicSdk/au/musicSearch.js": ("Rust 等价实现", [f"{MUSIC_SDK}/au.rs"], "Audius 搜索"),
    "utils/musicSdk/au/songList.js": ("Rust 等价实现", [f"{MUSIC_SDK}/au_songlist.rs"], "Audius 歌单"),
    "utils/musicSdk/au/utils.js": ("Rust 等价实现", [f"{MUSIC_SDK}/au_utils.rs"], "Audius 工具"),
    "utils/musicSdk/kg/hotSearch.js": ("Rust 等价实现", [f"{MUSIC_SDK}/hot_search.rs", f"{MUSIC_SDK}/kg.rs"], "酷狗热词"),
    "utils/musicSdk/kg/index.js": ("Rust 等价实现", [f"{MUSIC_SDK}/kg.rs"], "酷狗平台入口"),
    "utils/musicSdk/kg/leaderboard.js": ("Rust 等价实现", [f"{MUSIC_SDK}/leaderboard.rs"], "酷狗榜单"),
    "utils/musicSdk/kg/lyric.js": ("Rust 等价实现", [f"{MUSIC_SDK}/lyric.rs"], "酷狗歌词"),
    "utils/musicSdk/kg/musicInfo.js": ("Rust 等价实现", [f"{MUSIC_SDK}/music_info.rs"], "酷狗歌曲信息"),
    "utils/musicSdk/kg/musicSearch.js": ("Rust 等价实现", [f"{MUSIC_SDK}/kg.rs"], "酷狗搜索"),
    "utils/musicSdk/kg/pic.js": ("Rust 等价实现", [f"{MUSIC_SDK}/pic.rs"], "酷狗封面"),
    "utils/musicSdk/kg/songList.js": ("Rust 等价实现", [f"{MUSIC_SDK}/kg_songlist.rs"], "酷狗歌单"),
    "utils/musicSdk/kg/tipSearch.js": ("Rust 等价实现", [f"{MUSIC_SDK}/tip_search.rs"], "酷狗搜索建议"),
    "utils/musicSdk/kg/util.js": ("Rust 等价实现", [f"{MUSIC_SDK}/kg_songlist.rs", f"{MUSIC_SDK}/kg.rs"], "酷狗工具"),
    "utils/musicSdk/kg/vendors/infSign.min.js": ("Rust 等价实现", [f"{MUSIC_SDK}/kg_songlist.rs"], "酷狗签名（Rust 实现）"),
    "utils/musicSdk/kg/album.js": REMOVED_ALBUM_SINGER,
    "utils/musicSdk/kg/singer.js": REMOVED_ALBUM_SINGER,
    "utils/musicSdk/kg/comment.js": REMOVED_COMMENT,
    "utils/musicSdk/kw/album.js": ("Rust 等价实现", [f"{MUSIC_SDK}/kw_songlist.rs"], "酷我专辑（详情与歌曲列表）"),
    "utils/musicSdk/kw/decodeLyric.js": ("Rust 等价实现", [f"{MUSIC_SDK}/lyric.rs"], "歌词解码"),
    "utils/musicSdk/kw/hotSearch.js": ("Rust 等价实现", [f"{MUSIC_SDK}/hot_search.rs", f"{MUSIC_SDK}/kw.rs"], "酷我热词"),
    "utils/musicSdk/kw/index.js": ("Rust 等价实现", [f"{MUSIC_SDK}/platform.rs", f"{MUSIC_SDK}/kw.rs"], "酷我平台入口与特殊方法"),
    "utils/musicSdk/kw/leaderboard.js": ("Rust 等价实现", [f"{MUSIC_SDK}/leaderboard.rs"], "酷我榜单"),
    "utils/musicSdk/kw/lyric.js": ("Rust 等价实现", [f"{MUSIC_SDK}/lyric.rs"], "酷我歌词"),
    "utils/musicSdk/kw/musicSearch.js": ("Rust 等价实现", [f"{MUSIC_SDK}/kw.rs"], "酷我搜索"),
    "utils/musicSdk/kw/pic.js": ("Rust 等价实现", [f"{MUSIC_SDK}/pic.rs"], "酷我封面"),
    "utils/musicSdk/kw/songList.js": ("Rust 等价实现", [f"{MUSIC_SDK}/kw_songlist.rs"], "酷我歌单"),
    "utils/musicSdk/kw/tipSearch.js": ("Rust 等价实现", [f"{MUSIC_SDK}/tip_search.rs"], "酷我搜索建议"),
    "utils/musicSdk/kw/util.js": ("Rust 等价实现", [f"{MUSIC_SDK}/kw_songlist.rs", f"{MUSIC_SDK}/kw.rs"], "酷我工具"),
    "utils/musicSdk/kw/comment.js": REMOVED_COMMENT,
    "utils/musicSdk/mg/album.js": REMOVED_ALBUM_SINGER,
    "utils/musicSdk/mg/comment.js": REMOVED_COMMENT,
    "utils/musicSdk/mg/hotSearch.js": ("Rust 等价实现", [f"{MUSIC_SDK}/hot_search.rs", f"{MUSIC_SDK}/mg.rs"], "咪咕热词"),
    "utils/musicSdk/mg/index.js": ("Rust 等价实现", [f"{MUSIC_SDK}/mg.rs"], "咪咕平台入口"),
    "utils/musicSdk/mg/leaderboard.js": ("Rust 等价实现", [f"{MUSIC_SDK}/leaderboard.rs"], "咪咕榜单"),
    "utils/musicSdk/mg/lyric.js": ("Rust 等价实现", [f"{MUSIC_SDK}/lyric.rs", f"{MUSIC_SDK}/mg_mrc.rs"], "咪咕歌词与 MRC 解码"),
    "utils/musicSdk/mg/musicInfo.js": ("Rust 等价实现", [f"{MUSIC_SDK}/music_info.rs"], "咪咕歌曲信息"),
    "utils/musicSdk/mg/musicSearch.js": ("Rust 等价实现", [f"{MUSIC_SDK}/mg.rs"], "咪咕搜索"),
    "utils/musicSdk/mg/pic.js": ("Rust 等价实现", [f"{MUSIC_SDK}/pic.rs"], "咪咕封面"),
    "utils/musicSdk/mg/songId.js": ("Rust 等价实现", [f"{MUSIC_SDK}/mg_songlist.rs", f"{MUSIC_SDK}/mg.rs"], "咪咕 ID 处理"),
    "utils/musicSdk/mg/songList.js": ("Rust 等价实现", [f"{MUSIC_SDK}/mg_songlist.rs"], "咪咕歌单"),
    "utils/musicSdk/mg/tipSearch.js": ("Rust 等价实现", [f"{MUSIC_SDK}/tip_search.rs"], "咪咕搜索建议"),
    "utils/musicSdk/mg/utils/index.js": ("Rust 等价实现", [f"{MUSIC_SDK}/mg.rs", f"{MUSIC_SDK}/mg_songlist.rs"], "咪咕工具"),
    "utils/musicSdk/mg/utils/mrc.js": ("Rust 等价实现", [f"{MUSIC_SDK}/mg_mrc.rs"], "MRC 解码"),
    "utils/musicSdk/tx/comment.js": REMOVED_COMMENT,
    "utils/musicSdk/tx/hotSearch.js": ("Rust 等价实现", [f"{MUSIC_SDK}/hot_search.rs", f"{MUSIC_SDK}/tx.rs"], "QQ 热词"),
    "utils/musicSdk/tx/index.js": ("Rust 等价实现", [f"{MUSIC_SDK}/tx.rs"], "QQ 平台入口"),
    "utils/musicSdk/tx/leaderboard.js": ("Rust 等价实现", [f"{MUSIC_SDK}/leaderboard.rs"], "QQ 榜单"),
    "utils/musicSdk/tx/lyric.js": ("Rust 等价实现", [f"{MUSIC_SDK}/lyric.rs", f"{MUSIC_SDK}/qrc.rs"], "QQ 歌词与 QRC 解码"),
    "utils/musicSdk/tx/musicInfo.js": ("Rust 等价实现", [f"{MUSIC_SDK}/music_info.rs"], "QQ 歌曲信息"),
    "utils/musicSdk/tx/musicSearch.js": ("Rust 等价实现", [f"{MUSIC_SDK}/tx.rs"], "QQ 搜索"),
    "utils/musicSdk/tx/qrcDecode.js": ("Rust 等价实现", [f"{MUSIC_SDK}/qrc.rs"], "QRC 解码"),
    "utils/musicSdk/tx/songList.js": ("Rust 等价实现", [f"{MUSIC_SDK}/tx_songlist.rs"], "QQ 歌单"),
    "utils/musicSdk/tx/tipSearch.js": ("Rust 等价实现", [f"{MUSIC_SDK}/tip_search.rs"], "QQ 搜索建议"),
    "utils/musicSdk/tx/utils/crypto.js": ("Rust 等价实现", [f"{MUSIC_SDK}/tx.rs", "src/plugins/user_api_crypto.rs"], "QQ 请求加密"),
    "utils/musicSdk/tx/utils/index.js": ("Rust 等价实现", [f"{MUSIC_SDK}/tx.rs", f"{MUSIC_SDK}/tx_songlist.rs"], "QQ 工具"),
    "utils/musicSdk/wy/comment.js": REMOVED_COMMENT,
    "utils/musicSdk/wy/hotSearch.js": ("Rust 等价实现", [f"{MUSIC_SDK}/hot_search.rs", f"{MUSIC_SDK}/wy.rs"], "网易热词"),
    "utils/musicSdk/wy/index.js": ("Rust 等价实现", [f"{MUSIC_SDK}/wy.rs"], "网易平台入口"),
    "utils/musicSdk/wy/leaderboard.js": ("Rust 等价实现", [f"{MUSIC_SDK}/leaderboard.rs"], "网易榜单"),
    "utils/musicSdk/wy/lyric.js": ("Rust 等价实现", [f"{MUSIC_SDK}/lyric.rs"], "网易歌词"),
    "utils/musicSdk/wy/musicDetail.js": ("Rust 等价实现", [f"{MUSIC_SDK}/wy_music_detail.rs"], "网易歌曲详情"),
    "utils/musicSdk/wy/musicInfo.js": ("Rust 等价实现", [f"{MUSIC_SDK}/music_info.rs"], "网易歌曲信息"),
    "utils/musicSdk/wy/musicSearch.js": ("Rust 等价实现", [f"{MUSIC_SDK}/wy.rs"], "网易搜索"),
    "utils/musicSdk/wy/songList.js": ("Rust 等价实现", [f"{MUSIC_SDK}/wy_songlist.rs"], "网易歌单"),
    "utils/musicSdk/wy/tipSearch.js": ("Rust 等价实现", [f"{MUSIC_SDK}/tip_search.rs"], "网易搜索建议"),
    "utils/musicSdk/wy/utils/crypto.js": ("Rust 等价实现", [f"{MUSIC_SDK}/wy.rs"], "网易 eapi 加密"),
    "utils/musicSdk/wy/utils/index.js": ("Rust 等价实现", [f"{MUSIC_SDK}/wy.rs", f"{MUSIC_SDK}/wy_songlist.rs"], "网易工具"),
    # lang / theme / resources handled dynamically, but docs are explicit
    "lang/Readme.md": ("基线文档留档", ["docs/baseline/lang/Readme.md"], "原样留档"),
}


def map_src(rel: str) -> tuple[str, list[str], str] | None:
    # 1. resources and theme images (byte-identical copies)
    if rel.startswith("resources/fonts/"):
        return ("原样复用", [f"assets/fonts/{rel.rsplit('/', 1)[-1]}"], "字节哈希与 B27 一致")
    if rel.startswith("resources/"):
        return ("原样复用", [f"assets/{rel}"], "字节哈希与 B27 一致")
    if rel.startswith("theme/themes/images/"):
        name = rel.rsplit("/", 1)[-1]
        return ("原样复用", [f"assets/theme/{name}"], "字节哈希与 B27 一致")
    if rel.startswith("lang/") and rel.endswith(".json"):
        return ("原样复用", [f"src/{rel}"], "语言 JSON 随重写仓同步维护")
    if rel in OVERRIDES:
        return OVERRIDES[rel]

    # 2. custom-version removals
    if (
        rel.startswith("plugins/sync/")
        or rel.startswith("store/sync/")
        or rel.startswith("screens/Home/Views/Setting/settings/Sync/")
        or rel.startswith("screens/Home/Views/Setting/settings/Backup/")
    ):
        return REMOVED_SYNC if ("/Sync/" in rel or rel.startswith("plugins/sync/")) else REMOVED_BACKUP
    if rel.startswith("screens/Comment/") or rel.endswith("/CommentBtn.tsx"):
        return REMOVED_COMMENT
    if rel.startswith("screens/Home/Views/Setting/settings/Other/"):
        return REMOVED_OTHER
    if rel.startswith("types/") and "sync" in rel:
        return REMOVED_SYNC
    if rel.startswith("utils/musicSdk/bd/"):
        return B27_DISABLED

    # 3. lang, navigation, screens, store, types, theme, components, plugins, utils
    if rel == "lang/index.ts" or rel == "lang/i18n.ts":
        return ("Rust 等价实现", ["src/lang/mod.rs", UI_I18N], "三语加载与 UI 文案映射")
    if rel.startswith("navigation/"):
        if rel.endswith("SyncModeModal.tsx"):
            return REMOVED_SYNC
        return ("Slint 合并实现", [UI, CTRL, LIB], "React Navigation 路由由 Slint 主界面属性/弹窗状态等价承载")
    if rel.startswith("screens/"):
        if rel.startswith("screens/Home/Views/Download/"):
            return ("Slint 合并实现", [UI, "src/core/download.rs", "src/core/download_fs.rs", "src/core/download_ui.rs", CTRL, WORKER], "下载页")
        if rel.startswith("screens/Leaderboard/"):
            return ("Slint 合并实现", [UI, "src/core/leaderboard.rs", "src/store/leaderboard.rs", CTRL, WORKER, f"{MUSIC_SDK}/leaderboard.rs"], "排行榜页")
        if rel.startswith("screens/Mylist/"):
            return ("Slint 合并实现", [UI, "src/core/list.rs", "src/core/list_manager.rs", "src/core/mylist_tools.rs", "src/core/lxmc.rs", "src/core/local_media.rs", "src/core/local_media_tags.rs", "src/core/path_browser.rs", CTRL, WORKER], "我的列表/本地音乐/文件浏览")
        if rel.startswith("screens/Search/"):
            return ("Slint 合并实现", [UI, "src/core/search/mod.rs", "src/core/search/music.rs", "src/core/search/songlist.rs", "src/store/search/mod.rs", "src/core/hot_search.rs", CTRL, WORKER], "搜索页")
        if rel.startswith("screens/SongList/"):
            return ("Slint 合并实现", [UI, "src/core/songlist.rs", "src/store/songlist.rs", CTRL, WORKER, f"{MUSIC_SDK}/songlist.rs"], "歌单页")
        if rel.startswith("screens/SonglistDetail/"):
            return ("Slint 合并实现", [UI, "src/core/songlist.rs", "src/core/list.rs", CTRL, WORKER], "歌单详情页")
        if rel.startswith("screens/PlayDetail/"):
            return ("Slint 合并实现", [UI, LIB, "src/core/player/mod.rs", "src/core/player/lyric_playline.rs", "src/core/player/pitch.rs", "src/core/player/timeout_exit.rs", "src/plugins/desktop_lyric.rs", CTRL], "播放详情页（定制版无评论入口）")
        if rel.startswith("screens/Home/Views/Setting/"):
            if "/About" in rel:
                return ("Slint 合并实现", [SETTING, UI, CTRL, "src/core/license/mod.rs"], "关于页/授权入口")
            if "/Basic/" in rel:
                return ("Slint 合并实现", [SETTING, UI, CTRL, WORKER, "src/core/user_api.rs", "src/core/user_api_init.rs", "src/core/source_config.rs", "src/core/source_update.rs", "src/core/builtin_source.rs"], "基础设置/自定义源管理")
            if "/CustomSource" in rel or "/Source" in rel:
                return ("Slint 合并实现", [UI, CTRL, WORKER, "src/plugins/user_api_js.rs"], "自定义源设置")
            if "/Health" in rel or "/health/" in rel:
                return ("Slint 合并实现", [UI, CTRL, "src/core/health_diagnostics.rs", "src/core/health_digest.rs", "src/core/health_status.rs"], "源健康页")
            if "/List/" in rel:
                return ("Slint 合并实现", [SETTING, UI, CTRL], "列表设置")
            if "/Log" in rel:
                return ("Slint 合并实现", [UI, "src/core/runtime_log.rs", CTRL], "日志页")
            if "/LyricDesktop" in rel:
                return ("Slint 合并实现", [SETTING, UI, "src/plugins/desktop_lyric.rs", "android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java"], "桌面歌词设置")
            if "/Player/" in rel:
                return ("Slint 合并实现", [SETTING, UI, "src/core/player/control.rs", "src/core/player/init_events.rs", "src/core/player/equalizer.rs", "src/core/player/pitch.rs", "src/core/player/play_count.rs", "src/core/player/timeout_exit.rs", "src/plugins/android_player.rs", "android/app/src/main/java/cn/toside/music/mobile/player/Media3PlaybackService.java"], "播放设置")
            if "/Search/" in rel:
                return ("Slint 合并实现", [SETTING, UI, CTRL, "src/core/search/mod.rs"], "搜索设置")
            if "/Theme" in rel:
                return ("Slint 合并实现", [SETTING, UI, "src/core/theme.rs", CTRL], "主题设置")
            if "/Version" in rel:
                return ("Slint 合并实现", [UI, "src/core/version.rs", CTRL, WORKER], "版本更新页")
            if "/CleanCache" in rel:
                return ("Slint 合并实现", [UI, CTRL, "src/core/runtime_log.rs", "src/core/download_fs.rs", "android/app/src/main/java/cn/toside/music/mobile/player/PermissionBridge.java"], "缓存清理")
            return ("Slint 合并实现", [SETTING, UI, UI_I18N, LIB, CTRL], "设置框架与分组")
        if rel.startswith("screens/Home/"):
            return ("Slint 合并实现", [UI, LIB, CTRL], "首页/横竖屏布局")
        return ("Slint 合并实现", [UI, LIB, CTRL], "页面入口与路由")
    if rel.startswith("store/"):
        if rel.startswith("store/search/"):
            name = rel.split("/")[-1]
            if name.startswith("songlist"):
                return ("Rust 等价实现", [UI, "src/store/search/songlist.rs"], "歌单搜索状态")
            if name.startswith("music"):
                return ("Rust 等价实现", [UI, "src/store/search/music.rs"], "歌曲搜索状态")
            return ("Rust 等价实现", [UI, "src/store/search/mod.rs"], "搜索状态")
        if rel.startswith("store/userApi/"):
            return ("Rust 等价实现", ["src/core/user_api.rs", "src/core/api_source.rs", "src/store/setting.rs"], "用户源状态由服务与设置存储承载")
        if rel.startswith("store/version/"):
            return ("Rust 等价实现", ["src/core/version.rs", CTRL], "版本状态")
        if rel.startswith("store/theme/"):
            return ("Rust 等价实现", ["src/store/setting.rs", "src/core/theme.rs", CTRL], "主题状态")
        if rel.startswith("store/Provider"):
            return ("Rust 等价实现", [CTRL, LIB], "Provider 状态由控制器与 Slint 主界面承载")
        stem = rel.split("/")[-1].split(".")[0]
        target = {
            "common": "src/store/common.rs",
            "dislikeList": "src/store/dislike_list.rs",
            "download": "src/store/download.rs",
            "hotSearch": "src/store/hot_search.rs",
            "index": "src/store/mod.rs",
            "leaderboard": "src/store/leaderboard.rs",
            "list": "src/store/list.rs",
            "player": "src/store/player.rs",
            "setting": "src/store/setting.rs",
            "songlist": "src/store/songlist.rs",
        }.get(stem)
        if target:
            return ("Rust 等价实现", [target], "对应状态存储")
        return ("Rust 等价实现", ["src/store/mod.rs"], "状态存储模块")
    if rel.startswith("types/"):
        mapping = {
            "types/app.d.ts": [LIB, UI],
            "types/app_setting.d.ts": ["src/config/setting.rs", SETTING],
            "types/common.d.ts": ["src/store/common.rs"],
            "types/config_files.d.ts": ["src/config/setting.rs"],
            "types/dislike_list.d.ts": ["src/core/dislike_list.rs"],
            "types/download_list.d.ts": ["src/store/download.rs"],
            "types/list.d.ts": ["src/core/list.rs"],
            "types/music.d.ts": ["src/utils/music_info.rs"],
            "types/player.d.ts": ["src/store/player.rs", "src/core/player/mod.rs"],
            "types/theme.d.ts": ["src/core/theme.rs"],
            "types/user_api.d.ts": ["src/core/user_api.rs", "src/core/source_contract.rs"],
            "types/utils.d.ts": ["src/utils/common.rs"],
        }
        if rel in mapping:
            return ("Rust 等价实现", mapping[rel], "TypeScript 类型由 Rust 结构/枚举承载")
        if "sync" in rel:
            return REMOVED_SYNC
        return ("Rust 等价实现", ["src/lib.rs", "src/utils/common.rs"], "类型面合入对应 Rust 模块")
    if rel.startswith("theme/"):
        return ("Rust 等价实现", ["src/core/theme.rs", UI], "主题配色/字体变量由核心主题与 Slint 承载")
    if rel.startswith("components/"):
        if "MetadataEditModal" in rel:
            return ("Slint 合并实现", [UI, "src/core/local_media_tags.rs", CTRL], "元数据编辑弹窗")
        if "MusicAddModal" in rel or "MusicMultiAddModal" in rel:
            return ("Slint 合并实现", [UI, CTRL, "src/core/list.rs"], "列表添加弹窗")
        if "OnlineList" in rel:
            return ("Slint 合并实现", [UI, LIB, CTRL, "src/core/download_ui.rs"], "在线歌曲列表/下载动作")
        if "SearchTipList" in rel:
            return ("Slint 合并实现", [UI, CTRL, "src/core/search/mod.rs"], "搜索建议列表")
        if "SourceSelector" in rel:
            return ("Slint 合并实现", [UI, CTRL, "src/core/leaderboard.rs"], "音源选择器")
        if "TimeoutExitEditModal" in rel:
            return ("Slint 合并实现", [UI, "src/core/player/timeout_exit.rs", CTRL], "定时退出编辑")
        if "ChoosePath" in rel:
            return ("Slint 合并实现", [UI, "src/core/path_browser.rs", CTRL], "路径选择器")
        if "DesktopLyricEnable" in rel:
            return ("Slint 合并实现", [UI, "src/plugins/desktop_lyric.rs", "android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java"], "桌面歌词开关")
        if "PlayQualityTag" in rel:
            return ("Slint 合并实现", [UI, "src/core/music/play_quality.rs"], "音质标签")
        if rel.startswith("components/player/"):
            return ("Slint 合并实现", [UI, LIB, "src/core/player/mod.rs", "src/plugins/android_player.rs"], "播放器公共组件")
        return ("Slint 合并实现", [UI, LIB], "公共 UI 组件/图标/布局")
    if rel.startswith("plugins/"):
        return ("Rust 等价实现", ["src/plugins/mod.rs", "src/plugins/android_player.rs", CTRL], "原生插件薄层")
    if rel.startswith("utils/"):
        cand = Path("src") / Path(rel).with_suffix(".rs")
        if cand.exists():
            return ("Rust 等价实现", [str(cand)], "对应工具模块")
        if rel.startswith("utils/hooks/"):
            return ("Slint 合并实现", [UI, LIB, CTRL], "React hooks 由 Slint 回调/控制器替代")
        return ("Rust 等价实现", ["src/utils/mod.rs", "src/app_controller.rs"], "公用工具/控制器动作")
    if rel.startswith("core/"):
        cand = Path("src") / Path(rel).with_suffix(".rs")
        if cand.exists():
            return ("Rust 等价实现", [str(cand)], "对应核心模块")
        return ("Rust 等价实现", ["src/app_controller.rs", "src/lib.rs"], "核心流程由控制器/Slint 主循环承载")
    if rel.startswith("config/"):
        cand = Path("src") / Path(rel).with_suffix(".rs")
        if cand.exists():
            return ("Rust 等价实现", [str(cand)], "对应配置模块")
        return ("Rust 等价实现", ["src/config/mod.rs", "src/config/setting.rs"], "配置模块")
    if rel in ("app.ts", "index.js"):
        return ("Rust 等价实现", [LIB, CTRL], "应用入口由 Slint/Rust 主循环替代")
    if rel.startswith("event/"):
        return ("Rust 事件通道合入", [CTRL, WORKER, LIB], "事件通道替代")
    if rel.startswith("utils/musicSdk/"):
        return ("Rust 等价实现", [f"{MUSIC_SDK}/mod.rs"], "内置音源平台适配")
    return None


JAVA_MAP: dict[str, tuple[str, list[str], str]] = {
    "MainActivity.java": ("Rust/Slint 薄壳", ["android/app/src/main/java/cn/toside/music/mobile/MainActivity.java", LIB], "Slint Android 宿主 Activity 与 JNI 入口"),
    "MainApplication.java": ("Rust/Slint 薄壳", ["android/app/src/main/java/cn/toside/music/mobile/MainActivity.java", "android/app/src/main/AndroidManifest.xml", LIB], "无 React Native Application，直接使用默认 Application + Slint Activity"),
    "cache/CacheClearAsyncTask.java": ("Rust/Java 等价", ["android/app/src/main/java/cn/toside/music/mobile/player/PermissionBridge.java", "src/core/runtime_log.rs"], "缓存目录统计/清理"),
    "cache/CacheModule.java": ("Rust/Java 等价", ["src/plugins/permissions.rs", "android/app/src/main/java/cn/toside/music/mobile/player/PermissionBridge.java"], "缓存清理桥"),
    "cache/CachePackage.java": ("Rust/Java 等价", ["android/app/src/main/java/cn/toside/music/mobile/player/PermissionBridge.java"], "ReactPackage 注册面取消，直接 JNI 暴露"),
    "cache/Utils.java": ("Rust/Java 等价", ["android/app/src/main/java/cn/toside/music/mobile/player/PermissionBridge.java", "src/core/runtime_log.rs"], "缓存大小工具"),
    "crypto/AES.java": ("Rust 等价实现", ["src/plugins/user_api_crypto.rs", "src/plugins/user_api_js.rs"], "AES 加解密由 Rust 实现"),
    "crypto/CryptoModule.java": ("Rust 等价实现", ["src/plugins/user_api_crypto.rs", "src/plugins/user_api_js.rs"], "QuickJS 原生 crypto 桥"),
    "crypto/CryptoPackage.java": ("Rust 等价实现", ["src/plugins/user_api_js.rs"], "ReactPackage 注册面取消，直接暴露给 QuickJS"),
    "crypto/RSA.java": ("Rust 等价实现", ["src/plugins/user_api_crypto.rs"], "RSA 加密由 Rust 实现"),
    "equalizer/EqualizerModule.java": ("Rust/Java 等价", ["src/core/player/equalizer.rs", "src/plugins/android_player.rs", "android/app/src/main/java/cn/toside/music/mobile/player/PlayerBridge.java"], "均衡器桥"),
    "equalizer/EqualizerPackage.java": ("Rust/Java 等价", ["src/plugins/android_player.rs", "android/app/src/main/java/cn/toside/music/mobile/player/PlayerBridge.java"], "ReactPackage 注册面取消"),
    "lyric/LyricEvent.java": ("Rust/Java 等价", ["src/plugins/desktop_lyric.rs", "android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java"], "歌词事件常量"),
    "lyric/Lyric.java": ("Rust/Java 等价", ["src/core/player/lyric_playline.rs", "src/plugins/desktop_lyric.rs", "ui/main.slint"], "歌词播放/同步"),
    "lyric/LyricModule.java": ("Rust/Java 等价", ["src/plugins/desktop_lyric.rs", "android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java"], "桌面歌词桥"),
    "lyric/LyricPackage.java": ("Rust/Java 等价", ["src/plugins/desktop_lyric.rs", "android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java"], "ReactPackage 注册面取消"),
    "lyric/LyricPlayer.java": ("Rust/Java 等价", ["android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java", "src/plugins/desktop_lyric.rs"], "桌面歌词窗口播放器"),
    "lyric/LyricSwitchView.java": ("Rust/Java 等价", ["android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java", "ui/main.slint"], "歌词开关由 Slint 设置项承载"),
    "lyric/LyricTextView.java": ("Rust/Java 等价", ["android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java"], "桌面歌词文本视图"),
    "lyric/LyricView.java": ("Rust/Java 等价", ["android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java"], "桌面歌词浮动视图"),
    "lyric/Utils.java": ("Rust/Java 等价", ["src/plugins/desktop_lyric.rs", "src/core/player/lyric_playline.rs"], "歌词工具/颜色/位置"),
    "userApi/Console.java": ("Rust 等价实现", ["src/plugins/user_api_js.rs", "src/plugins/user_api_runtime.rs"], "QuickJS console 输出"),
    "userApi/HandlerWhat.java": ("Rust 等价实现", ["src/plugins/user_api_js.rs", "src/plugins/user_api_runtime.rs"], "宿主消息类型"),
    "userApi/JavaScriptThread.java": ("Rust 等价实现", ["src/plugins/user_api_js.rs", "src/plugins/user_api_runtime.rs"], "Rust 后台线程 + QuickJS 运行时"),
    "userApi/JsHandler.java": ("Rust 等价实现", ["src/plugins/user_api_js.rs", "src/core/http_request.rs"], "JS 请求/超时消息处理"),
    "userApi/QuickJS.java": ("Rust 等价实现", ["src/plugins/user_api_js.rs", "src/plugins/user_api_runtime.rs"], "rquickjs 宿主替代 Java QuickJS"),
    "userApi/UserApiModule.java": ("Rust 等价实现", ["src/core/user_api_service.rs", "src/plugins/user_api_js.rs"], "用户源管理服务"),
    "userApi/UserApiPackage.java": ("Rust 等价实现", ["src/plugins/user_api_js.rs"], "ReactPackage 注册面取消"),
    "userApi/UtilsEvent.java": ("Rust 等价实现", ["src/plugins/user_api_js.rs"], "用户源事件常量"),
    "utils/ApkInstallReceiver.java": ("Rust/Java 等价", ["android/app/src/main/java/cn/toside/music/mobile/utils/ApkInstallReceiver.java"], "安装结果广播接收器（按非 RN 宿主适配）"),
    "utils/AsyncTask.java": ("Rust/Java 等价", ["src/app_worker.rs", "src/plugins/permissions.rs"], "异步任务由 Rust worker 承载"),
    "utils/BatteryOptimizationUtil.java": ("Rust/Java 等价", ["android/app/src/main/java/cn/toside/music/mobile/player/PermissionBridge.java", "src/plugins/permissions.rs"], "电池优化白名单"),
    "utils/NotificationPermissionUtil.java": ("Rust/Java 等价", ["android/app/src/main/java/cn/toside/music/mobile/player/PermissionBridge.java", "src/plugins/permissions.rs", "src/core/player/permission_prompt.rs"], "通知权限"),
    "utils/UtilsEvent.java": ("Rust/Java 等价", ["src/plugins/permissions.rs", "android/app/src/main/java/cn/toside/music/mobile/player/PermissionBridge.java"], "设备工具事件常量"),
    "utils/UtilsModule.java": ("Rust/Java 等价", ["src/plugins/permissions.rs", "android/app/src/main/java/cn/toside/music/mobile/player/PermissionBridge.java"], "设备权限/安装/存储桥"),
    "utils/UtilsPackage.java": ("Rust/Java 等价", ["android/app/src/main/java/cn/toside/music/mobile/player/PermissionBridge.java"], "ReactPackage 注册面取消"),
}


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--baseline-repo", required=True)
    parser.add_argument("--commit", default=DEFAULT_COMMIT)
    parser.add_argument("--output", default="docs/SOURCE_MAP.md")
    args = parser.parse_args()

    repo = Path.cwd()
    baseline_files = git_list(args.baseline_repo, args.commit, "src")
    src_files = [p[4:] for p in baseline_files if p.startswith("src/")]
    java_prefix = "android/app/src/main/java/cn/toside/music/mobile/"
    java_files = [
        p[len(java_prefix):]
        for p in git_list(args.baseline_repo, args.commit, java_prefix)
        if p.endswith(".java")
    ]

    errors: list[str] = []
    hash_mismatches: list[str] = []
    rows: list[tuple[int, str, str, str, str, str]] = []

    for idx, rel in enumerate(src_files, 1):
        data = git_show(args.baseline_repo, args.commit, f"src/{rel}")
        is_binary = rel.startswith(
            ("resources/fonts/", "resources/images/", "resources/medias/", "theme/themes/images/")
        )
        lines = "-" if is_binary else str(data.count(b"\n") + (0 if data.endswith(b"\n") or not data else 1))
        mapped = map_src(rel)
        if mapped is None:
            errors.append(f"no mapping rule for src/{rel}")
            mapped = ("未映射", [], "")
        strategy, targets, note = mapped
        if targets:
            for t in targets:
                if not (repo / t).exists():
                    errors.append(f"missing target for src/{rel}: {t}")
        if strategy == "原样复用" and targets:
            local = repo / targets[0]
            if local.exists() and sha256(local.read_bytes()) != sha256(data):
                hash_mismatches.append(f"src/{rel} != {targets[0]}")
        target_cell = "、".join(f"`{t}`" for t in targets) if targets else "—（按定制版边界移除）"
        rows.append((idx, f"src/{rel}", lines, strategy, target_cell, note))

    for idx, rel in enumerate(java_files, len(rows) + 1):
        data = git_show(args.baseline_repo, args.commit, java_prefix + rel)
        lines = str(data.count(b"\n"))
        mapped = JAVA_MAP.get(rel)
        if mapped is None:
            errors.append(f"no Java mapping rule for {rel}")
            mapped = ("未映射", [], "")
        strategy, targets, note = mapped
        for t in targets:
            if not (repo / t).exists():
                errors.append(f"missing target for Java {rel}: {t}")
        if strategy == "原样复用" and targets:
            if sha256((repo / targets[0]).read_bytes()) != sha256(data):
                hash_mismatches.append(f"Java {rel} != {targets[0]}")
        target_cell = "、".join(f"`{t}`" for t in targets)
        rows.append((idx, java_prefix + rel, lines, strategy, target_cell, note))

    if errors:
        print("\n".join(errors), file=sys.stderr)
        return 1
    if hash_mismatches:
        print("hash mismatch:\n" + "\n".join(hash_mismatches), file=sys.stderr)
        return 1

    counts: dict[str, int] = {}
    for _, _, _, strategy, _, _ in rows:
        counts[strategy] = counts.get(strategy, 0) + 1

    out: list[str] = []
    out.append("# 原版 B27 → Rust 重写源码映射表\n")
    out.append(
        "本表由 `scripts/gen_source_map.py` 从只读基线 `mobile-app` 生成：文件清单使用 "
        "`git ls-tree`，文件内容与哈希使用 `git -C <baseline> show "
        f"{args.commit}:<path>` 读取，**不读取原版工作树**。\n"
    )
    out.append(
        f"- 基线 commit：`{args.commit}`\n"
        f"- 原版 `src/` 文件：{len(src_files)}；原版 Java 文件：{len(java_files)}；合计 {len(rows)}\n"
        "- 所有非移除目标路径均已在重写仓内做存在性校验；原样复用项已做 SHA-256 一致性校验。\n"
    )
    summary = "；".join(f"{k} {v} 项" for k, v in sorted(counts.items()))
    out.append(f"- 去向策略统计：{summary}\n")
    out.append(
        "- 定制版边界（`REWRITE_BOUNDARY.md`）：同步、评论、备份/恢复、「其他」设置页、"
        "无入口的 KG/MG 歌手/专辑适配器、B27 未启用的 bd 适配器均按移除/未启用登记；"
        "对应行不表示运行时缺失。\n"
    )
    out.append("\n| # | 原文件 | 原行数 | 去向策略 | 新项目目标（存在性校验） | 说明 |\n")
    out.append("|---:|---|---:|---|---|---|\n")
    for idx, rel, lines, strategy, target_cell, note in rows:
        out.append(f"| {idx} | `{rel}` | {lines} | {strategy} | {target_cell} | {note} |\n")
    out.append("\n## Java 文件去向（36 项）核对要点\n")
    out.append(
        "- 保留 8 个 Java 薄层/平台文件：`MainActivity`、`ApkInstallReceiver`、"
        "`PlayerBridge`、`Media3PlaybackService`、`PermissionBridge`、`DesktopLyricBridge`、"
        "`AudioFocusPolicy`、`PendingSlots`；其余 Java 模块按上表去向迁入 Rust 或取消 ReactPackage 注册面。\n"
        "- 原 `userApi/*`（QuickJS/Console/JavaScriptThread/JsHandler/UserApiModule 等）由 "
        "`src/plugins/user_api_js.rs`、`src/plugins/user_api_runtime.rs`、`src/core/user_api_service.rs` "
        "的 Rust rquickjs 宿主等价承载，不再保留 Java QuickJS 进程。\n"
        "- 原 `crypto/AES.java`、`crypto/RSA.java` 由 `src/plugins/user_api_crypto.rs` 等价实现；"
        "`lyric/*` 由 `DesktopLyricBridge.java` + `src/plugins/desktop_lyric.rs` + Slint 界面承载。\n"
    )
    (repo / args.output).write_text("".join(out), encoding="utf-8")
    print(f"wrote {args.output}: {len(src_files)} src + {len(java_files)} java = {len(rows)} rows")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
