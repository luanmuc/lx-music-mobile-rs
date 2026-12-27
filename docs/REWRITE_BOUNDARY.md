# 洛雪音乐定制 App · Rust 等价重写边界（冻结）

> 本文件是本次新重写项目的边界合同。旧 `lx-rewrite` 已作废并删除，与本次无任何关联。
> 基线：`mobile-app` `v1.9.4-b27`（HEAD `7035d65cbf0c1ff6fa56dedd73b1439a8bacbc46`，2026-12-28 由 B24 更新）。
> 本地开发阶段**不建云端仓库、不推送**；测试完成后按用户指示再创建云端仓库。
> 残留清理说明（2026-12-29）：定制版已移除同步设置入口与评论入口，重写仓不再保留 sync 初始化/存储、评论与无入口的 KG/MG 专辑歌手适配器；源码中的残留文件不作为还原项。

## 1. 定位

**等价重写（port），不是重新开发。**

唯一验收标准：原版当前基线 B27 能做什么、长什么样、如何响应，Rust 版完全一致。Rust + Slint 只替换实现技术，目标收益是去掉 RN/JS 桥接带来的额外运行层，获得更好的内存安全、启动/运行稳定性与性能；任何收益不得改变用户可见行为。

## 2. 硬边界

1. 只做一个项目：新 Rust App 仓库（本地暂定 `lx-music-mobile-rs`），只重写 App。
2. 原 `mobile-app`、音源仓 `backend-api`、播放器仓 `react-native-track-player`、遥测仓 `lx-telemetry` 全部只读参照，不改动。
3. 全部原 `src/` 685 个文件与 `android/.../java` 36 个 Java 文件在 `docs/SOURCE_MAP.md` 登记去向，不允许漏掉任何页面、设置项、权限分支、文案或资源。
4. 不新增、不删除、不重新设计：
   - 页面结构、组件层级、布局间距、颜色、字体、图标、动画、弹窗；
   - 路由、导航、横竖屏行为；
   - 设置项、默认值、设置迁移规则、存储键；
   - 三语语言包与文案、错误码、提示语；
   - 功能入口与业务流程。
5. 原代码已有的特殊行为、边界分支、历史兼容逻辑先原样保留；如需修复 bug，必须单独提出并由用户确认，不在等价重写里顺手改。
6. 不交付调试切片页或半成品作为成果；内部阶段包只用于开发验证，最终只交付一个完整测试包。

## 3. 重写 / 平台层划分

| 层级 | 处理方式 | 边界 |
|---|---|---|
| 页面与组件（原 223 个 screens TSX + 73 个 components TSX + navigation TSX） | Rust + Slint 全部重写 | 逐页逐组件按原 TSX 复刻，截图对照原版 |
| 状态/业务/工具模块（`store`、`core`、`plugins`、`utils`、`theme`、`lang`、`config`、`types`、`event`） | Rust 全部重写 | 原模块与函数逐项移植；语义、错误码、持久化格式不变 |
| 播放控制层（`core/player`、`plugins/player`、`core/init/player`、`store/player`、播放页/歌词状态） | Rust 全部重写 | 队列、`//default` 静音占位轨、播放模式、进度、播放预算/守卫、播放统计、音量渐弱、均衡器参数、歌词解析/滚动、音频焦点策略（原 `AudioFocusPolicy`/`PendingSlots` 规则逐条翻译到 Rust）、恢复续播、失败清缓存等全部由 Rust 控制，不再留一套 Java 策略 |
| 音源管理与宿主层（`core/init/userApi`、`core/userApi`、`core/source*`、`core/health*` 等） | Rust 重写 | `lx-source.js` / `builtin_source.js` 文件格式与内容不变；QuickJS JS 引擎不换；宿主协议、`message2call` 对应桥、音源导入/覆盖/启用/在线验签更新/健康诊断/日志逐项等价 |
| 下载/授权/更新/本地音乐/健康/日志 | Rust 重写 | 下载并发/暂停续传/重试/WiFi/目录权限/冲突避让；ed25519 设备码/激活码/吊销清单与现有数据格式兼容；版本检查、APK 下载安装；本地扫描；健康上报；日志分文件 |
| 资源/语言/主题/内置音源 | 原样复用 | 图片、字体、图标、音频、三语 JSON、主题资源、`builtin_source.js` 等直接使用原文件 |
| Android 平台执行层（原 36 个 Java 文件） | 保留/适配为薄 Kotlin/Java 层 + JNI | 只保留 Android/Media3 系统原语：Media3 ExoPlayer 解码输出、后台播放服务、MediaSession、通知栏、桌面歌词悬浮窗、扫码、文件选择、权限申请、安装 APK、音频设备/均衡器、设备信息、分享等；**不承载业务策略** |

### 播放器层说明

- 原 `react-native-track-player` 不再作为外部 RN 黑盒依赖。
- 原 fork 中属于 App 播放行为的代码收进新 App 的 `android/player` 薄执行层，按原源码保留 Media3 播放原语。
- 所有状态判断与策略规则（队列、双轨静音占位轨派发、焦点、duck、拔线/通话中断、续播复核、失败清缓存等）按原源码翻译到 Rust；不在 Kotlin/Java 留第二套管理逻辑。
- **不换自研 Rust 音频引擎**：不改变原版解码、缓存、MediaSession、音频焦点行为；这是“按原 App 源码重写”的边界。

## 4. 验收标准（100% 等价）

1. **页面等价**：全部页面、横竖屏、弹窗、设置子页、空态/加载态/错误态逐页对照原版。
2. **功能等价**：原版功能与全部定制功能逐条通过（播放全流程、音源、下载、离线授权、权限流程、更新、本地音乐、健康诊断、日志、统计、主题）。
3. **行为等价**：默认值、设置迁移、路由、权限触发顺序、错误码、提示文案、边界情况一致。
4. **数据兼容**：设置键、播放列表、授权码/吊销清单、下载文件组织、音源脚本格式不变。
5. **真机回归**：后台播放、通知栏/桌面歌词、音频焦点、扫码激活、所有文件访问、安装未知应用、下载续传、在线更新、真实 `lx-source.js` 取链。
6. **不交付半成品**：所有矩阵项通过、差异清零后再交付唯一完整测试包。

## 5. 技术栈与项目结构（本地）

- Rust stable（当前 1.101.0）+ Slint UI + Android 薄壳（Kotlin/Java）+ JNI + 原 QuickJS 引擎（宿主层 Rust）。
- Rust 模块目录镜像原 `src/`：`src/core`、`src/store`、`src/screens`、`src/components`、`src/navigation`、`src/plugins`、`src/utils`、`src/lang`、`src/theme`、`src/config`、`src/types`、`src/event`、`src/app.rs`；TSX 对应 Rust 视图模块 + `ui/**.slint`。
- 原 `android/app/src/main/java` 的平台层放 `android/` 下，保持原包名/类职责映射，使用 JNI 暴露给 Rust。
- 验收先做本地构建与测试；云端仓库、CI、发布均延后，等用户明确指示再建。

## 6. 推进顺序

1. **Phase 0**：固定并跟随最新原版基线（当前 B27），产出/更新 `SOURCE_MAP.md`、`REWRITE_BOUNDARY.md`、`PARITY_MATRIX.md`。
2. **Phase 1**：本地新仓库骨架、Rust/Slint/Android 薄壳、可启动构建链。
3. **Phase 2**：基础服务与核心业务（存储/迁移、授权、音源宿主、下载、日志、健康、更新、权限）。
4. **Phase 3**：播放控制层 Rust 重写 + Media3 薄执行层，真机验证全链路。
5. **Phase 4**：逐页 UI 复刻，逐页对照原版。
6. **Phase 5**：全量矩阵回归、真机验收、差异清零，再交付完整测试包；之后才按用户指示创建云端仓库。