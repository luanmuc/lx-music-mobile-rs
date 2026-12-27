//! 对应原 `src/core/player/equalizer.ts`：均衡器单例控制器。
//! 原生均衡器会话绑定/解绑/频段写入/启用由 `EqualizerPlatform` 注入执行。

use serde_json::{Map, Value};

use crate::core::player::equalizer_bands::normalize_bands_csv;
use crate::utils::js::js_truthy;

pub trait EqualizerPlatform {
    fn is_supported(&self) -> bool;
    /// 对应 `plugins/player.getAudioSessionId()`：未初始化/不支持时返回 0。
    fn get_audio_session_id(&mut self) -> i32;
    /// 绑定新音频会话；返回是否成功。
    fn bind(&mut self, session_id: i32) -> bool;
    /// 写入归一化后的 5 段 CSV（`applyBands`）。
    fn apply_bands(&mut self, normalized_csv: &str) -> bool;
    fn set_enabled(&mut self, enabled: bool);
    fn release(&mut self);
}

#[derive(Debug, Clone, Default)]
pub struct EqualizerController {
    bound_session_id: i32,
    applying: bool,
}

impl EqualizerController {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn bound_session_id(&self) -> i32 {
        self.bound_session_id
    }

    pub fn is_applying(&self) -> bool {
        self.applying
    }

    fn setting_enabled(setting: &Map<String, Value>) -> bool {
        setting
            .get("player.equalizer.enable")
            .map(js_truthy)
            .unwrap_or(false)
    }

    fn setting_bands<'a>(setting: &'a Map<String, Value>) -> Option<&'a str> {
        setting
            .get("player.equalizer.bands")
            .and_then(Value::as_str)
    }

    /// 对应 `applyEqualizer()`：不支持/并发重入返回 false；其余走内部流程并确保复位 applying 闸。
    pub fn apply(
        &mut self,
        setting: &Map<String, Value>,
        platform: &mut dyn EqualizerPlatform,
    ) -> bool {
        if !platform.is_supported() {
            return false;
        }
        if self.applying {
            return false;
        }
        self.applying = true;
        let result = self.apply_internal(setting, platform);
        self.applying = false;
        result
    }

    fn apply_internal(
        &mut self,
        setting: &Map<String, Value>,
        platform: &mut dyn EqualizerPlatform,
    ) -> bool {
        if !Self::setting_enabled(setting) {
            // 关闭态：已绑定会话时确保系统 effect 不再染色，但不 release（重新打开可立刻生效）。
            if self.bound_session_id != 0 {
                platform.set_enabled(false);
            }
            return false;
        }
        let session_id = platform.get_audio_session_id();
        if session_id <= 0 {
            return false;
        }
        if session_id != self.bound_session_id {
            if !platform.bind(session_id) {
                return false;
            }
            self.bound_session_id = session_id;
        }
        let normalized = normalize_bands_csv(Self::setting_bands(setting));
        if !platform.apply_bands(&normalized) {
            return false;
        }
        platform.set_enabled(true);
        true
    }

    /// 对应 `releaseEqualizer()`：换会话/退出时释放并清空已绑定会话。
    pub fn release(&mut self, platform: &mut dyn EqualizerPlatform) {
        self.bound_session_id = 0;
        platform.release();
    }

    /// 对应 `isEqualizerSupported()`。
    pub fn is_supported(platform: &dyn EqualizerPlatform) -> bool {
        platform.is_supported()
    }

    /// 对应 `previewEqualizerBands(csv)`：设置面板实时试听，不要求当前开关状态，
    /// 但必须支持且已有绑定会话（不写设置、不 enable）。
    pub fn preview_bands(&self, csv: &str, platform: &mut dyn EqualizerPlatform) -> bool {
        if !platform.is_supported() || self.bound_session_id == 0 {
            return false;
        }
        platform.apply_bands(&normalize_bands_csv(Some(csv)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct FakeEqPlatform {
        supported: bool,
        session_id: i32,
        bind_ok: bool,
        apply_ok: bool,
        calls: Vec<String>,
    }

    impl FakeEqPlatform {
        fn new() -> Self {
            Self {
                supported: true,
                session_id: 7,
                bind_ok: true,
                apply_ok: true,
                calls: Vec::new(),
            }
        }
    }

    impl EqualizerPlatform for FakeEqPlatform {
        fn is_supported(&self) -> bool {
            self.supported
        }
        fn get_audio_session_id(&mut self) -> i32 {
            self.calls.push(format!("session:{}", self.session_id));
            self.session_id
        }
        fn bind(&mut self, session_id: i32) -> bool {
            self.calls.push(format!("bind:{session_id}"));
            self.bind_ok
        }
        fn apply_bands(&mut self, normalized_csv: &str) -> bool {
            self.calls.push(format!("bands:{normalized_csv}"));
            self.apply_ok
        }
        fn set_enabled(&mut self, enabled: bool) {
            self.calls.push(format!("enabled:{enabled}"));
        }
        fn release(&mut self) {
            self.calls.push("release".into());
        }
    }

    fn setting(enabled: bool, bands: &str) -> Map<String, Value> {
        let mut m = Map::new();
        m.insert("player.equalizer.enable".into(), json!(enabled));
        m.insert("player.equalizer.bands".into(), json!(bands));
        m
    }

    #[test]
    fn unsupported_and_disabled_unbound_do_nothing() {
        let mut c = EqualizerController::new();
        let mut p = FakeEqPlatform::new();
        p.supported = false;
        assert!(!c.apply(&setting(true, "0,0,0,0,0"), &mut p));
        assert!(p.calls.is_empty());

        p.supported = true;
        assert!(!c.apply(&setting(false, "0,0,0,0,0"), &mut p));
        assert!(p.calls.is_empty());
        assert_eq!(c.bound_session_id(), 0);
        assert!(!c.is_applying());
    }

    #[test]
    fn enabled_binds_applies_normalized_bands_and_enables() {
        let mut c = EqualizerController::new();
        let mut p = FakeEqPlatform::new();
        assert!(c.apply(&setting(true, "-300, 2000,bad"), &mut p));
        assert_eq!(c.bound_session_id(), 7);
        assert_eq!(
            p.calls,
            vec!["session:7", "bind:7", "bands:-300,1500,0,0,0", "enabled:true"]
        );
        assert!(!c.is_applying());

        // 同一会话不重复 bind
        p.calls.clear();
        assert!(c.apply(&setting(true, "0,0,0,0,0"), &mut p));
        assert_eq!(p.calls, vec!["session:7", "bands:0,0,0,0,0", "enabled:true"]);

        // 会话变化则重建绑定
        p.session_id = 9;
        p.calls.clear();
        assert!(c.apply(&setting(true, "100"), &mut p));
        assert_eq!(c.bound_session_id(), 9);
        assert_eq!(p.calls, vec!["session:9", "bind:9", "bands:100,0,0,0,0", "enabled:true"]);
    }

    #[test]
    fn session_zero_bind_failure_and_apply_failure_paths() {
        let mut c = EqualizerController::new();
        let mut p = FakeEqPlatform::new();
        p.session_id = 0;
        assert!(!c.apply(&setting(true, "0,0,0,0,0"), &mut p));
        assert_eq!(p.calls, vec!["session:0"]);
        assert_eq!(c.bound_session_id(), 0);

        p.session_id = 7;
        p.bind_ok = false;
        p.calls.clear();
        assert!(!c.apply(&setting(true, "0,0,0,0,0"), &mut p));
        assert_eq!(p.calls, vec!["session:7", "bind:7"]);
        assert_eq!(c.bound_session_id(), 0);

        p.bind_ok = true;
        p.apply_ok = false;
        p.calls.clear();
        assert!(!c.apply(&setting(true, "0,0,0,0,0"), &mut p));
        // bind 成功已记会话，但 apply 失败不 enable
        assert_eq!(c.bound_session_id(), 7);
        assert_eq!(p.calls, vec!["session:7", "bind:7", "bands:0,0,0,0,0"]);
    }

    #[test]
    fn disabling_keeps_bound_session_and_enables_false_only_when_bound() {
        let mut c = EqualizerController::new();
        let mut p = FakeEqPlatform::new();
        assert!(c.apply(&setting(true, "0,0,0,0,0"), &mut p));
        p.calls.clear();
        assert!(!c.apply(&setting(false, "0,0,0,0,0"), &mut p));
        assert_eq!(p.calls, vec!["enabled:false"]);
        assert_eq!(c.bound_session_id(), 7);

        // 重新开启同会话无需重新 bind，直接写频段并启用
        p.calls.clear();
        assert!(c.apply(&setting(true, "50"), &mut p));
        assert_eq!(p.calls, vec!["session:7", "bands:50,0,0,0,0", "enabled:true"]);
    }

    #[test]
    fn preview_requires_supported_and_bound_session() {
        let mut c = EqualizerController::new();
        let mut p = FakeEqPlatform::new();
        assert!(!c.preview_bands("100", &mut p));
        assert!(p.calls.is_empty());
        assert!(c.apply(&setting(true, "0,0,0,0,0"), &mut p));
        p.calls.clear();
        assert!(c.preview_bands("-200,9999", &mut p));
        assert_eq!(p.calls, vec!["bands:-200,1500,0,0,0"]);
        p.supported = false;
        p.calls.clear();
        assert!(!c.preview_bands("100", &mut p));
        assert!(p.calls.is_empty());
    }

    #[test]
    fn release_resets_bound_session_and_calls_native_release() {
        let mut c = EqualizerController::new();
        let mut p = FakeEqPlatform::new();
        assert!(c.apply(&setting(true, "0,0,0,0,0"), &mut p));
        p.calls.clear();
        c.release(&mut p);
        assert_eq!(c.bound_session_id(), 0);
        assert_eq!(p.calls, vec!["release"]);
        // release 后 preview 不可用
        p.calls.clear();
        assert!(!c.preview_bands("1", &mut p));
        assert!(p.calls.is_empty());
    }

    #[test]
    fn reentrant_apply_is_blocked_by_gate_and_resets_after() {
        let mut c = EqualizerController::new();
        let mut p = FakeEqPlatform::new();
        c.applying = true;
        assert!(!c.apply(&setting(true, "0,0,0,0,0"), &mut p));
        assert!(p.calls.is_empty());
        c.applying = false;
        assert!(c.apply(&setting(true, "0,0,0,0,0"), &mut p));
        assert!(!c.is_applying());
    }

    #[test]
    fn is_supported_delegates_to_platform() {
        let mut p = FakeEqPlatform::new();
        assert!(EqualizerController::is_supported(&p));
        p.supported = false;
        assert!(!EqualizerController::is_supported(&p));
    }
}
