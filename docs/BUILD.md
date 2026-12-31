# 构建说明（Phase 1 已打通）

## 本机环境（2026-12-27 验证）

| 组件 | 路径 / 版本 | 备注 |
|---|---|---|
| Rust | `~/.cargo/bin/rustc 1.101.0` | 已装 `aarch64-linux-android` target |
| cargo-ndk | `4.1.2` | 已安装；第八十四批起因会覆盖 NDK r30 bindgen 的 target 参数，Android 构建改由脚本显式环境变量直驱 cargo |
| Android SDK | `/home/user/android-sdk` | `platforms/android-35`，`build-tools/35.0.0`（另有 34.0.0），`ndk/30.0.16248370`（NDK r30，匹配 Skia 预编译库 libc++ 21 符号） |
| JDK 17 | `/home/user/jdk17`（Temurin 17.0.21.1） | 系统默认 java 仍是 11；构建脚本显式使用 JDK 17 |
| Gradle | 8.8（wrapper 缓存已有） | 与原版 AGP 8.6.1 对齐 |
| Slint | 1.19.1 | Android 后端特性 `backend-android-activity-06` |
| QuickJS | `rquickjs 0.15` + `bindgen` | Android target 无预置 bindings，构建期用 NDK 自带 `libclang.so` 生成 |

系统 apt 源当前不可用，因此未安装系统级 JDK 17；复用本机已有的 `/home/user/jdk17`。

## 构建命令

```bash
cd /home/user/Doubao/chats/38461586906884098/lx-music-mobile-rs
# 按用户要求：重写全部完成前不构建 APK（2026-12-28 起暂停构建包）
./scripts/build-android.sh          # 默认 release 正式包（自建本地 release 签名，正式上线前可替换）
./scripts/build-android.sh release  # 等价显式指定 release
./scripts/build-android.sh debug    # 仅本地开发调试，不再作为交付包
```

脚本会：

1. 导出 `ANDROID_HOME`、`ANDROID_NDK_HOME`、`ANDROID_PLATFORM=35`、`ANDROID_BUILD_TOOLS_VERSION=35.0.0`、`ANDROID_JAR`、`JAVA_HOME=/home/user/jdk17`、`LIBCLANG_PATH=$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/lib`（供 `rquickjs-sys` bindgen 使用）。
2. 显式设置 `CC/CXX/AR_aarch64_linux_android`、`CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER` 与 `BINDGEN_EXTRA_CLANG_ARGS_aarch64_linux_android`（`--target=aarch64-linux-android21 --sysroot=... -I.../usr/include/aarch64-linux-android -isystem .../lib/clang/21/include`），执行 `cargo build --release --lib --target aarch64-linux-android` 并复制到 `android/app/src/main/jniLibs/arm64-v8a/`。
3. 运行 `scripts/check-android-symbols.sh`，拦截未解析的 `std::__ndk1::*` 符号（旧包曾因 `__hash_memory` 在 Android `dlopen` 阶段闪退）。
4. `cd android && ./gradlew --console=plain assembleDebug|assembleRelease`。

产物（全部重写完成、恢复出包后）：`android/app/build/outputs/apk/release/app-release.apk`。历史最后一包为第三十一批 debug 验证包 `android/app/build/outputs/apk/debug/app-debug.apk`（21MB，sha256 `14df0aa2f57738af4a49f8f767808dbc80126b77dc53f26aef50f96fb80e9010`），第三十二批起按要求未构建任何 APK。本地已生成 `android/lxmusic-release.jks` 并配置 `signingConfigs.release`（第八十一批已对齐 B27：versionCode `399`、versionName `1.9.4-b27`），供最终正式包使用，正式对外发布前应替换为用户自有安全证书。

> 注意：Slint Android 后端 build.rs 需要显式 `ANDROID_JAR`/`ANDROID_PLATFORM` 才能稳定定位 SDK 平台（仅 `ANDROID_HOME` 时曾报 `No Android platforms found`），构建脚本已固化这几个变量。

## Android 薄壳说明

- `MainActivity` 继承 `android.app.NativeActivity`；AndroidManifest 通过 `android.app.lib_name=lx_music_mobile_rs` 指定原生库。
- 开发期 `applicationId = com.luanmuc.lxmusic.rs`，避免覆盖原正式版 `com.luanmuc.lxmusic`；最终包名待用户确认。
- 保持原版 `minSdk 21 / targetSdk 29 / compileSdk 35 / AGP 8.6.1 / Gradle 8.8`；Android NDK 工具链使用 r30 `30.0.16248370`（匹配 Skia 预编译库 libc++ 21）。
- 目前仅 `arm64-v8a`；后续按需要补其他 ABI。
- 已加入 Media3 1.8.0（`media3-exoplayer`/`media3-session`）薄执行层：`player/Media3PlaybackService.java`（ExoPlayer + MediaSessionService）与 `player/PlayerBridge.java`（JNI 原语桥）；Rust 侧 `plugins/android_player.rs` 通过 Activity ClassLoader 调用桥类，`plugins/media3_queue.rs` 构造队列 JSON。Manifest 已声明网络/前台服务/唤醒锁/通知权限与 `mediaPlayback` 服务。
- `ui/main.slint` 已从占位壳替换为 B24 Vertical 主界面可交互多视图（搜索/歌单/排行榜/收藏/下载/设置/音源健康/音源管理 + 抽屉 + 迷你播放栏 + 播放详情 + 歌单详情），`src/lib.rs` 通过 120ms 轮询后台 worker 与 Media3 状态并接线搜索/榜单/歌单/收藏/队列取链/歌词/下载/设置循环/音源切换/桌面歌词；仍未实现 238 屏全量逐页复刻。
- 第二十八批新增 Android 桥：`DesktopLyricBridge`（`TYPE_APPLICATION_OVERLAY` 悬浮窗歌词，无权限跳 `ACTION_MANAGE_OVERLAY_PERMISSION`）、`PermissionBridge`（第五十五批起移除启动期 `POST_NOTIFICATIONS` 动态申请，按原版改为首次播放通知权限提醒；跳悬浮窗/应用详情设置）、`PlayerBridge` 均衡器（`audioSessionId` 绑定、启用/频段 ±100mB 并 clamp）、`Media3PlaybackService.getAudioSessionId()`。Manifest 新增 `SYSTEM_ALERT_WINDOW`。内置音源通过 `include_str!("../assets/builtin_source.js")` 注入，不放入 APK assets 单独文件。
- 第二十九批扩展 `DesktopLyricBridge` 样式原语（字号/透明度/宽度/最大行数/对齐/颜色/锁定/单行/切换动画）与 `PermissionBridge.isNightMode/openUrl`，支持设置页主题解析与桌面歌词完整外观参数。
- 第三十批搜索页使用 Slint `FlexboxLayout` 渲染热搜/历史标签与歌单网格，`ScrollView.scrolled`/`Timer` 触发自动加载；JSON 状态和搜索设置由 Rust `AppController`/`DataStore` 持久化。
- 第三十一批歌单广场使用 Slint 横向 `ScrollView` 排序页签 + 80% 标签抽屉（`TagGroupRow` 分组 `FlexboxLayout`）+ 2 列歌单网格 + 来源菜单/OpenList 弹窗；后台 worker 持有持久 `SonglistCore`（标签/分页缓存），列表请求区分 `reset_info`（首次/切源切排序切标签清 `listInfo`）与加载更多（保留累计列表），结果以 `seq` 防旧响应覆盖。
- 第三十二批歌单详情页按 B24 `SonglistDetail/**` + `OnlineList` 转换：Header 三处 setInfo 字段优先级、ActionBar 收藏/播放全部/返回、分页歌曲列表与 error/loading/end Footer、滚动到底/首屏不足自动加载、重复收藏确认弹窗；`SonglistAll` 全量拉取处理播放全部回填 tempList、收藏新建（`${source}_${toMD5(listId)}`）与更新已收藏（overwrite + updateTime）；详情页卸载以 `songlist_detail_seq` 丢弃在途响应。

## 尚未完成

- 真机安装启动验证：当前环境未连接设备/无模拟器，APK 已通过 aapt2 校验（包名、入口 Activity、原生库、min/target SDK 均正确）。
- 内置音源脚本：原版仓库不内置 `assets/builtin_source.js`，由发布构建从 `luanmuc/backend-api` 拉取最新 `lx-source.js` 注入；新项目将在 Phase 2 建立同等的构建期注入流程并固定验收快照。
- 正式签名：本地已生成自建 `android/lxmusic-release.jks` 并配置 release signing（仅用于后续测试正式包，正式发布前可替换用户自有证书）；ABI 拆分/通用包、R8/体积优化在后续阶段处理。
- 出包策略：按用户要求重写全部完成前不再构建 APK，完成后只构建正式包（release），不再交付 debug 包。
- 第三十三批排行榜页按 B24 `Leaderboard/**` 转换：38px HeaderBar、82%/最大200px 榜单抽屉与长按播放/收藏菜单、持久 `LeaderboardCore` 分页/缓存/全量、整列表/单曲播放、`board__` 收藏与同步更新（`syncSourceList` 分支）、`leaderboardSetting` 持久化；重复收藏确认弹窗提升 Root 级并改用 zh-cn「不要啊/是的」；本轮未构建 APK。

## 第三十四批排行榜交互与真源验证

- 按 B24 补齐排行榜横屏/两列、下拉刷新、行更多菜单、多选（单选/区间/全选|反选/下载选中/取消）、QualitySelect 下载、单曲/批量添加列表（新建列表）、系统分享/剪贴板；`PermissionBridge.java` 新增 `copyToClipboard` 与 `shareText(shareTitle, title, text)`，Rust 侧 `plugins/permissions.rs` 对应 `copy_text` / `share_text` JNI。
- 真实网络真源测试：`tests/leaderboard_live.rs` 与 `tests/source_regression_live.rs` 默认 `#[ignore]`，需联网手动运行：
  `cargo test --test leaderboard_live -- --ignored --nocapture`
  `LX_EXTRA_CA_BUNDLE=/etc/ssl/certs/ca-certificates.crt cargo test --test source_regression_live -- --ignored --nocapture`
  （或直接运行对应测试二进制）。`leaderboard_live` 对 `kw/kg/tx/wy/mg` 逐一校验 `LeaderboardCore::get_boards_list` 与 `get_list_detail(id,1)` 返回非空歌曲；`source_regression_live` 校验 kw 搜索/歌单、wy 榜单、内置聚合源以用户音源方式导入后的 musicUrl/pic/lyric/health、以及自定义 `lx-source.js` 的 musicUrl/lyric/pic/health 动作契约（真实网络偶发源失败时走多候选/重试，交付校验失败会按原版报 `SONG_MISMATCH`）。
- 云主机注意：当前执行环境出网证书由网关替换，reqwest 默认 webpki 内置根证书会 TLS 连接失败（`无法连接到服务器`），因此测试内 `SdkHttp` 额外加载系统 CA（`SSL_CERT_FILE` 或 `/etc/ssl/certs/ca-certificates.crt`），请求准备/解析仍复用生产 `prepare_request` 与 `LeaderboardCore`；真机使用公共 CA 不受此影响。2026-12-28 实测 5 源均返回榜单目录与 30 条/页歌曲（kw 43 榜 / kg 51 / tx 25 / wy 42 / mg 10）。
- 第四十批新增 `core/local_media_tags.rs`：纯 Rust 读写 mp3(ID3v2.2/2.3/2.4，写回保持 v2.3/v2.4 版本与 APIC/USLT)、flac(Vorbis Comment + PICTURE 块，保留 STREAMINFO/音频帧)、ogg/opus(Ogg 页重打包与 CRC 重算，头页按包头分页)、wav(RIFF LIST INFO + 内嵌 ID3 块)；`MetadataEditModal` 在线匹配封面/歌词复用 `FsLocalMediaProvider` 与 `get_pic_url`/`get_lyric_info`（真实网络调用只在 worker 线程，测试不联网）。
- 第三十九批新增 Android 存储权限桥（`PermissionBridge.java` 的 `checkStoragePermissions`/`getSdkInt`/`openAllFilesPermissionSettings`/`requestLegacyStoragePermission`/`getExternalStorageRoots`、`AndroidManifest.xml` 存储权限声明、Rust `permissions.rs` JNI 封装）仅随 Android 目标编译，本环境 `cargo check --lib`（host）与单测不会编译 Java/JNI 分支，需后续正式 Android 构建与真机验收时验证。
- 按用户要求重写完成前未构建任何 APK；`cargo test --lib` 602 passed / 0 failed，`cargo check --lib` 0 warning（2026-12-29 第五十八批后）。

## 基线更新至 v1.9.4-b27（2026-12-28）

- 原版 `mobile-app` 基线由 `v1.9.4-b24`（`971560c5`）更新到 `v1.9.4-b27`（`7035d65c`）；`docs/SOURCE_MAP.md` 重新生成（685 src 文件、36 Java 文件）。
- B27 适配：移除试听列表 `default`（`LEGACY_DEFAULT_LIST_ID` 仅兼容清理）、`allList=[loveList,...userList]`、`tempList.name=播放列表`、列表覆盖忽略 `defaultList`、启动清理 `@list__default`、旧选择与恢复播放忽略 default、单曲/搜索结果走临时列表、移除行内加号、B27 文案同步、版本展示与 `android versionName` 改 `1.9.4-b27`。
- 验证：`cargo check --lib` 0 warning，`cargo test --lib` 566 passed / 0 failed；未构建 APK。


## 第五十五批（首次播放权限提醒 + 桌面歌词悬浮窗授权）

- 新增 `src/core/player/permission_prompt.rs`（通知/电池优化隐藏键 `@notification_tip_enable` / `@ignoring_battery_optimization_tip_enable`、三按钮文案、`should_show_prompt`、`mark/reset_prompt_hidden`、悬浮窗确认框文案）。
- `AppController` 首次播放门禁与桌面歌词开启门禁：首次播放先通知提醒（暂存播放请求等待处理或从系统设置返回 1 秒后复查）再非阻塞弹电池优化提醒；桌面歌词无悬浮窗权限不落库、弹两按钮确认框，确认只打开系统设置页，取消保持关闭并 toast `disagree_tip`。
- `lib.rs` 新增 `dispatch_play` 包装全部播放入口、三按钮权限弹窗回调、系统设置返回 1 秒复查；`ui/main.slint` 新增权限提醒 Root 弹窗；`PermissionBridge.java` 新增通知/电池优化检查与系统设置跳转 JNI（含 `REQUEST_IGNORE_BATTERY_OPTIMIZATIONS`），移除启动期 `POST_NOTIFICATIONS` 动态申请（对齐原版首次播放提醒入口）。
- 验证：`cargo check --lib` 0 warning；`cargo test --lib` **590 passed / 0 failed**；Android 未编译/真机未验证；未构建 APK、未推送。


## 第五十六批（下载取消立即中断 + 迟到结果隔离 + 本地扫描渐进帧）

- 下载：`WorkerJob::Download` / `WorkerResult::Download{Progress}` 携带 `attempt_id` + 取消令牌；`AppController` 新增加/取消/匹配/结束尝试代次方法，暂停/删除/暂停全部/恢复前置取消，进度与结果只接受活动代次；`download_to_file` 连接与分块等待用 50ms 轮询令牌的 `tokio::select!`，取消 50–100ms 内返回 `CANCELLED`、保留 `.part`、不改名；`Cargo.toml` tokio 增 `macros` feature。
- 本地扫描：worker 新增 `LocalScanFiles` / `LocalScanBatch`（每 10 个文件一批）；控制器新增 `apply_local_scan_placeholders` / `apply_local_scan_partial` / `apply_local_scan_finish`；`lib.rs` 接三阶段提示（临时添加 toast、渐进替换、最终 i18n 成功/失败/空/导入失败）。
- 验证：`cargo check --lib` 0 warning；`cargo test --lib` **593 passed / 0 failed**（新增下载取消 2 项、扫描帧 1 项）；未构建 APK、未推送。


## 第五十七批（音源在线更新完整链路）

- 对照 B27 `src/screens/Home/Views/Setting/settings/Basic/Source.tsx` / `core/init/userApi/builtinSource.ts` / `utils/sha256.ts`：新增 `src/core/source_update.rs`（4 镜像脚本与 manifest URL、15s/9,000,000 UTF-16 码元/50,000 下限/8s 重载常量、`parse_source_manifest`、httpFetch JSON 非字符串判定、候选版本择优、同版本 manifest 完整性 fail-open/fail-closed 判定）。
- `app_worker`：新增独立线程异步任务 `CheckSourceUpdate`（4 镜像并发 reqwest 15s，状态码/非字符串 JSON/大小/版本校验后按最高版本择优）、`VerifySourceUpdate`（4 manifest 并发解析失败跳过）、`WaitSourceReload`（等待 `ApiInitPromiseWaiter` 8s，不阻塞后台任务队列），结果 `SourceUpdateChecked` / `SourceUpdateVerified` / `SourceReloadDone`。
- `AppController`：实现「更新音源」状态机：`begin_source_update_check`（写 `common.sourceUpdateLastCheckAt` + checking 防重入）、`reconcile_pending_builtin_source`（promote-active / block-import / clear-stale）、`on_source_update_check_result`（内置源目标解析与版本基线、本地/远端比较与失败文案降级）、`on_source_update_verify_result`（确认弹窗标题/消息）、`cancel_source_update_confirm`、`confirm_source_update`（同名歧义拒绝、非启用目标覆盖落键、启用目标覆盖并切源等待 8s、全新安装新增+写 pending+切源）、`on_source_reload_result`（成功落 4 个内置源键/清 pending/仅按旧 id 删除旧内置源；超时或失败保留 pending/旧源并区分文案）、`source_update_panel_text`。`switch_source_with_waiter` 抽出供更新复用。
- `lib.rs` / `ui/main.slint`：音源管理 tab 增加当前版本/上次检查状态行与「更新音源 / 更新中...」按钮；新增新版本确认弹窗（标题、当前/最新版本消息、取消/确认更新）及 `source-update-check/confirm/cancel` 回调；`push_sources` 推送状态并接 worker 三结果。
- 测试：`core/source_update.rs` 3 项 + 控制器 3 项（检查/最新/更旧/HTTP 失败/完整性校验失败与通过/非启用目标覆盖/取消/全新安装与 pending 提升/启用重载超时与成功/block-import/孤儿清理）；`cargo check --lib` 0 warning；`cargo test --lib` **599 passed / 0 failed**；Android 未编译/真机未验证；未构建 APK、未推送。


## 第五十八批（侧边栏/播放页入口 + 定时关闭 TimeoutExit 完整主链路）

- `src/app_controller.rs`：接入 `TimeoutExitController`/`VolumeFadeController` 平台适配器、弹窗状态与操作（open/close/input/confirm/cancel/start/stop/tick/exit）、`player.timeoutExit` 写回、`exit_app_now`/`back_to_home`、抽屉统计（`drawer_stats_texts`，今日时长使用 `dayTime`）；`dispatch_play`/`on_play_pause` 复位 `isPlayedStop`。
- `src/lib.rs`：`sync_timeout_exit_ui` 同步抽屉统计与定时/弹窗属性；新增 `timeout-exit-*`、`drawer-back-home`、`drawer-exit` 回调；主循环 120ms 调用 `timeout_exit_tick`；Media3 `playbackState==4` 在 `isPlayedStop` 时仅 `player__end` 不自动切歌。
- `ui/main.slint`：竖屏 DrawerNav 统计 Header/定时菜单/可选返回桌面·退出应用，宽屏 Aside 可选两项，播放详情竖屏/横屏定时入口，Root 级 `TimeoutExitEditModal`。
- Android 薄层：`PermissionBridge.moveTaskToBack`、`PlayerBridge.release`/`play()` ENDED 重播、Rust `permissions.rs`/`android_player.rs` JNI 封装。
- 测试：新增 3 项控制器单测（输入解析/上限/写设置/取消、播完等待与复位、抽屉统计）；`cargo check --lib` 0 warning；`cargo test --lib` **602 passed / 0 failed**；Android 未编译/真机未验证；未构建 APK、未推送。
- 未完成项已全部归入 `docs/PARITY_MATRIX.md`「未完成项清单（第五十八批只读审计补录）」TODO-01..12。


## 第五十九批（2026-12-29，歌单封面 + 播放进度保存/启动恢复 + 歌词罗马音 + 进度条拖动开关）

- 对照 B27 `src/components/Songlist/*`、`SonglistDetail/Header.tsx`、`core/init/player/playProgress.ts`、`core/init/player/playInfo.ts`、`core/player/player.ts`（`handleRestorePlay`）、`plugins/lyric.ts`、`components/player/PlayerBar/components/BarProgress.tsx`：
  - **TODO-01 歌单封面**：`app_worker` 新增 `WorkerJob::FetchSonglistCovers` / `WorkerResult::SonglistCovers`，在独立线程按完整 `img` URL 下载到 `downloads/songlist_pic_cache/<fnv64>.pic`（失败不返回条目，回传 requested 释放请求标记）；`AppController` 新增 `songlist_covers`/`songlist_covers_requesting`、`songlist_detail_img()`、`on_songlist_covers()`；`lib.rs` 新增 `load_cover_image`/`make_songlist_rows`/`request_songlist_covers`/`songlist_item_urls`，搜索歌单结果、歌单广场网格、歌单详情 Header 三处占位改为显示封面（无封面/未加载仍保留「歌单」占位），封面返回后刷新模型与 Header；`ui/main.slint` `SongRow` 增 `cover: image`，新增 `songlist-detail-cover` 属性与三处 `Image`（`image-fit: cover`）。
  - **TODO-06 播放进度保存 + 启动恢复**：`AppController` 新增 `pending_restore_progress`、`pending_play_autoplay`、`pending_play_start_position_ms`、`play_progress_now_ms/max_ms`、`last_progress_save_at_ms`；`prepare_play` 写全 `{time,maxTime,listId,index}` 且临时列表 `temp` 不写、普通切歌重置 time/maxTime=0；新增 `restore_playback_at_startup()`（读取 `getPlayInfo`，跳过 `default`/空/`temp` 与越界 index，取列表歌曲恢复队列，`isSavePlayTime=false` 时 time=0，`startupAutoPlay` 决定 `pending_play_autoplay`，恢复进度换算毫秒存入 `pending_play_start_position_ms`）与 `save_play_progress(now_ms)`；`lib.rs` 主循环每 tick 写入 Media3 位置/时长，播放中非临时队列且设置开启时按 2s 节流落盘（秒）；`WorkerResult::Play` 成功按 `pending_play_autoplay`/`pending_play_start_position_ms` 调 `set_queue(..., startMs, autoplay)`，非自动播放时 UI 停在不播放态；`run_ui` 在同意协议且授权后调用启动恢复（对应原版 `playInfo.ts`，不经过首次播放权限门禁）。
  - **TODO-06 歌词罗马音**：`LyricLine` 增 `roma`，`parse_lrc(lrc, tlrc, rlrc)` 解析 `rlyric` 并按时间容差匹配；`apply_lyric_info` 透传 `rlyric`；`lyric_at` 按原版 `extendedLyrics` 顺序在翻译后追加罗马音（受 `player.isShowLyricRoma` 控制）。
  - **TODO-08 `common.allowProgressBarSeek`**：`ui/main.slint` 新增 `allow-progress-bar-seek`（默认 false），播放详情横/竖屏进度条仅开关开启时挂 `TouchArea`；`lib.rs` 在 `apply_theme` 与 `push_player_settings` 同步该设置。
  - 测试：新增 `startup_restore_and_progress_save_follow_b27_rules`（覆盖恢复队列/index/进度、2s 落盘、`isSavePlayTime=false` 归零、`startupAutoPlay`、`default`/越界跳过、歌词翻译+罗马音顺序）；扩展 `parses_lrc_and_matches_translation` 校验 `roma`；共 **603 passed / 0 failed**。
- 验证：`cargo check --lib` 0 warning；`cargo test --lib` **603 passed / 0 failed**；Android 未编译/真机未验证；未构建 APK、未推送、未建云端仓库。文档同步：README/BUILD/PARITY_MATRIX/PROGRESS。
- 未完成：TODO-01 真机封面加载/缓存验证；TODO-06 剩余 `fadeOnTrackChange` 接主链路、`cacheSize`、`isShowNotificationImage`、`isAutoCleanPlayedList`、`isS2t` 核对；TODO-08 剩余完整滚动歌词/竖屏封面歌词分页/屏幕常亮；TODO-02..05、07、09、10、12 及真机验收。


## 第六十批（2026-12-29，本地多格式元数据 + 屏幕常亮）

- 对照原版依赖 `react-native-local-media-metadata`（jaudiotagger，`AudioFileIO`/`Metadata.java`）实际支持范围核对 TODO-02：
  - **新增 `src/core/local_media_extended.rs`**：纯 Rust 实现 MP4 系列（m4a/mp4/m4b/m4p）读取（`moov/mvhd` 时长、`udta/meta/ilst` 的 `©nam/©ART/©alb/©lyr/covr`，支持 `----` freeform data 与 UTF-16BE）与写入（重建 `moov/udta/meta/ilst`，自动补 `hdlr(mdir)`，按新旧 `moov` 长度差修正 `stco/co64` 分块偏移；文本/封面/歌词增删）；WMA(ASF) 读取文件属性时长（play_duration − preroll）、Content Description（Title/Author）与 Extended Content Description（`WM/AlbumTitle`/`WM/Artist`/`WM/Lyrics`/`WM/Picture`）；AIFF/AIFC 读取 `COMM` 80-bit 采样率时长 + `NAME/AUTH` 文本块，提供时长解析 `read_aiff_info`。
  - `local_media.rs`：`read_metadata` 新增 `m4a/mp4/m4b/m4p/wma`（`read_extended`）与 `aif/aiff/aifc`（`read_aiff_info` + `local_media_tags::read_audio_tags`）；aac/ape/amr 仍返回 None（已核对原版 jaudiotagger `SupportedFileFormat` 没有 aac/ape/amr reader，原版 `readMetadata` reject 后同样计入失败列表，不是缺口）。
  - `local_media_tags.rs`：`read_audio_tags` 覆盖 m4a/mp4/m4b/m4p/wma/aif/aiff/aifc；`write_metadata_tags`/`write_pic_tag`/`write_lyric_tag` 新增 MP4 系列（扩展模块）与 AIFF/AIFC（`ID3 ` chunk 重写、保留 SSND 音频并更新 FORM 大小）；WMA 写入暂未实现；DSF/DFF/RA/RM（原版 jaudiotagger 也支持）仍在 TODO。
  - 测试新增 5 项：MP4 读取时长 + 文本/封面/歌词写入读取 + stco 偏移修正 + 清空标签；WMA 时长/内容/扩展标签读取；M4A 标签分发读写；`read_metadata` m4a 分发与文件名回退；AIFF 时长/标签写入与 SSND 音频保留。`cargo test --lib` **608 passed / 0 failed**。
- 屏幕常亮（TODO-08/10 部分，对照 B27 `PlayDetail/Vertical/index.tsx`、`Horizontal/index.tsx`、`utils/nativeModules/utils.ts`）：
  - Android `PermissionBridge` 新增 `setKeepScreenOn(boolean)`、`onActivityPause()` 与 `foreground/keepScreenOnRequested` 状态：仅在前台且播放详情打开时对 Window 加 `FLAG_KEEP_SCREEN_ON`，暂停/退后台清除；`MainActivity.onPause` 调用 `onActivityPause()`。
  - Rust `plugins::permissions::set_keep_screen_on(bool)`（Android JNI + 桌面空实现）；`lib.rs` 的 `open-player-detail`/`hide-player-detail` 回调分别开关常亮。
- 验证：`cargo check --lib` 0 warning；`cargo test --lib` **608 passed / 0 failed**；Android 新 Java 桥未编译/真机未验证；未构建 APK、未推送、未建云端仓库。文档同步：README/BUILD/PARITY_MATRIX/PROGRESS。
- 未完成：TODO-02 剩余 WMA 写入、DSF/DFF/RA/RM 读取；TODO-08 剩余完整滚动歌词/竖屏封面歌词分页；TODO-03..07、09..12 及真机验收。

## 第六十一批验证记录（2026-12-29）

- `cargo check --lib`：0 warning。
- `cargo test --lib`：**612 passed / 0 failed**（新增切歌淡出/淡入状态机、恢复淡入、通知栏封面过滤相关测试）。
- 未构建 APK、未推送、未建云端仓库。


## 第六十二批验证记录（2026-12-29）

- `cargo check --lib`：0 warning。
- `cargo test --lib`：**614 passed / 0 failed**（新增 DSF/DFF 时长与 ID3 读写、下载启动恢复 autoStart/.part 进度相关测试）。
- Android Java 新桥（输入法可见性监听）未编译/真机未验证；未构建 APK、未推送、未建云端仓库。


## 第六十三批验证记录（2026-12-30）

- `cargo check --lib`：0 warning。
- `cargo test --lib`：**619 passed / 0 failed**（新增 `lxmusic://` 深链解析/校验 4 项、深链临时列表与收藏 1 项）。
- Android Java 新代码（ACTION_VIEW 收集、content:// 复制解析、onNewIntent/onBackPressed、Manifest intent-filter）未编译/真机未验证；未构建 APK、未推送、未建云端仓库。


## 第六十四批验证记录（2026-12-30）

- `cargo check --lib`：0 warning。
- `cargo test --lib`：**624 passed / 0 failed**（新增 WMA 写入 2 项、RA/RM 读取 1 项、缓存大小解析 1 项、随机已播放列表/自动清理 1 项）。
- Android Java 新代码（`PlayerBridge.init(Context, long)` 暴露 cacheSize、`Media3PlaybackService` 的 `SimpleCache`/`CacheDataSource.Factory`、`onDestroy` 释放）未编译/真机未验证；未构建 APK、未推送、未建云端仓库。


## 第六十五批验证记录（2026-12-30）

- `cargo check --lib`：0 warning。
- `cargo test --lib`：**627 passed / 0 failed**（新增主题背景色/rgba 解析 1 项、动态背景模糊缓存 1 项、主题图片内嵌匹配 1 项）。
- 主题背景图从只读基线以字节原样导出到 `assets/theme/`（5 张，总计约 3.0MB），通过 `include_bytes!` 打包；`image 0.25.10` 直接依赖仅启用 jpeg/png。
- 未构建 APK、未推送、未建云端仓库；主题/动态背景/字体描边视觉待真机验收。


## 第六十六批验证记录（2026-12-30）

- `cargo check --lib`：0 warning。
- `cargo test --lib`：**632 passed / 0 failed**（新增 `core/player/lyric_playline.rs` 5 项：40% 视口目标行、拖动暂停/停止拖动 3 秒恢复、进度设置关闭仍暂停、点击进度线隐藏并返回时间、`formatPlayTime2` 截断规则）。
- 改动：`ui/main.slint` 的 `LyricList` 改 Flickable+VerticalLayout（上下 space、42% 当前行滚动、PlayLine 虚线/时间/播放按钮与 300ms 过渡）、`IconButton` 与导航/播放/菜单/列表/返回/定时图标迁移到编译期嵌入的 `assets/fonts/icomoon.ttf`（同步导出 `selection.json`）；`src/lib.rs` 接入歌词行布局/用户滚动/进度线点击回调与 120ms 主循环状态机；`AppController` 新增 `lyric_generation`。
- 未构建 APK、未推送、未建云端仓库；字体图标、歌词拖动/PlayLine 视觉与手势待真机验收。

## 第六十七批验证记录（2026-12-30）

- 范围：TODO-04 多语言驱动界面（第一轮）。
- 改动：Slint 全局 `L10n`（167 个属性，280 处引用）由 `src/ui_i18n.rs` 按当前 `common.langId` 从 B27 三语 JSON 推送；`setting_defs` 设置行动态本地化，设置分类/详情标题、统计/版本/缓存动态文案接入原版键；语言切换即时刷新 L10n 与设置页。
- `cargo check --lib`：0 warning。
- `cargo test --lib`：**635 passed / 0 failed**（新增 `ui_i18n` 键完整性、语言反向查找、设置行随语言切换 3 项）。
- 未构建 APK、未推送、未创建云端仓库；待真机检查英文/繁体界面文字溢出与布局。

## 第六十八批验证记录（2026-12-30）

- 范围：TODO-04 多语言驱动第二轮、授权/协议文案对齐 B27、TODO-11 核实完成。
- 改动：新增 16 个原版 i18n 键推送；健康/下载/播放模式/导航静态文案改用原版键；下载队列活动数动态文案接入 `dl_section_active`；播放模式标签改用 `play_list_*`/`play_single_loop` 键；授权状态摘要与弹窗文案对齐 B27 `LicenseModal.tsx`，协议弹窗对齐 `PactModal.tsx`；TODO-11 核对为第五十八批已完成并标 DONE。
- `cargo check --lib`：0 warning。
- `cargo test --lib`：**635 passed / 0 failed**（i18n 全键三语完整性测试覆盖新增 16 键；授权摘要既有测试更新为 B27 文案）。
- Slint 剩余中文唯一字面量 50 个（多为 B27 自身硬编码的授权/协议/健康配置/自建下载提示等）；未构建 APK、未推送、未创建云端仓库；英文/繁体长文案布局待真机。

## 第六十九批验证记录（2026-12-30）

- 范围：TODO-05 播放链路（通知栏/蓝牙歌词与元数据、焦点策略、音频卸载、用户音量）。
- 改动：新增 `src/core/player/notification_metadata.rs`（6 项单测：默认开关、歌词标题/歌名-歌手、关闭恢复歌名、Unknow 回落、蓝牙全歌词条件、音质/子源标签）；`Media3Track`/`build_queue_json` 增加 `lyric`/`quality`/`subSource`；`AppController` 记录 `current_lrc_raw`/`current_low_bitrate`/`current_source_fragment`/`last_remote_lyric`，设置页切换与主循环歌词行联动刷新；`android_player.rs` 新增 5 个 JNI 入口；Android 新增原版 `player/focus/AudioFocusPolicy.java`、`PendingSlots.java` 并重写 `Media3PlaybackService` 焦点/噪声/卸载接线，`PlayerBridge` 扩展元数据/焦点/音量接口。
- `cargo check --lib`：0 warning。
- `cargo test --lib`：**641 passed / 0 failed**（较上批 +6）。
- Android Java 仅做 `javac` 词法/类型编译校验（PlayerBridge/Media3PlaybackService/focus 均通过，未构建 APK）；未推送、未创建云端仓库，真机焦点/蓝牙歌词/卸载待验收。

## 第七十批验证记录（2026-12-30）

- 范围：TODO-05 通知栏按钮/图标/渠道、桌面歌词与播放模式通知联动、蓝牙歌词开启即时刷新。
- 改动：从原 fork `ac3a8e9` 导出 `drawable-{mdpi,hdpi,xhdpi,xxhdpi,xxxhdpi}/{play,pause,next,previous,stop,lyric,lyric_inactive,notify_mode_order,notify_mode_loop,notify_mode_single,notify_mode_random,forward,rewind}.png` 与 `drawable-nodpi/default_artwork.png`；新增 `src/core/player/notification_actions.rs`（事件解析 + 桌面歌词切换决策，2 项单测）；`android_player.rs` 新增 `set_notification_repeat_mode`/`set_lyric_button_active`/`consume_pending_actions`；`AppController` 在启动/切换播放模式/切换桌面歌词开关时同步通知栏状态，并修复 `player.isShowBluetoothLyric` 开启时按当前 `lastLyric` 立即刷新标题；`Media3PlaybackService` 增加 `LxNotificationProvider`（5 键动作+原图标）、`MusicService` 通知渠道、4 个自定义会话命令与事件入队；`PlayerBridge` 增加通知模式/歌词按钮命令、待处理动作队列与默认封面 URI。
- `cargo check --lib`：0 warning。
- `cargo test --lib`：**644 passed / 0 failed**（较上批 +3：通知动作解析、桌面歌词切换决策、蓝牙歌词开启刷新回归）。
- Android Java 类型校验：`javac` 编译 `PlayerBridge.java`、`Media3PlaybackService.java`、`focus/*.java` + 资源 `R.java` 通过（exit 0，仅 deprecation note；未构建 APK）。
- 剩余：`set_queue` 双轨队列、下一首预加载、compact 布局/按钮文案本地化仍待后续；真机通知按钮/蓝牙歌词/焦点/卸载未验收；未推送、未创建云端仓库。

## 第七十一批验证记录（2026-12-30）

- 范围：TODO-05 B27 `buildTracks` 双轨队列（URL 轨 + default 静音占位轨）、原生队列镜像与占位轨自动下一首。
- 改动：从原版基线导出 `src/resources/medias/Silence02s.mp3` 到 `assets/resources/medias/Silence02s.mp3` 与 `android/app/src/main/assets/resources/medias/Silence02s.mp3`（2194 bytes，SHA-256 `1e61678eed5294174633ecb58bd57555c0c2bdf078056dff1cbcd0d86970fc8e`）；`src/plugins/media3_queue.rs` 新增 `DEFAULT_SILENCE_URL`、`math_random_token()`、`Media3Track::{from_build_track, music_id, user_agent}`；`src/lib.rs` Play 成功分支改走 `plugin_track::build_tracks` 双轨并按原 `handlePlayMusic` 执行 add → getQueue 定位 → skip → seek/pause/play → 旧轨裁剪 → 镜像同步，主循环检测 `currentMediaId` 进入 default 轨即 pause + `playNext(true)`；`src/app_controller.rs` 新增 `native_queue_mirror`/`sync_native_queue_mirror`，`apply_repeat_mode` 保持 Media3 repeat=0/shuffle=false（对齐 B27 由 Rust 调度）；`src/plugins/android_player.rs` 新增 `add_tracks`/`remove_tracks`/`get_queue_json`/`is_cached` JNI 与桌面空桩；`PlayerBridge.java` 新增 `buildMediaItem`/`parseMediaItems`/`addTracks`/`removeTracks`/`getQueue`/`isCached` 与快照 `currentMediaId`；`Media3PlaybackService.java` 暴露 static `sharedCache` + `isCached(url)`。
- `cargo check --lib`：0 warning。
- `cargo test --lib`：**647 passed / 0 failed**（较上批 +3：双轨队列保留 default 占位、随机 token 形态、原生队列镜像非法输入保留旧值）。
- Android Java 类型校验：`javac` 编译 `PlayerBridge.java`、`Media3PlaybackService.java`、`focus/*.java` + 资源 `R.java` 通过（exit 0，仅 deprecation note；未构建 APK）。
- 剩余：下一首预加载（`PreloadNextController` 接线）、通知按钮文案本地化/compact 布局真机核对、真机双轨切歌/焦点/蓝牙歌词/缓存命中验收；未推送、未创建云端仓库。

## 第七十二批验证记录（2026-12-30）

- 范围：TODO-05 `preloadNextMusic.ts` 全链路接线（主循环进度触发 → 下一首计算/随机预选缓存 → 独立后台线程取链/缓存/HEAD 校验/刷新 → 结果收尾）及随机预选缓存被 `next_or_prev` 消费。
- 改动：
  - `src/core/player/init_events.rs`：新增 `PreloadBegin` 与异步接口 `begin_preload`/`set_pending_info`/`complete_preload`/`reset` 辅助（`has_info`/`info_is_temp_play`/`set_pre_progress`/`on_toggle_method_config_updated`），原有同步 `start_preload` 测试保持。
  - `src/app_controller.rs`：新增 `preload_next`、`random_next_music_info`；新增 `peek_next_play_music_info`（临时列表 → 当前曲 → 已播放历史清理/前进 → `filter_list`（不喜欢/下线源/已播放，清空已播放回退）→ 模式分支；random 写入随机预选缓存）、`on_play_progress_changed`、`complete_preload_next`；`prepare_play_inner` 切歌重置预加载与随机缓存，restore 分支写入 `setProgress` 基准；`play_current` 清随机缓存；`next_or_prev`（delta>0）在历史之后消费 `random_next_music_info`；`update_setting_value("player.togglePlayMethod")` 触发原版 configUpdated 预加载重置规则。
  - `src/app_worker.rs`：新增 `WorkerJob::PreloadNext`/`WorkerResult::PreloadNext`；独立线程 `run_preload_next` 执行 `getMusicUrl({recordPlay:false})`（本地/下载项走 `index::get_music_url`，在线项 `online.get_music_url(..., allow_toggle_source=true, record_play=false, context=None→preload)`），日志记录 `preload next music url`、`preload url: …`，随后 `is_cached` 与 `check_url`（HEAD 仅 200），未缓存且不可用时 `isRefresh:true` 再取并记录 `preload url refresh: …`。
  - `src/lib.rs`：主循环在 `!loading_url && current_music.is_some()` 时以 `position/1000`、`duration/1000` 调用 `on_play_progress_changed` 并派发 `WorkerJob::PreloadNext`；收到 `WorkerResult::PreloadNext` 调用 `complete_preload_next(seq)`（过期代次忽略）。
- `cargo check --lib`：0 warning。
- `cargo test --lib`：**650 passed / 0 failed**（较上批 +3：异步状态机 `preload_async_begin_fill_complete_and_config_rules`、主链路随机预选/进度窗口/缓存消费、configUpdated 重置/过期 seq/临时条目不重置）。
- 未改 Java，Android 侧沿用第七十一批 `javac` 校验结果；未构建 APK、未推送、未创建云端仓库。
- 剩余：通知按钮文案本地化/compact 布局真机核对；真机双轨自动切歌/预加载缓存命中/焦点/蓝牙歌词/卸载验收；TODO-04/07/09/10/12、G-01..G-06。

## 第七十三批验证记录（2026-12-30）

- 范围：TODO-10 Android 平台缺口（原 fork `MusicManager`/`ExoPlayback`/`Track`/`MusicService` 逐项对照），仅改 Android Java/Manifest，无 Rust 业务改动。
- 改动：
  - `android/app/src/main/java/cn/toside/music/mobile/player/Media3PlaybackService.java`：
    - 唤醒/Wi-Fi 锁：`onCreate` 创建非引用计数 `PARTIAL_WAKE_LOCK`（`track-player-wake-lock`）与 `WIFI_MODE_FULL` WiFiLock（`track-player-wifi-lock`）；新增 `Player.Listener`（`onPlaybackStateChanged`/`onPlayWhenReadyChanged`/`onPlaybackSuppressionReasonChanged`）复刻 fork `ExoPlayback.handlePlaybackStateChange` 状态映射（BUFFERING+未播放=CONNECTING），进入播放态时补申请焦点/注册 noisy 接收器并持有两锁（WiFiLock 仅非本地 URI 持有），进入暂停释放两锁，进入停止注销 noisy、释放锁并 `resetFocus`/`abandonAudioFocus`；`onDestroy` 释放。
    - 加载/数据源：ExoPlayer 显式 `setWakeMode(C.WAKE_MODE_NONE)`；`DefaultLoadControl` 对齐 B27 `setupPlayer({maxBuffer:1000})`（min 50s、max 1000s、play 1s、rebuffer 2s、back 0）；替换 `DefaultMediaSourceFactory` 为 `LxMediaSourceFactory`：按 `Utils.isLocal` 分类，本地/asset 走 `DefaultDataSource`，远程用轨道 `lx.userAgent`（缺省 `Util.getUserAgent(ctx, "react-native-track-player")`）构建 `DefaultHttpDataSource`（8s 超时、允许跨协议重定向），仅远程包 `CacheDataSource`（`FLAG_IGNORE_CACHE_ON_ERROR`）；`ProgressiveMediaSource` 启用 `setConstantBitrateSeekingEnabled(true)`。
    - 任务移除：`onTaskRemoved` 不再因未播放 `stopSelf`，也不调用 `MediaSessionService` 默认的 `pauseAllPlayersAndStopSelf`，对齐 B27 `updateOptions` 未启用 `stopWithApp`（默认 false）。
  - `android/app/src/main/java/cn/toside/music/mobile/player/PlayerBridge.java`：新增 `MediaController.Listener.onDisconnected` 断连清理，1s 后自动重建控制器；期间待发命令保留在 `pending` 并在连接成功后补发；释放/失败路径避免重连泄漏；均衡器随断开释放重建。
  - `android/app/src/main/AndroidManifest.xml`：补 `ACCESS_WIFI_STATE`（B27 清单权限一致）。
- 网络切换/音频输出切换核对：B27 `package.json`/`src/`/fork 均无 NetInfo、ConnectivityManager、AudioDeviceCallback 等显式监听；网络恢复依赖 ExoPlayer/HTTP 数据源默认重试与缓存容错，音频输出切换由系统路由与 Media3 AudioSink 自动跟随，耳机拔出/蓝牙断开继续走原 `ACTION_AUDIO_BECOMING_NOISY` + `AudioFocusPolicy` 外设判定，不新增原版不存在的行为。
- 验证：`grep` 确认原版与 fork 无对应显式监听；`/home/user/jdk17/bin/javac -source 17 -target 17` 连同 `AudioFocusPolicy.java`/`PendingSlots.java`/`PlayerBridge.java`/`Media3PlaybackService.java` 编译通过（exit 0，仅 deprecation note）；`cargo check --lib` 0 warning；`cargo test --lib` **650 passed / 0 failed**（本轮 Java-only，无 Rust 用例变化）。
- 未构建 APK、未运行 Gradle、未推送、未创建云端仓库；真机未验收。
- 剩余：TODO-05 通知按钮文案/compact 布局与真机验收；TODO-04/07/09/10（全量 Gradle 编译与真机验收）/12、G-01..G-06。


## 第七十四批验证记录（2026-12-30）

- 范围：TODO-04 自建 UI/动态状态文案三语化、TODO-05 通知 compact 布局核实、TODO-12 启动图标/Manifest 资源补齐、Android Java 全量编译修复。
- 改动：
  - `ui/main.slint` + `src/ui_i18n.rs`：新增 28 个 `L10n.c_*` 属性并替换下拉刷新、下载当前歌曲、设置分类、刷新诊断、健康指标、音源停用/启用/刷新/导入提示、更新提示开关、播放模式、文件选择器、空态/重试等硬编码中文；`CUSTOM_I18N` 共 30 条（`key, zh_cn, zh_tw, en_us`）+ `custom_text(locale,key)` + 28 个 setter，语言切换同步刷新；新增 `custom_i18n_entries_complete_and_unique` 单测。
  - `src/lib.rs`：`apply_playback_started` 的“正在加载歌词…”与主循环“音质/音源”“♪ 正在播放/已暂停”“播放失败”改用三语键/`custom_text`。
  - `src/app_controller.rs`：列表更新成功/失败、收藏成功、操作失败、缓存设置/清理、存储权限、仅 WiFi 暂停、下载暂停/完成、清空已完成、日志清理、本地音乐、目录创建/读取失败等状态文案改用 B27 三语键（`i18n_text`/`i18n_text_with`）；保留动态播放/下载状态、授权/协议中文（按 B27 原样与用户“不机翻法律文本”要求）。
  - `Media3PlaybackService.java`：`LxNotificationProvider.addNotificationActions` 调用 super 后按 B27 `setShowActionsInCompactView(1,2)` 将 compact 裁为 `[Play/Pause, Next]`；核实 B27 `MetadataManager` 的通知按钮 displayName 本身硬编码英文 Previous/Play/Pause/Next 与中文 `词`/`播放模式`，无多语言键缺口。
  - `PermissionBridge.java`：修正 zxing `IntentIntegrator`/`IntentResult` 全限定名为 `com.google.zxing.integration.android.*`（`com.journeyapps.barcodescanner` 仅含 ScanContract 等）。
  - 资源/Manifest：从只读基线 B27 `7035d65c` 复制 26 个资源（各密度 `ic_launcher`/`ic_launcher_round`、`mipmap-anydpi-v26` 自适应图标、`ic_launcher_foreground`、10 个 `launch_screen`、`rounded_corner`、`ic_launcher_background`、`network_security_config`）；`AndroidManifest.xml` 补 `icon`/`roundIcon`/`networkSecurityConfig`/`requestLegacyExternalStorage`；未复制 B27 的 `strings/styles/file_paths`（沿用本仓定制版本；第八十一批已将 `strings.xml` 的 `app_name` 对齐 B27 并保留通知渠道名，`styles.xml`/`file_paths.xml` 按无 AppCompat/非 RN FileProvider 边界适配，详见末节）。
- 验证：`cd android && JAVA_HOME=/home/user/jdk17 PATH=/home/user/jdk17/bin:$PATH ./gradlew :app:compileReleaseJavaWithJavac --offline` → `BUILD SUCCESSFUL`；`cargo check --lib` 0 warning；`cargo test --lib` **651 passed / 0 failed**（+1 `custom_i18n_entries_complete_and_unique`）；未构建 APK、未真机验收、未推送、未创建云端仓库。
- 剩余：TODO-04 `src/lib.rs`/`app_controller.rs` 其余用户可见中文（下载任务状态、更新/权限/分享/在线源等）与英文/繁体长文案真机布局；TODO-05 真机双轨切歌/预加载/焦点/蓝牙歌词/卸载/compact 展示验收；TODO-07/09 旧运行时模块合并/清理与键盘监听真机验收；TODO-10 真机验收；TODO-12 设置 theme 分组/逐页视觉截图；G-01..G-06。


## 第七十五批验证记录（2026-12-30）

- 范围：TODO-04 剩余用户可见状态/提示三语收口（lib.rs / app_controller.rs / 健康页 / 下载 / 更新 / 权限 / 列表页脚与标签）。
- 改动：
  - `src/ui_i18n.rs`：`CUSTOM_I18N` 30 → **84** 条（+54 条，全部含 zh_cn/zh_tw/en_us，单测逐条校验），新增 `c_bg_task_unavailable`、`c_unknown_*`、下载队列汇总/动作/失败详情、播放状态（加载链接/正在播放/失败/首末曲/暂无歌词）、更新安装提示、列表/分享/收藏、权限与目录选择、健康探测/切换失败等；`custom_i18n_entries_complete_and_unique` 断言 84 条无重复且三语非空。
  - `src/lib.rs`：全部 `status_text`/`set_status_text` 赋值已无硬编码中文；收藏/播放失败、下载入队/完成/队列汇总、批量下载计数、分享/复制、列表添加/移动/冲突、更新检查/下载/安装、权限弹窗与按钮、文件选择器回退、目录读取错误、导入解析/冲突/成功失败、导出、日志清理、下载任务打开/分享/暂停/继续/重试/删除、健康单源/全局探测确认等改为 B27 三语键或 `CUSTOM_I18N` 模板（`tr_with` 辅助占位符替换）；搜索来源 `source_real_*`/`source_alias_*`、歌单排序 `songlist_*`、标签默认/热门、四类列表 Footer（`list_loading`/`list_end`/`list_error`）与列表弹窗标题改用 B27 原版三语键；健康页 `zh_text_lib` 静态中文 helper 移除，全部改用 `app.i18n_text`。
  - `src/app_controller.rs`：新增 `i18n_format`、`health_config_error_text_i18n`、`custom_text`；健康模块（`health_platform_label`/`health_source_label`/`localize_health_finding_zh`/`append_health_finding_lines` 改为 `&self`，行状态/横幅/诊断/配置错误）全部按当前界面语言输出，替换原 `zh_text`/`zh_format` 固定 zh_cn helper；播放状态（获取播放链接/首末曲/正在播放/播放失败/暂无歌词）、下载任务状态（等待中/获取歌曲信息/下载中/已完成/下载失败/等待重试 `{num}/{max}`）、文件不存在/已删除、下载目录重置/更新、日志弹窗、自定义源导入成功/失败/体积过大、音源切换/导入/删除/取消收藏/收藏/移除、健康摘要相关提示、授权激活/退出等改用三语；`about_license` 文案、`LicenseModal` 授权状态与 PactModal 法律全文按 B27 原样保留中文（符合不机翻法律文本约束）。
  - 校验：`cargo check --lib` 0 warning；`cargo test --lib` **651 passed / 0 failed**（测试总数不变，`custom_i18n_entries_complete_and_unique` 断言 84 条）；未构建 APK、未真机验收、未推送、未创建云端仓库。
- 剩余：TODO-04 真机英文/繁体长文案布局检查与 `app_controller.rs` 少量自定义健康摘要/授权吊销/错误详情提示（非状态栏 toast）；TODO-05/10/12 真机验收与 theme 分组/逐页视觉；TODO-07/09 旧运行时模块合并/清理与键盘监听真机验收；G-01..G-06、最终 release。

## 第七十六–七十七批（2026-12-30）

- 基线保持 B27 只读 commit `7035d65cbf0c1ff6fa56dedd73b1439a8bacbc46`；未读取原版工作树、未触碰只读仓。
- TODO-04 收口：`src/ui_i18n.rs` 的 `CUSTOM_I18N` 84→178 条（+94），健康摘要/诊断报告/快照/配置校验/授权吊销/路径与源错误状态全部三语；`src/app_controller.rs` 新增 `custom_format`；静态中文配置错误 helper 仅测试编译；B27 `LicenseModal` 状态与 Pact 法律全文继续保留中文。
- TODO-07/09 收口：移除零调用旧原型模块（`core/init/startup.rs`、`core/init/data_init.rs`、`utils/boot_log.rs`、`core/player/runtime.rs`、`init_runtime.rs`、`init_events2.rs`、`lyric_flow.rs`、`metadata_flow.rs`、`url_flow.rs`、`player_entry.rs`、`play_meta.rs`、`queue.rs`、`play_status.rs`、`played_list.rs`、`temp_play_list.rs`、`play_info.rs`、`play_index.rs`、`progress.rs`、`player_plugin.rs`、`playlist_plugin.rs`、`player_restore.rs`、`meta_update.rs`、`player_event.rs`）；`core/download_manager.rs` 裁剪为仅保留 `restore_download_list` 启动恢复与 4 项单测；活跃下载/播放链路为 `AppController` + `app_worker` + `lib.rs`。
- G-02：新增 `scripts/check_parity.sh`（Rust 测试清单覆盖下载/播放/授权/权限/音源/健康/i18n/列表 + 文档约束 + 全量 `cargo test --lib`）。
- 验证命令：
  - `export PATH="$HOME/.cargo/bin:$PATH"`
  - `cargo check --lib` → 0 warning
  - `CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_TEST_INCREMENTAL=false CARGO_PROFILE_TEST_CODEGEN_UNITS=256 cargo test --lib -q` → **530 passed / 0 failed**（清理前 651，移除旧原型 121 项重复测试）
  - `./scripts/check_parity.sh` → 通过（530 tests）
  - `cd android && JAVA_HOME=/home/user/jdk17 PATH=/home/user/jdk17/bin:$PATH ./gradlew :app:compileReleaseJavaWithJavac --offline` → 此前第七十四批 `BUILD SUCCESSFUL`，本两批未改 Java
- 仍未构建 APK、未推送、未创建云端仓库；剩余 G-03 真源回归、G-04 真机验收、G-05 性能稳定性、G-06 最终单正式 release 包审查。

## 第八十批（2026-12-30）G-03 真源回归通过

- 范围：G-03 真源回归（内置聚合源 + 用户 `lx-source.js` 搜索/榜单/歌单/取链/歌词/封面/健康），仅测试与测试用根证书注入，不改生产逻辑。
- `src/core/http_client.rs`：`send_request` 支持可选环境变量 `LX_EXTRA_CA_BUNDLE`（读取 PEM bundle 并 `add_root_certificate`，读/解析失败保持默认行为；未设置时行为与之前完全一致，Android 生产不设置）。
- `tests/source_regression_live.rs`（`#[ignore = "requires real network"]`）：
  - kw 搜索（`search_platform` 5 条，首条 `Headlights/周深`）、wy 榜单（`wy__19723756` 30 条，首条 `慢性病 (Live)`），wy 榜单为新格式 `meta.songId`，按生产链路 `to_old_music_info` 转旧格式调歌词；
  - kw 歌单：`get_tags` 8 热词/8 分类组、热门 `2189-10000` 第 1 页 35 条 / total 10523；
  - 内置源 `builtin_source_script()` 以 `startup_user_apis` 导入（5 平台 tx/mg/kw/wy/kg 就绪、版本 10.15.0），实测 kw 128k 取链（真实交付校验曾拦截一次 `SONG_MISMATCH`（自带标签 Track 4 与《Headlights》不符），换候选后成功；另实测 `kuwoOfficial` 子源 `kw-lv.kuwo.cn` 渠道成功）、kw 封面（`img4.kuwo.cn`）、wy 歌词（1437 字）、kw health（含 suyinKuwo/kuwoOfficial/nianxinMcp/yunmgeKw 等 20+ 源与 `_coverageGaps/_platformRisk/_platformSummary/_fallbackPlatform/_memory`）；
  - 自定义用户 `lx-source.js`（含头部元信息、`lx.send('inited', sources.kw actions musicUrl/lyric/pic/health)`、`lx.on('request')`）：通过 `DataStore::add_user_api` + `UserApiStore::set_list` + `UserApiController::set_api_source`（等待 init waiter）实测 4 动作返回符合契约。
- 验证命令：
  - `LX_EXTRA_CA_BUNDLE=/etc/ssl/certs/ca-certificates.crt CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_TEST_INCREMENTAL=false CARGO_PROFILE_TEST_CODEGEN_UNITS=256 cargo test --test source_regression_live -- --ignored --nocapture` → **1 passed / 0 failed**（约 4.1s）
  - `cargo check --lib` → 0 warning
  - `CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_TEST_INCREMENTAL=false CARGO_PROFILE_TEST_CODEGEN_UNITS=256 cargo test --lib -q` → **530 passed / 0 failed**
  - `./scripts/check_parity.sh` → 通过（530 tests）
- 未构建 APK、未推送、未创建云端仓库；剩余 G-04 真机验收、G-05 性能稳定性、G-06 最终正式 release 包审查。

## 第八十一批（2026-12-30）静态矩阵 TODO 收口（A-02/A-03/A-05/A-06/B-01）

- 基线读取合规：重写 `scripts/gen_source_map.py`，仅用 `git ls-tree` 与 `git -C <baseline> show <commit>:<path>` 读取 B27 只读基线，不扫描、不读取原版工作树；对每个非移除目标路径做重写仓存在性校验，对原样复用项做 SHA-256 校验。
- 源码映射（A-02/A-03）：重生 `docs/SOURCE_MAP.md`，685 个原版 `src/` 文件 + 36 个原版 Java 文件共 721 行，逐文件给出策略（Rust 等价实现 / Slint 合并实现 / 原样复用 / 定制版移除 / B27 未启用 / 基线文档留档）、实际目标路径与说明；Java 36 文件逐项映射到保留的 8 个 Java 薄层文件或对应 Rust 模块（QuickJS→rquickjs 宿主、AES/RSA→`plugins/user_api_crypto.rs` 等）。
- 资源（A-05）：从基线 `git show` 补入 `defaultUser.jpg` 与 8 张 `notification*.png` 至 `assets/resources/images/`；`src/resources` 12 文件、主题 5 图哈希与 B27 一致；Android assets 的 `fonts/icomoon.ttf`、`script/user-api-preload.js` 字节一致，另镜像 `Silence02s.mp3` 供 Media3 asset URL；simplify-chinese 文档/许可证与 `rn_edit_text_material.xml` 原样留档至 `docs/baseline/`。未链接的 `rn_edit_text_material.xml` 为 React Native/AppCompat 专用背景，已登记为无 AppCompat Slint APK 的非功能项。
- 版本与名称（A-06）：`android/app/src/main/res/values/strings.xml` 的 `app_name` 对齐 B27 `落雪音乐`；`ui/main.slint` 窗口标题同步；`android/app/build.gradle` 对齐 `versionCode 399`、`versionName 1.9.4-b27`；开发期 `applicationId com.luanmuc.lxmusic.rs` 单列，最终发布包名以用户发布决策为准。
- 导航（B-01）：新增 `src/lib.rs::navigation_smoke_tests`，断言 Home/PlayDetail/SonglistDetail/Version/Pact/License 6 个保留可见面与 Comment/SyncMode 2 个定制移除项不泄漏，并覆盖 player/songlist/musicSearch/file 深链入口。
- 验证：`cargo check --lib` 0 warning；`CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_TEST_INCREMENTAL=false CARGO_PROFILE_TEST_CODEGEN_UNITS=256 cargo test --lib -q` → **531 passed / 0 failed**；`./scripts/check_parity.sh` 通过；`cd android && JAVA_HOME=/home/user/jdk17 PATH=/home/user/jdk17/bin:$PATH ./gradlew :app:compileReleaseJavaWithJavac --offline` → `BUILD SUCCESSFUL`；未构建 APK、未推送、未创建云端仓库。


## 第八十二批（2026-12-30/31）Android JNI 编译修复与 release 构建内存阻塞

- 修复 Android-only JNI 代码（`src/plugins/android_player.rs` 3 处 `get_string` 类型推断、`src/plugins/permissions.rs` 8 处 `Option/Result` 混用并新增 `call_optional_string`）；`cargo ndk -t arm64-v8a check --lib`（JDK17 + NDK 环境）通过 0 error。
- 正式 `./scripts/build-android.sh release --offline` 在最终 `lx-music-mobile-rs` cdylib rustc 编译阶段峰值 RSS 3.3–3.4 GiB；4 GiB 无 swap 构建机可用内存耗尽，构建进程被终止以保护环境，release APK 未生成。已验证 thin LTO、关闭 LTO + codegen-units=256、App 单包 opt-level=1 均无法压进 4 GiB 安全预算。
- 待解决：使用 ≥8 GiB 内存构建机（或拆分 Slint 生成代码）后重新构建唯一正式 release APK；未推送、未创建云端仓库，未交付 debug 包。


## 第八十三批（2026-12-31）云端仓库与正式 release 构建

- 云端仓库：`luanmuc/lx-music-mobile-rs`（main）；工作流 `.github/workflows/build-release.yml`（`workflow_dispatch` / `v*` tag 触发）：Ubuntu 16GiB runner + JDK17 + Android SDK 35/build-tools 35.0.0/NDK 26.1.10909125 + Rust aarch64-linux-android + cargo-ndk，运行 `bash scripts/build-android.sh release`，上传 workflow artifact 并创建/更新 GitHub Release。
- 修复：移除已失效的 `android-actions/setup-android@v3`（上游 `sdkmanager tools` 包不存在），改为直接调用 runner 已有 cmdline-tools；`android/app/build.gradle` 添加 `lint { disable 'ExpiredTargetSdkVersion' }` 以保留 B27 `targetSdk 29` 并避免 lintVitalRelease 阻断。
- 构建结果（run https://github.com/luanmuc/lx-music-mobile-rs/actions/runs/52808064888，success，6m36s）：Release `v1.9.4-b27-rs.1`，asset `lx-music-mobile-rs-1.9.4-b27-arm64-release.apk` 19,323,361 bytes，sha256 `bb03ada7db6c84cf092c0e57a9f5584efee7a522bba03cef4a4ef43ed464baae`。
- 下载后校验：`apksigner verify` 通过（v1/v2，签名证书 `CN=lxmusic`）；`aapt dump badging` 确认 package `com.luanmuc.lxmusic.rs`、versionCode `399`、versionName `1.9.4-b27`、minSdk 21、targetSdk 29、compileSdk 35；Rust 产物仅 arm64-v8a。
- 直链：https://github.com/luanmuc/lx-music-mobile-rs/releases/download/v1.9.4-b27-rs.1/lx-music-mobile-rs-1.9.4-b27-arm64-release.apk ；校验文件：https://github.com/luanmuc/lx-music-mobile-rs/releases/download/v1.9.4-b27-rs.1/SHA256SUMS.txt
- 状态：release APK 已生成并完成包信息/签名审查（G-06 DONE）；G-04 真机验收、G-05 性能稳定性待用户设备验证。自建测试签名，正式对外发布前替换用户自有证书。


## 第八十四批（2026-12-31）启动闪退根因、工具链修复与启动诊断

- 根因证据：旧 `v1.9.4-b27-rs.1` 的 `liblx_music_mobile_rs.so` 动态符号表存在未解析符号 `_ZNSt6__ndk113__hash_memoryEPKvm`（`UND`）且动态段含 `BIND_NOW`；该符号由 Skia 0.157.0 预编译静态库（Clang 21/libc++ 21 构建）引用，旧 NDK r26 `libc++_static.a` 不提供，Android `dlopen` 加载原生库即失败，`NativeActivity` 启动闪退；桌面构建宿主 libc++ 提供该符号，因此此前未暴露。
- 工具链：NDK 升级到 r30 `30.0.16248370`（`libc++_static.a` / `libc++_shared.so` 均含该符号）；`scripts/build-android.sh` 改为显式环境变量直驱 `cargo build --target aarch64-linux-android`（规避 `cargo-ndk 4.1.2` 覆盖 `BINDGEN_EXTRA_CLANG_ARGS_*` 导致 NDK r30 头文件报 `Unversioned target triples are not supported!`）；新增 `scripts/check-android-symbols.sh` 并在构建中执行，若再次出现未解析 `std::__ndk1::*` 符号直接失败。
- 启动诊断：新增 `src/core/startup_diag.rs`（Android `__android_log_write` logcat 桥、`files/logs/startup.log` 启动节点、Rust panic 记录 `rust-panic.log`）；`MainActivity.onCreate` 在 `super.onCreate` 前安装 Java 未捕获异常处理器写 `files/logs/java-crash.log`；`PermissionBridge.init` 的窗口 View 监听改为 `MAIN.post` 到 Android 主线程；`android_main` / `run_ui` 关键节点写追踪。
- 架构文档：新增 `docs/ARCHITECTURE.md`，明确原版 RN/TS 直译遗留的中心控制器/闭包刷新/线程模型问题，给出域规则、应用服务、UI 适配、平台端口、启动诊断五层目标架构与渐进迁移顺序（阶段 0 本批完成）。
- 验证：`cargo check --lib` 0 warning；`CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_TEST_INCREMENTAL=false CARGO_PROFILE_TEST_CODEGEN_UNITS=256 cargo test --lib -q` → **532 passed / 0 failed**；Android `cargo check --target aarch64-linux-android --lib`（NDK r30 + 正确 bindgen target）通过；`scripts/check-android-symbols.sh` 对旧包 `.so` 实测能报错拦截 `__hash_memory`。
- 云端重建：run https://github.com/luanmuc/lx-music-mobile-rs/actions/runs/52817161015 成功，Release `v1.9.4-b27-rs.2`，asset `lx-music-mobile-rs-1.9.4-b27-arm64-release.apk` 19,281,422 bytes，sha256 `9acbba8a854a9adbb268acb3719eaf22030cf07a793688c8be62b0d1009ab617`；解包 `liblx_music_mobile_rs.so` 经 `llvm-readelf --dyn-syms` 与 `scripts/check-android-symbols.sh` 校验无未解析 libc++ 符号；`apksigner verify` v1/v2 通过；`aapt dump badging`：package `com.luanmuc.lxmusic.rs`、versionCode 399、versionName 1.9.4-b27、minSdk 21/targetSdk 29、compileSdk 35、arm64-v8a。
- 直链：https://github.com/luanmuc/lx-music-mobile-rs/releases/download/v1.9.4-b27-rs.2/lx-music-mobile-rs-1.9.4-b27-arm64-release.apk ；校验文件：https://github.com/luanmuc/lx-music-mobile-rs/releases/download/v1.9.4-b27-rs.2/SHA256SUMS.txt
- 诊断落盘位置（若真机仍有异常）：应用内部 `files/logs/startup.log`、`rust-panic.log`、`java-crash.log`，同时 Rust 日志进入 logcat tag `lx-music-rs`，Java 未捕获异常 tag `LXMusicCrash`。

## 第八十五批（2026-12-31）修复 Android 中文乱码/方块（内置 CJK 字体）

- 真机现象：rs.2 正常启动但所有中文显示为方块，英文/数字与 icomoon 图标正常。
- 根因：Slint Android 后端未发现系统 CJK 字体，`ui/main.slint` 只嵌入了 `assets/fonts/icomoon.ttf` 图标字体，默认 sans-serif 不含中文字形；桌面端因宿主机系统字体回退正常，未暴露。
- 修复：
  - `assets/fonts/NotoSansCJKsc-Regular.otf`：从系统 Noto Sans CJK Regular TTC 提取的 SC 字面（16,437,340 bytes），SIL OFL 1.1，许可证随仓 `assets/fonts/LICENSE-NotoSansCJK.txt`。
  - `Cargo.toml`：Slint（三处 target/feature 配置）启用 `unstable-fontique-012`。
  - `src/ui_fonts.rs`：`BUNDLED_CJK_FONT = include_bytes!(...)`，`ensure_bundled_ui_fonts()` 通过 `slint::fontique_012::shared_collection()` 注册字体，将 `SansSerif`/`SystemUi`/`UiSansSerif` 通用字族设为该字体，并为 `Hani`/`Hira`/`Kana`/`Hang`/`Bopo` 脚本追加回退；`run_ui()` 在 `MainWindow::new()` 之前调用，覆盖桌面与 Android。
  - `build.rs` 增加字体文件 `rerun-if-changed`；新增单测校验字体数据可被 fontique 解析且包含 `Noto Sans CJK SC` 字族。
- 验证：`cargo check --lib` 0 warning；`CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_TEST_INCREMENTAL=false CARGO_PROFILE_TEST_CODEGEN_UNITS=256 cargo test --lib -q` → **533 passed / 0 failed**；Android `cargo check --target aarch64-linux-android --lib`（NDK r30 环境）通过。
- 云端构建：run https://github.com/luanmuc/lx-music-mobile-rs/actions/runs/52856546735 成功，Release `v1.9.4-b27-rs.3`，APK 32,878,165 bytes，sha256 `21b885f408c399ee162aa5ee8615ae049427f1a608f7a3a6425e01a9dfdc1cfa`；解包 `.so` 44,785,272 bytes，`strings -el` 确认含 `Noto Sans CJK SC` 字体名称数据；`scripts/check-android-symbols.sh` 通过、无 `_ZNSt6__ndk1*` 未解析符号；`apksigner verify` v1/v2 通过；`aapt dump badging`：package `com.luanmuc.lxmusic.rs`、versionCode 399、versionName 1.9.4-b27、minSdk 21/targetSdk 29、compileSdk 35、arm64-v8a。
- 直链：https://github.com/luanmuc/lx-music-mobile-rs/releases/download/v1.9.4-b27-rs.3/lx-music-mobile-rs-1.9.4-b27-arm64-release.apk ；校验文件：https://github.com/luanmuc/lx-music-mobile-rs/releases/download/v1.9.4-b27-rs.3/SHA256SUMS.txt

## 第八十六批（2026-12-31）按 B27 重修 ModalContent / LicenseModal / VersionModal 与主题语义 token

- 触发：rs.3 真机截图显示授权/更新内容在搜索页上叠成白底，无遮罩/卡片边界、长文不换行且布局与 B27 不符。核对 B27 源码发现根因：① Slint 8 位 hex 颜色格式是 `#RRGGBBAA`，旧 `ui/main.slint` 全部按 Android `#AARRGGBB` 书写，所有 8 位色实际 alpha=0，遮罩/边框/高亮全透明；② 旧 LicenseModal 为全屏白板、旧 VersionModal 为固定高圆角10卡片并把全部版本信息拼成一段文本；③ `ThemePalette` 多个语义 token 为近似手填值。
- 改动：
  - `ui/main.slint`：全部 8 位颜色改为正确 alpha 位置（无 `#……00` 残留）；`ThemeColors` 新增并默认对齐 green 主题的 `primary-light-100-alpha-100`、`primary-alpha-900/800/600/100`、`button-background`、`button-font`、`border-background`、`primary-font-active`，默认 `background/surface-alt/border/primary-soft/danger` 修正为 B27 green 实际值。
  - `src/core/theme.rs` + `src/lib.rs::apply_theme`：16 主题按 B27 `themes.ts` 与 `buildActiveThemeColors` 精确生成并推送全部语义 token（content/main background、各 alpha、button、border、primary-font-active）。
  - `src/navigation/components/ModalContent + LicenseModal` 对应重写：遮罩 `#3232324d`、居中卡片宽 90% 高 78% 圆角4、20px 主色浅色 header、状态卡（圆点/状态/授权 ID 提示）、设备码+复制 chip、扫码按钮、多行 TextInput、错误/相机设置/成功横幅、双药丸按钮（busy 禁态）、页脚吊销清单时间与清除授权；控制器新增 `license_modal_state()`，拆分 `license_error/license_message`，新增 `license-copy-device` 回调、格式校验、扫码 busy 状态，清除授权提示改为原版文案。
  - `src/navigation/components/ModalContent + VersionModal` 对应重写：`VersionModalView` 改为 `latest/current/desc/history: Vec<VersionHistoryItem>` 结构化字段，独立标签 + 13px lineHeight18 可换行说明与历史版本列表、主色 tip、等宽圆角4 忽略/关闭/确认按钮（disabled 0.3、后台下载/安装/重试状态不变）。
- 验证：`cargo check --lib` 0 warning；`CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_TEST_INCREMENTAL=false CARGO_PROFILE_TEST_CODEGEN_UNITS=256 cargo test --lib -q` → **533 passed / 0 failed**（`version_modal_view_states_and_history_filter` 改为断言结构化字段）。
- 状态：本地提交；未构建 APK、未推送/未建云端仓库；其余弹窗与页面仍待逐页按 B27 核对，真机视觉待 G-04 复验。


## 第八十七批（2026-12-31）按 B27 重修 Home 共享框架 + Slint 组件化 / Rust UI 投影分层

- 触发：rs.3 真机截图被用户指出“完全两个 APP”；并追问是否按源码直译导致 Rust 架构不合适。
- 根因与架构结论：行为仍以 B27 唯一蓝本，但实现不能把 React 组件树压平成 7.8k 行 Slint 单文件：旧版底部 5-tab 导航/平铺播放条均为原版不存在，Header/Drawer/PlayerBar 未走 `scaleSizeW/H`。目标 UI 架构改为“theme.slint + 每原版组件一个 `ui/components/*.slint` + main.slint 只装配”，展示格式化逻辑放 `src/ui_model/*`；AppController 仍作聚合门面，不在 UI 纠偏期大爆炸拆分。
- 改动：删除竖屏底部 5-tab 与旧平铺播放条，按 B27 重写 `HomePlayerBar`（悬浮圆角卡片/64% 胶囊三键/进度条/PlayQualityTag/标题/状态行）、Header（42+statusBar、无底边框、menu e920）、Search HeaderBar/BlankView/chips（scaleSize 缩放）、DrawerNav（统计 Header + 原版菜单 + TimeoutExit/back_home/nav_exit）、横屏 Aside（68 宽仅图标）；`ThemePalette` 40 个语义 token；Slint `base-scale` 由 Android `PermissionBridge.getUiMetrics()` 的 widthPx/heightPx/density/statusBarPx 按 `min(w/375,h/667,3.1)/density` 计算；抽取 `ui/theme.slint` 与 5 个组件文件；新增 `src/ui_model/player_bar.rs` 两个纯投影函数与 2 项单测。
- 验证：`cargo check --lib` 0 warning；`CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_TEST_INCREMENTAL=false CARGO_PROFILE_TEST_CODEGEN_UNITS=256 cargo test --lib -q` → **535 passed / 0 failed**；Android `cargo check --target aarch64-linux-android --lib`（NDK r30 环境）通过。
- 云端构建：run https://github.com/luanmuc/lx-music-mobile-rs/actions/runs/52879723087 成功，Release `v1.9.4-b27-rs.4`，APK 32,955,359 bytes，sha256 `88c329c807288f07484c8fb422114daa4096be0812d617176990bfe81d5450f4`；本地下载 sha256 一致，apksigner v1/v2 通过，aapt 包信息 package `com.luanmuc.lxmusic.rs`、versionCode 399、versionName 1.9.4-b27、minSdk 21/targetSdk 29、compileSdk 35；workflow 首次 run `52878980873` 在 `:app:packageRelease` 失败、第二次加 `--stacktrace` 重跑成功。直链：https://github.com/luanmuc/lx-music-mobile-rs/releases/download/v1.9.4-b27-rs.4/lx-music-mobile-rs-1.9.4-b27-arm64-release.apk ；校验文件：https://github.com/luanmuc/lx-music-mobile-rs/releases/download/v1.9.4-b27-rs.4/SHA256SUMS.txt。
- 未完成：搜索结果/歌单/排行榜/收藏/下载/设置/播放详情等页面仍为旧近似实现，继续逐页按 B27 组件树重写。


## 第八十八批（2026-12-31）搜索页按 B27 组件树重写

- ThemePalette 重生成 47 字段（补 c-450/c-250/c-350/c-badge-primary/secondary/tertiary/c-primary-background-hover，恢复内建 bg-image）；ThemeColors 增加 sw/sh 纯函数。
- 新组件：`ui/types.slint`、`ui/components/empty_pic.slint`、`ui/components/online_song_row.slint`、`ui/components/songlist_grid.slint`；重写搜索页 OnlineList 行/footer、歌单动态列网格、SourceSelector Menu、SearchTipList、SearchTypeTab 1.4px 下划线、HistoryChip 高度与 500ms 长按、历史清空按钮尺寸。
- Rust：`make_songlist_rows` 修复 idx 全部为 0 与 source_label 为空。
- 验证：`cargo check --lib` 0 warning；`CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_TEST_INCREMENTAL=false CARGO_PROFILE_TEST_CODEGEN_UNITS=256 cargo test --lib -q` → 535 passed / 0 failed；Android `cargo check --target aarch64-linux-android --lib` 通过。

- 云端构建：run https://github.com/luanmuc/lx-music-mobile-rs/actions/runs/52891668935 成功，Release `v1.9.4-b27-rs.5`，APK 32,975,843 bytes，sha256 `637bc80e67e75f4a177c8582a3e38917ea421f2d7bbdba0729093e0da01a2cb2`；本地下载 sha256 一致，apksigner 通过，aapt package `com.luanmuc.lxmusic.rs`、versionCode 399、versionName 1.9.4-b27。直链：https://github.com/luanmuc/lx-music-mobile-rs/releases/download/v1.9.4-b27-rs.5/lx-music-mobile-rs-1.9.4-b27-arm64-release.apk ；校验文件：https://github.com/luanmuc/lx-music-mobile-rs/releases/download/v1.9.4-b27-rs.5/SHA256SUMS.txt。
