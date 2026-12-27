//! 对应原版 `src/utils/tools.ts` 的首次播放权限提醒与 `DesktopLyricEnable.tsx` 悬浮窗授权流程：
//! - 通知权限提醒：`checkNotificationPermission` / `resetNotificationPermissionCheck`
//! - 电池优化提醒：`checkIgnoringBatteryOptimization` / `resetIgnoringBatteryOptimizationCheck`
//! - 桌面歌词悬浮窗权限：`checkDesktopLyricOverlayPermission` / `openDesktopLyricOverlayPermissionActivity`
//!
//! 提示持久化键与三按钮文案严格沿用 B27（`@notification_tip_enable`、
//! `@ignoring_battery_optimization_tip_enable`）；「不再提醒」写 `'1'`，`getData` 非 null 即跳过，
//! 「打扰了」不写持久化，「去开启/去设置」打开系统页面并在返回前台 1 秒后复查一次。

use serde_json::json;

use crate::config::constant::STORAGE_DATA_PREFIX;
use crate::lang::I18n;
use crate::plugins::storage::Storage;

/// 首次播放/首次后台播放时检查的两类系统权限提醒。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionPromptKind {
    Notification,
    BatteryOptimization,
}

impl PermissionPromptKind {
    /// 持久化隐藏键（对应 `storageDataPrefix.notificationTipEnable` 等）。
    pub fn storage_key(self) -> &'static str {
        match self {
            Self::Notification => STORAGE_DATA_PREFIX.notification_tip_enable,
            Self::BatteryOptimization => STORAGE_DATA_PREFIX.ignoring_battery_optimization_tip_enable,
        }
    }

    pub fn title_key(self) -> &'static str {
        match self {
            Self::Notification => "notifications_check_title",
            Self::BatteryOptimization => "ignoring_battery_optimization_check_title",
        }
    }

    pub fn message_key(self) -> &'static str {
        match self {
            Self::Notification => "notifications_check_tip",
            Self::BatteryOptimization => "ignoring_battery_optimization_check_tip",
        }
    }

    /// 确认按钮文案键：通知为「去开启」(agree_go)，电池优化为「去设置」(agree_to)。
    pub fn agree_key(self) -> &'static str {
        match self {
            Self::Notification => "agree_go",
            Self::BatteryOptimization => "agree_to",
        }
    }

    fn storage_short(self) -> &'static str {
        match self {
            Self::Notification => "notification",
            Self::BatteryOptimization => "battery_optimization",
        }
    }
}

/// 一次权限提醒弹窗的完整文案（对应原版 Alert.alert 的 title/message/3 个按钮）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionPromptTexts {
    pub kind: PermissionPromptKind,
    pub title: String,
    pub message: String,
    pub never_show: String,
    pub disagree: String,
    pub agree: String,
}

/// 读取三语文案（当前语言缺失回退 zh_cn，与 `I18n.get_message` 一致）。
pub fn prompt_texts(i18n: &I18n, kind: PermissionPromptKind) -> PermissionPromptTexts {
    PermissionPromptTexts {
        kind,
        title: i18n.t(kind.title_key()),
        message: i18n.t(kind.message_key()),
        never_show: i18n.t("never_show"),
        disagree: i18n.t("disagree"),
        agree: i18n.t(kind.agree_key()),
    }
}

/// 对应 `const isHide = await getData(key); if (isHide != null) return`。
pub fn is_prompt_hidden(storage: &Storage, kind: PermissionPromptKind) -> bool {
    storage
        .get_data_raw(kind.storage_key())
        .map(|value| !value.is_null())
        .unwrap_or(false)
}

/// 是否需要展示提醒：未隐藏且当前权限未开启。
pub fn should_show_prompt(storage: &Storage, kind: PermissionPromptKind, enabled: bool) -> bool {
    !is_prompt_hidden(storage, kind) && !enabled
}

/// 「不再提醒」：写 `'1'`（对应 `saveData(key, '1')`）。
pub fn mark_prompt_hidden(storage: &Storage, kind: PermissionPromptKind) -> Result<(), String> {
    storage
        .save_data(kind.storage_key(), &json!("1"))
        .map_err(|err| err.to_string())
}

/// 清缓存/重置入口：删除隐藏位（对应 `resetNotificationPermissionCheck` 等）。
pub fn reset_prompt_hidden(storage: &Storage, kind: PermissionPromptKind) {
    let _ = storage.remove_data(kind.storage_key());
}

/// 悬浮窗权限提示文案（对应 `setting_lyric_desktop_permission_tip` 与 disagree/agree_go）。
pub fn overlay_permission_texts(i18n: &I18n) -> PermissionPromptTexts {
    PermissionPromptTexts {
        kind: PermissionPromptKind::Notification,
        title: String::new(),
        message: i18n.t("setting_lyric_desktop_permission_tip"),
        never_show: String::new(),
        disagree: i18n.t("disagree"),
        agree: i18n.t("agree_go"),
    }
}

/// 日志/调试用途的短标签。
pub fn kind_tag(kind: PermissionPromptKind) -> &'static str {
    kind.storage_short()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::storage::MemoryStorage;

    fn storage() -> Storage {
        Storage::new(MemoryStorage::new())
    }

    #[test]
    fn notification_and_battery_prompts_use_b27_keys_and_texts() {
        assert_eq!(
            PermissionPromptKind::Notification.storage_key(),
            "@notification_tip_enable"
        );
        assert_eq!(
            PermissionPromptKind::BatteryOptimization.storage_key(),
            "@ignoring_battery_optimization_tip_enable"
        );
        assert_eq!(PermissionPromptKind::Notification.title_key(), "notifications_check_title");
        assert_eq!(
            PermissionPromptKind::BatteryOptimization.title_key(),
            "ignoring_battery_optimization_check_title"
        );
        assert_eq!(PermissionPromptKind::Notification.agree_key(), "agree_go");
        assert_eq!(PermissionPromptKind::BatteryOptimization.agree_key(), "agree_to");

        let zh = I18n::new("zh_cn");
        let notif = prompt_texts(&zh, PermissionPromptKind::Notification);
        assert_eq!(notif.title, "通知权限提醒");
        assert!(notif.message.contains("MusicService"));
        assert_eq!(notif.never_show, "不再提醒");
        assert_eq!(notif.disagree, "我就不");
        assert_eq!(notif.agree, "去开启");
        let battery = prompt_texts(&zh, PermissionPromptKind::BatteryOptimization);
        assert_eq!(battery.title, "后台运行权限设置提醒");
        assert!(battery.message.contains("忽略电池优化"));
        assert_eq!(battery.agree, "去设置");

        let en = I18n::new("en_us");
        let en_notif = prompt_texts(&en, PermissionPromptKind::Notification);
        assert_eq!(en_notif.title, "Notification Permission Reminder");
        assert_eq!(en_notif.never_show, "Never show again");
        assert_eq!(en_notif.disagree, "Deny");
        assert_eq!(en_notif.agree, "Turn it on");

        assert_eq!(
            overlay_permission_texts(&zh).message,
            "桌面歌词功能需要在系统权限设置中授予 LX Music 显示悬浮窗口的权限才能使用，是否去相关界面授予该权限？"
        );
        assert_eq!(overlay_permission_texts(&zh).disagree, "我就不");
        assert_eq!(overlay_permission_texts(&zh).agree, "去开启");
    }

    #[test]
    fn should_show_only_when_not_hidden_and_permission_disabled() {
        let store = storage();
        for kind in [PermissionPromptKind::Notification, PermissionPromptKind::BatteryOptimization] {
            assert!(should_show_prompt(&store, kind, false));
            assert!(!should_show_prompt(&store, kind, true));
            mark_prompt_hidden(&store, kind).unwrap();
            assert!(is_prompt_hidden(&store, kind));
            assert!(!should_show_prompt(&store, kind, false));
            reset_prompt_hidden(&store, kind);
            assert!(!is_prompt_hidden(&store, kind));
            assert!(should_show_prompt(&store, kind, false));
        }
        // 两枚键互不影响：隐藏通知提醒不会隐藏电池优化提醒。
        mark_prompt_hidden(&store, PermissionPromptKind::Notification).unwrap();
        assert!(!is_prompt_hidden(&store, PermissionPromptKind::BatteryOptimization));
        assert_eq!(store.get_data_raw("@notification_tip_enable"), Some(json!("1")));
        assert_eq!(kind_tag(PermissionPromptKind::Notification), "notification");
        assert_eq!(kind_tag(PermissionPromptKind::BatteryOptimization), "battery_optimization");
    }

    #[test]
    fn null_stored_value_is_not_treated_as_hidden_like_js_get_data() {
        let store = storage();
        store
            .save_data(PermissionPromptKind::Notification.storage_key(), &serde_json::Value::Null)
            .unwrap();
        // 原版 getData 返回 null 时 `isHide != null` 为 false，因此仍应提醒。
        assert!(!is_prompt_hidden(&store, PermissionPromptKind::Notification));
        assert!(should_show_prompt(&store, PermissionPromptKind::Notification, false));
    }
}
