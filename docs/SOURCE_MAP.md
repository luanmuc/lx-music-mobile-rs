# 原版 B27 → Rust 重写源码映射表
本表由 `scripts/gen_source_map.py` 从只读基线 `mobile-app` 生成：文件清单使用 `git ls-tree`，文件内容与哈希使用 `git -C <baseline> show 7035d65cbf0c1ff6fa56dedd73b1439a8bacbc46:<path>` 读取，**不读取原版工作树**。
- 基线 commit：`7035d65cbf0c1ff6fa56dedd73b1439a8bacbc46`
- 原版 `src/` 文件：685；原版 Java 文件：36；合计 721
- 所有非移除目标路径均已在重写仓内做存在性校验；原样复用项已做 SHA-256 一致性校验。
- 去向策略统计：B27 未启用 6 项；Rust 事件通道合入 5 项；Rust 等价实现 282 项；Rust/Java 等价 22 项；Rust/Slint 薄壳 2 项；Slint 合并实现 316 项；原样复用 20 项；基线文档留档 5 项；定制版移除 62 项；边界等价（占位） 1 项
- 定制版边界（`REWRITE_BOUNDARY.md`）：同步、评论、备份/恢复、「其他」设置页、无入口的 KG/MG 歌手/专辑适配器、B27 未启用的 bd 适配器均按移除/未启用登记；对应行不表示运行时缺失。

| # | 原文件 | 原行数 | 去向策略 | 新项目目标（存在性校验） | 说明 |
|---:|---|---:|---|---|---|
| 1 | `src/app.ts` | 77 | Rust 等价实现 | `src/lib.rs`、`src/app_controller.rs` | 应用入口由 Slint/Rust 主循环替代 |
| 2 | `src/components/DesktopLyricEnable.tsx` | 78 | Slint 合并实现 | `ui/main.slint`、`src/plugins/desktop_lyric.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java` | 桌面歌词开关 |
| 3 | `src/components/MetadataEditModal/InputItem.tsx` | 47 | Slint 合并实现 | `ui/main.slint`、`src/core/local_media_tags.rs`、`src/app_controller.rs` | 元数据编辑弹窗 |
| 4 | `src/components/MetadataEditModal/MetadataForm.tsx` | 241 | Slint 合并实现 | `ui/main.slint`、`src/core/local_media_tags.rs`、`src/app_controller.rs` | 元数据编辑弹窗 |
| 5 | `src/components/MetadataEditModal/ParseName.tsx` | 65 | Slint 合并实现 | `ui/main.slint`、`src/core/local_media_tags.rs`、`src/app_controller.rs` | 元数据编辑弹窗 |
| 6 | `src/components/MetadataEditModal/PicItem.tsx` | 91 | Slint 合并实现 | `ui/main.slint`、`src/core/local_media_tags.rs`、`src/app_controller.rs` | 元数据编辑弹窗 |
| 7 | `src/components/MetadataEditModal/TextAreaItem.tsx` | 81 | Slint 合并实现 | `ui/main.slint`、`src/core/local_media_tags.rs`、`src/app_controller.rs` | 元数据编辑弹窗 |
| 8 | `src/components/MetadataEditModal/index.tsx` | 155 | Slint 合并实现 | `ui/main.slint`、`src/core/local_media_tags.rs`、`src/app_controller.rs` | 元数据编辑弹窗 |
| 9 | `src/components/MusicAddModal/CreateUserList.tsx` | 75 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/core/list.rs` | 列表添加弹窗 |
| 10 | `src/components/MusicAddModal/List.tsx` | 76 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/core/list.rs` | 列表添加弹窗 |
| 11 | `src/components/MusicAddModal/ListItem.tsx` | 56 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/core/list.rs` | 列表添加弹窗 |
| 12 | `src/components/MusicAddModal/MusicAddModal.tsx` | 89 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/core/list.rs` | 列表添加弹窗 |
| 13 | `src/components/MusicAddModal/Title.tsx` | 25 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/core/list.rs` | 列表添加弹窗 |
| 14 | `src/components/MusicAddModal/index.tsx` | 32 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/core/list.rs` | 列表添加弹窗 |
| 15 | `src/components/MusicMultiAddModal/List.tsx` | 74 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/core/list.rs` | 列表添加弹窗 |
| 16 | `src/components/MusicMultiAddModal/ListItem.tsx` | 48 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/core/list.rs` | 列表添加弹窗 |
| 17 | `src/components/MusicMultiAddModal/MusicMultiAddModal.tsx` | 89 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/core/list.rs` | 列表添加弹窗 |
| 18 | `src/components/MusicMultiAddModal/Title.tsx` | 25 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/core/list.rs` | 列表添加弹窗 |
| 19 | `src/components/MusicMultiAddModal/index.tsx` | 32 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/core/list.rs` | 列表添加弹窗 |
| 20 | `src/components/OnlineList/List.tsx` | 294 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs`、`src/core/download_ui.rs` | 在线歌曲列表/下载动作 |
| 21 | `src/components/OnlineList/ListItem.tsx` | 180 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs`、`src/core/download_ui.rs` | 在线歌曲列表/下载动作 |
| 22 | `src/components/OnlineList/ListMenu.tsx` | 81 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs`、`src/core/download_ui.rs` | 在线歌曲列表/下载动作 |
| 23 | `src/components/OnlineList/MultipleModeBar.tsx` | 170 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs`、`src/core/download_ui.rs` | 在线歌曲列表/下载动作 |
| 24 | `src/components/OnlineList/QualitySelect.tsx` | 169 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs`、`src/core/download_ui.rs` | 在线歌曲列表/下载动作 |
| 25 | `src/components/OnlineList/index.tsx` | 146 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs`、`src/core/download_ui.rs` | 在线歌曲列表/下载动作 |
| 26 | `src/components/OnlineList/listAction.ts` | 18 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs`、`src/core/download_ui.rs` | 在线歌曲列表/下载动作 |
| 27 | `src/components/PageContent.tsx` | 79 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs` | 公共 UI 组件/图标/布局 |
| 28 | `src/components/PlayQualityTag.tsx` | 50 | Slint 合并实现 | `ui/main.slint`、`src/core/music/play_quality.rs` | 音质标签 |
| 29 | `src/components/SearchTipList/List.tsx` | 36 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/core/search/mod.rs` | 搜索建议列表 |
| 30 | `src/components/SearchTipList/index.tsx` | 147 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/core/search/mod.rs` | 搜索建议列表 |
| 31 | `src/components/SizeView.tsx` | 72 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs` | 公共 UI 组件/图标/布局 |
| 32 | `src/components/SourceSelector.tsx` | 93 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/core/leaderboard.rs` | 音源选择器 |
| 33 | `src/components/TimeoutExitEditModal.tsx` | 258 | Slint 合并实现 | `ui/main.slint`、`src/core/player/timeout_exit.rs`、`src/app_controller.rs` | 定时退出编辑 |
| 34 | `src/components/common/Badge.tsx` | 53 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs` | 公共 UI 组件/图标/布局 |
| 35 | `src/components/common/Button.tsx` | 46 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs` | 公共 UI 组件/图标/布局 |
| 36 | `src/components/common/ButtonPrimary.tsx` | 29 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs` | 公共 UI 组件/图标/布局 |
| 37 | `src/components/common/CheckBox/Checkbox.tsx` | 129 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs` | 公共 UI 组件/图标/布局 |
| 38 | `src/components/common/CheckBox/index.tsx` | 125 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs` | 公共 UI 组件/图标/布局 |
| 39 | `src/components/common/ChoosePath/List.tsx` | 216 | Slint 合并实现 | `ui/main.slint`、`src/core/path_browser.rs`、`src/app_controller.rs` | 路径选择器 |
| 40 | `src/components/common/ChoosePath/components/Footer.tsx` | 45 | Slint 合并实现 | `ui/main.slint`、`src/core/path_browser.rs`、`src/app_controller.rs` | 路径选择器 |
| 41 | `src/components/common/ChoosePath/components/Header.tsx` | 142 | Slint 合并实现 | `ui/main.slint`、`src/core/path_browser.rs`、`src/app_controller.rs` | 路径选择器 |
| 42 | `src/components/common/ChoosePath/components/ListItem.tsx` | 99 | Slint 合并实现 | `ui/main.slint`、`src/core/path_browser.rs`、`src/app_controller.rs` | 路径选择器 |
| 43 | `src/components/common/ChoosePath/components/Main.tsx` | 73 | Slint 合并实现 | `ui/main.slint`、`src/core/path_browser.rs`、`src/app_controller.rs` | 路径选择器 |
| 44 | `src/components/common/ChoosePath/components/NewFolderModal.tsx` | 122 | Slint 合并实现 | `ui/main.slint`、`src/core/path_browser.rs`、`src/app_controller.rs` | 路径选择器 |
| 45 | `src/components/common/ChoosePath/components/OpenStorageModal.tsx` | 229 | Slint 合并实现 | `ui/main.slint`、`src/core/path_browser.rs`、`src/app_controller.rs` | 路径选择器 |
| 46 | `src/components/common/ChoosePath/index.tsx` | 151 | Slint 合并实现 | `ui/main.slint`、`src/core/path_browser.rs`、`src/app_controller.rs` | 路径选择器 |
| 47 | `src/components/common/ConfirmAlert.tsx` | 126 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs` | 公共 UI 组件/图标/布局 |
| 48 | `src/components/common/Dialog.tsx` | 113 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs` | 公共 UI 组件/图标/布局 |
| 49 | `src/components/common/DorpDownMenu.tsx` | 50 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs` | 公共 UI 组件/图标/布局 |
| 50 | `src/components/common/DorpDownPanel/Panel.tsx` | 125 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs` | 公共 UI 组件/图标/布局 |
| 51 | `src/components/common/DorpDownPanel/index.tsx` | 40 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs` | 公共 UI 组件/图标/布局 |
| 52 | `src/components/common/DrawerLayoutFixed.tsx` | 98 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs` | 公共 UI 组件/图标/布局 |
| 53 | `src/components/common/FileSelect.tsx` | 36 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs` | 公共 UI 组件/图标/布局 |
| 54 | `src/components/common/Icon.tsx` | 71 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs` | 公共 UI 组件/图标/布局 |
| 55 | `src/components/common/Image.tsx` | 94 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs` | 公共 UI 组件/图标/布局 |
| 56 | `src/components/common/ImageBackground.tsx` | 100 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs` | 公共 UI 组件/图标/布局 |
| 57 | `src/components/common/Input.tsx` | 137 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs` | 公共 UI 组件/图标/布局 |
| 58 | `src/components/common/Loading.tsx` | 46 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs` | 公共 UI 组件/图标/布局 |
| 59 | `src/components/common/LoadingMask.tsx` | 80 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs` | 公共 UI 组件/图标/布局 |
| 60 | `src/components/common/Menu.tsx` | 215 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs` | 公共 UI 组件/图标/布局 |
| 61 | `src/components/common/Modal.tsx` | 102 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs` | 公共 UI 组件/图标/布局 |
| 62 | `src/components/common/Popup.tsx` | 184 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs` | 公共 UI 组件/图标/布局 |
| 63 | `src/components/common/ScaledImage.tsx` | 49 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs` | 公共 UI 组件/图标/布局 |
| 64 | `src/components/common/Slider.tsx` | 52 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs` | 公共 UI 组件/图标/布局 |
| 65 | `src/components/common/StatusBar.tsx` | 13 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs` | 公共 UI 组件/图标/布局 |
| 66 | `src/components/common/Text.tsx` | 124 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs` | 公共 UI 组件/图标/布局 |
| 67 | `src/components/player/PlayerBar/components/BarProgress.tsx` | 59 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/plugins/android_player.rs` | 播放器公共组件 |
| 68 | `src/components/player/PlayerBar/components/ControlBtn.tsx` | 163 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/plugins/android_player.rs` | 播放器公共组件 |
| 69 | `src/components/player/PlayerBar/components/Pic.tsx` | 51 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/plugins/android_player.rs` | 播放器公共组件 |
| 70 | `src/components/player/PlayerBar/components/PlayInfo.tsx` | 97 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/plugins/android_player.rs` | 播放器公共组件 |
| 71 | `src/components/player/PlayerBar/components/Status.tsx` | 26 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/plugins/android_player.rs` | 播放器公共组件 |
| 72 | `src/components/player/PlayerBar/components/Title.tsx` | 99 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/plugins/android_player.rs` | 播放器公共组件 |
| 73 | `src/components/player/PlayerBar/index.tsx` | 104 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/plugins/android_player.rs` | 播放器公共组件 |
| 74 | `src/components/player/Progress.tsx` | 228 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/plugins/android_player.rs` | 播放器公共组件 |
| 75 | `src/components/player/ProgressBar.tsx` | 156 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/plugins/android_player.rs` | 播放器公共组件 |
| 76 | `src/config/buildNumber.ts` | 2 | Rust 等价实现 | `src/config/build_number.rs` | 对应本地无 buildNumber 时显示 1.9.4 的口径 |
| 77 | `src/config/constant.ts` | 163 | Rust 等价实现 | `src/config/constant.rs` | 对应配置模块 |
| 78 | `src/config/defaultSetting.ts` | 106 | Rust 等价实现 | `src/config/mod.rs`、`src/config/setting.rs` | 配置模块 |
| 79 | `src/config/globalData.ts` | 82 | Rust 等价实现 | `src/lib.rs`、`src/app_controller.rs` | 全局只读上下文合入 Slint 主循环与控制器 |
| 80 | `src/config/index.js` | 11 | Rust 等价实现 | `src/app_controller.rs`、`src/plugins/media3_queue.rs` | 默认占位音频/常量由控制器与 Media3 队列承载 |
| 81 | `src/config/migrate.ts` | 180 | Rust 等价实现 | `src/config/migrate_setting.rs` | 旧配置迁移规则 |
| 82 | `src/config/migrateSetting.ts` | 72 | Rust 等价实现 | `src/config/migrate_setting.rs` | 设置版本迁移 |
| 83 | `src/config/setting.ts` | 141 | Rust 等价实现 | `src/config/setting.rs` | 对应配置模块 |
| 84 | `src/config/sourceAvailability.ts` | 24 | Rust 等价实现 | `src/config/mod.rs`、`src/config/setting.rs` | 配置模块 |
| 85 | `src/core/apiSource.ts` | 57 | Rust 等价实现 | `src/core/api_source.rs` | 自定义源切换与请求入口 |
| 86 | `src/core/common.ts` | 117 | Rust 等价实现 | `src/core/common.rs` | 公共弹窗/协议/通用动作 |
| 87 | `src/core/desktopLyric.ts` | 134 | Rust 等价实现 | `src/plugins/desktop_lyric.rs`、`src/lib.rs` | 桌面歌词状态与窗口同步 |
| 88 | `src/core/dislikeList.ts` | 27 | Rust 等价实现 | `src/core/dislike_list.rs`、`src/utils/dislike_manage.rs` | 不喜欢列表规则与持久化 |
| 89 | `src/core/download/downloadErrors.ts` | 11 | Rust 等价实现 | `src/core/download_fs.rs`、`src/core/download.rs` | 下载错误分类 |
| 90 | `src/core/download/downloadFs.ts` | 260 | Rust 等价实现 | `src/core/download_fs.rs` | 下载文件系统抽象与命名 |
| 91 | `src/core/download/downloadStorage.ts` | 66 | Rust 等价实现 | `src/core/download_fs.rs`、`src/plugins/storage.rs` | 下载列表存储接入 |
| 92 | `src/core/download/downloadUiActions.ts` | 110 | Rust 等价实现 | `src/core/download_ui.rs`、`src/app_controller.rs` | 下载页动作 |
| 93 | `src/core/downloadManager.ts` | 1045 | Rust 等价实现 | `src/core/download_manager.rs`、`src/app_controller.rs`、`src/app_worker.rs` | 下载任务调度由控制器/worker 承载，保留恢复辅助 |
| 94 | `src/core/healthDiagnostics.ts` | 844 | Rust 等价实现 | `src/core/health_diagnostics.rs` | 健康诊断数据与导出 |
| 95 | `src/core/healthDiagnosticsView.ts` | 162 | Rust 等价实现 | `src/core/health_diagnostics.rs`、`src/app_controller.rs` | 健康诊断视图模型 |
| 96 | `src/core/healthDigest.ts` | 195 | Rust 等价实现 | `src/core/health_digest.rs` | 健康摘要 |
| 97 | `src/core/healthDigestUpload.ts` | 152 | Rust 等价实现 | `src/core/health_digest.rs`、`src/app_worker.rs` | 健康摘要上传任务 |
| 98 | `src/core/healthLog.ts` | 611 | Rust 等价实现 | `src/core/health_log.rs`、`src/core/health_log_runtime.rs` | 健康日志 |
| 99 | `src/core/healthSourceBinding.ts` | 34 | Rust 等价实现 | `src/core/health_source_binding.rs` | 源健康绑定 |
| 100 | `src/core/healthStatus.ts` | 212 | Rust 等价实现 | `src/core/health_status.rs` | 健康状态聚合 |
| 101 | `src/core/hotSearch.ts` | 37 | Rust 等价实现 | `src/core/hot_search.rs` | 热词缓存与拉取 |
| 102 | `src/core/init/common.ts` | 70 | Rust 等价实现 | `src/lib.rs`、`src/app_controller.rs` | 初始化公共步骤合入主循环/控制器 |
| 103 | `src/core/init/dataInit.ts` | 53 | Rust 等价实现 | `src/app_controller.rs`、`src/lib.rs` | 数据初始化与迁移在控制器启动路径执行 |
| 104 | `src/core/init/deeplink/fileAction.ts` | 37 | Rust 等价实现 | `src/app_controller.rs`、`src/lib.rs` | 核心流程由控制器/Slint 主循环承载 |
| 105 | `src/core/init/deeplink/index.ts` | 115 | Rust 等价实现 | `src/core/init/deeplink.rs`、`src/app_controller.rs` | lxmusic:// 深链入口 |
| 106 | `src/core/init/deeplink/musicAction.js` | 214 | Rust 等价实现 | `src/app_controller.rs`、`src/lib.rs` | 核心流程由控制器/Slint 主循环承载 |
| 107 | `src/core/init/deeplink/playSonglist.ts` | 45 | Rust 等价实现 | `src/app_controller.rs`、`src/lib.rs` | 核心流程由控制器/Slint 主循环承载 |
| 108 | `src/core/init/deeplink/playerAction.ts` | 33 | Rust 等价实现 | `src/app_controller.rs`、`src/lib.rs` | 核心流程由控制器/Slint 主循环承载 |
| 109 | `src/core/init/deeplink/songlistAction.js` | 95 | Rust 等价实现 | `src/app_controller.rs`、`src/lib.rs` | 核心流程由控制器/Slint 主循环承载 |
| 110 | `src/core/init/deeplink/utils.js` | 40 | Rust 等价实现 | `src/app_controller.rs`、`src/lib.rs` | 核心流程由控制器/Slint 主循环承载 |
| 111 | `src/core/init/i18n.ts` | 22 | Rust 等价实现 | `src/core/init/i18n.rs` | 语言初始化 |
| 112 | `src/core/init/index.ts` | 129 | Rust 等价实现 | `src/core/init/mod.rs`、`src/app_controller.rs`、`src/lib.rs` | 初始化顺序编排 |
| 113 | `src/core/init/player/equalizer.ts` | 14 | Rust 等价实现 | `src/core/player/equalizer.rs` | 均衡器状态 |
| 114 | `src/core/init/player/index.ts` | 23 | Rust 等价实现 | `src/core/player/init_events.rs`、`src/app_controller.rs` | 播放器初始化事件 |
| 115 | `src/core/init/player/lyric.ts` | 69 | Rust 等价实现 | `src/core/player/lyric_playline.rs`、`src/lib.rs`、`src/plugins/desktop_lyric.rs` | 歌词行与桌面歌词同步 |
| 116 | `src/core/init/player/playInfo.ts` | 46 | Rust 等价实现 | `src/app_controller.rs`、`src/core/player/plugin_track.rs` | 播放信息同步 |
| 117 | `src/core/init/player/playProgress.ts` | 181 | Rust 等价实现 | `src/app_controller.rs`、`src/lib.rs`、`src/core/player/play_count.rs` | 进度与播放计数 |
| 118 | `src/core/init/player/playStatus.ts` | 82 | Rust 等价实现 | `src/core/player/init_events.rs`、`src/core/player/control.rs` | 播放状态事件 |
| 119 | `src/core/init/player/player.ts` | 87 | Rust 等价实现 | `src/core/player/init_events.rs`、`src/core/player/control.rs`、`src/app_controller.rs` | 播放器初始化与事件接线 |
| 120 | `src/core/init/player/playerEvent.ts` | 155 | Rust 等价实现 | `src/core/player/init_events.rs`、`src/core/player/playback_error.rs`、`src/core/player/url_request.rs` | 播放事件/错误/取链请求 |
| 121 | `src/core/init/player/preloadNextMusic.ts` | 79 | Rust 等价实现 | `src/core/player/init_events.rs`、`src/app_worker.rs` | 下一曲预取 |
| 122 | `src/core/init/player/watchList.ts` | 42 | Rust 等价实现 | `src/core/player/init_events.rs`、`src/core/player/queue_filter.rs` | 列表变化监听 |
| 123 | `src/core/init/sync.ts` | 16 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 124 | `src/core/init/theme.ts` | 39 | Rust 等价实现 | `src/core/theme.rs` | 主题初始化 |
| 125 | `src/core/init/userApi/builtinSource.ts` | 300 | Rust 等价实现 | `src/core/user_api_init.rs`、`src/core/builtin_source.rs` | 内置聚合源装载 |
| 126 | `src/core/init/userApi/index.ts` | 724 | Rust 等价实现 | `src/core/user_api_init.rs`、`src/app_controller.rs` | 自定义源初始化 |
| 127 | `src/core/init/userApi/mediaBody.ts` | 35 | Rust 等价实现 | `src/core/user_api_media.rs` | 自定义源媒体请求体 |
| 128 | `src/core/init/userApi/request.js` | 125 | Rust 等价实现 | `src/app_controller.rs`、`src/lib.rs` | 核心流程由控制器/Slint 主循环承载 |
| 129 | `src/core/init/userApi/sourceContract.ts` | 192 | Rust 等价实现 | `src/core/source_contract.rs`、`src/plugins/user_api_js.rs` | 源脚本契约校验 |
| 130 | `src/core/leaderboard.ts` | 206 | Rust 等价实现 | `src/core/leaderboard.rs` | 榜单查询与会话 |
| 131 | `src/core/license/codec.ts` | 175 | Rust 等价实现 | `src/core/license/codec.rs` | 对应核心模块 |
| 132 | `src/core/license/index.ts` | 286 | Rust 等价实现 | `src/core/license/mod.rs` | 离线授权主服务 |
| 133 | `src/core/license/pubkey.ts` | 12 | Rust 等价实现 | `src/core/license/pubkey.rs` | 对应核心模块 |
| 134 | `src/core/license/verify.ts` | 128 | Rust 等价实现 | `src/core/license/verify.rs` | 对应核心模块 |
| 135 | `src/core/list.ts` | 180 | Rust 等价实现 | `src/core/list.rs`、`src/core/list_manager.rs` | 列表读写与状态 |
| 136 | `src/core/lyric.ts` | 123 | Rust 等价实现 | `src/utils/lrc_tools.rs`、`src/core/player/lyric_playline.rs` | 歌词解析/播放行 |
| 137 | `src/core/music/download.ts` | 100 | Rust 等价实现 | `src/core/music/download.rs` | 在线下载取链 |
| 138 | `src/core/music/index.ts` | 92 | Rust 等价实现 | `src/core/music/index.rs` | 音乐聚合入口 |
| 139 | `src/core/music/local.ts` | 236 | Rust 等价实现 | `src/core/music/local.rs` | 本地音乐读取 |
| 140 | `src/core/music/online.ts` | 308 | Rust 等价实现 | `src/core/music/online.rs` | 在线音乐取链 |
| 141 | `src/core/music/otherSourceCache.ts` | 54 | Rust 等价实现 | `src/core/music/other_source_cache.rs` | 跨源缓存 |
| 142 | `src/core/music/playbackBudget.ts` | 141 | Rust 等价实现 | `src/core/music/playback_budget.rs` | 播放预算 |
| 143 | `src/core/music/playbackGuard.ts` | 135 | Rust 等价实现 | `src/core/music/playback_guard.rs` | 播放守卫 |
| 144 | `src/core/music/sourceLabel.ts` | 81 | Rust 等价实现 | `src/core/music/source_label.rs` | 音源标签 |
| 145 | `src/core/music/timeout.ts` | 35 | Rust 等价实现 | `src/core/music/playback_budget.rs`、`src/core/music/online.rs` | 取链超时与预算 |
| 146 | `src/core/music/utils.ts` | 881 | Rust 等价实现 | `src/core/music/sdk_utils.rs`、`src/core/music/find_music.rs`、`src/core/music/user_api_sdk.rs` | 跨源查找/工具 |
| 147 | `src/core/officialVersion.ts` | 53 | Rust 等价实现 | `src/core/version.rs`、`src/app_worker.rs` | 官方版本检查 |
| 148 | `src/core/player/equalizer.ts` | 71 | Rust 等价实现 | `src/core/player/equalizer.rs` | 均衡器控制 |
| 149 | `src/core/player/equalizerBands.ts` | 50 | Rust 等价实现 | `src/core/player/equalizer_bands.rs` | 均衡器频段表 |
| 150 | `src/core/player/pitch.ts` | 30 | Rust 等价实现 | `src/core/player/pitch.rs` | 音调 |
| 151 | `src/core/player/playCount.ts` | 152 | Rust 等价实现 | `src/core/player/play_count.rs` | 播放计数 |
| 152 | `src/core/player/playInfo.ts` | 144 | Rust 等价实现 | `src/core/player/plugin_track.rs`、`src/app_controller.rs` | 播放信息状态 |
| 153 | `src/core/player/playStatus.ts` | 17 | Rust 等价实现 | `src/core/player/control.rs`、`src/core/player/init_events.rs` | 播放状态 |
| 154 | `src/core/player/playedList.ts` | 23 | Rust 等价实现 | `src/core/player/control.rs`、`src/core/player/queue_filter.rs` | 已播列表与队列过滤 |
| 155 | `src/core/player/player.ts` | 817 | Rust 等价实现 | `src/core/player/init_events.rs`、`src/core/player/control.rs`、`src/core/player/plugin_track.rs`、`src/app_controller.rs` | 播放器控制 |
| 156 | `src/core/player/progress.ts` | 14 | Rust 等价实现 | `src/core/player/init_events.rs`、`src/app_controller.rs` | 进度推进 |
| 157 | `src/core/player/repeatMode.ts` | 24 | Rust 等价实现 | `src/core/player/repeat_mode.rs` | 循环模式 |
| 158 | `src/core/player/tempPlayList.ts` | 26 | Rust 等价实现 | `src/core/player/control.rs`、`src/core/player/queue_filter.rs`、`src/app_controller.rs` | 临时播放列表 |
| 159 | `src/core/player/timeoutExit.ts` | 133 | Rust 等价实现 | `src/core/player/timeout_exit.rs` | 定时退出 |
| 160 | `src/core/player/utils.ts` | 137 | Rust 等价实现 | `src/core/player/plugin_track.rs`、`src/core/player/playback_error.rs` | 播放器辅助 |
| 161 | `src/core/player/volumeFade.ts` | 135 | Rust 等价实现 | `src/core/player/volume_fade.rs` | 音量淡入淡出 |
| 162 | `src/core/player/volumeFadeCurve.ts` | 53 | Rust 等价实现 | `src/core/player/volume_fade_curve.rs` | 淡化曲线 |
| 163 | `src/core/search/music.ts` | 62 | Rust 等价实现 | `src/core/search/music.rs` | 对应核心模块 |
| 164 | `src/core/search/search.ts` | 39 | Rust 等价实现 | `src/core/search/mod.rs` | 搜索调度 |
| 165 | `src/core/search/songlist.ts` | 58 | Rust 等价实现 | `src/core/search/songlist.rs` | 对应核心模块 |
| 166 | `src/core/songlist.ts` | 233 | Rust 等价实现 | `src/core/songlist.rs` | 对应核心模块 |
| 167 | `src/core/sourceConfig.ts` | 413 | Rust 等价实现 | `src/core/source_config.rs` | 源配置 |
| 168 | `src/core/sourceHealthPersistence.ts` | 357 | Rust 等价实现 | `src/core/source_health_persistence.rs` | 源健康持久化 |
| 169 | `src/core/sync.ts` | 67 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 170 | `src/core/syncSourceList.ts` | 32 | Rust 等价实现 | `src/app_controller.rs`、`src/core/list.rs` | 列表源同步合并逻辑保留；同步服务已移除 |
| 171 | `src/core/theme.ts` | 20 | Rust 等价实现 | `src/core/theme.rs` | 对应核心模块 |
| 172 | `src/core/userApi.ts` | 100 | Rust 等价实现 | `src/core/user_api.rs`、`src/core/user_api_service.rs` | 自定义源管理服务 |
| 173 | `src/core/version.ts` | 119 | Rust 等价实现 | `src/core/version.rs` | 版本比较与更新状态 |
| 174 | `src/event/Event.ts` | 71 | Rust 事件通道合入 | `src/app_controller.rs`、`src/app_worker.rs`、`src/lib.rs` | 事件总线由控制器/worker 通道及 Slint 属性替代 |
| 175 | `src/event/appEvent.ts` | 218 | Rust 事件通道合入 | `src/app_controller.rs`、`src/app_worker.rs`、`src/lib.rs` | 事件通道替代 |
| 176 | `src/event/dislikeEvent.ts` | 68 | Rust 事件通道合入 | `src/app_controller.rs`、`src/app_worker.rs`、`src/lib.rs` | 事件通道替代 |
| 177 | `src/event/listEvent.ts` | 293 | Rust 事件通道合入 | `src/app_controller.rs`、`src/app_worker.rs`、`src/lib.rs` | 事件通道替代 |
| 178 | `src/event/stateEvent.ts` | 161 | Rust 事件通道合入 | `src/app_controller.rs`、`src/app_worker.rs`、`src/lib.rs` | 事件通道替代 |
| 179 | `src/lang/Readme.md` | 39 | 基线文档留档 | `docs/baseline/lang/Readme.md` | 原样留档 |
| 180 | `src/lang/en-us.json` | 1101 | 原样复用 | `src/lang/en-us.json` | 语言 JSON 随重写仓同步维护 |
| 181 | `src/lang/i18n.ts` | 98 | Rust 等价实现 | `src/lang/mod.rs`、`src/ui_i18n.rs` | 三语加载与 UI 文案映射 |
| 182 | `src/lang/index.ts` | 63 | Rust 等价实现 | `src/lang/mod.rs`、`src/ui_i18n.rs` | 三语加载与 UI 文案映射 |
| 183 | `src/lang/zh-cn.json` | 1101 | 原样复用 | `src/lang/zh-cn.json` | 语言 JSON 随重写仓同步维护 |
| 184 | `src/lang/zh-tw.json` | 1101 | 原样复用 | `src/lang/zh-tw.json` | 语言 JSON 随重写仓同步维护 |
| 185 | `src/navigation/components/LicenseModal.tsx` | 406 | Slint 合并实现 | `ui/main.slint`、`src/core/license/mod.rs`、`src/app_controller.rs` | 离线授权弹窗 |
| 186 | `src/navigation/components/ModalContent.tsx` | 55 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs` | 弹窗通用容器 |
| 187 | `src/navigation/components/PactModal.tsx` | 228 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/lib.rs` | 许可协议弹窗（B27 中文法律全文保留） |
| 188 | `src/navigation/components/SyncModeModal.tsx` | 219 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 189 | `src/navigation/components/VersionModal.tsx` | 266 | Slint 合并实现 | `ui/main.slint`、`src/core/version.rs`、`src/app_worker.rs`、`src/app_controller.rs` | 版本更新弹窗 |
| 190 | `src/navigation/event.ts` | 35 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/lib.rs` | React Navigation 路由由 Slint 主界面属性/弹窗状态等价承载 |
| 191 | `src/navigation/hooks.ts` | 66 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/lib.rs` | React Navigation 路由由 Slint 主界面属性/弹窗状态等价承载 |
| 192 | `src/navigation/index.ts` | 42 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/lib.rs` | React Navigation 路由由 Slint 主界面属性/弹窗状态等价承载 |
| 193 | `src/navigation/navigation.ts` | 593 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/lib.rs` | React Navigation 路由由 Slint 主界面属性/弹窗状态等价承载 |
| 194 | `src/navigation/regLaunchedEvent.ts` | 24 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/lib.rs` | React Navigation 路由由 Slint 主界面属性/弹窗状态等价承载 |
| 195 | `src/navigation/registerScreens.tsx` | 57 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/lib.rs` | React Navigation 路由由 Slint 主界面属性/弹窗状态等价承载 |
| 196 | `src/navigation/screenNames.ts` | 11 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/lib.rs` | React Navigation 路由由 Slint 主界面属性/弹窗状态等价承载 |
| 197 | `src/navigation/utils.ts` | 199 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/lib.rs` | React Navigation 路由由 Slint 主界面属性/弹窗状态等价承载 |
| 198 | `src/plugins/equalizer.ts` | 74 | Rust 等价实现 | `src/core/player/equalizer.rs`、`src/plugins/android_player.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/PlayerBridge.java` | 均衡器 JNI 薄层 |
| 199 | `src/plugins/lyric.ts` | 139 | Rust 等价实现 | `src/plugins/desktop_lyric.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java`、`ui/main.slint` | 桌面歌词窗口 |
| 200 | `src/plugins/player/hook.ts` | 197 | Rust 等价实现 | `src/plugins/android_player.rs`、`src/app_controller.rs` | 播放器事件钩子 |
| 201 | `src/plugins/player/index.ts` | 92 | Rust 等价实现 | `src/plugins/android_player.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/Media3PlaybackService.java`、`src/core/player/play_transitions.rs` | Media3 播放服务桥 |
| 202 | `src/plugins/player/playList.ts` | 390 | Rust 等价实现 | `src/plugins/media3_queue.rs`、`src/core/player/plugin_track.rs`、`src/app_controller.rs` | Media3 队列镜像 |
| 203 | `src/plugins/player/service.ts` | 332 | Rust 等价实现 | `src/plugins/android_player.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/Media3PlaybackService.java`、`src/core/player/init_events.rs` | 播放前台服务 |
| 204 | `src/plugins/player/utils.ts` | 374 | Rust 等价实现 | `src/core/player/plugin_track.rs`、`src/core/player/notification_metadata.rs`、`src/core/player/notification_actions.rs` | 通知元数据/动作 |
| 205 | `src/plugins/storage.ts` | 264 | Rust 等价实现 | `src/plugins/storage.rs`、`src/plugins/file_storage.rs` | 文件存储桥 |
| 206 | `src/plugins/sync/client/auth.ts` | 109 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 207 | `src/plugins/sync/client/client.ts` | 288 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 208 | `src/plugins/sync/client/index.ts` | 72 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 209 | `src/plugins/sync/client/modules/dislike/handler.ts` | 55 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 210 | `src/plugins/sync/client/modules/dislike/index.ts` | 4 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 211 | `src/plugins/sync/client/modules/dislike/localEvent.ts` | 28 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 212 | `src/plugins/sync/client/modules/index.ts` | 20 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 213 | `src/plugins/sync/client/modules/list/handler.ts` | 109 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 214 | `src/plugins/sync/client/modules/list/index.ts` | 4 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 215 | `src/plugins/sync/client/modules/list/localEvent.ts` | 28 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 216 | `src/plugins/sync/client/sync/handler.ts` | 34 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 217 | `src/plugins/sync/client/sync/index.ts` | 8 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 218 | `src/plugins/sync/client/utils.ts` | 119 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 219 | `src/plugins/sync/constants.ts` | 71 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 220 | `src/plugins/sync/data.ts` | 9 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 221 | `src/plugins/sync/dislikeEvent.ts` | 51 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 222 | `src/plugins/sync/index.ts` | 7 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 223 | `src/plugins/sync/listEvent.ts` | 158 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 224 | `src/plugins/sync/log.ts` | 23 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 225 | `src/plugins/sync/utils.ts` | 25 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 226 | `src/resources/fonts/icomoon.ttf` | - | 原样复用 | `assets/fonts/icomoon.ttf` | 字节哈希与 B27 一致 |
| 227 | `src/resources/fonts/selection.json` | - | 原样复用 | `assets/fonts/selection.json` | 字节哈希与 B27 一致 |
| 228 | `src/resources/images/defaultUser.jpg` | - | 原样复用 | `assets/resources/images/defaultUser.jpg` | 字节哈希与 B27 一致 |
| 229 | `src/resources/images/notification.hdpi.png` | - | 原样复用 | `assets/resources/images/notification.hdpi.png` | 字节哈希与 B27 一致 |
| 230 | `src/resources/images/notification.ldpi.png` | - | 原样复用 | `assets/resources/images/notification.ldpi.png` | 字节哈希与 B27 一致 |
| 231 | `src/resources/images/notification.mdpi.png` | - | 原样复用 | `assets/resources/images/notification.mdpi.png` | 字节哈希与 B27 一致 |
| 232 | `src/resources/images/notification.xhdpi.png` | - | 原样复用 | `assets/resources/images/notification.xhdpi.png` | 字节哈希与 B27 一致 |
| 233 | `src/resources/images/notification2.hdpi.png` | - | 原样复用 | `assets/resources/images/notification2.hdpi.png` | 字节哈希与 B27 一致 |
| 234 | `src/resources/images/notification2.ldpi.png` | - | 原样复用 | `assets/resources/images/notification2.ldpi.png` | 字节哈希与 B27 一致 |
| 235 | `src/resources/images/notification2.mdpi.png` | - | 原样复用 | `assets/resources/images/notification2.mdpi.png` | 字节哈希与 B27 一致 |
| 236 | `src/resources/images/notification2.xhdpi.png` | - | 原样复用 | `assets/resources/images/notification2.xhdpi.png` | 字节哈希与 B27 一致 |
| 237 | `src/resources/medias/Silence02s.mp3` | - | 原样复用 | `assets/resources/medias/Silence02s.mp3` | 字节哈希与 B27 一致 |
| 238 | `src/screens/Comment/CommentHot.tsx` | 124 | 定制版移除 | —（按定制版边界移除） | 定制版已无评论页入口（B-11）；评论 UI/适配器不纳入必需还原项 |
| 239 | `src/screens/Comment/CommentNew.tsx` | 125 | 定制版移除 | —（按定制版边界移除） | 定制版已无评论页入口（B-11）；评论 UI/适配器不纳入必需还原项 |
| 240 | `src/screens/Comment/components/CommentFloor.tsx` | 163 | 定制版移除 | —（按定制版边界移除） | 定制版已无评论页入口（B-11）；评论 UI/适配器不纳入必需还原项 |
| 241 | `src/screens/Comment/components/CommentImage.tsx` | 72 | 定制版移除 | —（按定制版边界移除） | 定制版已无评论页入口（B-11）；评论 UI/适配器不纳入必需还原项 |
| 242 | `src/screens/Comment/components/CommentText.tsx` | 60 | 定制版移除 | —（按定制版边界移除） | 定制版已无评论页入口（B-11）；评论 UI/适配器不纳入必需还原项 |
| 243 | `src/screens/Comment/components/Header.tsx` | 68 | 定制版移除 | —（按定制版边界移除） | 定制版已无评论页入口（B-11）；评论 UI/适配器不纳入必需还原项 |
| 244 | `src/screens/Comment/components/List.tsx` | 145 | 定制版移除 | —（按定制版边界移除） | 定制版已无评论页入口（B-11）；评论 UI/适配器不纳入必需还原项 |
| 245 | `src/screens/Comment/index.tsx` | 232 | 定制版移除 | —（按定制版边界移除） | 定制版已无评论页入口（B-11）；评论 UI/适配器不纳入必需还原项 |
| 246 | `src/screens/Comment/utils.ts` | 59 | 定制版移除 | —（按定制版边界移除） | 定制版已无评论页入口（B-11）；评论 UI/适配器不纳入必需还原项 |
| 247 | `src/screens/Home/Horizontal/Aside.tsx` | 147 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 248 | `src/screens/Home/Horizontal/Header.tsx` | 140 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 249 | `src/screens/Home/Horizontal/Main.tsx` | 47 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 250 | `src/screens/Home/Horizontal/index.tsx` | 34 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 251 | `src/screens/Home/Vertical/Content.tsx` | 60 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 252 | `src/screens/Home/Vertical/DrawerNav.tsx` | 212 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 253 | `src/screens/Home/Vertical/Header.tsx` | 158 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 254 | `src/screens/Home/Vertical/Main.tsx` | 449 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 255 | `src/screens/Home/Vertical/index.tsx` | 11 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 256 | `src/screens/Home/Views/Download/Settings.tsx` | 449 | Slint 合并实现 | `ui/main.slint`、`src/core/download.rs`、`src/core/download_fs.rs`、`src/core/download_ui.rs`、`src/app_controller.rs`、`src/app_worker.rs` | 下载页 |
| 257 | `src/screens/Home/Views/Download/index.tsx` | 469 | Slint 合并实现 | `ui/main.slint`、`src/core/download.rs`、`src/core/download_fs.rs`、`src/core/download_ui.rs`、`src/app_controller.rs`、`src/app_worker.rs` | 下载页 |
| 258 | `src/screens/Home/Views/Leaderboard/BoardsList/List.tsx` | 72 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 259 | `src/screens/Home/Views/Leaderboard/BoardsList/ListItem.tsx` | 76 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 260 | `src/screens/Home/Views/Leaderboard/BoardsList/ListMenu.tsx` | 71 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 261 | `src/screens/Home/Views/Leaderboard/BoardsList/index.tsx` | 57 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 262 | `src/screens/Home/Views/Leaderboard/Horizontal/LeftBar.tsx` | 115 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 263 | `src/screens/Home/Views/Leaderboard/Horizontal/index.tsx` | 65 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 264 | `src/screens/Home/Views/Leaderboard/MusicList.tsx` | 100 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 265 | `src/screens/Home/Views/Leaderboard/Vertical/HeaderBar/ActiveListName.tsx` | 56 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 266 | `src/screens/Home/Views/Leaderboard/Vertical/HeaderBar/SourceSelector.tsx` | 45 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 267 | `src/screens/Home/Views/Leaderboard/Vertical/HeaderBar/index.tsx` | 59 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 268 | `src/screens/Home/Views/Leaderboard/Vertical/index.tsx` | 172 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 269 | `src/screens/Home/Views/Leaderboard/index.tsx` | 12 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 270 | `src/screens/Home/Views/Leaderboard/listAction.ts` | 63 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 271 | `src/screens/Home/Views/Mylist/MusicList/ActiveList.tsx` | 105 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 272 | `src/screens/Home/Views/Mylist/MusicList/List.tsx` | 302 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 273 | `src/screens/Home/Views/Mylist/MusicList/ListItem.tsx` | 160 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 274 | `src/screens/Home/Views/Mylist/MusicList/ListMenu.tsx` | 167 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 275 | `src/screens/Home/Views/Mylist/MusicList/ListMusicSearch.tsx` | 147 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 276 | `src/screens/Home/Views/Mylist/MusicList/ListSearchBar.tsx` | 170 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 277 | `src/screens/Home/Views/Mylist/MusicList/MultipleModeBar.tsx` | 161 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 278 | `src/screens/Home/Views/Mylist/MusicList/MusicPositionModal.tsx` | 174 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 279 | `src/screens/Home/Views/Mylist/MusicList/MusicToggleModal.tsx` | 543 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 280 | `src/screens/Home/Views/Mylist/MusicList/index.tsx` | 184 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 281 | `src/screens/Home/Views/Mylist/MusicList/listAction.ts` | 175 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 282 | `src/screens/Home/Views/Mylist/MyList/DuplicateMusic.tsx` | 332 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 283 | `src/screens/Home/Views/Mylist/MyList/List.tsx` | 190 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 284 | `src/screens/Home/Views/Mylist/MyList/ListImportExport.tsx` | 127 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 285 | `src/screens/Home/Views/Mylist/MyList/ListMenu.tsx` | 157 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 286 | `src/screens/Home/Views/Mylist/MyList/ListMusicSort.tsx` | 168 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 287 | `src/screens/Home/Views/Mylist/MyList/ListNameEdit.tsx` | 145 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 288 | `src/screens/Home/Views/Mylist/MyList/index.tsx` | 62 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 289 | `src/screens/Home/Views/Mylist/MyList/listAction.ts` | 252 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 290 | `src/screens/Home/Views/Mylist/MyList/utils.ts` | 144 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 291 | `src/screens/Home/Views/Mylist/index.tsx` | 70 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 292 | `src/screens/Home/Views/Search/BlankView/HistorySearch.tsx` | 134 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 293 | `src/screens/Home/Views/Search/BlankView/HotSearch.tsx` | 98 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 294 | `src/screens/Home/Views/Search/BlankView/index.tsx` | 81 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 295 | `src/screens/Home/Views/Search/HeaderBar/SearchInput.tsx` | 70 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 296 | `src/screens/Home/Views/Search/HeaderBar/index.tsx` | 81 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 297 | `src/screens/Home/Views/Search/List.tsx` | 47 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 298 | `src/screens/Home/Views/Search/MusicList.tsx` | 111 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 299 | `src/screens/Home/Views/Search/SearchTypeSelector.tsx` | 80 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 300 | `src/screens/Home/Views/Search/SonglistList.tsx` | 92 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 301 | `src/screens/Home/Views/Search/TipList.tsx` | 135 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 302 | `src/screens/Home/Views/Search/index.tsx` | 131 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 303 | `src/screens/Home/Views/Setting/Horizontal/NavList.tsx` | 130 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/ui_i18n.rs`、`src/lib.rs`、`src/app_controller.rs` | 设置框架与分组 |
| 304 | `src/screens/Home/Views/Setting/Horizontal/index.tsx` | 45 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/ui_i18n.rs`、`src/lib.rs`、`src/app_controller.rs` | 设置框架与分组 |
| 305 | `src/screens/Home/Views/Setting/Main.tsx` | 67 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/ui_i18n.rs`、`src/lib.rs`、`src/app_controller.rs` | 设置框架与分组 |
| 306 | `src/screens/Home/Views/Setting/Vertical/Header.tsx` | 62 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/ui_i18n.rs`、`src/lib.rs`、`src/app_controller.rs` | 设置框架与分组 |
| 307 | `src/screens/Home/Views/Setting/Vertical/Main.tsx` | 177 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/ui_i18n.rs`、`src/lib.rs`、`src/app_controller.rs` | 设置框架与分组 |
| 308 | `src/screens/Home/Views/Setting/Vertical/NavList.tsx` | 103 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/ui_i18n.rs`、`src/lib.rs`、`src/app_controller.rs` | 设置框架与分组 |
| 309 | `src/screens/Home/Views/Setting/Vertical/index.tsx` | 28 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/ui_i18n.rs`、`src/lib.rs`、`src/app_controller.rs` | 设置框架与分组 |
| 310 | `src/screens/Home/Views/Setting/components/Button.tsx` | 31 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/ui_i18n.rs`、`src/lib.rs`、`src/app_controller.rs` | 设置框架与分组 |
| 311 | `src/screens/Home/Views/Setting/components/CheckBoxItem.tsx` | 24 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/ui_i18n.rs`、`src/lib.rs`、`src/app_controller.rs` | 设置框架与分组 |
| 312 | `src/screens/Home/Views/Setting/components/InputItem.tsx` | 96 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/ui_i18n.rs`、`src/lib.rs`、`src/app_controller.rs` | 设置框架与分组 |
| 313 | `src/screens/Home/Views/Setting/components/Section.tsx` | 38 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/ui_i18n.rs`、`src/lib.rs`、`src/app_controller.rs` | 设置框架与分组 |
| 314 | `src/screens/Home/Views/Setting/components/Slider.tsx` | 42 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/ui_i18n.rs`、`src/lib.rs`、`src/app_controller.rs` | 设置框架与分组 |
| 315 | `src/screens/Home/Views/Setting/components/SubTitle.tsx` | 30 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/ui_i18n.rs`、`src/lib.rs`、`src/app_controller.rs` | 设置框架与分组 |
| 316 | `src/screens/Home/Views/Setting/index.tsx` | 25 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/ui_i18n.rs`、`src/lib.rs`、`src/app_controller.rs` | 设置框架与分组 |
| 317 | `src/screens/Home/Views/Setting/settings/About.tsx` | 162 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs`、`src/core/license/mod.rs` | 关于页/授权入口 |
| 318 | `src/screens/Home/Views/Setting/settings/Backup/All.js` | 0 | 定制版移除 | —（按定制版边界移除） | 定制版已移除备份/恢复设置页（B-08）；不纳入必需还原项 |
| 319 | `src/screens/Home/Views/Setting/settings/Backup/ListImportExport.tsx` | 92 | 定制版移除 | —（按定制版边界移除） | 定制版已移除备份/恢复设置页（B-08）；不纳入必需还原项 |
| 320 | `src/screens/Home/Views/Setting/settings/Backup/Part.tsx` | 41 | 定制版移除 | —（按定制版边界移除） | 定制版已移除备份/恢复设置页（B-08）；不纳入必需还原项 |
| 321 | `src/screens/Home/Views/Setting/settings/Backup/actions.ts` | 229 | 定制版移除 | —（按定制版边界移除） | 定制版已移除备份/恢复设置页（B-08）；不纳入必需还原项 |
| 322 | `src/screens/Home/Views/Setting/settings/Backup/index.tsx` | 17 | 定制版移除 | —（按定制版边界移除） | 定制版已移除备份/恢复设置页（B-08）；不纳入必需还原项 |
| 323 | `src/screens/Home/Views/Setting/settings/Basic/DrawerLayoutPosition.tsx` | 60 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs`、`src/app_worker.rs`、`src/core/user_api.rs`、`src/core/user_api_init.rs`、`src/core/source_config.rs`、`src/core/source_update.rs`、`src/core/builtin_source.rs` | 基础设置/自定义源管理 |
| 324 | `src/screens/Home/Views/Setting/settings/Basic/FontSize.tsx` | 98 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs`、`src/app_worker.rs`、`src/core/user_api.rs`、`src/core/user_api_init.rs`、`src/core/source_config.rs`、`src/core/source_update.rs`、`src/core/builtin_source.rs` | 基础设置/自定义源管理 |
| 325 | `src/screens/Home/Views/Setting/settings/Basic/IsAllowProgressBarSeek.tsx` | 30 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs`、`src/app_worker.rs`、`src/core/user_api.rs`、`src/core/user_api_init.rs`、`src/core/source_config.rs`、`src/core/source_update.rs`、`src/core/builtin_source.rs` | 基础设置/自定义源管理 |
| 326 | `src/screens/Home/Views/Setting/settings/Basic/IsAlwaysKeepStatusbarHeight.tsx` | 35 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs`、`src/app_worker.rs`、`src/core/user_api.rs`、`src/core/user_api_init.rs`、`src/core/source_config.rs`、`src/core/source_update.rs`、`src/core/builtin_source.rs` | 基础设置/自定义源管理 |
| 327 | `src/screens/Home/Views/Setting/settings/Basic/IsAutoHidePlayBar.tsx` | 31 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs`、`src/app_worker.rs`、`src/core/user_api.rs`、`src/core/user_api_init.rs`、`src/core/source_config.rs`、`src/core/source_update.rs`、`src/core/builtin_source.rs` | 基础设置/自定义源管理 |
| 328 | `src/screens/Home/Views/Setting/settings/Basic/IsEnableDebugLog.tsx` | 30 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs`、`src/app_worker.rs`、`src/core/user_api.rs`、`src/core/user_api_init.rs`、`src/core/source_config.rs`、`src/core/source_update.rs`、`src/core/builtin_source.rs` | 基础设置/自定义源管理 |
| 329 | `src/screens/Home/Views/Setting/settings/Basic/IsHomePageScroll.tsx` | 30 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs`、`src/app_worker.rs`、`src/core/user_api.rs`、`src/core/user_api_init.rs`、`src/core/source_config.rs`、`src/core/source_update.rs`、`src/core/builtin_source.rs` | 基础设置/自定义源管理 |
| 330 | `src/screens/Home/Views/Setting/settings/Basic/IsShowBackBtn.tsx` | 30 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs`、`src/app_worker.rs`、`src/core/user_api.rs`、`src/core/user_api_init.rs`、`src/core/source_config.rs`、`src/core/source_update.rs`、`src/core/builtin_source.rs` | 基础设置/自定义源管理 |
| 331 | `src/screens/Home/Views/Setting/settings/Basic/IsShowExitBtn.tsx` | 30 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs`、`src/app_worker.rs`、`src/core/user_api.rs`、`src/core/user_api_init.rs`、`src/core/source_config.rs`、`src/core/source_update.rs`、`src/core/builtin_source.rs` | 基础设置/自定义源管理 |
| 332 | `src/screens/Home/Views/Setting/settings/Basic/IsStartupAutoPlay.tsx` | 31 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs`、`src/app_worker.rs`、`src/core/user_api.rs`、`src/core/user_api_init.rs`、`src/core/source_config.rs`、`src/core/source_update.rs`、`src/core/builtin_source.rs` | 基础设置/自定义源管理 |
| 333 | `src/screens/Home/Views/Setting/settings/Basic/IsStartupPushPlayDetailScreen.tsx` | 31 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs`、`src/app_worker.rs`、`src/core/user_api.rs`、`src/core/user_api_init.rs`、`src/core/source_config.rs`、`src/core/source_update.rs`、`src/core/builtin_source.rs` | 基础设置/自定义源管理 |
| 334 | `src/screens/Home/Views/Setting/settings/Basic/IsUseSystemFileSelector.tsx` | 35 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs`、`src/app_worker.rs`、`src/core/user_api.rs`、`src/core/user_api_init.rs`、`src/core/source_config.rs`、`src/core/source_update.rs`、`src/core/builtin_source.rs` | 基础设置/自定义源管理 |
| 335 | `src/screens/Home/Views/Setting/settings/Basic/Language.tsx` | 46 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs`、`src/app_worker.rs`、`src/core/user_api.rs`、`src/core/user_api_init.rs`、`src/core/source_config.rs`、`src/core/source_update.rs`、`src/core/builtin_source.rs` | 基础设置/自定义源管理 |
| 336 | `src/screens/Home/Views/Setting/settings/Basic/ShareType.tsx` | 64 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs`、`src/app_worker.rs`、`src/core/user_api.rs`、`src/core/user_api_init.rs`、`src/core/source_config.rs`、`src/core/source_update.rs`、`src/core/builtin_source.rs` | 基础设置/自定义源管理 |
| 337 | `src/screens/Home/Views/Setting/settings/Basic/Source.tsx` | 537 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs`、`src/app_worker.rs`、`src/core/user_api.rs`、`src/core/user_api_init.rs`、`src/core/source_config.rs`、`src/core/source_update.rs`、`src/core/builtin_source.rs` | 基础设置/自定义源管理 |
| 338 | `src/screens/Home/Views/Setting/settings/Basic/SourceName.tsx` | 64 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs`、`src/app_worker.rs`、`src/core/user_api.rs`、`src/core/user_api_init.rs`、`src/core/source_config.rs`、`src/core/source_update.rs`、`src/core/builtin_source.rs` | 基础设置/自定义源管理 |
| 339 | `src/screens/Home/Views/Setting/settings/Basic/UserApiEditModal/ImportBtn.tsx` | 62 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs`、`src/app_worker.rs`、`src/core/user_api.rs`、`src/core/user_api_init.rs`、`src/core/source_config.rs`、`src/core/source_update.rs`、`src/core/builtin_source.rs` | 基础设置/自定义源管理 |
| 340 | `src/screens/Home/Views/Setting/settings/Basic/UserApiEditModal/List.tsx` | 165 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs`、`src/app_worker.rs`、`src/core/user_api.rs`、`src/core/user_api_init.rs`、`src/core/source_config.rs`、`src/core/source_update.rs`、`src/core/builtin_source.rs` | 基础设置/自定义源管理 |
| 341 | `src/screens/Home/Views/Setting/settings/Basic/UserApiEditModal/ScriptImportExport.tsx` | 98 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs`、`src/app_worker.rs`、`src/core/user_api.rs`、`src/core/user_api_init.rs`、`src/core/source_config.rs`、`src/core/source_update.rs`、`src/core/builtin_source.rs` | 基础设置/自定义源管理 |
| 342 | `src/screens/Home/Views/Setting/settings/Basic/UserApiEditModal/ScriptImportOnline.tsx` | 142 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs`、`src/app_worker.rs`、`src/core/user_api.rs`、`src/core/user_api_init.rs`、`src/core/source_config.rs`、`src/core/source_update.rs`、`src/core/builtin_source.rs` | 基础设置/自定义源管理 |
| 343 | `src/screens/Home/Views/Setting/settings/Basic/UserApiEditModal/action.ts` | 25 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs`、`src/app_worker.rs`、`src/core/user_api.rs`、`src/core/user_api_init.rs`、`src/core/source_config.rs`、`src/core/source_update.rs`、`src/core/builtin_source.rs` | 基础设置/自定义源管理 |
| 344 | `src/screens/Home/Views/Setting/settings/Basic/UserApiEditModal/index.tsx` | 176 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs`、`src/app_worker.rs`、`src/core/user_api.rs`、`src/core/user_api_init.rs`、`src/core/source_config.rs`、`src/core/source_update.rs`、`src/core/builtin_source.rs` | 基础设置/自定义源管理 |
| 345 | `src/screens/Home/Views/Setting/settings/Basic/index.tsx` | 44 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs`、`src/app_worker.rs`、`src/core/user_api.rs`、`src/core/user_api_init.rs`、`src/core/source_config.rs`、`src/core/source_update.rs`、`src/core/builtin_source.rs` | 基础设置/自定义源管理 |
| 346 | `src/screens/Home/Views/Setting/settings/CleanCache.tsx` | 146 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/core/runtime_log.rs`、`src/core/download_fs.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/PermissionBridge.java` | 缓存清理 |
| 347 | `src/screens/Home/Views/Setting/settings/CustomSource.tsx` | 21 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/app_worker.rs`、`src/plugins/user_api_js.rs` | 自定义源设置 |
| 348 | `src/screens/Home/Views/Setting/settings/Health.tsx` | 814 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/core/health_diagnostics.rs`、`src/core/health_digest.rs`、`src/core/health_status.rs` | 源健康页 |
| 349 | `src/screens/Home/Views/Setting/settings/List/AddMusicLocationType.tsx` | 49 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs` | 列表设置 |
| 350 | `src/screens/Home/Views/Setting/settings/List/IsClickPlayList.tsx` | 32 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs` | 列表设置 |
| 351 | `src/screens/Home/Views/Setting/settings/List/IsShowAlbumName.tsx` | 34 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs` | 列表设置 |
| 352 | `src/screens/Home/Views/Setting/settings/List/IsShowInterval.tsx` | 34 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs` | 列表设置 |
| 353 | `src/screens/Home/Views/Setting/settings/List/index.tsx` | 22 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs` | 列表设置 |
| 354 | `src/screens/Home/Views/Setting/settings/Log.tsx` | 144 | Slint 合并实现 | `ui/main.slint`、`src/core/runtime_log.rs`、`src/app_controller.rs` | 日志页 |
| 355 | `src/screens/Home/Views/Setting/settings/LyricDesktop/IsLockLyric.tsx` | 33 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/plugins/desktop_lyric.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java` | 桌面歌词设置 |
| 356 | `src/screens/Home/Views/Setting/settings/LyricDesktop/IsShowLyric.tsx` | 34 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/plugins/desktop_lyric.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java` | 桌面歌词设置 |
| 357 | `src/screens/Home/Views/Setting/settings/LyricDesktop/IsShowToggleAnima.tsx` | 33 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/plugins/desktop_lyric.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java` | 桌面歌词设置 |
| 358 | `src/screens/Home/Views/Setting/settings/LyricDesktop/IsSingleLine.tsx` | 34 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/plugins/desktop_lyric.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java` | 桌面歌词设置 |
| 359 | `src/screens/Home/Views/Setting/settings/LyricDesktop/MaxLineNum.tsx` | 62 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/plugins/desktop_lyric.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java` | 桌面歌词设置 |
| 360 | `src/screens/Home/Views/Setting/settings/LyricDesktop/TextOpacity.tsx` | 63 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/plugins/desktop_lyric.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java` | 桌面歌词设置 |
| 361 | `src/screens/Home/Views/Setting/settings/LyricDesktop/TextPositionX.tsx` | 67 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/plugins/desktop_lyric.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java` | 桌面歌词设置 |
| 362 | `src/screens/Home/Views/Setting/settings/LyricDesktop/TextPositionY.tsx` | 65 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/plugins/desktop_lyric.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java` | 桌面歌词设置 |
| 363 | `src/screens/Home/Views/Setting/settings/LyricDesktop/TextSize.tsx` | 62 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/plugins/desktop_lyric.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java` | 桌面歌词设置 |
| 364 | `src/screens/Home/Views/Setting/settings/LyricDesktop/Theme.tsx` | 82 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/plugins/desktop_lyric.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java` | 桌面歌词设置 |
| 365 | `src/screens/Home/Views/Setting/settings/LyricDesktop/ViewWidth.tsx` | 63 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/plugins/desktop_lyric.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java` | 桌面歌词设置 |
| 366 | `src/screens/Home/Views/Setting/settings/LyricDesktop/index.tsx` | 36 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/plugins/desktop_lyric.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java` | 桌面歌词设置 |
| 367 | `src/screens/Home/Views/Setting/settings/Other/DislikeEditModal.tsx` | 177 | 定制版移除 | —（按定制版边界移除） | 定制版已移除「其他」设置页（B-08）；底层不喜欢规则保留在 core/dislike_list.rs |
| 368 | `src/screens/Home/Views/Setting/settings/Other/DislikeList.tsx` | 50 | 定制版移除 | —（按定制版边界移除） | 定制版已移除「其他」设置页（B-08）；底层不喜欢规则保留在 core/dislike_list.rs |
| 369 | `src/screens/Home/Views/Setting/settings/Other/MetaCache.tsx` | 83 | 定制版移除 | —（按定制版边界移除） | 定制版已移除「其他」设置页（B-08）；底层不喜欢规则保留在 core/dislike_list.rs |
| 370 | `src/screens/Home/Views/Setting/settings/Other/ResourceCache.tsx` | 81 | 定制版移除 | —（按定制版边界移除） | 定制版已移除「其他」设置页（B-08）；底层不喜欢规则保留在 core/dislike_list.rs |
| 371 | `src/screens/Home/Views/Setting/settings/Other/index.tsx` | 21 | 定制版移除 | —（按定制版边界移除） | 定制版已移除「其他」设置页（B-08）；底层不喜欢规则保留在 core/dislike_list.rs |
| 372 | `src/screens/Home/Views/Setting/settings/Player/IsAutoCleanPlayedList.tsx` | 36 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/core/player/control.rs`、`src/core/player/init_events.rs`、`src/core/player/equalizer.rs`、`src/core/player/pitch.rs`、`src/core/player/play_count.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/android_player.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/Media3PlaybackService.java` | 播放设置 |
| 373 | `src/screens/Home/Views/Setting/settings/Player/IsAutoResumeAfterInterrupt.tsx` | 39 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/core/player/control.rs`、`src/core/player/init_events.rs`、`src/core/player/equalizer.rs`、`src/core/player/pitch.rs`、`src/core/player/play_count.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/android_player.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/Media3PlaybackService.java` | 播放设置 |
| 374 | `src/screens/Home/Views/Setting/settings/Player/IsDuckOnTransientDuck.tsx` | 39 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/core/player/control.rs`、`src/core/player/init_events.rs`、`src/core/player/equalizer.rs`、`src/core/player/pitch.rs`、`src/core/player/play_count.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/android_player.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/Media3PlaybackService.java` | 播放设置 |
| 375 | `src/screens/Home/Views/Setting/settings/Player/IsEnableAudioOffload.tsx` | 37 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/core/player/control.rs`、`src/core/player/init_events.rs`、`src/core/player/equalizer.rs`、`src/core/player/pitch.rs`、`src/core/player/play_count.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/android_player.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/Media3PlaybackService.java` | 播放设置 |
| 376 | `src/screens/Home/Views/Setting/settings/Player/IsHandleAudioFocus.tsx` | 32 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/core/player/control.rs`、`src/core/player/init_events.rs`、`src/core/player/equalizer.rs`、`src/core/player/pitch.rs`、`src/core/player/play_count.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/android_player.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/Media3PlaybackService.java` | 播放设置 |
| 377 | `src/screens/Home/Views/Setting/settings/Player/IsS2T.tsx` | 31 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/core/player/control.rs`、`src/core/player/init_events.rs`、`src/core/player/equalizer.rs`、`src/core/player/pitch.rs`、`src/core/player/play_count.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/android_player.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/Media3PlaybackService.java` | 播放设置 |
| 378 | `src/screens/Home/Views/Setting/settings/Player/IsSavePlayTime.tsx` | 30 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/core/player/control.rs`、`src/core/player/init_events.rs`、`src/core/player/equalizer.rs`、`src/core/player/pitch.rs`、`src/core/player/play_count.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/android_player.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/Media3PlaybackService.java` | 播放设置 |
| 379 | `src/screens/Home/Views/Setting/settings/Player/IsShowBluetoothFullLyric.tsx` | 39 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/core/player/control.rs`、`src/core/player/init_events.rs`、`src/core/player/equalizer.rs`、`src/core/player/pitch.rs`、`src/core/player/play_count.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/android_player.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/Media3PlaybackService.java` | 播放设置 |
| 380 | `src/screens/Home/Views/Setting/settings/Player/IsShowBluetoothLyric.tsx` | 47 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/core/player/control.rs`、`src/core/player/init_events.rs`、`src/core/player/equalizer.rs`、`src/core/player/pitch.rs`、`src/core/player/play_count.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/android_player.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/Media3PlaybackService.java` | 播放设置 |
| 381 | `src/screens/Home/Views/Setting/settings/Player/IsShowLyricRoma.tsx` | 32 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/core/player/control.rs`、`src/core/player/init_events.rs`、`src/core/player/equalizer.rs`、`src/core/player/pitch.rs`、`src/core/player/play_count.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/android_player.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/Media3PlaybackService.java` | 播放设置 |
| 382 | `src/screens/Home/Views/Setting/settings/Player/IsShowLyricTranslation.tsx` | 32 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/core/player/control.rs`、`src/core/player/init_events.rs`、`src/core/player/equalizer.rs`、`src/core/player/pitch.rs`、`src/core/player/play_count.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/android_player.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/Media3PlaybackService.java` | 播放设置 |
| 383 | `src/screens/Home/Views/Setting/settings/Player/IsShowNotificationImage.tsx` | 31 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/core/player/control.rs`、`src/core/player/init_events.rs`、`src/core/player/equalizer.rs`、`src/core/player/pitch.rs`、`src/core/player/play_count.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/android_player.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/Media3PlaybackService.java` | 播放设置 |
| 384 | `src/screens/Home/Views/Setting/settings/Player/IsShowNotificationLyric.tsx` | 33 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/core/player/control.rs`、`src/core/player/init_events.rs`、`src/core/player/equalizer.rs`、`src/core/player/pitch.rs`、`src/core/player/play_count.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/android_player.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/Media3PlaybackService.java` | 播放设置 |
| 385 | `src/screens/Home/Views/Setting/settings/Player/MaxCache.tsx` | 52 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/core/player/control.rs`、`src/core/player/init_events.rs`、`src/core/player/equalizer.rs`、`src/core/player/pitch.rs`、`src/core/player/play_count.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/android_player.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/Media3PlaybackService.java` | 播放设置 |
| 386 | `src/screens/Home/Views/Setting/settings/Player/PlayHighQuality.tsx` | 75 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/core/player/control.rs`、`src/core/player/init_events.rs`、`src/core/player/equalizer.rs`、`src/core/player/pitch.rs`、`src/core/player/play_count.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/android_player.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/Media3PlaybackService.java` | 播放设置 |
| 387 | `src/screens/Home/Views/Setting/settings/Player/index.tsx` | 44 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/core/player/control.rs`、`src/core/player/init_events.rs`、`src/core/player/equalizer.rs`、`src/core/player/pitch.rs`、`src/core/player/play_count.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/android_player.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/Media3PlaybackService.java` | 播放设置 |
| 388 | `src/screens/Home/Views/Setting/settings/Search/IsShowHistorySearch.tsx` | 32 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs`、`src/core/search/mod.rs` | 搜索设置 |
| 389 | `src/screens/Home/Views/Setting/settings/Search/IsShowHotSearch.tsx` | 31 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs`、`src/core/search/mod.rs` | 搜索设置 |
| 390 | `src/screens/Home/Views/Setting/settings/Search/index.tsx` | 18 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/app_controller.rs`、`src/core/search/mod.rs` | 搜索设置 |
| 391 | `src/screens/Home/Views/Setting/settings/Sync/History.tsx` | 179 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 392 | `src/screens/Home/Views/Setting/settings/Sync/IsEnable.tsx` | 237 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 393 | `src/screens/Home/Views/Setting/settings/Sync/index.tsx` | 20 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 394 | `src/screens/Home/Views/Setting/settings/Theme/IsAutoTheme.tsx` | 45 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/core/theme.rs`、`src/app_controller.rs` | 主题设置 |
| 395 | `src/screens/Home/Views/Setting/settings/Theme/IsDynamicBg.tsx` | 30 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/core/theme.rs`、`src/app_controller.rs` | 主题设置 |
| 396 | `src/screens/Home/Views/Setting/settings/Theme/IsFontShadow.tsx` | 29 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/core/theme.rs`、`src/app_controller.rs` | 主题设置 |
| 397 | `src/screens/Home/Views/Setting/settings/Theme/IsHideBgDark.tsx` | 38 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/core/theme.rs`、`src/app_controller.rs` | 主题设置 |
| 398 | `src/screens/Home/Views/Setting/settings/Theme/Theme.tsx` | 162 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/core/theme.rs`、`src/app_controller.rs` | 主题设置 |
| 399 | `src/screens/Home/Views/Setting/settings/Theme/index.tsx` | 21 | Slint 合并实现 | `src/setting_defs.rs`、`ui/main.slint`、`src/core/theme.rs`、`src/app_controller.rs` | 主题设置 |
| 400 | `src/screens/Home/Views/Setting/settings/Version.tsx` | 115 | Slint 合并实现 | `ui/main.slint`、`src/core/version.rs`、`src/app_controller.rs`、`src/app_worker.rs` | 版本更新页 |
| 401 | `src/screens/Home/Views/Setting/settings/health/HealthConfigModal.tsx` | 204 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/core/health_diagnostics.rs`、`src/core/health_digest.rs`、`src/core/health_status.rs` | 源健康页 |
| 402 | `src/screens/Home/Views/Setting/settings/health/HealthDigestBox.tsx` | 31 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/core/health_diagnostics.rs`、`src/core/health_digest.rs`、`src/core/health_status.rs` | 源健康页 |
| 403 | `src/screens/Home/Views/Setting/settings/health/HealthSourceTable.tsx` | 156 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/core/health_diagnostics.rs`、`src/core/health_digest.rs`、`src/core/health_status.rs` | 源健康页 |
| 404 | `src/screens/Home/Views/Setting/settings/health/styles.ts` | 217 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/core/health_diagnostics.rs`、`src/core/health_digest.rs`、`src/core/health_status.rs` | 源健康页 |
| 405 | `src/screens/Home/Views/Setting/settings/health/types.ts` | 55 | Slint 合并实现 | `ui/main.slint`、`src/app_controller.rs`、`src/core/health_diagnostics.rs`、`src/core/health_digest.rs`、`src/core/health_status.rs` | 源健康页 |
| 406 | `src/screens/Home/Views/SongList/Content.tsx` | 78 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 407 | `src/screens/Home/Views/SongList/HeaderBar/OpenList/Modal.tsx` | 143 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 408 | `src/screens/Home/Views/SongList/HeaderBar/OpenList/index.tsx` | 68 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 409 | `src/screens/Home/Views/SongList/HeaderBar/SortTab.tsx` | 83 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 410 | `src/screens/Home/Views/SongList/HeaderBar/SourceSelector.tsx` | 45 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 411 | `src/screens/Home/Views/SongList/HeaderBar/Tag/CurrentTagBtn.tsx` | 49 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 412 | `src/screens/Home/Views/SongList/HeaderBar/Tag/index.tsx` | 54 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 413 | `src/screens/Home/Views/SongList/HeaderBar/index.tsx` | 69 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 414 | `src/screens/Home/Views/SongList/List.tsx` | 89 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 415 | `src/screens/Home/Views/SongList/TagList/List.tsx` | 97 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 416 | `src/screens/Home/Views/SongList/TagList/TagGroup.tsx` | 71 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 417 | `src/screens/Home/Views/SongList/TagList/index.tsx` | 47 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 418 | `src/screens/Home/Views/SongList/components/Songlist/List.tsx` | 217 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 419 | `src/screens/Home/Views/SongList/components/Songlist/ListItem.tsx` | 91 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 420 | `src/screens/Home/Views/SongList/components/Songlist/index.tsx` | 45 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 421 | `src/screens/Home/Views/SongList/index.tsx` | 58 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 422 | `src/screens/Home/index.tsx` | 38 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 首页/横竖屏布局 |
| 423 | `src/screens/PlayDetail/Horizontal/Lyric.tsx` | 335 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 424 | `src/screens/PlayDetail/Horizontal/MoreBtn/Btn.tsx` | 33 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 425 | `src/screens/PlayDetail/Horizontal/MoreBtn/MusicAddBtn.tsx` | 26 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 426 | `src/screens/PlayDetail/Horizontal/MoreBtn/PlayModeBtn.tsx` | 65 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 427 | `src/screens/PlayDetail/Horizontal/MoreBtn/TimeoutExitBtn.tsx` | 23 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 428 | `src/screens/PlayDetail/Horizontal/MoreBtn/index.tsx` | 32 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 429 | `src/screens/PlayDetail/Horizontal/Pic.tsx` | 64 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 430 | `src/screens/PlayDetail/Horizontal/Player/ControlBtn.tsx` | 81 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 431 | `src/screens/PlayDetail/Horizontal/Player/PlayInfo.tsx` | 144 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 432 | `src/screens/PlayDetail/Horizontal/Player/Status.tsx` | 21 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 433 | `src/screens/PlayDetail/Horizontal/Player/index.tsx` | 29 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 434 | `src/screens/PlayDetail/Horizontal/components/Btn.tsx` | 66 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 435 | `src/screens/PlayDetail/Horizontal/components/CommentBtn.tsx` | 16 | 定制版移除 | —（按定制版边界移除） | 定制版已无评论页入口（B-11）；评论 UI/适配器不纳入必需还原项 |
| 436 | `src/screens/PlayDetail/Horizontal/components/DesktopLyricBtn.tsx` | 31 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 437 | `src/screens/PlayDetail/Horizontal/components/Header.tsx` | 89 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 438 | `src/screens/PlayDetail/Horizontal/constant.ts` | 4 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 439 | `src/screens/PlayDetail/Horizontal/index.tsx` | 109 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 440 | `src/screens/PlayDetail/Vertical/Lyric.tsx` | 375 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 441 | `src/screens/PlayDetail/Vertical/Pic.tsx` | 62 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 442 | `src/screens/PlayDetail/Vertical/Player/components/ControlBtn.tsx` | 88 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 443 | `src/screens/PlayDetail/Vertical/Player/components/MoreBtn/Btn.tsx` | 34 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 444 | `src/screens/PlayDetail/Vertical/Player/components/MoreBtn/CommentBtn.tsx` | 16 | 定制版移除 | —（按定制版边界移除） | 定制版已无评论页入口（B-11）；评论 UI/适配器不纳入必需还原项 |
| 445 | `src/screens/PlayDetail/Vertical/Player/components/MoreBtn/DesktopLyricBtn.tsx` | 31 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 446 | `src/screens/PlayDetail/Vertical/Player/components/MoreBtn/MusicAddBtn.tsx` | 26 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 447 | `src/screens/PlayDetail/Vertical/Player/components/MoreBtn/PlayModeBtn.tsx` | 63 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 448 | `src/screens/PlayDetail/Vertical/Player/components/MoreBtn/index.tsx` | 30 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 449 | `src/screens/PlayDetail/Vertical/Player/components/PlayInfo.tsx` | 113 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 450 | `src/screens/PlayDetail/Vertical/Player/components/Status.tsx` | 21 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 451 | `src/screens/PlayDetail/Vertical/Player/index.tsx` | 44 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 452 | `src/screens/PlayDetail/Vertical/components/Btn.tsx` | 61 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 453 | `src/screens/PlayDetail/Vertical/components/Header.tsx` | 82 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 454 | `src/screens/PlayDetail/Vertical/components/TimeoutExitBtn.tsx` | 29 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 455 | `src/screens/PlayDetail/Vertical/index.tsx` | 124 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 456 | `src/screens/PlayDetail/components/PlayLine.tsx` | 136 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 457 | `src/screens/PlayDetail/components/PlayListModal.tsx` | 134 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 458 | `src/screens/PlayDetail/components/SettingPopup/index.tsx` | 62 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 459 | `src/screens/PlayDetail/components/SettingPopup/settings/SettingEqualizer.tsx` | 96 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 460 | `src/screens/PlayDetail/components/SettingPopup/settings/SettingLrcAlign.tsx` | 57 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 461 | `src/screens/PlayDetail/components/SettingPopup/settings/SettingLrcFontSize.tsx` | 54 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 462 | `src/screens/PlayDetail/components/SettingPopup/settings/SettingLyricProgress.tsx` | 28 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 463 | `src/screens/PlayDetail/components/SettingPopup/settings/SettingPlaybackPitch.tsx` | 67 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 464 | `src/screens/PlayDetail/components/SettingPopup/settings/SettingPlaybackRate.tsx` | 73 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 465 | `src/screens/PlayDetail/components/SettingPopup/settings/SettingTrackFade.tsx` | 65 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 466 | `src/screens/PlayDetail/components/SettingPopup/settings/SettingVolume.tsx` | 55 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 467 | `src/screens/PlayDetail/components/SettingPopup/settings/style.ts` | 32 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 468 | `src/screens/PlayDetail/index.tsx` | 30 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/core/player/mod.rs`、`src/core/player/lyric_playline.rs`、`src/core/player/pitch.rs`、`src/core/player/timeout_exit.rs`、`src/plugins/desktop_lyric.rs`、`src/app_controller.rs` | 播放详情页（定制版无评论入口） |
| 469 | `src/screens/SonglistDetail/ActionBar.tsx` | 71 | Slint 合并实现 | `ui/main.slint`、`src/core/songlist.rs`、`src/core/list.rs`、`src/app_controller.rs`、`src/app_worker.rs` | 歌单详情页 |
| 470 | `src/screens/SonglistDetail/Header.tsx` | 151 | Slint 合并实现 | `ui/main.slint`、`src/core/songlist.rs`、`src/core/list.rs`、`src/app_controller.rs`、`src/app_worker.rs` | 歌单详情页 |
| 471 | `src/screens/SonglistDetail/MusicList.tsx` | 124 | Slint 合并实现 | `ui/main.slint`、`src/core/songlist.rs`、`src/core/list.rs`、`src/app_controller.rs`、`src/app_worker.rs` | 歌单详情页 |
| 472 | `src/screens/SonglistDetail/index.tsx` | 53 | Slint 合并实现 | `ui/main.slint`、`src/core/songlist.rs`、`src/core/list.rs`、`src/app_controller.rs`、`src/app_worker.rs` | 歌单详情页 |
| 473 | `src/screens/SonglistDetail/listAction.ts` | 82 | Slint 合并实现 | `ui/main.slint`、`src/core/songlist.rs`、`src/core/list.rs`、`src/app_controller.rs`、`src/app_worker.rs` | 歌单详情页 |
| 474 | `src/screens/SonglistDetail/state.ts` | 13 | Slint 合并实现 | `ui/main.slint`、`src/core/songlist.rs`、`src/core/list.rs`、`src/app_controller.rs`、`src/app_worker.rs` | 歌单详情页 |
| 475 | `src/screens/index.ts` | 9 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | 页面入口与路由 |
| 476 | `src/store/Provider/Provider.tsx` | 27 | Rust 等价实现 | `src/app_controller.rs`、`src/lib.rs` | Provider 状态由控制器与 Slint 主界面承载 |
| 477 | `src/store/Provider/ThemeProvider.tsx` | 28 | Rust 等价实现 | `src/app_controller.rs`、`src/lib.rs` | Provider 状态由控制器与 Slint 主界面承载 |
| 478 | `src/store/Provider/index.ts` | 1 | Rust 等价实现 | `src/app_controller.rs`、`src/lib.rs` | Provider 状态由控制器与 Slint 主界面承载 |
| 479 | `src/store/common/action.ts` | 42 | Rust 等价实现 | `src/store/mod.rs` | 状态存储模块 |
| 480 | `src/store/common/hook.ts` | 125 | Rust 等价实现 | `src/store/mod.rs` | 状态存储模块 |
| 481 | `src/store/common/state.ts` | 27 | Rust 等价实现 | `src/store/mod.rs` | 状态存储模块 |
| 482 | `src/store/dislikeList/action.ts` | 21 | Rust 等价实现 | `src/store/mod.rs` | 状态存储模块 |
| 483 | `src/store/dislikeList/event.ts` | 22 | Rust 等价实现 | `src/store/mod.rs` | 状态存储模块 |
| 484 | `src/store/dislikeList/hook.ts` | 21 | Rust 等价实现 | `src/store/mod.rs` | 状态存储模块 |
| 485 | `src/store/dislikeList/index.ts` | 4 | Rust 等价实现 | `src/store/mod.rs` | 对应状态存储 |
| 486 | `src/store/dislikeList/state.ts` | 19 | Rust 等价实现 | `src/store/mod.rs` | 状态存储模块 |
| 487 | `src/store/download/action.ts` | 28 | Rust 等价实现 | `src/store/mod.rs` | 状态存储模块 |
| 488 | `src/store/download/hook.ts` | 18 | Rust 等价实现 | `src/store/mod.rs` | 状态存储模块 |
| 489 | `src/store/download/state.ts` | 9 | Rust 等价实现 | `src/store/mod.rs` | 状态存储模块 |
| 490 | `src/store/hotSearch/action.ts` | 37 | Rust 等价实现 | `src/store/mod.rs` | 状态存储模块 |
| 491 | `src/store/hotSearch/state.ts` | 29 | Rust 等价实现 | `src/store/mod.rs` | 状态存储模块 |
| 492 | `src/store/index.ts` | 5 | Rust 等价实现 | `src/store/mod.rs` | 对应状态存储 |
| 493 | `src/store/leaderboard/action.ts` | 34 | Rust 等价实现 | `src/store/mod.rs` | 状态存储模块 |
| 494 | `src/store/leaderboard/state.ts` | 54 | Rust 等价实现 | `src/store/mod.rs` | 状态存储模块 |
| 495 | `src/store/list/action.ts` | 36 | Rust 等价实现 | `src/store/mod.rs` | 状态存储模块 |
| 496 | `src/store/list/hook.ts` | 104 | Rust 等价实现 | `src/store/mod.rs` | 状态存储模块 |
| 497 | `src/store/list/state.ts` | 43 | Rust 等价实现 | `src/store/mod.rs` | 状态存储模块 |
| 498 | `src/store/player/action.ts` | 130 | Rust 等价实现 | `src/store/mod.rs` | 状态存储模块 |
| 499 | `src/store/player/hook.ts` | 126 | Rust 等价实现 | `src/store/mod.rs` | 状态存储模块 |
| 500 | `src/store/player/state.ts` | 97 | Rust 等价实现 | `src/store/mod.rs` | 状态存储模块 |
| 501 | `src/store/search/action.ts` | 65 | Rust 等价实现 | `ui/main.slint`、`src/store/search/mod.rs` | 搜索状态 |
| 502 | `src/store/search/music/action.ts` | 97 | Rust 等价实现 | `ui/main.slint`、`src/store/search/mod.rs` | 搜索状态 |
| 503 | `src/store/search/music/state.ts` | 58 | Rust 等价实现 | `ui/main.slint`、`src/store/search/mod.rs` | 搜索状态 |
| 504 | `src/store/search/songlist/action.ts` | 96 | Rust 等价实现 | `ui/main.slint`、`src/store/search/mod.rs` | 搜索状态 |
| 505 | `src/store/search/songlist/state.ts` | 61 | Rust 等价实现 | `ui/main.slint`、`src/store/search/mod.rs` | 搜索状态 |
| 506 | `src/store/search/state.ts` | 29 | Rust 等价实现 | `ui/main.slint`、`src/store/search/mod.rs` | 搜索状态 |
| 507 | `src/store/setting/action.ts` | 21 | Rust 等价实现 | `src/store/mod.rs` | 状态存储模块 |
| 508 | `src/store/setting/hook.ts` | 35 | Rust 等价实现 | `src/store/mod.rs` | 状态存储模块 |
| 509 | `src/store/setting/state.ts` | 13 | Rust 等价实现 | `src/store/mod.rs` | 状态存储模块 |
| 510 | `src/store/songlist/action.ts` | 61 | Rust 等价实现 | `src/store/mod.rs` | 状态存储模块 |
| 511 | `src/store/songlist/state.ts` | 125 | Rust 等价实现 | `src/store/mod.rs` | 状态存储模块 |
| 512 | `src/store/sync/action.ts` | 24 | 定制版移除 | —（按定制版边界移除） | 定制版已移除备份/恢复设置页（B-08）；不纳入必需还原项 |
| 513 | `src/store/sync/hook.ts` | 15 | 定制版移除 | —（按定制版边界移除） | 定制版已移除备份/恢复设置页（B-08）；不纳入必需还原项 |
| 514 | `src/store/sync/state.ts` | 19 | 定制版移除 | —（按定制版边界移除） | 定制版已移除备份/恢复设置页（B-08）；不纳入必需还原项 |
| 515 | `src/store/theme/action.ts` | 16 | Rust 等价实现 | `src/store/setting.rs`、`src/core/theme.rs`、`src/app_controller.rs` | 主题状态 |
| 516 | `src/store/theme/hook.ts` | 57 | Rust 等价实现 | `src/store/setting.rs`、`src/core/theme.rs`、`src/app_controller.rs` | 主题状态 |
| 517 | `src/store/theme/state.ts` | 287 | Rust 等价实现 | `src/store/setting.rs`、`src/core/theme.rs`、`src/app_controller.rs` | 主题状态 |
| 518 | `src/store/userApi/action.ts` | 32 | Rust 等价实现 | `src/core/user_api.rs`、`src/core/api_source.rs`、`src/store/setting.rs` | 用户源状态由服务与设置存储承载 |
| 519 | `src/store/userApi/event.ts` | 26 | Rust 等价实现 | `src/core/user_api.rs`、`src/core/api_source.rs`、`src/store/setting.rs` | 用户源状态由服务与设置存储承载 |
| 520 | `src/store/userApi/hook.ts` | 29 | Rust 等价实现 | `src/core/user_api.rs`、`src/core/api_source.rs`、`src/store/setting.rs` | 用户源状态由服务与设置存储承载 |
| 521 | `src/store/userApi/index.ts` | 4 | Rust 等价实现 | `src/core/user_api.rs`、`src/core/api_source.rs`、`src/store/setting.rs` | 用户源状态由服务与设置存储承载 |
| 522 | `src/store/userApi/state.ts` | 22 | Rust 等价实现 | `src/core/user_api.rs`、`src/core/api_source.rs`、`src/store/setting.rs` | 用户源状态由服务与设置存储承载 |
| 523 | `src/store/version/action.ts` | 30 | Rust 等价实现 | `src/core/version.rs`、`src/app_controller.rs` | 版本状态 |
| 524 | `src/store/version/hook.ts` | 94 | Rust 等价实现 | `src/core/version.rs`、`src/app_controller.rs` | 版本状态 |
| 525 | `src/store/version/state.ts` | 67 | Rust 等价实现 | `src/core/version.rs`、`src/app_controller.rs` | 版本状态 |
| 526 | `src/theme/Colors.js` | 126 | Rust 等价实现 | `src/core/theme.rs`、`ui/main.slint` | 主题配色/字体变量由核心主题与 Slint 承载 |
| 527 | `src/theme/Typography.js` | 54 | Rust 等价实现 | `src/core/theme.rs`、`ui/main.slint` | 主题配色/字体变量由核心主题与 Slint 承载 |
| 528 | `src/theme/index.js` | 17 | Rust 等价实现 | `src/core/theme.rs`、`ui/main.slint` | 主题配色/字体变量由核心主题与 Slint 承载 |
| 529 | `src/theme/themes/colorUtils.js` | 73 | Rust 等价实现 | `src/core/theme.rs`、`ui/main.slint` | 主题配色/字体变量由核心主题与 Slint 承载 |
| 530 | `src/theme/themes/createThemes.js` | 314 | Rust 等价实现 | `src/core/theme.rs`、`ui/main.slint` | 主题配色/字体变量由核心主题与 Slint 承载 |
| 531 | `src/theme/themes/images/china_ink.jpg` | - | 原样复用 | `assets/theme/china_ink.jpg` | 字节哈希与 B27 一致 |
| 532 | `src/theme/themes/images/jqbg.jpg` | - | 原样复用 | `assets/theme/jqbg.jpg` | 字节哈希与 B27 一致 |
| 533 | `src/theme/themes/images/landingMoon2.png` | - | 原样复用 | `assets/theme/landingMoon2.png` | 字节哈希与 B27 一致 |
| 534 | `src/theme/themes/images/myzcbg.jpg` | - | 原样复用 | `assets/theme/myzcbg.jpg` | 字节哈希与 B27 一致 |
| 535 | `src/theme/themes/images/xnkl.png` | - | 原样复用 | `assets/theme/xnkl.png` | 字节哈希与 B27 一致 |
| 536 | `src/theme/themes/index.ts` | 137 | Rust 等价实现 | `src/core/theme.rs`、`ui/main.slint` | 主题配色/字体变量由核心主题与 Slint 承载 |
| 537 | `src/theme/themes/themes.ts` | 4037 | Rust 等价实现 | `src/core/theme.rs`、`ui/main.slint` | 主题配色/字体变量由核心主题与 Slint 承载 |
| 538 | `src/theme/themes/utils.js` | 75 | Rust 等价实现 | `src/core/theme.rs`、`ui/main.slint` | 主题配色/字体变量由核心主题与 Slint 承载 |
| 539 | `src/types/app.d.ts` | 87 | Rust 等价实现 | `src/lib.rs`、`ui/main.slint` | TypeScript 类型由 Rust 结构/枚举承载 |
| 540 | `src/types/app_setting.d.ts` | 408 | Rust 等价实现 | `src/config/setting.rs`、`src/setting_defs.rs` | TypeScript 类型由 Rust 结构/枚举承载 |
| 541 | `src/types/common.d.ts` | 16 | Rust 等价实现 | `src/store/common.rs` | TypeScript 类型由 Rust 结构/枚举承载 |
| 542 | `src/types/config_files.d.ts` | 9 | Rust 等价实现 | `src/config/setting.rs` | TypeScript 类型由 Rust 结构/枚举承载 |
| 543 | `src/types/dislike_list.d.ts` | 37 | Rust 等价实现 | `src/core/dislike_list.rs` | TypeScript 类型由 Rust 结构/枚举承载 |
| 544 | `src/types/dislike_list_sync.d.ts` | 30 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 545 | `src/types/download_list.d.ts` | 95 | Rust 等价实现 | `src/store/download.rs` | TypeScript 类型由 Rust 结构/枚举承载 |
| 546 | `src/types/list.d.ts` | 133 | Rust 等价实现 | `src/core/list.rs` | TypeScript 类型由 Rust 结构/枚举承载 |
| 547 | `src/types/list_sync.d.ts` | 46 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 548 | `src/types/music.d.ts` | 116 | Rust 等价实现 | `src/utils/music_info.rs` | TypeScript 类型由 Rust 结构/枚举承载 |
| 549 | `src/types/player.d.ts` | 88 | Rust 等价实现 | `src/store/player.rs`、`src/core/player/mod.rs` | TypeScript 类型由 Rust 结构/枚举承载 |
| 550 | `src/types/sync.d.ts` | 64 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 551 | `src/types/sync_common.d.ts` | 50 | 定制版移除 | —（按定制版边界移除） | 定制版已删除同步设置/同步模态入口（REWRITE_BOUNDARY、B-16）；不纳入必需还原项 |
| 552 | `src/types/theme.d.ts` | 323 | Rust 等价实现 | `src/core/theme.rs` | TypeScript 类型由 Rust 结构/枚举承载 |
| 553 | `src/types/user_api.d.ts` | 69 | Rust 等价实现 | `src/core/user_api.rs`、`src/core/source_contract.rs` | TypeScript 类型由 Rust 结构/枚举承载 |
| 554 | `src/types/utils.d.ts` | 26 | Rust 等价实现 | `src/utils/common.rs` | TypeScript 类型由 Rust 结构/枚举承载 |
| 555 | `src/utils/bootLog.ts` | 11 | Rust 等价实现 | `src/app_controller.rs`、`src/core/runtime_log.rs` | 启动日志已合入运行时日志 |
| 556 | `src/utils/common.ts` | 246 | Rust 等价实现 | `src/utils/common.rs` | 对应工具模块 |
| 557 | `src/utils/data.ts` | 697 | Rust 等价实现 | `src/utils/mod.rs`、`src/app_controller.rs` | 公用工具/控制器动作 |
| 558 | `src/utils/dislikeManage.ts` | 57 | Rust 等价实现 | `src/utils/dislike_manage.rs` | 不喜欢列表管理 |
| 559 | `src/utils/errorHandle.ts` | 41 | Rust 等价实现 | `src/utils/js.rs`、`src/lib.rs` | 错误处理与 JS 语义辅助 |
| 560 | `src/utils/fileNameTemplate.ts` | 29 | Rust 等价实现 | `src/utils/file_name_template.rs` | 文件命名模板 |
| 561 | `src/utils/fs.ts` | 91 | Rust 等价实现 | `src/core/local_media.rs`、`src/core/download_fs.rs`、`src/plugins/storage.rs` | 文件系统操作 |
| 562 | `src/utils/hooks/index.js` | 10 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | React hooks 由 Slint 回调/控制器替代 |
| 563 | `src/utils/hooks/useAnimateColor.ts` | 37 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | React hooks 由 Slint 回调/控制器替代 |
| 564 | `src/utils/hooks/useAnimateNumber.ts` | 63 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | React hooks 由 Slint 回调/控制器替代 |
| 565 | `src/utils/hooks/useAssertApiSupport.js` | 7 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | React hooks 由 Slint 回调/控制器替代 |
| 566 | `src/utils/hooks/useBackHandler.ts` | 12 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | React hooks 由 Slint 回调/控制器替代 |
| 567 | `src/utils/hooks/useDeviceOrientation.js` | 37 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | React hooks 由 Slint 回调/控制器替代 |
| 568 | `src/utils/hooks/useDrag.ts` | 66 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | React hooks 由 Slint 回调/控制器替代 |
| 569 | `src/utils/hooks/useHorizontalMode.ts` | 9 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | React hooks 由 Slint 回调/控制器替代 |
| 570 | `src/utils/hooks/useKeyboard.js` | 35 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | React hooks 由 Slint 回调/控制器替代 |
| 571 | `src/utils/hooks/useLayout.tsx` | 17 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | React hooks 由 Slint 回调/控制器替代 |
| 572 | `src/utils/hooks/usePlayTime.js` | 19 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | React hooks 由 Slint 回调/控制器替代 |
| 573 | `src/utils/hooks/useUnmounted.tsx` | 13 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | React hooks 由 Slint 回调/控制器替代 |
| 574 | `src/utils/hooks/useWindowSize.ts` | 19 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs`、`src/app_controller.rs` | React hooks 由 Slint 回调/控制器替代 |
| 575 | `src/utils/index.ts` | 206 | Rust 等价实现 | `src/utils/mod.rs` | 工具导出面 |
| 576 | `src/utils/listManage.ts` | 332 | Rust 等价实现 | `src/core/list_manager.rs`、`src/core/list.rs` | 列表管理 |
| 577 | `src/utils/localMediaMetadata.ts` | 57 | Rust 等价实现 | `src/core/local_media.rs`、`src/core/local_media_tags.rs`、`src/core/local_media_extended.rs` | 本地媒体元数据 |
| 578 | `src/utils/log.ts` | 325 | Rust 等价实现 | `src/core/runtime_log.rs`、`src/utils/logger.rs` | 日志 |
| 579 | `src/utils/logger.ts` | 114 | Rust 等价实现 | `src/core/runtime_log.rs`、`src/utils/logger.rs` | 日志 |
| 580 | `src/utils/lrcTools.ts` | 103 | Rust 等价实现 | `src/utils/lrc_tools.rs`、`src/core/player/lyric_playline.rs` | 歌词工具 |
| 581 | `src/utils/message.ts` | 9 | Rust 等价实现 | `src/lib.rs`、`src/ui_i18n.rs` | 提示消息 |
| 582 | `src/utils/music.ts` | 8 | Rust 等价实现 | `src/utils/music.rs` | 音乐辅助 |
| 583 | `src/utils/musicSdk/api-source-info.ts` | 11 | Rust 等价实现 | `src/utils/music_sdk/platform.rs`、`src/config/source_availability.rs` | 音源能力信息 |
| 584 | `src/utils/musicSdk/api-source.js` | 56 | Rust 等价实现 | `src/core/api_source.rs`、`src/utils/music_sdk/platform.rs` | 自定义源/平台源聚合 |
| 585 | `src/utils/musicSdk/au/hotSearch.js` | 29 | Rust 等价实现 | `src/utils/music_sdk/hot_search.rs`、`src/utils/music_sdk/au.rs` | Audius 热词 |
| 586 | `src/utils/musicSdk/au/index.js` | 36 | Rust 等价实现 | `src/utils/music_sdk/au.rs`、`src/utils/music_sdk/platform.rs` | Audius 平台入口 |
| 587 | `src/utils/musicSdk/au/leaderboard.js` | 85 | Rust 等价实现 | `src/utils/music_sdk/leaderboard.rs`、`src/utils/music_sdk/au.rs` | Audius 榜单 |
| 588 | `src/utils/musicSdk/au/musicSearch.js` | 66 | Rust 等价实现 | `src/utils/music_sdk/au.rs` | Audius 搜索 |
| 589 | `src/utils/musicSdk/au/songList.js` | 117 | Rust 等价实现 | `src/utils/music_sdk/au_songlist.rs` | Audius 歌单 |
| 590 | `src/utils/musicSdk/au/utils.js` | 124 | Rust 等价实现 | `src/utils/music_sdk/au_utils.rs` | Audius 工具 |
| 591 | `src/utils/musicSdk/bd/hotSearch.js` | 24 | B27 未启用 | `src/utils/music_sdk/mod.rs` | B27 的 index.js 已注释 bd，不在 allSources 中；未支持源沿用统一错误语义 |
| 592 | `src/utils/musicSdk/bd/index.js` | 48 | B27 未启用 | `src/utils/music_sdk/mod.rs` | B27 的 index.js 已注释 bd，不在 allSources 中；未支持源沿用统一错误语义 |
| 593 | `src/utils/musicSdk/bd/leaderboard.js` | 153 | B27 未启用 | `src/utils/music_sdk/mod.rs` | B27 的 index.js 已注释 bd，不在 allSources 中；未支持源沿用统一错误语义 |
| 594 | `src/utils/musicSdk/bd/musicInfo.js` | 23 | B27 未启用 | `src/utils/music_sdk/mod.rs` | B27 的 index.js 已注释 bd，不在 allSources 中；未支持源沿用统一错误语义 |
| 595 | `src/utils/musicSdk/bd/musicSearch.js` | 89 | B27 未启用 | `src/utils/music_sdk/mod.rs` | B27 的 index.js 已注释 bd，不在 allSources 中；未支持源沿用统一错误语义 |
| 596 | `src/utils/musicSdk/bd/songList.js` | 264 | B27 未启用 | `src/utils/music_sdk/mod.rs` | B27 的 index.js 已注释 bd，不在 allSources 中；未支持源沿用统一错误语义 |
| 597 | `src/utils/musicSdk/index.js` | 193 | Rust 等价实现 | `src/utils/music_sdk/mod.rs`、`src/utils/music_sdk/platform.rs` | 平台目录聚合 |
| 598 | `src/utils/musicSdk/kg/album.js` | 63 | 定制版移除 | —（按定制版边界移除） | 定制版无歌手/专辑详情入口（REWRITE_BOUNDARY），KG/MG 专辑与歌手适配器不纳入 |
| 599 | `src/utils/musicSdk/kg/comment.js` | 103 | 定制版移除 | —（按定制版边界移除） | 定制版已无评论页入口（B-11）；评论 UI/适配器不纳入必需还原项 |
| 600 | `src/utils/musicSdk/kg/hotSearch.js` | 34 | Rust 等价实现 | `src/utils/music_sdk/hot_search.rs`、`src/utils/music_sdk/kg.rs` | 酷狗热词 |
| 601 | `src/utils/musicSdk/kg/index.js` | 38 | Rust 等价实现 | `src/utils/music_sdk/kg.rs` | 酷狗平台入口 |
| 602 | `src/utils/musicSdk/kg/leaderboard.js` | 208 | Rust 等价实现 | `src/utils/music_sdk/leaderboard.rs` | 酷狗榜单 |
| 603 | `src/utils/musicSdk/kg/lyric.js` | 165 | Rust 等价实现 | `src/utils/music_sdk/lyric.rs` | 酷狗歌词 |
| 604 | `src/utils/musicSdk/kg/musicInfo.js` | 116 | Rust 等价实现 | `src/utils/music_sdk/music_info.rs` | 酷狗歌曲信息 |
| 605 | `src/utils/musicSdk/kg/musicSearch.js` | 107 | Rust 等价实现 | `src/utils/music_sdk/kg.rs` | 酷狗搜索 |
| 606 | `src/utils/musicSdk/kg/pic.js` | 48 | Rust 等价实现 | `src/utils/music_sdk/pic.rs` | 酷狗封面 |
| 607 | `src/utils/musicSdk/kg/singer.js` | 63 | 定制版移除 | —（按定制版边界移除） | 定制版无歌手/专辑详情入口（REWRITE_BOUNDARY），KG/MG 专辑与歌手适配器不纳入 |
| 608 | `src/utils/musicSdk/kg/songList.js` | 1019 | Rust 等价实现 | `src/utils/music_sdk/kg_songlist.rs` | 酷狗歌单 |
| 609 | `src/utils/musicSdk/kg/tipSearch.js` | 25 | Rust 等价实现 | `src/utils/music_sdk/tip_search.rs` | 酷狗搜索建议 |
| 610 | `src/utils/musicSdk/kg/util.js` | 66 | Rust 等价实现 | `src/utils/music_sdk/kg_songlist.rs`、`src/utils/music_sdk/kg.rs` | 酷狗工具 |
| 611 | `src/utils/musicSdk/kg/vendors/infSign.min.js` | 2 | Rust 等价实现 | `src/utils/music_sdk/kg_songlist.rs` | 酷狗签名（Rust 实现） |
| 612 | `src/utils/musicSdk/kw/album.js` | 131 | Rust 等价实现 | `src/utils/music_sdk/kw_songlist.rs` | 酷我专辑（详情与歌曲列表） |
| 613 | `src/utils/musicSdk/kw/comment.js` | 82 | 定制版移除 | —（按定制版边界移除） | 定制版已无评论页入口（B-11）；评论 UI/适配器不纳入必需还原项 |
| 614 | `src/utils/musicSdk/kw/decodeLyric.js` | 33 | Rust 等价实现 | `src/utils/music_sdk/lyric.rs` | 歌词解码 |
| 615 | `src/utils/musicSdk/kw/hotSearch.js` | 23 | Rust 等价实现 | `src/utils/music_sdk/hot_search.rs`、`src/utils/music_sdk/kw.rs` | 酷我热词 |
| 616 | `src/utils/musicSdk/kw/index.js` | 102 | Rust 等价实现 | `src/utils/music_sdk/platform.rs`、`src/utils/music_sdk/kw.rs` | 酷我平台入口与特殊方法 |
| 617 | `src/utils/musicSdk/kw/leaderboard.js` | 229 | Rust 等价实现 | `src/utils/music_sdk/leaderboard.rs` | 酷我榜单 |
| 618 | `src/utils/musicSdk/kw/lyric.js` | 267 | Rust 等价实现 | `src/utils/music_sdk/lyric.rs` | 酷我歌词 |
| 619 | `src/utils/musicSdk/kw/musicSearch.js` | 129 | Rust 等价实现 | `src/utils/music_sdk/kw.rs` | 酷我搜索 |
| 620 | `src/utils/musicSdk/kw/pic.js` | 9 | Rust 等价实现 | `src/utils/music_sdk/pic.rs` | 酷我封面 |
| 621 | `src/utils/musicSdk/kw/songList.js` | 497 | Rust 等价实现 | `src/utils/music_sdk/kw_songlist.rs` | 酷我歌单 |
| 622 | `src/utils/musicSdk/kw/tipSearch.js` | 32 | Rust 等价实现 | `src/utils/music_sdk/tip_search.rs` | 酷我搜索建议 |
| 623 | `src/utils/musicSdk/kw/util.js` | 223 | Rust 等价实现 | `src/utils/music_sdk/kw_songlist.rs`、`src/utils/music_sdk/kw.rs` | 酷我工具 |
| 624 | `src/utils/musicSdk/mg/album.js` | 51 | 定制版移除 | —（按定制版边界移除） | 定制版无歌手/专辑详情入口（REWRITE_BOUNDARY），KG/MG 专辑与歌手适配器不纳入 |
| 625 | `src/utils/musicSdk/mg/comment.js` | 96 | 定制版移除 | —（按定制版边界移除） | 定制版已无评论页入口（B-11）；评论 UI/适配器不纳入必需还原项 |
| 626 | `src/utils/musicSdk/mg/hotSearch.js` | 22 | Rust 等价实现 | `src/utils/music_sdk/hot_search.rs`、`src/utils/music_sdk/mg.rs` | 咪咕热词 |
| 627 | `src/utils/musicSdk/mg/index.js` | 32 | Rust 等价实现 | `src/utils/music_sdk/mg.rs` | 咪咕平台入口 |
| 628 | `src/utils/musicSdk/mg/leaderboard.js` | 246 | Rust 等价实现 | `src/utils/music_sdk/leaderboard.rs` | 咪咕榜单 |
| 629 | `src/utils/musicSdk/mg/lyric.js` | 103 | Rust 等价实现 | `src/utils/music_sdk/lyric.rs`、`src/utils/music_sdk/mg_mrc.rs` | 咪咕歌词与 MRC 解码 |
| 630 | `src/utils/musicSdk/mg/musicInfo.js` | 163 | Rust 等价实现 | `src/utils/music_sdk/music_info.rs` | 咪咕歌曲信息 |
| 631 | `src/utils/musicSdk/mg/musicSearch.js` | 227 | Rust 等价实现 | `src/utils/music_sdk/mg.rs` | 咪咕搜索 |
| 632 | `src/utils/musicSdk/mg/pic.js` | 8 | Rust 等价实现 | `src/utils/music_sdk/pic.rs` | 咪咕封面 |
| 633 | `src/utils/musicSdk/mg/songId.js` | 31 | Rust 等价实现 | `src/utils/music_sdk/mg_songlist.rs`、`src/utils/music_sdk/mg.rs` | 咪咕 ID 处理 |
| 634 | `src/utils/musicSdk/mg/songList.js` | 378 | Rust 等价实现 | `src/utils/music_sdk/mg_songlist.rs` | 咪咕歌单 |
| 635 | `src/utils/musicSdk/mg/tipSearch.js` | 25 | Rust 等价实现 | `src/utils/music_sdk/tip_search.rs` | 咪咕搜索建议 |
| 636 | `src/utils/musicSdk/mg/utils/index.js` | 29 | Rust 等价实现 | `src/utils/music_sdk/mg.rs`、`src/utils/music_sdk/mg_songlist.rs` | 咪咕工具 |
| 637 | `src/utils/musicSdk/mg/utils/mrc.js` | 104 | Rust 等价实现 | `src/utils/music_sdk/mg_mrc.rs` | MRC 解码 |
| 638 | `src/utils/musicSdk/options.js` | 9 | Rust 等价实现 | `src/core/http_request.rs`、`src/utils/music_sdk/http.rs` | 平台请求选项/头 |
| 639 | `src/utils/musicSdk/tx/comment.js` | 284 | 定制版移除 | —（按定制版边界移除） | 定制版已无评论页入口（B-11）；评论 UI/适配器不纳入必需还原项 |
| 640 | `src/utils/musicSdk/tx/hotSearch.js` | 54 | Rust 等价实现 | `src/utils/music_sdk/hot_search.rs`、`src/utils/music_sdk/tx.rs` | QQ 热词 |
| 641 | `src/utils/musicSdk/tx/index.js` | 33 | Rust 等价实现 | `src/utils/music_sdk/tx.rs` | QQ 平台入口 |
| 642 | `src/utils/musicSdk/tx/leaderboard.js` | 247 | Rust 等价实现 | `src/utils/music_sdk/leaderboard.rs` | QQ 榜单 |
| 643 | `src/utils/musicSdk/tx/lyric.js` | 306 | Rust 等价实现 | `src/utils/music_sdk/lyric.rs`、`src/utils/music_sdk/qrc.rs` | QQ 歌词与 QRC 解码 |
| 644 | `src/utils/musicSdk/tx/musicInfo.js` | 98 | Rust 等价实现 | `src/utils/music_sdk/music_info.rs` | QQ 歌曲信息 |
| 645 | `src/utils/musicSdk/tx/musicSearch.js` | 149 | Rust 等价实现 | `src/utils/music_sdk/tx.rs` | QQ 搜索 |
| 646 | `src/utils/musicSdk/tx/qrcDecode.js` | 249 | Rust 等价实现 | `src/utils/music_sdk/qrc.rs` | QRC 解码 |
| 647 | `src/utils/musicSdk/tx/songList.js` | 437 | Rust 等价实现 | `src/utils/music_sdk/tx_songlist.rs` | QQ 歌单 |
| 648 | `src/utils/musicSdk/tx/tipSearch.js` | 29 | Rust 等价实现 | `src/utils/music_sdk/tip_search.rs` | QQ 搜索建议 |
| 649 | `src/utils/musicSdk/tx/utils/crypto.js` | 24 | Rust 等价实现 | `src/utils/music_sdk/tx.rs`、`src/plugins/user_api_crypto.rs` | QQ 请求加密 |
| 650 | `src/utils/musicSdk/tx/utils/index.js` | 15 | Rust 等价实现 | `src/utils/music_sdk/tx.rs`、`src/utils/music_sdk/tx_songlist.rs` | QQ 工具 |
| 651 | `src/utils/musicSdk/utils.js` | 42 | Rust 等价实现 | `src/utils/music_sdk/mod.rs`、`src/utils/music_sdk/songlist_utils.rs` | 平台通用工具 |
| 652 | `src/utils/musicSdk/versionChars.ts` | 124 | Rust 等价实现 | `src/utils/music_sdk/mod.rs`、`src/utils/music_sdk/platform.rs` | 版本特性判断 |
| 653 | `src/utils/musicSdk/wy/comment.js` | 207 | 定制版移除 | —（按定制版边界移除） | 定制版已无评论页入口（B-11）；评论 UI/适配器不纳入必需还原项 |
| 654 | `src/utils/musicSdk/wy/hotSearch.js` | 20 | Rust 等价实现 | `src/utils/music_sdk/hot_search.rs`、`src/utils/music_sdk/wy.rs` | 网易热词 |
| 655 | `src/utils/musicSdk/wy/index.js` | 34 | Rust 等价实现 | `src/utils/music_sdk/wy.rs` | 网易平台入口 |
| 656 | `src/utils/musicSdk/wy/leaderboard.js` | 208 | Rust 等价实现 | `src/utils/music_sdk/leaderboard.rs` | 网易榜单 |
| 657 | `src/utils/musicSdk/wy/lyric.js` | 292 | Rust 等价实现 | `src/utils/music_sdk/lyric.rs` | 网易歌词 |
| 658 | `src/utils/musicSdk/wy/musicDetail.js` | 114 | Rust 等价实现 | `src/utils/music_sdk/wy_music_detail.rs` | 网易歌曲详情 |
| 659 | `src/utils/musicSdk/wy/musicInfo.js` | 26 | Rust 等价实现 | `src/utils/music_sdk/music_info.rs` | 网易歌曲信息 |
| 660 | `src/utils/musicSdk/wy/musicSearch.js` | 123 | Rust 等价实现 | `src/utils/music_sdk/wy.rs` | 网易搜索 |
| 661 | `src/utils/musicSdk/wy/songList.js` | 337 | Rust 等价实现 | `src/utils/music_sdk/wy_songlist.rs` | 网易歌单 |
| 662 | `src/utils/musicSdk/wy/tipSearch.js` | 33 | Rust 等价实现 | `src/utils/music_sdk/tip_search.rs` | 网易搜索建议 |
| 663 | `src/utils/musicSdk/wy/utils/crypto.js` | 60 | Rust 等价实现 | `src/utils/music_sdk/wy.rs` | 网易 eapi 加密 |
| 664 | `src/utils/musicSdk/wy/utils/index.js` | 26 | Rust 等价实现 | `src/utils/music_sdk/wy.rs`、`src/utils/music_sdk/wy_songlist.rs` | 网易工具 |
| 665 | `src/utils/musicSdk/xm.js` | 55 | 边界等价（占位） | `src/utils/music_sdk/platform.rs`、`src/utils/music_sdk/mod.rs` | B27 的 xm 仅 reject 占位且不在 allSources；未支持源错误语义覆盖 |
| 666 | `src/utils/nativeModules/cache.ts` | 6 | Rust 等价实现 | `src/plugins/permissions.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/PermissionBridge.java`、`src/core/runtime_log.rs` | 缓存大小/清理薄层 |
| 667 | `src/utils/nativeModules/crypto.ts` | 91 | Rust 等价实现 | `src/plugins/user_api_crypto.rs`、`src/core/license/codec.rs` | AES/RSA 与授权编码 |
| 668 | `src/utils/nativeModules/lyricDesktop.ts` | 243 | Rust 等价实现 | `src/plugins/desktop_lyric.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java` | 桌面歌词原生桥 |
| 669 | `src/utils/nativeModules/userApi.ts` | 113 | Rust 等价实现 | `src/plugins/user_api_js.rs`、`src/plugins/user_api_runtime.rs` | QuickJS 宿主（Rust 侧替代 Java QuickJS） |
| 670 | `src/utils/nativeModules/utils.ts` | 178 | Rust 等价实现 | `src/plugins/permissions.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/PermissionBridge.java`、`src/app_controller.rs` | 权限/设备工具薄层 |
| 671 | `src/utils/officialVersion.ts` | 81 | Rust 等价实现 | `src/core/version.rs` | 官方版本检查入口 |
| 672 | `src/utils/pixelRatio.ts` | 95 | Slint 合并实现 | `ui/main.slint`、`src/utils/common.rs` | Slint 逻辑缩放替代 |
| 673 | `src/utils/request.js` | 234 | Rust 等价实现 | `src/core/http_client.rs`、`src/core/http_request.rs` | HTTP 请求封装 |
| 674 | `src/utils/scroll.ts` | 159 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs` | 滚动控制由 Slint 列表/回调承载 |
| 675 | `src/utils/sha256.ts` | 36 | Rust 等价实现 | `src/utils/sha256.rs`、`src/core/source_update.rs` | SHA-256 |
| 676 | `src/utils/simplify-chinese-main/.gitignore` | 18 | 基线文档留档 | `docs/baseline/utils/simplify-chinese-main/.gitignore` | 原样留档 |
| 677 | `src/utils/simplify-chinese-main/LICENSE.md` | 22 | 基线文档留档 | `docs/baseline/utils/simplify-chinese-main/LICENSE.md` | 原样留档 |
| 678 | `src/utils/simplify-chinese-main/README.md` | 10 | 基线文档留档 | `docs/baseline/utils/simplify-chinese-main/README.md` | 原样留档 |
| 679 | `src/utils/simplify-chinese-main/chinese.js` | 2541 | Rust 等价实现 | `src/utils/simplify_chinese.rs`、`src/utils/simplify_chinese_data.txt` | 繁简转换表 |
| 680 | `src/utils/simplify-chinese-main/index.d.ts` | 2 | Rust 等价实现 | `src/utils/simplify_chinese.rs` | 类型面由 Rust 模块替代 |
| 681 | `src/utils/simplify-chinese-main/index.js` | 35 | Rust 等价实现 | `src/utils/simplify_chinese.rs` | 繁简转换 API |
| 682 | `src/utils/simplify-chinese-main/package.json` | 10 | 基线文档留档 | `docs/baseline/utils/simplify-chinese-main/package.json` | 原样留档 |
| 683 | `src/utils/tools.ts` | 715 | Rust 等价实现 | `src/utils/common.rs`、`src/app_controller.rs`、`src/lib.rs`、`src/core/path_browser.rs` | 通用工具/路径与外部动作 |
| 684 | `src/utils/version.js` | 198 | Rust 等价实现 | `src/utils/version.rs`、`src/core/version.rs` | 版本辅助 |
| 685 | `src/utils/windowSizeTools.ts` | 64 | Slint 合并实现 | `ui/main.slint`、`src/lib.rs` | 窗口尺寸由 Slint 根属性驱动 |
| 686 | `android/app/src/main/java/cn/toside/music/mobile/MainActivity.java` | 18 | Rust/Slint 薄壳 | `android/app/src/main/java/cn/toside/music/mobile/MainActivity.java`、`src/lib.rs` | Slint Android 宿主 Activity 与 JNI 入口 |
| 687 | `android/app/src/main/java/cn/toside/music/mobile/MainApplication.java` | 74 | Rust/Slint 薄壳 | `android/app/src/main/java/cn/toside/music/mobile/MainActivity.java`、`android/app/src/main/AndroidManifest.xml`、`src/lib.rs` | 无 React Native Application，直接使用默认 Application + Slint Activity |
| 688 | `android/app/src/main/java/cn/toside/music/mobile/cache/CacheClearAsyncTask.java` | 41 | Rust/Java 等价 | `android/app/src/main/java/cn/toside/music/mobile/player/PermissionBridge.java`、`src/core/runtime_log.rs` | 缓存目录统计/清理 |
| 689 | `android/app/src/main/java/cn/toside/music/mobile/cache/CacheModule.java` | 74 | Rust/Java 等价 | `src/plugins/permissions.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/PermissionBridge.java` | 缓存清理桥 |
| 690 | `android/app/src/main/java/cn/toside/music/mobile/cache/CachePackage.java` | 24 | Rust/Java 等价 | `android/app/src/main/java/cn/toside/music/mobile/player/PermissionBridge.java` | ReactPackage 注册面取消，直接 JNI 暴露 |
| 691 | `android/app/src/main/java/cn/toside/music/mobile/cache/Utils.java` | 77 | Rust/Java 等价 | `android/app/src/main/java/cn/toside/music/mobile/player/PermissionBridge.java`、`src/core/runtime_log.rs` | 缓存大小工具 |
| 692 | `android/app/src/main/java/cn/toside/music/mobile/crypto/AES.java` | 98 | Rust 等价实现 | `src/plugins/user_api_crypto.rs`、`src/plugins/user_api_js.rs` | AES 加解密由 Rust 实现 |
| 693 | `android/app/src/main/java/cn/toside/music/mobile/crypto/CryptoModule.java` | 194 | Rust 等价实现 | `src/plugins/user_api_crypto.rs`、`src/plugins/user_api_js.rs` | QuickJS 原生 crypto 桥 |
| 694 | `android/app/src/main/java/cn/toside/music/mobile/crypto/CryptoPackage.java` | 23 | Rust 等价实现 | `src/plugins/user_api_js.rs` | ReactPackage 注册面取消，直接暴露给 QuickJS |
| 695 | `android/app/src/main/java/cn/toside/music/mobile/crypto/RSA.java` | 113 | Rust 等价实现 | `src/plugins/user_api_crypto.rs` | RSA 加密由 Rust 实现 |
| 696 | `android/app/src/main/java/cn/toside/music/mobile/equalizer/EqualizerModule.java` | 159 | Rust/Java 等价 | `src/core/player/equalizer.rs`、`src/plugins/android_player.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/PlayerBridge.java` | 均衡器桥 |
| 697 | `android/app/src/main/java/cn/toside/music/mobile/equalizer/EqualizerPackage.java` | 24 | Rust/Java 等价 | `src/plugins/android_player.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/PlayerBridge.java` | ReactPackage 注册面取消 |
| 698 | `android/app/src/main/java/cn/toside/music/mobile/lyric/Lyric.java` | 311 | Rust/Java 等价 | `src/core/player/lyric_playline.rs`、`src/plugins/desktop_lyric.rs`、`ui/main.slint` | 歌词播放/同步 |
| 699 | `android/app/src/main/java/cn/toside/music/mobile/lyric/LyricEvent.java` | 22 | Rust/Java 等价 | `src/plugins/desktop_lyric.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java` | 歌词事件常量 |
| 700 | `android/app/src/main/java/cn/toside/music/mobile/lyric/LyricModule.java` | 224 | Rust/Java 等价 | `src/plugins/desktop_lyric.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java` | 桌面歌词桥 |
| 701 | `android/app/src/main/java/cn/toside/music/mobile/lyric/LyricPackage.java` | 22 | Rust/Java 等价 | `src/plugins/desktop_lyric.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java` | ReactPackage 注册面取消 |
| 702 | `android/app/src/main/java/cn/toside/music/mobile/lyric/LyricPlayer.java` | 369 | Rust/Java 等价 | `android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java`、`src/plugins/desktop_lyric.rs` | 桌面歌词窗口播放器 |
| 703 | `android/app/src/main/java/cn/toside/music/mobile/lyric/LyricSwitchView.java` | 202 | Rust/Java 等价 | `android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java`、`ui/main.slint` | 歌词开关由 Slint 设置项承载 |
| 704 | `android/app/src/main/java/cn/toside/music/mobile/lyric/LyricTextView.java` | 214 | Rust/Java 等价 | `android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java` | 桌面歌词文本视图 |
| 705 | `android/app/src/main/java/cn/toside/music/mobile/lyric/LyricView.java` | 611 | Rust/Java 等价 | `android/app/src/main/java/cn/toside/music/mobile/player/DesktopLyricBridge.java` | 桌面歌词浮动视图 |
| 706 | `android/app/src/main/java/cn/toside/music/mobile/lyric/Utils.java` | 32 | Rust/Java 等价 | `src/plugins/desktop_lyric.rs`、`src/core/player/lyric_playline.rs` | 歌词工具/颜色/位置 |
| 707 | `android/app/src/main/java/cn/toside/music/mobile/userApi/Console.java` | 43 | Rust 等价实现 | `src/plugins/user_api_js.rs`、`src/plugins/user_api_runtime.rs` | QuickJS console 输出 |
| 708 | `android/app/src/main/java/cn/toside/music/mobile/userApi/HandlerWhat.java` | 10 | Rust 等价实现 | `src/plugins/user_api_js.rs`、`src/plugins/user_api_runtime.rs` | 宿主消息类型 |
| 709 | `android/app/src/main/java/cn/toside/music/mobile/userApi/JavaScriptThread.java` | 81 | Rust 等价实现 | `src/plugins/user_api_js.rs`、`src/plugins/user_api_runtime.rs` | Rust 后台线程 + QuickJS 运行时 |
| 710 | `android/app/src/main/java/cn/toside/music/mobile/userApi/JsHandler.java` | 64 | Rust 等价实现 | `src/plugins/user_api_js.rs`、`src/core/http_request.rs` | JS 请求/超时消息处理 |
| 711 | `android/app/src/main/java/cn/toside/music/mobile/userApi/QuickJS.java` | 235 | Rust 等价实现 | `src/plugins/user_api_js.rs`、`src/plugins/user_api_runtime.rs` | rquickjs 宿主替代 Java QuickJS |
| 712 | `android/app/src/main/java/cn/toside/music/mobile/userApi/UserApiModule.java` | 89 | Rust 等价实现 | `src/core/user_api_service.rs`、`src/plugins/user_api_js.rs` | 用户源管理服务 |
| 713 | `android/app/src/main/java/cn/toside/music/mobile/userApi/UserApiPackage.java` | 21 | Rust 等价实现 | `src/plugins/user_api_js.rs` | ReactPackage 注册面取消 |
| 714 | `android/app/src/main/java/cn/toside/music/mobile/userApi/UtilsEvent.java` | 24 | Rust 等价实现 | `src/plugins/user_api_js.rs` | 用户源事件常量 |
| 715 | `android/app/src/main/java/cn/toside/music/mobile/utils/ApkInstallReceiver.java` | 49 | Rust/Java 等价 | `android/app/src/main/java/cn/toside/music/mobile/utils/ApkInstallReceiver.java` | 安装结果广播接收器（按非 RN 宿主适配） |
| 716 | `android/app/src/main/java/cn/toside/music/mobile/utils/AsyncTask.java` | 52 | Rust/Java 等价 | `src/app_worker.rs`、`src/plugins/permissions.rs` | 异步任务由 Rust worker 承载 |
| 717 | `android/app/src/main/java/cn/toside/music/mobile/utils/BatteryOptimizationUtil.java` | 63 | Rust/Java 等价 | `android/app/src/main/java/cn/toside/music/mobile/player/PermissionBridge.java`、`src/plugins/permissions.rs` | 电池优化白名单 |
| 718 | `android/app/src/main/java/cn/toside/music/mobile/utils/NotificationPermissionUtil.java` | 87 | Rust/Java 等价 | `android/app/src/main/java/cn/toside/music/mobile/player/PermissionBridge.java`、`src/plugins/permissions.rs`、`src/core/player/permission_prompt.rs` | 通知权限 |
| 719 | `android/app/src/main/java/cn/toside/music/mobile/utils/UtilsEvent.java` | 23 | Rust/Java 等价 | `src/plugins/permissions.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/PermissionBridge.java` | 设备工具事件常量 |
| 720 | `android/app/src/main/java/cn/toside/music/mobile/utils/UtilsModule.java` | 864 | Rust/Java 等价 | `src/plugins/permissions.rs`、`android/app/src/main/java/cn/toside/music/mobile/player/PermissionBridge.java` | 设备权限/安装/存储桥 |
| 721 | `android/app/src/main/java/cn/toside/music/mobile/utils/UtilsPackage.java` | 23 | Rust/Java 等价 | `android/app/src/main/java/cn/toside/music/mobile/player/PermissionBridge.java` | ReactPackage 注册面取消 |

## Java 文件去向（36 项）核对要点
- 保留 8 个 Java 薄层/平台文件：`MainActivity`、`ApkInstallReceiver`、`PlayerBridge`、`Media3PlaybackService`、`PermissionBridge`、`DesktopLyricBridge`、`AudioFocusPolicy`、`PendingSlots`；其余 Java 模块按上表去向迁入 Rust 或取消 ReactPackage 注册面。
- 原 `userApi/*`（QuickJS/Console/JavaScriptThread/JsHandler/UserApiModule 等）由 `src/plugins/user_api_js.rs`、`src/plugins/user_api_runtime.rs`、`src/core/user_api_service.rs` 的 Rust rquickjs 宿主等价承载，不再保留 Java QuickJS 进程。
- 原 `crypto/AES.java`、`crypto/RSA.java` 由 `src/plugins/user_api_crypto.rs` 等价实现；`lyric/*` 由 `DesktopLyricBridge.java` + `src/plugins/desktop_lyric.rs` + Slint 界面承载。
