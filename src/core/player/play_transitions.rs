//! 对应原 `src/core/player/player.ts` 的 `getFadeMs`/`getFadeTargetVolume`/`withTrackChangeFade`/`withResumeFade`：
//! 切歌淡出 → 执行切换 → 淡入；恢复播放先置 0 → 起播 → 淡入。
//! 切换/起播抛错时仍必须完成淡入，最后保留原错误。定时推进由宿主按 `VolumeFadeController` 的 60ms tick 驱动。

use std::cell::Cell;
use std::rc::Rc;

use serde_json::{Map, Value};

use crate::core::player::volume_fade::{
    FadeStartOutcome, FadeTickOutcome, VolumeFadeController, VolumeFadePlatform,
};
use crate::core::player::volume_fade_curve::normalize_fade_ms;
use crate::utils::js::{js_truthy, value_to_number};

/// 切歌淡入淡出时长；开关关闭或值非法按 `normalizeFadeMs`（回退 300）。
pub fn get_track_change_fade_ms(setting: &Map<String, Value>) -> f64 {
    let enabled = setting
        .get("player.fadeOnTrackChange")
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

/// 渐变目标音量：Number(setting['player.volume'])，有限则夹到 0–1，非有限回落 1。
pub fn get_fade_target_volume(setting: &Map<String, Value>) -> f64 {
    let volume = value_to_number(setting.get("player.volume"));
    if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        1.0
    }
}

pub type SwitchOperation = Box<dyn FnOnce() -> Result<(), String>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionPhase {
    FadingOut,
    FadingIn,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TransitionPoll {
    FadingOut,
    FadingIn,
    Completed(Result<(), String>),
}

/// 已启动的切歌/恢复渐变事务；宿主在每次 60ms 定时到点调用 `poll`。
pub struct FadeTransitionRunner {
    phase: TransitionPhase,
    target_volume: f64,
    fade_ms: f64,
    fade_done: Rc<Cell<bool>>,
    switch_op: Option<SwitchOperation>,
    result: Option<Result<(), String>>,
}

impl FadeTransitionRunner {
    pub fn phase(&self) -> TransitionPhase {
        self.phase
    }

    pub fn is_fade_done(&self) -> bool {
        self.fade_done.get()
    }

    fn new_fade_signal() -> Rc<Cell<bool>> {
        Rc::new(Cell::new(false))
    }

    fn done_callback(signal: Rc<Cell<bool>>) -> Option<Box<dyn FnOnce()>> {
        Some(Box::new(move || signal.set(true)))
    }

    /// 宿主每帧调用：推进当前阶段的渐变；淡出完成时执行切换并启动淡入；
    /// 淡入完成（或被新渐变取消而释放等待）时返回 `Completed(result)`。
    pub fn poll(
        &mut self,
        controller: &mut VolumeFadeController,
        platform: &mut dyn VolumeFadePlatform,
    ) -> TransitionPoll {
        match self.phase {
            TransitionPhase::FadingOut => {
                if !self.fade_done.get() {
                    let _tick = controller.tick(platform);
                    if !self.fade_done.get() {
                        return TransitionPoll::FadingOut;
                    }
                }
                // 淡出完成或被取消：原版 await 返回后执行 switchTrack（无论淡出被取消还是正常完成）。
                let result = match self.switch_op.take() {
                    Some(op) => op(),
                    None => Ok(()),
                };
                self.result = Some(result);
                // finally 中无条件启动淡入（切歌失败也必须跑完，否则音量停在 0）。
                let signal = Self::new_fade_signal();
                let outcome = controller.fade_volume_to(
                    platform,
                    0.0,
                    self.target_volume,
                    self.fade_ms,
                    Self::done_callback(signal.clone()),
                );
                self.fade_done = signal;
                self.phase = TransitionPhase::FadingIn;
                if matches!(outcome, FadeStartOutcome::CompletedSingleStep { .. })
                    || self.fade_done.get()
                {
                    return TransitionPoll::Completed(
                        self.result.take().unwrap_or_else(|| Ok(())),
                    );
                }
                TransitionPoll::FadingIn
            }
            TransitionPhase::FadingIn => {
                if !self.fade_done.get() {
                    let _tick = controller.tick(platform);
                    if !self.fade_done.get() {
                        return TransitionPoll::FadingIn;
                    }
                }
                TransitionPoll::Completed(self.result.take().unwrap_or_else(|| Ok(())))
            }
        }
    }
}

/// 对应 `withTrackChangeFade(fadeMs, targetVolume, switchTrack)`：
/// - `fadeMs <= 0` 或播放器未就绪：直接执行 switch，不做任何音量写入，返回 Completed(结果)；
/// - 否则启动 target→0 淡出，返回 Pending runner；淡出完成后由 `poll` 执行 switch 并无条件淡入
///   0→target；淡入完成后返回原 switch 结果（失败也保留错误，不吞）。
pub fn start_track_change_fade(
    controller: &mut VolumeFadeController,
    platform: &mut dyn VolumeFadePlatform,
    fade_ms: f64,
    target_volume: f64,
    switch_op: SwitchOperation,
) -> Result<FadeTransitionRunner, Result<(), String>> {
    // Result::Err 表示无需渐变、已同步执行完成的结果，避免额外枚举；
    // 更清晰起见见 `TrackChangeStart` 包装（下面）。
    if fade_ms <= 0.0 || !platform.is_ready() {
        return Err(switch_op());
    }
    let signal = FadeTransitionRunner::new_fade_signal();
    let outcome = controller.fade_volume_to(
        platform,
        target_volume,
        0.0,
        fade_ms,
        FadeTransitionRunner::done_callback(signal.clone()),
    );
    if matches!(outcome, FadeStartOutcome::CompletedNotReady) {
        return Err(switch_op());
    }
    if matches!(outcome, FadeStartOutcome::CompletedSingleStep { .. })
        || signal.get()
    {
        let result = switch_op();
        return Err(result);
    }
    Ok(FadeTransitionRunner {
        phase: TransitionPhase::FadingOut,
        target_volume,
        fade_ms,
        fade_done: signal,
        switch_op: Some(switch_op),
        result: None,
    })
}

/// 清晰版切歌启动结果（推荐宿主使用该入口）。
pub enum TrackChangeStart {
    Completed(Result<(), String>),
    Pending(FadeTransitionRunner),
}

pub fn with_track_change_fade_start(
    controller: &mut VolumeFadeController,
    platform: &mut dyn VolumeFadePlatform,
    fade_ms: f64,
    target_volume: f64,
    switch_op: SwitchOperation,
) -> TrackChangeStart {
    match start_track_change_fade(controller, platform, fade_ms, target_volume, switch_op) {
        Ok(runner) => TrackChangeStart::Pending(runner),
        Err(result) => TrackChangeStart::Completed(result),
    }
}

/// 对应 `withResumeFade(fadeMs, targetVolume, resume)`：
/// - `fadeMs <= 0` 或未就绪：直接执行 resume，不碰音量，返回 Completed(结果)；
/// - 否则先同步执行 `fadeVolumeTo(target, 0, 0)`（单帧写 0）→ 执行 resume → 无论成功失败启动
///   0→target 淡入，返回 Pending runner（若淡入单帧完成则直接 Completed(原结果)）。
pub fn with_resume_fade_start(
    controller: &mut VolumeFadeController,
    platform: &mut dyn VolumeFadePlatform,
    fade_ms: f64,
    target_volume: f64,
    resume_op: SwitchOperation,
) -> TrackChangeStart {
    if fade_ms <= 0.0 || !platform.is_ready() {
        return TrackChangeStart::Completed(resume_op());
    }
    // await fadeVolumeTo(target, 0, 0)：ms=0 单帧，立即写入 0 并 resolve（未就绪则直接 resolve）。
    let _ = controller.fade_volume_to(platform, target_volume, 0.0, 0.0, None);
    let result = resume_op();
    // finally 中启动淡入（即使 resume 抛错也必须执行）。
    let signal = FadeTransitionRunner::new_fade_signal();
    let outcome = controller.fade_volume_to(
        platform,
        0.0,
        target_volume,
        fade_ms,
        FadeTransitionRunner::done_callback(signal.clone()),
    );
    if matches!(outcome, FadeStartOutcome::CompletedSingleStep { .. })
        || matches!(outcome, FadeStartOutcome::CompletedNotReady)
        || signal.get()
    {
        return TrackChangeStart::Completed(result);
    }
    TrackChangeStart::Pending(FadeTransitionRunner {
        phase: TransitionPhase::FadingIn,
        target_volume,
        fade_ms,
        fade_done: signal,
        switch_op: None,
        result: Some(result),
    })
}

/// 供宿主/测试复用：判断一次 tick 是否意味着渐变已收尾（Completed 或 Cancelled）。
pub fn tick_ends_fade(outcome: FadeTickOutcome) -> bool {
    matches!(
        outcome,
        FadeTickOutcome::Completed { .. } | FadeTickOutcome::CancelledNotReady
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::RefCell;

    struct FakeFadePlatform {
        ready: bool,
        volumes: Vec<f64>,
    }

    impl FakeFadePlatform {
        fn new() -> Self {
            Self { ready: true, volumes: Vec::new() }
        }
    }

    impl VolumeFadePlatform for FakeFadePlatform {
        fn is_ready(&self) -> bool {
            self.ready
        }
        fn set_volume(&mut self, volume: f64) {
            self.volumes.push(volume);
        }
    }

    fn approx_vec(actual: &[f64], expected: &[f64]) {
        assert_eq!(actual.len(), expected.len(), "actual={actual:?} expected={expected:?}");
        for (a, e) in actual.iter().zip(expected) {
            assert!((a - e).abs() < 1e-9, "actual={actual:?} expected={expected:?}");
        }
    }

    #[test]
    fn helpers_follow_setting_rules() {
        let mut s = Map::new();
        assert_eq!(get_track_change_fade_ms(&s), 0.0);
        s.insert("player.fadeOnTrackChange".into(), json!(true));
        assert_eq!(get_track_change_fade_ms(&s), 300.0);
        s.insert("player.fadeDurationMs".into(), json!(150));
        assert_eq!(get_track_change_fade_ms(&s), 150.0);
        s.insert("player.fadeDurationMs".into(), json!(999));
        assert_eq!(get_track_change_fade_ms(&s), 300.0);
        s.insert("player.fadeOnTrackChange".into(), json!(0));
        assert_eq!(get_track_change_fade_ms(&s), 0.0);

        assert_eq!(get_fade_target_volume(&s), 1.0);
        s.insert("player.volume".into(), json!(0.4));
        assert_eq!(get_fade_target_volume(&s), 0.4);
        s.insert("player.volume".into(), json!(2.5));
        assert_eq!(get_fade_target_volume(&s), 1.0);
        s.insert("player.volume".into(), json!(-1));
        assert_eq!(get_fade_target_volume(&s), 0.0);
        s.insert("player.volume".into(), json!("bad"));
        assert_eq!(get_fade_target_volume(&s), 1.0);
        s.insert("player.volume".into(), json!(null));
        assert_eq!(get_fade_target_volume(&s), 0.0);
    }

    #[test]
    fn track_change_disabled_or_not_ready_runs_switch_immediately() {
        let mut c = VolumeFadeController::new();
        let mut p = FakeFadePlatform::new();
        let calls = Rc::new(RefCell::new(0));
        let calls2 = calls.clone();
        let start = with_track_change_fade_start(
            &mut c,
            &mut p,
            0.0,
            0.6,
            Box::new(move || {
                *calls2.borrow_mut() += 1;
                Ok(())
            }),
        );
        assert!(matches!(start, TrackChangeStart::Completed(Ok(()))));
        assert_eq!(*calls.borrow(), 1);
        assert!(p.volumes.is_empty());

        p.ready = false;
        let calls3 = Rc::new(RefCell::new(0));
        let calls4 = calls3.clone();
        let start = with_track_change_fade_start(
            &mut c,
            &mut p,
            300.0,
            0.6,
            Box::new(move || {
                *calls4.borrow_mut() += 1;
                Err("switch fail".into())
            }),
        );
        match start {
            TrackChangeStart::Completed(Err(msg)) => assert_eq!(msg, "switch fail"),
            _ => panic!("expected immediate error result"),
        }
        assert_eq!(*calls3.borrow(), 1);
        assert!(p.volumes.is_empty());
    }

    #[test]
    fn track_change_fades_out_switches_then_fades_in_and_keeps_error() {
        let mut c = VolumeFadeController::new();
        let mut p = FakeFadePlatform::new();
        let events: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let ev = events.clone();
        let start = with_track_change_fade_start(
            &mut c,
            &mut p,
            300.0,
            0.5,
            Box::new(move || {
                ev.borrow_mut().push("switch".into());
                Err("boom".into())
            }),
        );
        let TrackChangeStart::Pending(mut runner) = start else { panic!("expected pending") };
        assert_eq!(runner.phase(), TransitionPhase::FadingOut);
        // 淡出首帧立即写入 0.4
        approx_vec(&p.volumes, &[0.4]);
        assert_eq!(runner.poll(&mut c, &mut p), TransitionPoll::FadingOut);
        assert_eq!(runner.poll(&mut c, &mut p), TransitionPoll::FadingOut);
        assert_eq!(runner.poll(&mut c, &mut p), TransitionPoll::FadingOut);
        // 第 4 次推进完 0.2->0，立刻执行 switch 并写入淡入首帧 0.1
        assert_eq!(runner.poll(&mut c, &mut p), TransitionPoll::FadingIn);
        assert_eq!(*events.borrow(), vec!["switch".to_string()]);
        approx_vec(&p.volumes, &[0.4, 0.3, 0.2, 0.1, 0.0, 0.1]);
        assert_eq!(runner.phase(), TransitionPhase::FadingIn);
        assert_eq!(runner.poll(&mut c, &mut p), TransitionPoll::FadingIn);
        assert_eq!(runner.poll(&mut c, &mut p), TransitionPoll::FadingIn);
        assert_eq!(runner.poll(&mut c, &mut p), TransitionPoll::FadingIn);
        assert_eq!(
            runner.poll(&mut c, &mut p),
            TransitionPoll::Completed(Err("boom".into()))
        );
        approx_vec(&p.volumes, &[0.4, 0.3, 0.2, 0.1, 0.0, 0.1, 0.2, 0.3, 0.4, 0.5]);
        assert_eq!(*events.borrow(), vec!["switch".to_string()]);
    }

    #[test]
    fn track_change_success_returns_ok_after_fade_in() {
        let mut c = VolumeFadeController::new();
        let mut p = FakeFadePlatform::new();
        let start = with_track_change_fade_start(&mut c, &mut p, 150.0, 0.9, Box::new(|| Ok(())));
        let TrackChangeStart::Pending(mut runner) = start else { panic!("pending") };
        // 150ms = 3 帧：首帧 0.6；第 1 次 tick 0.3；第 2 次 tick 0 后切换+淡入首帧 0.3
        assert_eq!(runner.poll(&mut c, &mut p), TransitionPoll::FadingOut);
        assert_eq!(runner.poll(&mut c, &mut p), TransitionPoll::FadingIn);
        assert_eq!(runner.poll(&mut c, &mut p), TransitionPoll::FadingIn);
        assert_eq!(
            runner.poll(&mut c, &mut p),
            TransitionPoll::Completed(Ok(()))
        );
        approx_vec(&p.volumes, &[0.6, 0.3, 0.0, 0.3, 0.6, 0.9]);
    }

    #[test]
    fn resume_disabled_runs_immediately_without_volume_changes() {
        let mut c = VolumeFadeController::new();
        let mut p = FakeFadePlatform::new();
        let calls = Rc::new(RefCell::new(0));
        let calls2 = calls.clone();
        let start = with_resume_fade_start(
            &mut c,
            &mut p,
            0.0,
            0.7,
            Box::new(move || {
                *calls2.borrow_mut() += 1;
                Ok(())
            }),
        );
        assert!(matches!(start, TrackChangeStart::Completed(Ok(()))));
        assert_eq!(*calls.borrow(), 1);
        assert!(p.volumes.is_empty());
        p.ready = false;
        let calls3 = Rc::new(RefCell::new(0));
        let calls4 = calls3.clone();
        let start = with_resume_fade_start(
            &mut c,
            &mut p,
            300.0,
            0.7,
            Box::new(move || {
                *calls4.borrow_mut() += 1;
                Err("resume fail".into())
            }),
        );
        assert!(matches!(start, TrackChangeStart::Completed(Err(_))));
        assert_eq!(*calls3.borrow(), 1);
        assert!(p.volumes.is_empty());
    }

    #[test]
    fn resume_zero_then_resume_then_fade_in_even_on_error() {
        let mut c = VolumeFadeController::new();
        let mut p = FakeFadePlatform::new();
        let events: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let ev = events.clone();
        let start = with_resume_fade_start(
            &mut c,
            &mut p,
            300.0,
            0.5,
            Box::new(move || {
                ev.borrow_mut().push("resume".into());
                Err("resume fail".into())
            }),
        );
        // 先写 0，再执行 resume，再写淡入首帧 0.1
        approx_vec(&p.volumes, &[0.0, 0.1]);
        assert_eq!(*events.borrow(), vec!["resume".to_string()]);
        let TrackChangeStart::Pending(mut runner) = start else { panic!("expected pending") };
        assert_eq!(runner.phase(), TransitionPhase::FadingIn);
        assert_eq!(runner.poll(&mut c, &mut p), TransitionPoll::FadingIn);
        assert_eq!(runner.poll(&mut c, &mut p), TransitionPoll::FadingIn);
        assert_eq!(runner.poll(&mut c, &mut p), TransitionPoll::FadingIn);
        assert_eq!(
            runner.poll(&mut c, &mut p),
            TransitionPoll::Completed(Err("resume fail".into()))
        );
        approx_vec(&p.volumes, &[0.0, 0.1, 0.2, 0.3, 0.4, 0.5]);
    }

    #[test]
    fn external_cancel_during_fade_out_still_runs_switch_and_fade_in() {
        let mut c = VolumeFadeController::new();
        let mut p = FakeFadePlatform::new();
        let calls = Rc::new(RefCell::new(0));
        let calls2 = calls.clone();
        let start = with_track_change_fade_start(
            &mut c,
            &mut p,
            300.0,
            0.5,
            Box::new(move || {
                *calls2.borrow_mut() += 1;
                Ok(())
            }),
        );
        let TrackChangeStart::Pending(mut runner) = start else { panic!("pending") };
        assert!(runner.is_fade_done() == false);
        // 用户操作/新渐变取消旧链：等待被释放
        assert!(c.cancel_volume_fade());
        assert!(runner.is_fade_done());
        // 下一次推进不重复 tick 音量，直接执行切换并启动淡入
        let before = p.volumes.len();
        assert_eq!(runner.poll(&mut c, &mut p), TransitionPoll::FadingIn);
        assert_eq!(*calls.borrow(), 1);
        assert_eq!(p.volumes.len(), before + 1);
        while let TransitionPoll::FadingIn = runner.poll(&mut c, &mut p) {}
    }

    #[test]
    fn tick_ends_fade_helper() {
        assert!(tick_ends_fade(FadeTickOutcome::Completed { volume: 0.0 }));
        assert!(tick_ends_fade(FadeTickOutcome::CancelledNotReady));
        assert!(!tick_ends_fade(FadeTickOutcome::Stale));
        assert!(!tick_ends_fade(FadeTickOutcome::Wrote { volume: 1.0, next_delay_ms: 60.0 }));
    }
}
