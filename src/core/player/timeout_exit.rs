//! 对应原 `src/core/player/timeoutExit.ts`：定时退出播放器的控制器（不含 React Hook 绑定）。
//! 定时器/退出/音量副作用经 `TimeoutExitPlatform` 注入；时间钩子以自增 id 管理。

use serde_json::{Map, Value};

use crate::core::player::volume_fade_curve::normalize_fade_ms;
use crate::utils::js::{js_truthy, math_round, value_to_number};

pub trait TimeoutExitPlatform {
    fn exit_app(&mut self, reason: &str);
    fn set_volume(&mut self, volume: f64);
    fn cancel_volume_fade(&mut self);
    fn fade_out_for_sleep(&mut self, fade_ms: f64, from: f64);
    /// 对应 `performance.now()`（毫秒）。
    fn now_ms(&self) -> f64;
    fn set_bg_timeout(&mut self, delay_ms: f64);
    fn clear_bg_timeout(&mut self);
    fn set_fade_timeout(&mut self, delay_ms: f64);
    fn clear_fade_timeout(&mut self);
    fn start_interval(&mut self);
    fn clear_interval(&mut self);
}

pub type TimeHook = Box<dyn FnMut(f64, bool)>;

/// 对应 `getSettingVolume()`：`Number(setting['player.volume'])`，非有限回落 1，并夹到 0–1。
pub fn get_setting_volume(setting: &Map<String, Value>) -> f64 {
    let value = value_to_number(setting.get("player.volume"));
    if !value.is_finite() {
        return 1.0;
    }
    value.clamp(0.0, 1.0)
}

/// 对应 `getFadeMs()`：`player.fadeOnSleepTimeout` 非真值返回 0，否则 normalizeFadeMs(fadeDurationMs)。
pub fn get_sleep_fade_ms(setting: &Map<String, Value>) -> f64 {
    let enabled = setting
        .get("player.fadeOnSleepTimeout")
        .map(js_truthy)
        .unwrap_or(false);
    if !enabled {
        return 0.0;
    }
    match setting.get("player.fadeDurationMs") {
        Some(v) => normalize_fade_ms(v),
        None => normalize_fade_ms(&Value::Null),
    }
}

pub struct TimeoutExitController {
    time: f64,
    start_time_ms: f64,
    hooks: Vec<(u64, TimeHook)>,
    next_hook_id: u64,
    bg_timeout_active: bool,
    fade_timeout_active: bool,
    interval_active: bool,
}

impl Default for TimeoutExitController {
    fn default() -> Self {
        Self::new()
    }
}

impl TimeoutExitController {
    pub fn new() -> Self {
        Self {
            time: -1.0,
            start_time_ms: 0.0,
            hooks: Vec::new(),
            next_hook_id: 1,
            bg_timeout_active: false,
            fade_timeout_active: false,
            interval_active: false,
        }
    }

    pub fn is_bg_timeout_active(&self) -> bool {
        self.bg_timeout_active
    }

    pub fn is_fade_timeout_active(&self) -> bool {
        self.fade_timeout_active
    }

    pub fn is_interval_active(&self) -> bool {
        self.interval_active
    }

    /// 对应 `getTimeoutExitTime()`：返回保存的初始剩余秒数（未启动为 -1），不做时间流逝扣减。
    pub fn get_timeout_exit_time(&self) -> f64 {
        self.time
    }

    /// 对应 `getTime()`：`max(time - Math.round((performance.now() - startTime) / 1000), -1)`。
    pub fn get_time(&self, platform: &dyn TimeoutExitPlatform) -> f64 {
        let elapsed_sec = math_round((platform.now_ms() - self.start_time_ms) / 1000.0);
        (self.time - elapsed_sec).max(-1.0)
    }

    fn call_hooks(&mut self, platform: &dyn TimeoutExitPlatform, is_played_stop: bool) {
        let time = self.get_time(platform);
        for (_, hook) in self.hooks.iter_mut() {
            hook(time, is_played_stop);
        }
    }

    /// 对应 `clearTimeout()`：
    /// 先处理渐弱定时器（清除、取消渐变、把音量恢复到设置值）；无主定时器时直接返回；
    /// 否则清主定时器与 1s 间隔、time=-1 并通知时间钩子。
    pub fn clear_timeout(
        &mut self,
        platform: &mut dyn TimeoutExitPlatform,
        setting: &Map<String, Value>,
        is_played_stop: bool,
    ) {
        if self.fade_timeout_active {
            self.fade_timeout_active = false;
            platform.clear_fade_timeout();
            platform.cancel_volume_fade();
            platform.set_volume(get_setting_volume(setting));
        }
        if !self.bg_timeout_active {
            return;
        }
        self.bg_timeout_active = false;
        platform.clear_bg_timeout();
        if self.interval_active {
            self.interval_active = false;
            platform.clear_interval();
        }
        self.time = -1.0;
        self.call_hooks(platform, is_played_stop);
    }

    /// 对应 `start(time)`：清旧定时 → 记 time/startTime → 满足 `fadeMs > 0 && time*1000 > fadeMs`
    /// 时安排 `time*1000 - fadeMs` 后的睡眠渐弱 → 安排 time*1000 主定时退出 → 启动 1s 间隔通知钩子。
    pub fn start(
        &mut self,
        platform: &mut dyn TimeoutExitPlatform,
        setting: &Map<String, Value>,
        time: f64,
        is_played_stop: bool,
    ) {
        self.clear_timeout(platform, setting, is_played_stop);
        self.time = time;
        self.start_time_ms = platform.now_ms();
        let fade_ms = get_sleep_fade_ms(setting);
        if fade_ms > 0.0 && time * 1000.0 > fade_ms {
            self.fade_timeout_active = true;
            platform.set_fade_timeout(time * 1000.0 - fade_ms);
        }
        self.bg_timeout_active = true;
        platform.set_bg_timeout(time * 1000.0);
        self.interval_active = true;
        platform.start_interval();
    }

    /// 渐弱定时器到点：清标记；若 `timeoutExitPlayed && isPlay` 则跳过（播完再退，不静音）；
    /// 否则当场按当前设置读取 fadeMs/音量并发起渐弱。
    pub fn on_fade_timeout(
        &mut self,
        platform: &mut dyn TimeoutExitPlatform,
        setting: &Map<String, Value>,
        timeout_exit_played: bool,
        is_play: bool,
    ) {
        self.fade_timeout_active = false;
        if timeout_exit_played && is_play {
            return;
        }
        platform.fade_out_for_sleep(get_sleep_fade_ms(setting), get_setting_volume(setting));
    }

    /// 主定时器到点：先 `clear_timeout()`（含恢复渐弱音量），再执行 `exit()`：
    /// `timeoutExitPlayed && isPlay` 时置 `is_played_stop=true` 并通知钩子；否则调用 `exit_app("Timeout Exit")`。
    pub fn on_bg_timeout(
        &mut self,
        platform: &mut dyn TimeoutExitPlatform,
        setting: &Map<String, Value>,
        timeout_exit_played: bool,
        is_play: bool,
        is_played_stop: &mut bool,
    ) {
        self.clear_timeout(platform, setting, *is_played_stop);
        if timeout_exit_played && is_play {
            *is_played_stop = true;
            self.call_hooks(platform, *is_played_stop);
        } else {
            platform.exit_app("Timeout Exit");
        }
    }

    /// 1s 间隔到点：通知所有钩子（不改变状态）。
    pub fn on_interval_tick(&mut self, platform: &dyn TimeoutExitPlatform, is_played_stop: bool) {
        self.call_hooks(platform, is_played_stop);
    }

    /// 对应 `addTimeHook(hook)`：登记后立即用当前 `getTime/isPlayedStop` 调一次；返回 hook id。
    pub fn add_time_hook(
        &mut self,
        platform: &dyn TimeoutExitPlatform,
        is_played_stop: bool,
        mut hook: TimeHook,
    ) -> u64 {
        let id = self.next_hook_id;
        self.next_hook_id += 1;
        let time = self.get_time(platform);
        hook(time, is_played_stop);
        self.hooks.push((id, hook));
        id
    }

    /// 对应 `removeTimeHook(hook)`：`splice(indexOf(hook), 1)`；
    /// 未找到时 indexOf=-1 会删除数组最后一项（原版行为），空数组则无事发生。
    pub fn remove_time_hook(&mut self, id: u64) {
        if let Some(pos) = self.hooks.iter().position(|(hook_id, _)| *hook_id == id) {
            let _removed = self.hooks.remove(pos);
        } else if !self.hooks.is_empty() {
            let _removed = self.hooks.remove(self.hooks.len() - 1);
        }
    }

    /// 对应 `stopTimeoutExit()`：清定时/渐弱并通知钩子。
    pub fn stop(
        &mut self,
        platform: &mut dyn TimeoutExitPlatform,
        setting: &Map<String, Value>,
        is_played_stop: bool,
    ) {
        self.clear_timeout(platform, setting, is_played_stop);
    }

    /// 对应 `cancelTimeoutExit()`：复位 isPlayedStop 为 false 并立即通知钩子（不清定时器）。
    pub fn cancel(
        &mut self,
        platform: &dyn TimeoutExitPlatform,
        is_played_stop: &mut bool,
    ) {
        *is_played_stop = false;
        self.call_hooks(platform, *is_played_stop);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Default)]
    struct FakePlatform {
        events: Vec<String>,
        now: f64,
        scheduled_bg: Vec<f64>,
        scheduled_fade: Vec<f64>,
    }

    impl FakePlatform {
        fn new(now: f64) -> Self {
            Self { now, ..Self::default() }
        }
    }

    impl TimeoutExitPlatform for FakePlatform {
        fn exit_app(&mut self, reason: &str) {
            self.events.push(format!("exit:{reason}"));
        }
        fn set_volume(&mut self, volume: f64) {
            self.events.push(format!("volume:{volume}"));
        }
        fn cancel_volume_fade(&mut self) {
            self.events.push("cancel_fade".into());
        }
        fn fade_out_for_sleep(&mut self, fade_ms: f64, from: f64) {
            self.events.push(format!("sleep_fade:{fade_ms}:{from}"));
        }
        fn now_ms(&self) -> f64 {
            self.now
        }
        fn set_bg_timeout(&mut self, delay_ms: f64) {
            self.scheduled_bg.push(delay_ms);
            self.events.push(format!("set_bg:{delay_ms}"));
        }
        fn clear_bg_timeout(&mut self) {
            self.events.push("clear_bg".into());
        }
        fn set_fade_timeout(&mut self, delay_ms: f64) {
            self.scheduled_fade.push(delay_ms);
            self.events.push(format!("set_fade:{delay_ms}"));
        }
        fn clear_fade_timeout(&mut self) {
            self.events.push("clear_fade".into());
        }
        fn start_interval(&mut self) {
            self.events.push("start_interval".into());
        }
        fn clear_interval(&mut self) {
            self.events.push("clear_interval".into());
        }
    }

    fn setting(volume: f64, fade_on: bool, fade_duration: i64) -> Map<String, Value> {
        let mut m = Map::new();
        m.insert("player.volume".into(), json!(volume));
        m.insert("player.fadeOnSleepTimeout".into(), json!(fade_on));
        m.insert("player.fadeDurationMs".into(), json!(fade_duration));
        m
    }

    fn hook_log() -> (Rc<RefCell<Vec<(f64, bool)>>>, TimeHook) {
        let log = Rc::new(RefCell::new(Vec::new()));
        let l = log.clone();
        (
            log,
            Box::new(move |time, stop| l.borrow_mut().push((time, stop))),
        )
    }

    #[test]
    fn setting_volume_and_fade_helpers_follow_js_number_rules() {
        assert_eq!(get_setting_volume(&setting(0.4, true, 300)), 0.4);
        assert_eq!(get_setting_volume(&setting(1.7, false, 300)), 1.0);
        assert_eq!(get_setting_volume(&setting(-2.0, false, 300)), 0.0);
        let mut m = Map::new();
        assert_eq!(get_setting_volume(&m), 1.0); // undefined -> NaN -> 1
        m.insert("player.volume".into(), json!(null));
        assert_eq!(get_setting_volume(&m), 0.0); // Number(null)=0
        m.insert("player.volume".into(), json!("0.25"));
        assert_eq!(get_setting_volume(&m), 0.25);
        m.insert("player.volume".into(), json!("bad"));
        assert_eq!(get_setting_volume(&m), 1.0);

        assert_eq!(get_sleep_fade_ms(&setting(1.0, false, 300)), 0.0);
        assert_eq!(get_sleep_fade_ms(&setting(1.0, true, 300)), 300.0);
        assert_eq!(get_sleep_fade_ms(&setting(1.0, true, 999)), 300.0); // 非法回落默认 300
        let mut off = Map::new();
        off.insert("player.fadeOnSleepTimeout".into(), json!(1));
        off.insert("player.fadeDurationMs".into(), json!("150"));
        assert_eq!(get_sleep_fade_ms(&off), 150.0);
    }

    #[test]
    fn get_time_rounds_elapsed_and_floors_at_minus_one() {
        let mut c = TimeoutExitController::new();
        let mut p = FakePlatform::new(1000.0);
        c.start(&mut p, &setting(1.0, false, 300), 10.5, false);
        // 1500ms -> round(1.5)=2（JS Math.round 向 +inf）
        p.now = 2500.0;
        assert_eq!(c.get_time(&p), 8.5);
        p.now = 1999.0; // 999ms -> round(.999)=1
        assert_eq!(c.get_time(&p), 9.5);
        p.now = 2000.0; // 1000ms -> 1
        assert_eq!(c.get_time(&p), 9.5);
        p.now = 999_999.0;
        assert_eq!(c.get_time(&p), -1.0);
        assert_eq!(c.get_timeout_exit_time(), 10.5);
    }

    #[test]
    fn start_schedules_fade_before_main_and_interval_with_expected_delays() {
        let mut c = TimeoutExitController::new();
        let mut p = FakePlatform::new(500.0);
        let s = setting(0.5, true, 150);
        c.start(&mut p, &s, 10.0, false);
        assert_eq!(p.scheduled_fade, vec![9850.0]);
        assert_eq!(p.scheduled_bg, vec![10000.0]);
        assert!(c.is_bg_timeout_active());
        assert!(c.is_fade_timeout_active());
        assert!(c.is_interval_active());
        assert_eq!(c.get_timeout_exit_time(), 10.0);

        // 渐弱时长不短于总时长：不安排 fade 定时
        let mut c2 = TimeoutExitController::new();
        let mut p2 = FakePlatform::new(0.0);
        c2.start(&mut p2, &setting(0.5, true, 300), 0.3, false);
        assert!(p2.scheduled_fade.is_empty());
        assert!(!c2.is_fade_timeout_active());
        assert_eq!(p2.scheduled_bg, vec![300.0]);
    }

    #[test]
    fn restart_clears_old_timers_restores_volume_and_notifies_hooks() {
        let mut c = TimeoutExitController::new();
        let mut p = FakePlatform::new(0.0);
        let s = setting(0.7, true, 300);
        let (log, hook) = hook_log();
        c.add_time_hook(&p, false, hook);
        log.borrow_mut().clear();

        c.start(&mut p, &s, 10.0, false);
        assert!(log.borrow().is_empty());
        p.events.clear();
        p.now = 1000.0;
        c.start(&mut p, &s, 20.0, false);
        assert!(p.events.contains(&"clear_fade".to_string()));
        assert!(p.events.contains(&"cancel_fade".to_string()));
        assert!(p.events.contains(&"volume:0.7".to_string()));
        assert!(p.events.contains(&"clear_bg".to_string()));
        assert!(p.events.contains(&"clear_interval".to_string()));
        // clear 时 time=-1、elapsed=1000ms -> getTime=-2 -> 夹到 -1
        assert_eq!(*log.borrow(), vec![(-1.0, false)]);
        assert_eq!(c.get_timeout_exit_time(), 20.0);
        assert_eq!(p.scheduled_bg.last(), Some(&20000.0));
    }

    #[test]
    fn fade_timeout_skips_when_playing_after_exit_flag_and_otherwise_fades() {
        let mut c = TimeoutExitController::new();
        let mut p = FakePlatform::new(0.0);
        let s = setting(0.6, true, 153);
        c.start(&mut p, &s, 5.0, false);
        p.events.clear();
        c.on_fade_timeout(&mut p, &setting(0.2, true, 500), true, true);
        assert!(p.events.is_empty());
        assert!(!c.is_fade_timeout_active());

        // 非“播完再退”或当前未播放：按触发时设置重新计算
        c.start(&mut p, &s, 5.0, false);
        p.events.clear();
        c.on_fade_timeout(&mut p, &setting(0.2, true, 500), true, false);
        assert_eq!(p.events, vec!["sleep_fade:500:0.2"]);
        // fade 开关已关 -> fadeMs 0 仍调用 fadeOutForSleep（平台按其语义忽略）
        p.events.clear();
        c.on_fade_timeout(&mut p, &setting(0.2, false, 500), false, false);
        assert_eq!(p.events, vec!["sleep_fade:0:0.2"]);
    }

    #[test]
    fn bg_timeout_exits_app_or_marks_played_stop_and_notifies_hooks() {
        let mut c = TimeoutExitController::new();
        let mut p = FakePlatform::new(0.0);
        let s = setting(0.8, true, 300);
        let (log, hook) = hook_log();
        c.add_time_hook(&p, false, hook);
        log.borrow_mut().clear();

        c.start(&mut p, &s, 5.0, false);
        p.events.clear();
        p.now = 5000.0;
        let mut is_played_stop = false;
        c.on_bg_timeout(&mut p, &s, false, true, &mut is_played_stop);
        assert!(!is_played_stop);
        assert!(p.events.contains(&"exit:Timeout Exit".to_string()));
        assert!(!c.is_bg_timeout_active());
        assert!(!c.is_interval_active());
        assert_eq!(*log.borrow(), vec![(-1.0, false)]);

        // timeoutExitPlayed && isPlay：置 isPlayedStop 并通知钩子，不退出
        let mut c2 = TimeoutExitController::new();
        let mut p2 = FakePlatform::new(0.0);
        let (log2, hook2) = hook_log();
        c2.add_time_hook(&p2, false, hook2);
        log2.borrow_mut().clear();
        c2.start(&mut p2, &s, 5.0, false);
        p2.events.clear();
        p2.now = 2500.0;
        let mut stop = false;
        c2.on_bg_timeout(&mut p2, &s, true, true, &mut stop);
        assert!(stop);
        assert!(!p2.events.contains(&"exit:Timeout Exit".to_string()));
        // clear 时 time=-1 + 已完成 elapsed 2.5s -> -4.5 -> 夹到 -1；exit() 的 callHooks 同样 -1、stop=true
        assert_eq!(*log2.borrow(), vec![(-1.0, false), (-1.0, true)]);
        // 即使 fadeTimeout 仍标记活跃，主定时器清理也会恢复音量
        assert!(p2.events.contains(&"cancel_fade".to_string()));
        assert!(p2.events.contains(&"volume:0.8".to_string()));
    }

    #[test]
    fn hooks_add_immediate_notify_interval_remove_and_unknown_remove_quirk() {
        let mut c = TimeoutExitController::new();
        let mut p = FakePlatform::new(1000.0);
        c.start(&mut p, &setting(1.0, false, 300), 3.0, false);
        p.now = 2000.0; // elapsed 1s -> 2
        let (log1, hook1) = hook_log();
        let id1 = c.add_time_hook(&p, false, hook1);
        assert_eq!(*log1.borrow(), vec![(2.0, false)]);
        let (log2, hook2) = hook_log();
        let id2 = c.add_time_hook(&p, true, hook2);
        assert_eq!(*log2.borrow(), vec![(2.0, true)]);

        p.now = 3000.0;
        c.on_interval_tick(&p, false);
        assert_eq!(log1.borrow().last(), Some(&(1.0, false)));
        assert_eq!(log2.borrow().last(), Some(&(1.0, false)));

        c.remove_time_hook(id1);
        p.now = 4000.0;
        c.on_interval_tick(&p, false);
        assert_eq!(log1.borrow().len(), 2);
        assert_eq!(log2.borrow().len(), 3);
        // 移除不存在的 id：indexOf=-1 -> splice(-1,1) 删除最后一项（id2）
        c.remove_time_hook(99999);
        c.on_interval_tick(&p, false);
        assert_eq!(log1.borrow().len(), 2);
        assert_eq!(log2.borrow().len(), 3);
        // 空数组移除不 panic
        c.remove_time_hook(99999);
        let _ = id2;
    }

    #[test]
    fn stop_clears_and_cancel_resets_played_stop_without_clearing() {
        let mut c = TimeoutExitController::new();
        let mut p = FakePlatform::new(0.0);
        let s = setting(0.9, true, 300);
        let (log, hook) = hook_log();
        c.add_time_hook(&p, false, hook);
        log.borrow_mut().clear();
        c.start(&mut p, &s, 8.0, false);
        p.now = 2000.0; // elapsed 2 -> remaining 6
        let mut stop = true;
        c.cancel(&p, &mut stop);
        assert!(!stop);
        assert_eq!(*log.borrow(), vec![(6.0, false)]);
        assert!(c.is_bg_timeout_active());
        assert_eq!(c.get_timeout_exit_time(), 8.0);

        log.borrow_mut().clear();
        p.events.clear();
        c.stop(&mut p, &s, false);
        assert!(!c.is_bg_timeout_active());
        assert!(!c.is_fade_timeout_active());
        assert!(!c.is_interval_active());
        assert_eq!(c.get_timeout_exit_time(), -1.0);
        assert_eq!(*log.borrow(), vec![(-1.0, false)]);
        // 再次 stop：无定时器、无渐弱，不触发额外副作用/钩子
        p.events.clear();
        c.stop(&mut p, &s, false);
        assert!(p.events.is_empty());
        assert_eq!(log.borrow().len(), 1);
    }
}
