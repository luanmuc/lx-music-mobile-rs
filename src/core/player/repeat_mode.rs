//! 对应原 `src/core/player/repeatMode.ts`：播放模式到原生通知栏按钮整数的映射与同步。

use serde_json::{Map, Value};

use crate::utils::js::js_string;

/// 播放模式 → 原生通知栏按钮整数（0=顺序 1=列表循环 2=单曲循环 3=随机）。
pub fn mode_to_native(mode: &str) -> i32 {
    match mode {
        "list" => 0,
        "listLoop" => 1,
        "singleLoop" => 2,
        "random" => 3,
        "none" => 0,
        _ => 1,
    }
}

pub trait RepeatModePlatform {
    /// 原生 `TrackPlayer.setNotificationRepeatMode(n)`（返回 Promise；错误由调用层按原版吞掉）。
    fn set_notification_repeat_mode(&mut self, mode: i32) -> Result<(), String>;
}

/// 对应 `syncNotificationRepeatMode(mode?)`：
/// 不传 mode 时读取设置 `player.togglePlayMethod`，未知/缺失按 `1`（列表循环）兜底；原生异常静默忽略。
pub fn sync_notification_repeat_mode(
    setting: &Map<String, Value>,
    platform: &mut dyn RepeatModePlatform,
    mode: Option<&str>,
) -> i32 {
    let native = match mode {
        Some(m) => mode_to_native(m),
        None => match setting.get("player.togglePlayMethod") {
            None | Some(Value::Null) => 1,
            Some(Value::String(s)) => mode_to_native(s),
            Some(v) => mode_to_native(&js_string(Some(v))),
        },
    };
    let _ = platform.set_notification_repeat_mode(native);
    native
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct FakePlatform {
        calls: Vec<i32>,
        fail: bool,
    }

    impl RepeatModePlatform for FakePlatform {
        fn set_notification_repeat_mode(&mut self, mode: i32) -> Result<(), String> {
            self.calls.push(mode);
            if self.fail {
                Err("native missing".into())
            } else {
                Ok(())
            }
        }
    }

    #[test]
    fn maps_known_and_unknown_modes() {
        assert_eq!(mode_to_native("list"), 0);
        assert_eq!(mode_to_native("listLoop"), 1);
        assert_eq!(mode_to_native("singleLoop"), 2);
        assert_eq!(mode_to_native("random"), 3);
        assert_eq!(mode_to_native("none"), 0);
        assert_eq!(mode_to_native("other"), 1);
    }

    #[test]
    fn sync_uses_override_then_setting_then_fallback_and_swallows_errors() {
        let mut setting = Map::new();
        setting.insert("player.togglePlayMethod".into(), json!("random"));
        let mut platform = FakePlatform { calls: vec![], fail: false };
        assert_eq!(sync_notification_repeat_mode(&setting, &mut platform, None), 3);
        assert_eq!(sync_notification_repeat_mode(&setting, &mut platform, Some("singleLoop")), 2);
        assert_eq!(sync_notification_repeat_mode(&setting, &mut platform, Some("unknown")), 1);
        assert_eq!(platform.calls, vec![3, 2, 1]);

        let empty = Map::new();
        let mut failing = FakePlatform { calls: vec![], fail: true };
        assert_eq!(sync_notification_repeat_mode(&empty, &mut failing, None), 1);
        assert_eq!(failing.calls, vec![1]);
    }
}
