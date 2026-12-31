# Rust 重写架构说明与演进路线

本文回答两个问题：**这次启动闪退是不是“原版架构直接翻译成 Rust”造成的**，以及 **Rust 版应该采用什么架构、哪些地方需要调整**。结论先行：

1. 本次启动即闪退的直接原因不是业务架构，而是 **Android 原生库工具链/符号不匹配**：Skia 预编译静态库由 libc++ 21 构建，引用了 `std::__ndk1::__hash_memory`；旧 NDK r26 的 `libc++_static.a` 不包含该符号，而最终 `.so` 带 `BIND_NOW`，Android `dlopen` 时解析失败，`NativeActivity` 在加载原生库阶段直接崩溃。桌面端因宿主 libc++ 提供该符号而正常运行，掩盖了问题。
2. 但“逐文件把 TypeScript/React Native 逻辑搬进 Rust”确实留下了架构债：核心域逻辑拆分合理，**UI 适配层和状态编排层过度集中**，把原版 JS 单线程事件模型直接映射成巨型 `AppController` + 巨型 `lib.rs` 闭包 + `Rc<RefCell<_>>`，继续堆功能会越来越难维护。需要按下面的分层逐步收口，但不能推翻已验证的 B27 等价逻辑。

## 1. 原版与当前 Rust 版的架构对照

原版 `mobile-app` B27 是 React Native + TypeScript：

- 业务规则分布在 `src/core/*`、`src/store/*`，以模块级函数和可观察状态为主；
- UI 是 React 组件树，依赖状态订阅/事件回调刷新；
- 原生能力通过 RN NativeModules / TurboModules（播放器、权限、存储、悬浮窗等）调用。

当前重写版把 660 个 TS/TSX 文件映射成约 100 个 Rust 模块、5.6 万行代码，分三层：

- `src/core/*`、`src/store/*`、`src/utils/*`：域规则与持久化，基本保持原版模块边界，单测覆盖 531 项；
- `src/app_controller.rs`（约 1.15 万行）、`src/app_worker.rs`（约 2 千行）：把原版多个 store/action 合并成一个中心控制器，后台任务经 channel 交给 worker；
- `src/lib.rs`（约 1 万行）：Slint UI 绑定、属性同步、事件注册、启动流程全部集中在这里；
- `src/plugins/*` + `android/app/src/main/java/**`：Android 权限、Media3 播放、桌面歌词的 JNI 薄层。

这个结构在“功能对齐、快速追 B27”阶段有效，但存在四个明确的 Rust 架构问题：

1. **中心控制器过重**：`AppController` 同时持有设置、列表、搜索、播放、下载、健康、授权、主题等状态与行为，所有 UI 回调都 `borrow_mut()` 整包状态，后续任何领域拆分都要跨过巨型结构体。
2. **UI 同步靠手写命令式刷新**：`lib.rs` 里有大量 `push_*` / `sync_*` / `set_*` 属性同步函数，每次状态变化手动决定刷新范围；漏刷、错刷或重入 `borrow` 的风险随页面增多而上升。
3. **线程模型不统一**：Rust 主线程（Slint 事件循环）持有 `Rc<RefCell<AppController>>`，worker 线程通过 channel 回传，JNI 桥接层又各自维护 `JavaVM`/全局类引用；Activity 窗口访问与原生线程职责没有硬性边界（本批已把 `PermissionBridge.init` 的窗口 View 访问统一投递回 Android 主线程）。
4. **启动路径无分层诊断**：`android_main` 顺序执行存储、播放桥、权限桥、Slint 初始化，任一步失败只吞到 `log::`，而 Android 之前没有安装 logcat logger，出问题只能盲猜。

## 2. 目标 Rust 架构（分五层）

保持 B27 行为不变的前提下，目标结构：

```
bootstrap 启动/生命周期/诊断
   ↓
ui（Slint 线程）──命令──▶ application（应用服务/编排，按领域拆分）
   ▲                          │ 调用
   └────状态快照/增量事件─────┤
                              ▼
                    core/domain（纯 Rust 规则与状态）
                              │ 通过 trait
                              ▼
                    platform ports（播放/权限/通知/文件/系统）
                              ├─ Android JNI adapter（主线程约束、统一 JavaVM、错误上抛）
                              └─ Desktop adapter（无操作/桌面实现）
```

### 2.1 `core/domain`：纯规则层（保留并继续用单测锁住）

- 对应现有 `core/{list,player,search,songlist,download,health,license,theme,...}` 与 `store/*`；
- 不依赖 Slint、不直接碰 Android `Activity/View`，尽量不阻塞网络；
- 输入输出用明确的数据结构/`Value` 快照，默认值、边界分支必须继续逐条对齐 B27。

### 2.2 `application`：应用服务层（后续从 `AppController` 渐进拆分）

按领域拆成若干服务/门面（不要求一次改完）：

- `SettingsService`、`ListService`、`SearchService`、`PlayerService`、`DownloadService`、`HealthService`、`LicenseService`、`ThemeService`；
- 每个服务只拥有本领域状态，对外提供“命令方法 + 视图快照/事件”；
- 用统一的命令入队/事件出队（`Command`/`AppEvent`）取代回调里随意跨模块改状态；
- 过渡期保留 `AppController` 作为聚合门面，内部逐步委托给子服务，现有 531 项测试不需要重写。

### 2.3 `ui`：Slint 线程只做展示与输入转发

- UI 回调只做参数校验、把用户动作转成命令/worker job；
- 状态变化由 application 产生 `UiPatch`/快照，集中刷新 Slint 属性，不再让每个回调自己记得刷新哪些字段；
- 不在 UI 回调中执行网络、QuickJS 初始化、文件扫描等长阻塞操作。

### 2.3.1 UI 必须按原版组件树拆 Slint 组件（第八十七批纠偏）

“按源码重写”指的是行为、默认值、文案、尺寸公式逐条对齐 B27，**不是**把 B27 的 316 个 TSX/组件合并成一个 `ui/main.slint` 再手拼布局。rs.3 真机与 B27 像两个 App 的直接原因就是旧实现把 React 组件树压平成单个 7.8k 行文件：底部 5-tab 导航、平铺播放条都是原版不存在的臆造，Header/Drawer/PlayerBar 的尺寸也没有走 `scaleSizeW/H`。

目标 UI 架构与 B27 一一对应：

- `ui/theme.slint`：只放 `ThemeColors`（themes.ts / buildActiveThemeColors 的语义 token 与 `base-scale`/`font-scale`）；
- `ui/components/<snake_case>.slint`：每个原版组件一个文件（如 `player/PlayerBar/index.tsx` → `home_player_bar.slint`，`DrawerNav.tsx` → `drawer_menu_item.slint`），只声明 props/callbacks 与展示，不读全局控制器；
- `ui/main.slint`：只做页面装配（MainWindow + 路由/弹窗可见性 + 回调接线），不再新写与 TSX 无对应关系的视觉组件；
- `src/ui_model/*`：把状态转成界面文案/数值的纯函数（如 `player_bar::title/quality_label`），可单测；`src/lib.rs` 只负责把投影写入 Slint 属性。

已落地的第一批拆分：`ui/theme.slint`、`ui/components/{app_text,search_type_tab,history_chip,drawer_menu_item,home_player_bar}.slint`，`ui/main.slint` 通过 `import`/`export … from` 装配。后续每批改页面先读 B27 TSX，再按同一路径建组件文件，禁止继续往 `main.slint` 里塞无来源的近似布局。

### 2.4 `platform`：平台端口 + 薄适配器

- 定义 trait：`PlayerPort`、`PermissionPort`、`DesktopLyricPort`、`ClipboardPort`、`StoragePort` 等；
- Android 适配器规则：
  - 只在调用时 `attach_current_thread`，跨调用只保存 `GlobalRef`；
  - 任何 `Activity`/`Window`/`View`/`PopupWindow`/`Notification` UI 操作必须 `post` 到 Android 主线程，原生线程只保存引用；
  - JNI 错误必须通过 `log::warn!` 进 logcat（本批已安装 Android logger）；
  - Java 侧只保留 Media3/权限/窗口原语，不承载业务策略；
- 构建链约束：Skia 预编译静态库的 libc++ ABI 必须与 NDK 匹配，构建时跑 `scripts/check-android-symbols.sh`，禁止任何未解析 `std::__ndk1::*` 符号进入 release `.so`。

### 2.5 `bootstrap`：明确启动阶段与故障可观测

1. 安装 Android logcat logger 与 panic hook（越早越好）；
2. 获取 `internal_data_path` 并建立启动追踪文件 `files/logs/startup.log`；
3. 初始化存储；
4. 初始化 JNI 桥（播放/歌词/权限），记录每项成功与否；
5. 调用 `slint::android::init`；
6. `run_ui`：创建窗口 → 创建控制器/worker → 注册回调 → 进入事件循环；
7. Java 层在 `MainActivity.onCreate` 最先安装未捕获异常记录，写入 `files/logs/java-crash.log`。

## 3. 本次启动闪退的根因与修复证据

- 旧 release `.so` 存在未解析动态符号：`_ZNSt6__ndk113__hash_memoryEPKvm`（`readelf --dyn-syms` 显示 `UND`），且动态段为 `BIND_NOW`/`NOW`；
- 该符号来自 Skia 0.157.0 预编译静态库（使用 libc++ 21 构建），NDK r26 的 `libc++_static.a` 不包含它；
- Android `dlopen` 在加载 `liblx_music_mobile_rs.so` 时找不到该符号，`NativeActivity` 启动即崩；桌面端宿主 libc++ 有该符号，所以桌面运行正常；
- 修复：Android 工具链升级到 **NDK r30（30.0.16248370）**，其 `libc++_static.a`/`libc++_shared.so` 均包含 `_ZNSt6__ndk113__hash_memoryEPKvm`；在 `scripts/build-android.sh` 中接入 `scripts/check-android-symbols.sh`，若再次出现未解析 libc++ 符号直接使构建失败。

## 4. 渐进调整顺序

- **阶段 0（本批，已完成）**：NDK r30 工具链修复 + 原生符号审计脚本 + Android logcat 日志 + 启动/panic/Java 崩溃文件诊断 + `PermissionBridge.init` 主线程投递。
- **阶段 1**：把 `android_main` / JNI 初始化从 `lib.rs` 抽成 `bootstrap`/`platform` 模块，合并三个插件各自重复的 `JavaVM`/`loadClass` 代码，保留现有行为与返回值。
- **阶段 2**：按领域拆 `AppController`，先拆设置/列表/搜索/下载等低耦合服务，保留聚合门面与现有测试。
- **阶段 3（进行中）**：① UI 组件化：第八十七批已拆出 theme + AppText/SearchTypeTab/HistoryChip/DrawerMenuItem/HomePlayerBar，后续按 B27 页面逐个拆 `ui/components/*.slint`；② 视图投影抽到 `src/ui_model/*`（已落 `player_bar`）；③ 逐步把 `lib.rs` 的 `push_*` 改为由状态快照/事件统一刷新，减少手写 setter 与 `RefCell` 重入风险。
- **阶段 2 说明**：`AppController` 仍保留 248 个字段的聚合门面，不在 UI 纠偏期间大爆炸拆分；新逻辑先进 `core/*` / `ui_model/*`，按领域逐块迁出。
- **阶段 4**：启动期耗时分析，必要时把非首屏必需初始化继续移到后台 worker，先保证首帧稳定，再谈性能。

原则：以上都是**渐进收口**，不做大爆炸重写；每批必须保持桌面 `cargo check --lib` 0 warning、`cargo test --lib -q` 全通过，并继续以 B27 只读基线为唯一行为蓝本。
