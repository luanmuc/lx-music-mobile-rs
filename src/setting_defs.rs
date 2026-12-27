//! 设置页数据构造：严格按原版 B27 文件转换：
//! - `src/screens/Home/Views/Setting/Vertical/Main.tsx`（分组列表/顺序/底部版本与听歌统计）
//! - `components/{Section,SubTitle,CheckBoxItem,InputItem,Slider,Button}.tsx`（控件类型）
//! - `settings/{Basic,Player,LyricDesktop,Search,List,CleanCache,Log,About}.tsx` 及各子项文件
//! 不添加原版没有的设置项；状态 key、默认值、选项顺序、文案均取自原版。

use serde_json::Value;

use crate::app_controller::AppController;
use crate::SettingRow;

pub const KIND_CHECKBOX: i32 = 0;
pub const KIND_CHOICE: i32 = 1;
pub const KIND_INPUT: i32 = 2;
pub const KIND_SLIDER: i32 = 3;
pub const KIND_BUTTON: i32 = 4;
pub const KIND_INFO: i32 = 5;
pub const KIND_THEME: i32 = 6;
pub const KIND_HEADING: i32 = 7;
pub const KIND_LINK: i32 = 8;

/// 原版 `Setting/Vertical/Main.tsx` 的 `GROUP_LIST` 顺序。
pub const GROUP_LIST: &[(&str, &str)] = &[
    ("basic", "基本设置"),
    ("player", "播放设置"),
    ("lyric_desktop", "桌面歌词"),
    ("search", "搜索设置"),
    ("list", "列表设置"),
    ("clean_cache", "清理缓存"),
    ("log", "运行日志"),
    ("about", "关于 LX Music"),
];

fn base(kind: i32) -> SettingRow {
    SettingRow {
        title: "".into(),
        summary: "".into(),
        value: "".into(),
        key: "".into(),
        option: "".into(),
        heading: "".into(),
        kind,
        checked: false,
        number_value: 0.0,
        min_value: 0.0,
        max_value: 0.0,
        step: 0.0,
        tile_color: crate::core::theme::parse_color("#00000000"),
    }
}

fn heading(title: &str) -> SettingRow {
    let mut r = base(KIND_HEADING);
    r.heading = title.into();
    r
}

fn info(title: &str, summary: &str, value: &str) -> SettingRow {
    let mut r = base(KIND_INFO);
    r.title = title.into();
    r.summary = summary.into();
    r.value = value.into();
    r
}

fn link(title: &str, value: &str, action: &str) -> SettingRow {
    let mut r = base(KIND_LINK);
    r.title = title.into();
    r.value = value.into();
    r.key = action.into();
    r
}

fn button(title: &str, summary: &str, action: &str, label: &str) -> SettingRow {
    let mut r = base(KIND_BUTTON);
    r.title = title.into();
    r.summary = summary.into();
    r.key = action.into();
    r.option = label.into();
    r
}

fn bool_value(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0) != 0.0,
        Some(Value::String(s)) => !s.is_empty() && s != "false" && s != "0",
        _ => false,
    }
}

fn checkbox(app: &AppController, key: &str, label: &str, help: &str) -> SettingRow {
    let mut r = base(KIND_CHECKBOX);
    r.key = key.into();
    r.title = label.into();
    r.summary = help.into();
    r.checked = bool_value(Some(&app.setting_value(key)));
    r
}

fn choice_group(
    _app: &AppController,
    title: &str,
    key: &str,
    current: &str,
    options: &[(&str, &str)],
) -> Vec<SettingRow> {
    let mut rows = vec![heading(title)];
    for (value, label) in options {
        let mut r = base(KIND_CHOICE);
        r.key = key.into();
        r.option = (*value).into();
        r.title = (*label).into();
        r.checked = current == *value;
        rows.push(r);
    }
    rows
}

fn slider(app: &AppController, key: &str, title: &str, min: f64, max: f64, step: f64) -> SettingRow {
    let mut r = base(KIND_SLIDER);
    let number = app
        .setting_value(key)
        .as_f64()
        .or_else(|| app.setting_value(key).as_str().and_then(|s| s.parse().ok()))
        .unwrap_or(min);
    r.key = key.into();
    r.title = title.into();
    r.value = format_number(number).into();
    r.number_value = number as f32;
    r.min_value = min as f32;
    r.max_value = max as f32;
    r.step = step as f32;
    r
}

fn format_number(n: f64) -> String {
    if (n.fract()).abs() < f64::EPSILON {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

fn text(app: &AppController, key: &str) -> String {
    match app.setting_value(key) {
        Value::String(s) => s,
        Value::Null => String::new(),
        other => other.to_string(),
    }
}


/// 对应原版 `Theme/Theme.tsx`：默认只显示当前主题与“更多主题”，点击更多展开全部内置主题。
fn theme_rows(app: &AppController) -> Vec<SettingRow> {
    let active_id = app.theme_palette().id;
    let mut rows = vec![heading("主题颜色")];
    for palette in crate::core::theme::THEMES {
        if !app.show_all_themes && palette.id != active_id {
            continue;
        }
        let mut r = base(KIND_THEME);
        r.key = "theme.id".into();
        r.option = palette.id.into();
        r.title = palette.name.into();
        r.summary = palette.primary.into();
        r.tile_color = crate::core::theme::parse_color(palette.primary);
        r.checked = palette.id == active_id;
        rows.push(r);
    }
    if !app.show_all_themes {
        rows.push(button("", "", "theme_more", "更多主题"));
    }
    rows
}

/// 对应原版 `LyricDesktop/Theme.tsx` 的 9 组主题色（播放色 + 阴影色）。
const DESKTOP_LYRIC_THEMES: &[(&str, &str)] = &[
    ("#08e664", "rgba(0,0,0,0.6)"),
    ("#fffa12", "rgba(0,0,0,0.6)"),
    ("#019ce4", "rgba(0,0,0,0.6)"),
    ("#ff1222", "rgba(0,0,0,0.6)"),
    ("#ef6976", "rgba(0,0,0,0.6)"),
    ("#c851d4", "rgba(0,0,0,0.6)"),
    ("#ffa600", "rgba(0,0,0,0.6)"),
    ("#000000", "#ffffff"),
    ("#ffffff", "rgba(0,0,0,0.6)"),
];

fn desktop_lyric_theme_rows(app: &AppController) -> Vec<SettingRow> {
    let current_played = text(app, "desktopLyric.style.lyricPlayedColor");
    let mut rows = vec![heading("歌词主题色")];
    for (played, shadow) in DESKTOP_LYRIC_THEMES {
        let mut r = base(KIND_THEME);
        r.key = "@desktopLyricTheme".into();
        r.option = format!("{played}|{shadow}").into();
        r.title = (*played).into();
        r.summary = (*played).into();
        r.tile_color = crate::core::theme::parse_color(played);
        r.checked = current_played.eq_ignore_ascii_case(played);
        rows.push(r);
    }
    rows
}

fn build_basic(app: &AppController) -> Vec<SettingRow> {
    let mut rows = vec![heading("基本设置")];
    // 对应 Basic/index.tsx 中组件顺序
    rows.push(checkbox(app, "player.startupAutoPlay", "启动后自动播放音乐", ""));
    rows.push(checkbox(app, "player.startupPushPlayDetailScreen", "启动后打开播放详情页", ""));
    rows.push(checkbox(app, "common.showBackBtn", "显示返回桌面按钮", ""));
    rows.push(checkbox(app, "common.showExitBtn", "显示退出应用按钮", ""));
    rows.push(checkbox(app, "common.autoHidePlayBar", "弹出键盘时自动隐藏播放栏", ""));
    rows.push(checkbox(app, "common.homePageScroll", "启用竖屏首页横向滚动", ""));
    rows.push(checkbox(app, "common.allowProgressBarSeek", "允许通过底栏进度条调整播放进度", ""));
    rows.push(checkbox(app, "common.enableDebugLog", "详细调试日志（收集运行/解析日志便于排障）", ""));
    rows.push(checkbox(
        app,
        "common.useSystemFileSelector",
        "使用系统文件选择器",
        "启用该选项后，导入备份文件、自定义源等操作将不需要申请存储权限，但可能在某些系统上不可用。\n\n若启用该选项后无法导入文件，则可关闭该选项，回退到软件内置文件选择器。",
    ));
    rows.push(checkbox(
        app,
        "common.alwaysKeepStatusbarHeight",
        "总是保留状态栏高度",
        "默认情况下，软件会动态判断是否需要为系统状态栏保留间距，但如果在你的设备上出现软件可交互内容与状态栏内容显示重叠的情况，可以启用该选项以始终为系统状态栏保留空间。",
    ));
    // Theme/index.tsx：Theme + IsAutoTheme + IsHideBgDark + IsDynamicBg + IsFontShadow
    rows.extend(theme_rows(app));
    rows.push(checkbox(app, "common.isAutoTheme", "跟随系统亮、暗模式切换主题", ""));
    rows.push(checkbox(app, "theme.hideBgDark", "隐藏黑色主题背景", ""));
    rows.push(checkbox(app, "theme.dynamicBg", "使用动态背景", ""));
    rows.push(checkbox(app, "theme.fontShadow", "启用字体阴影", ""));
    // DrawerLayoutPosition.tsx
    rows.extend(choice_group(
        app,
        "导航、收藏列表弹出方向",
        "common.drawerLayoutPosition",
        &text(app, "common.drawerLayoutPosition"),
        &[("left", "左侧"), ("right", "右侧")],
    ));
    // Language.tsx
    rows.extend(choice_group(
        app,
        "语言",
        "common.langId",
        &text(app, "common.langId"),
        &[("zh_cn", "简体中文"), ("zh_tw", "繁體中文"), ("en_us", "English")],
    ));
    // FontSize.tsx
    let font_size = app.common.state.font_size;
    rows.push(heading("字体大小设置（重启后生效）"));
    rows.push(info("", "", "LX Music 字体大小预览"));
    for (size, label) in [
        (0.8, "更小"),
        (0.9, "小"),
        (1.0, "标准"),
        (1.1, "大"),
        (1.2, "更大"),
        (1.3, "非常大"),
    ] {
        let mut r = base(KIND_CHOICE);
        r.key = "@fontSize".into();
        r.option = format!("{size}").into();
        r.title = label.into();
        r.checked = (font_size - size).abs() < 0.01;
        rows.push(r);
    }
    // ShareType.tsx
    rows.extend(choice_group(
        app,
        "分享方式",
        "common.shareType",
        &text(app, "common.shareType"),
        &[("system", "使用系统分享"), ("clipboard", "复制到剪贴板")],
    ));
    rows
}

fn build_player(app: &AppController) -> Vec<SettingRow> {
    let mut rows = vec![heading("播放设置")];
    rows.push(checkbox(app, "player.isSavePlayTime", "记住播放进度", ""));
    rows.push(checkbox(
        app,
        "player.isAutoCleanPlayedList",
        "自动清空已播放列表",
        "随机播放模式下，通过点击「与播放列表相同的列表」内的歌曲切歌时，若启用「自动清空已播放列表」，则已播放的歌曲将重新参与随机播放。",
    ));
    rows.push(checkbox(app, "player.isHandleAudioFocus", "音频焦点控制", "修改后立即生效"));
    rows.push(checkbox(app, "player.autoResumeAfterInterrupt", "被打断结束后自动继续播放", ""));
    rows.push(checkbox(app, "player.duckOnTransientDuck", "导航播报等要求压低音量时，自动降低本应用音量", ""));
    rows.push(checkbox(
        app,
        "player.isEnableAudioOffload",
        "启用音频卸载",
        "启用音频卸载可以节省耗电量，但在某些设备上可能会出现所有歌曲都提示「音频加载出错」或「无法完整播放整首歌」的问题，这是由于当前系统的 bug 导致的。\n\n对于遇到这个问题的人可以关闭该选项后完全重启应用再试。",
    ));
    rows.push(checkbox(app, "player.isShowBluetoothLyric", "显示蓝牙歌词", ""));
    rows.push(checkbox(app, "player.isShowBluetoothFullLyric", "显示完整蓝牙歌词（需设备支持）", ""));
    rows.push(checkbox(
        app,
        "player.isShowNotificationLyric",
        "通知栏显示歌词",
        "开启后通知栏标题显示当前歌词，关闭时显示歌名",
    ));
    rows.push(checkbox(app, "player.isShowNotificationImage", "在通知栏显示歌曲专辑封面图片", ""));
    rows.push(checkbox(app, "player.isShowLyricTranslation", "显示歌词翻译（如果可用）", ""));
    rows.push(checkbox(app, "player.isShowLyricRoma", "显示歌词罗马音（如果可用）", ""));
    rows.push(checkbox(app, "player.isS2t", "将播放的中文歌词转换为繁体", ""));
    // MaxCache.tsx
    let cache_raw = text(app, "player.cacheSize");
    let cache_size = cache_raw.parse::<i64>().ok().filter(|n| *n != 0).map(|n| n.to_string()).unwrap_or_default();
    let mut input = base(KIND_INPUT);
    input.key = "player.cacheSize".into();
    input.title = "最大缓存大小（MiB）".into();
    input.option = "禁用缓存".into();
    input.value = cache_size.into();
    rows.push(input);
    // PlayHighQuality.tsx：TRY_QUALITYS_LIST + 128k 反转，flac24bit 仅当前音源有该音质才显示
    let snap = app.service_client.snapshot();
    let has_flac24bit = snap.quality_list.as_object().map(|m| {
        m.values().any(|list| {
            list.as_array()
                .map(|a| a.iter().any(|q| q.as_str() == Some("flac24bit")))
                .unwrap_or(false)
        })
    }).unwrap_or(false);
    let quality_options: Vec<(&str, &str)> = [("128k", "128k"), ("320k", "320k"), ("flac", "flac"), ("flac24bit", "flac24bit")]
        .into_iter()
        .filter(|(value, _)| *value != "flac24bit" || has_flac24bit)
        .collect();
    rows.extend(choice_group(
        app,
        "优先播放的音质（如果可用）",
        "player.playQuality",
        &text(app, "player.playQuality"),
        &quality_options,
    ));
    rows
}

fn build_lyric_desktop(app: &AppController) -> Vec<SettingRow> {
    let mut rows = vec![heading("桌面歌词")];
    rows.push(checkbox(app, "desktopLyric.enable", "显示歌词", ""));
    rows.push(checkbox(app, "desktopLyric.isLock", "锁定歌词", ""));
    rows.push(checkbox(app, "desktopLyric.showToggleAnima", "显示歌词切换动画", ""));
    rows.push(checkbox(app, "desktopLyric.isSingleLine", "使用单行歌词", ""));
    rows.extend(desktop_lyric_theme_rows(app));
    rows.push(slider(app, "desktopLyric.style.fontSize", "歌词字体大小", 100.0, 500.0, 2.0));
    rows.push(slider(app, "desktopLyric.width", "窗口百分比宽度", 10.0, 100.0, 1.0));
    rows.push(slider(app, "desktopLyric.maxLineNum", "最大行数", 1.0, 8.0, 1.0));
    rows.push(slider(app, "desktopLyric.style.opacity", "歌词字体透明度", 10.0, 100.0, 2.0));
    rows.extend(choice_group(
        app,
        "歌词水平对齐方式",
        "desktopLyric.textPosition.x",
        &text(app, "desktopLyric.textPosition.x"),
        &[("left", "居左"), ("center", "居中"), ("right", "居右")],
    ));
    rows.extend(choice_group(
        app,
        "歌词垂直对齐方式",
        "desktopLyric.textPosition.y",
        &text(app, "desktopLyric.textPosition.y"),
        &[("top", "居顶"), ("center", "居中"), ("bottom", "居底")],
    ));
    rows
}

fn build_search(app: &AppController) -> Vec<SettingRow> {
    vec![
        heading("搜索设置"),
        checkbox(app, "search.isShowHotSearch", "显示热门搜索", ""),
        checkbox(app, "search.isShowHistorySearch", "显示历史搜索记录", ""),
    ]
}

fn build_list(app: &AppController) -> Vec<SettingRow> {
    let mut rows = vec![heading("列表设置")];
    rows.push(checkbox(
        app,
        "list.isClickPlayList",
        "点击列表里的歌曲时自动切换到当前列表播放（仅对「歌单」和「排行榜」有效）",
        "",
    ));
    rows.push(checkbox(app, "list.isShowAlbumName", "显示歌曲专辑名", ""));
    rows.push(checkbox(app, "list.isShowInterval", "显示歌曲时长", ""));
    rows.extend(choice_group(
        app,
        "添加歌曲到列表时的位置",
        "list.addMusicLocationType",
        &text(app, "list.addMusicLocationType"),
        &[("top", "顶部"), ("bottom", "底部")],
    ));
    rows
}

fn build_clean_cache(app: &AppController) -> Vec<SettingRow> {
    let mut rows = vec![heading("清理缓存")];
    rows.push(heading("一键清理全部缓存"));
    rows.push(info(&app.cache_size_text(), "", ""));
    rows.push(button("", "", "cache_all", "清理缓存"));
    rows.push(heading("资源缓存管理（包括歌曲、图片缓存）"));
    rows.push(button("", "", "cache_resource", "清理缓存"));
    rows.push(heading("歌曲链接缓存"));
    rows.push(button("", "", "cache_url", "清理缓存"));
    rows.push(heading("歌词缓存"));
    rows.push(button("", "", "cache_lyric", "清理缓存"));
    rows.push(heading("其他音源缓存"));
    rows.push(button("", "", "cache_other_source", "清理缓存"));
    let meta_tip = app.cache_meta_tip();
    if !meta_tip.is_empty() {
        rows.push(info("", "", &meta_tip));
    }
    rows
}

fn build_log(app: &AppController) -> Vec<SettingRow> {
    let mut rows = vec![heading("运行日志")];
    let writable = app.log_dir_writable();
    let dir = app.log_dir_display();
    let (title, summary) = if writable {
        (
            "记录应用运行与音源解析信息，用于排查问题：全局异常、聚合音源解析/探测/健康日志、播放音源诊断等。",
            format!("{}{dir}", app.i18n_text("setting_log_dir")),
        )
    } else if app.log_dir_is_public() {
        (
            "记录应用运行与音源解析信息，用于排查问题：全局异常、聚合音源解析/探测/健康日志、播放音源诊断等。",
            format!("{}{dir}", app.i18n_text("setting_log_dir")),
        )
    } else {
        (
            "记录应用运行与音源解析信息，用于排查问题：全局异常、聚合音源解析/探测/健康日志、播放音源诊断等。",
            format!("{}{dir}", app.i18n_text("setting_log_private_tip")),
        )
    };
    rows.push(info(title, &summary, ""));
    let mut r = base(KIND_CHECKBOX);
    r.key = "@userApiLog".into();
    r.title = "记录自定义源日志".into();
    r.checked = app.is_enable_user_api_log;
    rows.push(r);
    rows.push(heading("查看与清理"));
    rows.push(link("全局错误", "", "log_category_error"));
    rows.push(link("音源日志", "", "log_category_source"));
    rows.push(link("运行诊断", "", "log_category_diagnose"));
    rows.push(link("调试日志", "", "log_category_debug"));
    rows
}

fn build_about(app: &AppController) -> Vec<SettingRow> {
    let _ = app;
    vec![
        heading("关于 LX Music"),
        info("本机授权（离线激活码）：", "", ""),
        link("", "查看设备码 / 输入激活码", "about_license"),
        info("本软件完全免费，代码已开源。开源地址：", "", ""),
        link("", "https://github.com/lyswhut/lx-music-mobile", "about_home"),
        info("当前版本：", "", "1.9.4-b27"),
        link("", "检查更新", "about_update"),
        info("最新版下载地址：", "", ""),
        link("", "GitHub Releases", "about_releases"),
        info("软件的常见问题可转至：", "", ""),
        link("", "移动版常见问题", "about_faq"),
        info(
            "",
            "",
            "本软件没有客服，但我们整理了一些常见的使用问题。仔细、仔细、仔细地阅读常见问题后，仍有问题可到 GitHub 提交 Issue。",
        ),
        link("", "提交 Issue", "about_issue"),
        info(
            "",
            "",
            "由于软件开发的初衷仅是为了对新技术的学习与研究，因此软件直至停止维护都将会一直保持纯净。\n目前本项目的原始发布地址只有 GitHub，其他渠道均为第三方转载发布，可信度请自行鉴别。\n本项目没有微信公众号之类的所谓「官方账号」，也未在小米、华为、vivo 等应用商店发布同名应用，谨防被骗！\n若你使用过程中遇到广告或者引流（如需要加群、关注公众号之类才能使用或者升级）的信息，则表明你当前运行的软件是「第三方修改版」。\n若在升级新版本时提示「签名不一致」，则表明你手机上的旧版本或者将要安装的新版本中有一方是「第三方修改版」。",
        ),
        link("", "查看许可协议", "about_pact"),
        info("By: 落雪无痕", "", ""),
    ]
}

/// 将界面构造时使用的 B27 简体中文文案转换为当前语言的 i18n 文案。
/// 原版本身硬编码的文案（如关于页声明、语言名称、日志分类名）在 zh-cn.json 无对应键，保持原样。
fn localized_text(app: &AppController, text: &str, kind: i32) -> String {
    if text.is_empty() {
        return String::new();
    }
    let key = match text {
        // 同中文值对应多个原版键时按设置行语义选取。
        "清理缓存" => {
            if kind == KIND_HEADING {
                Some("setting_clean_cache")
            } else {
                Some("setting_other_cache_clear_btn")
            }
        }
        "歌词字体大小" => Some("setting_lyric_desktop_text_size"),
        "记住播放进度" => Some("setting_play_save_play_time"),
        "居左" => Some("setting_lyric_desktop_text_x_left"),
        "居中" => Some("setting_lyric_desktop_text_x_center"),
        "居右" => Some("setting_lyric_desktop_text_x_right"),
        "当前版本：" => Some("setting_about_current_version"),
        "下载" => Some("nav_download"),
        "收藏" => Some("nav_love"),
        "歌单" => Some("nav_songlist"),
        "设置" => Some("nav_setting"),
        "导入" => Some("list_import"),
        "导出" => Some("list_export"),
        "确认" => Some("confirm"),
        "取消" => Some("cancel"),
        _ => crate::lang::keys_for_zh_cn_text(text).into_iter().next(),
    };
    match key {
        Some(key) => app.i18n_text(key),
        None => text.to_string(),
    }
}

fn localize_rows(app: &AppController, rows: &mut [SettingRow]) {
    for row in rows {
        row.title = localized_text(app, &row.title, row.kind).into();
        row.summary = localized_text(app, &row.summary, row.kind).into();
        row.heading = localized_text(app, &row.heading, row.kind).into();
        row.option = localized_text(app, &row.option, row.kind).into();
        row.value = localized_text(app, &row.value, row.kind).into();
    }
}

pub fn build_detail(app: &AppController, category: &str) -> Vec<SettingRow> {
    let mut rows = match category {
        "basic" => build_basic(app),
        "player" => build_player(app),
        "lyric_desktop" => build_lyric_desktop(app),
        "search" => build_search(app),
        "list" => build_list(app),
        "clean_cache" => build_clean_cache(app),
        "log" => build_log(app),
        "about" => build_about(app),
        _ => build_basic(app),
    };
    localize_rows(app, &mut rows);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_list_matches_b24_vertical_main_order() {
        let ids: Vec<&str> = GROUP_LIST.iter().map(|(id, _)| *id).collect();
        assert_eq!(
            ids,
            vec!["basic", "player", "lyric_desktop", "search", "list", "clean_cache", "log", "about"]
        );
    }

    #[test]
    fn desktop_lyric_theme_count_matches_b24() {
        assert_eq!(DESKTOP_LYRIC_THEMES.len(), 9);
    }

    #[test]
    fn setting_rows_follow_selected_language() {
        use crate::plugins::file_storage::FileStorage;
        use crate::plugins::storage::Storage;
        use std::time::{SystemTime, UNIX_EPOCH};
        let dir = std::env::temp_dir().join(format!(
            "lx-setting-i18n-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let storage = Storage::new(FileStorage::new(dir.join("storage")).unwrap());
        let mut app = AppController::new(storage, dir.clone()).expect("controller init");
        let zh = build_detail(&app, "basic");
        assert_eq!(zh[0].heading, "基本设置");
        assert!(zh.iter().any(|r| r.title == "启动后自动播放音乐"));
        app.update_setting_value("common.langId", serde_json::json!("en_us")).unwrap();
        let en = build_detail(&app, "basic");
        assert_eq!(en[0].heading, "General");
        assert!(en.iter().any(|r| r.title == "Automatically play music on startup"));
        assert!(!en.iter().any(|r| r.title == "启动后自动播放音乐"));
        let log = build_detail(&app, "log");
        assert!(log.iter().any(|r| r.summary.starts_with("Log folder: ")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
