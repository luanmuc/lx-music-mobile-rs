//! 通知栏自定义按钮事件与桌面歌词按钮切换决策（对应 B27 fork `MusicService` 的
//! `ACTION_TOGGLE_DESKTOP_LYRIC` / `ACTION_CYCLE_REPEAT` 以及 `src/plugins/player/service.ts`
//! 的 `toggleDesktopLyric` / `remote-cycle-repeat` 监听）。

use serde_json::Value;

/// 通知栏自定义按钮点击事件（经 Android 薄层 `consumePendingActions` 回传）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationAction {
    ToggleDesktopLyric,
    CycleRepeat,
}

impl NotificationAction {
    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "toggleDesktopLyric" => Some(Self::ToggleDesktopLyric),
            "cycleRepeat" => Some(Self::CycleRepeat),
            _ => None,
        }
    }

    pub fn as_wire(self) -> &'static str {
        match self {
            Self::ToggleDesktopLyric => "toggleDesktopLyric",
            Self::CycleRepeat => "cycleRepeat",
        }
    }
}

/// 解析原生回传的事件 JSON 数组；未知事件/非数组/非法 JSON 一律忽略。
pub fn parse_pending_actions(json: &str) -> Vec<NotificationAction> {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| item.as_str().and_then(NotificationAction::from_wire))
        .collect()
}

/// 通知栏「词」按钮点击后的动作，对齐 B27 `service.ts::toggleDesktopLyric`：
/// 已开启时直接关闭（不再检查权限）；未开启时先检查悬浮窗权限，无权限则回滚设置并提示。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopLyricToggleDecision {
    Disable,
    Enable,
    PermissionDenied,
}

pub fn desktop_lyric_toggle_decision(
    enabled: bool,
    has_overlay_permission: bool,
) -> DesktopLyricToggleDecision {
    if enabled {
        DesktopLyricToggleDecision::Disable
    } else if has_overlay_permission {
        DesktopLyricToggleDecision::Enable
    } else {
        DesktopLyricToggleDecision::PermissionDenied
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_known_actions_and_skips_unknown_or_malformed() {
        assert_eq!(
            parse_pending_actions(r#"["toggleDesktopLyric","cycleRepeat"]"#),
            vec![NotificationAction::ToggleDesktopLyric, NotificationAction::CycleRepeat]
        );
        assert_eq!(
            parse_pending_actions(r#"["cycleRepeat","unknown",1,null,"toggleDesktopLyric"]"#),
            vec![NotificationAction::CycleRepeat, NotificationAction::ToggleDesktopLyric]
        );
        assert!(parse_pending_actions("not json").is_empty());
        assert!(parse_pending_actions("{}").is_empty());
        assert!(parse_pending_actions("[]").is_empty());
        assert_eq!(NotificationAction::ToggleDesktopLyric.as_wire(), "toggleDesktopLyric");
        assert_eq!(NotificationAction::CycleRepeat.as_wire(), "cycleRepeat");
        assert_eq!(NotificationAction::from_wire("other"), None);
    }

    #[test]
    fn toggle_desktop_lyric_decision_matches_b27_service_handler() {
        assert_eq!(
            desktop_lyric_toggle_decision(true, false),
            DesktopLyricToggleDecision::Disable
        );
        assert_eq!(
            desktop_lyric_toggle_decision(true, true),
            DesktopLyricToggleDecision::Disable
        );
        assert_eq!(
            desktop_lyric_toggle_decision(false, true),
            DesktopLyricToggleDecision::Enable
        );
        assert_eq!(
            desktop_lyric_toggle_decision(false, false),
            DesktopLyricToggleDecision::PermissionDenied
        );
    }
}
