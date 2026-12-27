//! 对应原 `src/core/player/volumeFade.ts` 的单例渐变控制器（不含原生调用）：
//! 单例只允许一条渐变链，新渐变/取消会作废旧链并释放等待；每帧按 `buildFadeSteps` 写入音量，
//! 定时器到点由宿主调用 `tick` 推进；未就绪/服务消失时停止且不向原生写入。

use crate::core::player::volume_fade_curve::{build_fade_steps, FadeStep, FADE_STEP_MS};

pub trait VolumeFadePlatform {
    /// 对应 `global.lx.playerStatus.isInitialized`。
    fn is_ready(&self) -> bool;
    /// 对应 `TrackPlayer.setVolume`（写入 0–1 音量）。
    fn set_volume(&mut self, volume: f64);
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FadeStartOutcome {
    /// 播放器未就绪：直接完成，不写任何音量。
    CompletedNotReady,
    /// 只生成 1 帧（如 ms=0）：立即写入该帧并完成，不进入 fading。
    CompletedSingleStep { volume: f64 },
    /// 多帧链已写入第一帧，等待宿主每 60ms 调用 `tick`。
    InProgress,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FadeTickOutcome {
    /// 定时器属于已被取代/作废的链：忽略，不影响当前链。
    Stale,
    /// 服务未就绪：已按取消收尾（generation++、等待释放），不写音量。
    CancelledNotReady,
    /// 写入一帧且还有下一帧：宿主应在 60ms 后再次调用 `tick`。
    Wrote { volume: f64, next_delay_ms: f64 },
    /// 最后一帧已写入并完成：fading=false、等待回调已释出。
    Completed { volume: f64 },
}

/// 单例渐变控制器；`pending` 对应原版 `pendingResolve`（链完成/取消/被取代时都会调用）。
#[derive(Default)]
pub struct VolumeFadeController {
    generation: u64,
    fading: bool,
    timer_active: bool,
    active_generation: u64,
    steps: Vec<FadeStep>,
    next_index: usize,
    pending: Option<Box<dyn FnOnce()>>,
}

impl VolumeFadeController {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_fading_volume(&self) -> bool {
        self.fading
    }

    pub fn has_timer(&self) -> bool {
        self.timer_active
    }

    fn stop(&mut self) {
        self.generation += 1;
        self.fading = false;
        self.timer_active = false;
        self.steps.clear();
        self.next_index = 0;
        if let Some(resolve) = self.pending.take() {
            resolve();
        }
    }

    /// 对应 `cancelVolumeFade()`：无进行中的渐变且无定时器时什么都不做返回 false；
    /// 否则取消、作废旧链并释放等待，返回 true。
    pub fn cancel_volume_fade(&mut self) -> bool {
        if !self.fading && !self.timer_active {
            return false;
        }
        self.stop();
        true
    }

    /// 对应 `fadeVolumeTo(from, to, ms)`：
    /// 先 `stop()`（释放旧链）→ 未就绪立即完成 → 单帧立即写入完成 → 多帧立即写第一帧并进入 fading。
    /// `on_done` 对应返回 Promise 的 resolve，链完成、被取消、被新链取代或未就绪时都会调用一次。
    pub fn fade_volume_to(
        &mut self,
        platform: &mut dyn VolumeFadePlatform,
        from: f64,
        to: f64,
        ms: f64,
        on_done: Option<Box<dyn FnOnce()>>,
    ) -> FadeStartOutcome {
        self.stop();
        if !platform.is_ready() {
            if let Some(resolve) = on_done {
                resolve();
            }
            return FadeStartOutcome::CompletedNotReady;
        }
        let steps = build_fade_steps(from, to, ms);
        if steps.len() == 1 {
            platform.set_volume(steps[0].volume);
            if let Some(resolve) = on_done {
                resolve();
            }
            return FadeStartOutcome::CompletedSingleStep {
                volume: steps[0].volume,
            };
        }
        let gen = self.generation;
        self.fading = true;
        self.steps = steps;
        self.next_index = 0;
        self.active_generation = gen;
        self.pending = on_done;
        // 原版 Promise executor 内同步执行第一次 tick()：立即写入第一帧并安排后续定时器。
        match self.tick(platform) {
            FadeTickOutcome::Wrote { .. } => FadeStartOutcome::InProgress,
            FadeTickOutcome::Completed { volume } => FadeStartOutcome::CompletedSingleStep { volume },
            _ => FadeStartOutcome::CompletedNotReady,
        }
    }

    /// 定时器到点调用（原版 tick）：代际不符忽略；未就绪按取消收尾；
    /// 否则写下一帧，写完最后一帧置 completing 状态并释放等待。
    pub fn tick(&mut self, platform: &mut dyn VolumeFadePlatform) -> FadeTickOutcome {
        if self.active_generation != self.generation {
            return FadeTickOutcome::Stale;
        }
        if !platform.is_ready() {
            self.stop();
            return FadeTickOutcome::CancelledNotReady;
        }
        let Some(step) = self.steps.get(self.next_index).copied() else {
            return FadeTickOutcome::Stale;
        };
        platform.set_volume(step.volume);
        self.next_index += 1;
        if self.next_index >= self.steps.len() {
            self.timer_active = false;
            self.fading = false;
            self.steps.clear();
            self.next_index = 0;
            if let Some(resolve) = self.pending.take() {
                resolve();
            }
            FadeTickOutcome::Completed { volume: step.volume }
        } else {
            self.timer_active = true;
            FadeTickOutcome::Wrote {
                volume: step.volume,
                next_delay_ms: FADE_STEP_MS,
            }
        }
    }

    /// 对应 `fadeOutForSleep(fadeMs, from)`：`fadeMs` 为 0 或未就绪时不动作；
    /// 否则发起 from → 0 的渐变（不等待）。
    pub fn fade_out_for_sleep(
        &mut self,
        platform: &mut dyn VolumeFadePlatform,
        fade_ms: f64,
        from: f64,
    ) -> Option<FadeStartOutcome> {
        if fade_ms == 0.0 || !platform.is_ready() {
            return None;
        }
        Some(self.fade_volume_to(platform, from, 0.0, fade_ms, None))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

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

    fn counter() -> (Rc<RefCell<u32>>, Box<dyn FnOnce()>) {
        let count = Rc::new(RefCell::new(0));
        let c = count.clone();
        (count, Box::new(move || *c.borrow_mut() += 1))
    }

    #[test]
    fn not_ready_resolves_immediately_without_writing() {
        let mut c = VolumeFadeController::new();
        let mut p = FakeFadePlatform::new();
        p.ready = false;
        let (count, cb) = counter();
        let out = c.fade_volume_to(&mut p, 1.0, 0.0, 300.0, Some(cb));
        assert_eq!(out, FadeStartOutcome::CompletedNotReady);
        assert_eq!(*count.borrow(), 1);
        assert!(p.volumes.is_empty());
        assert!(!c.is_fading_volume());
        assert!(!c.has_timer());
    }

    #[test]
    fn single_step_writes_immediately_and_completes() {
        let mut c = VolumeFadeController::new();
        let mut p = FakeFadePlatform::new();
        let (count, cb) = counter();
        let out = c.fade_volume_to(&mut p, 1.0, 0.0, 0.0, Some(cb));
        assert_eq!(out, FadeStartOutcome::CompletedSingleStep { volume: 0.0 });
        assert_eq!(p.volumes, vec![0.0]);
        assert_eq!(*count.borrow(), 1);
        assert!(!c.is_fading_volume());
        assert!(!c.has_timer());
    }

    #[test]
    fn multi_step_fade_writes_first_frame_then_ticks_to_completion() {
        let mut c = VolumeFadeController::new();
        let mut p = FakeFadePlatform::new();
        let (count, cb) = counter();
        let out = c.fade_volume_to(&mut p, 1.0, 0.0, 300.0, Some(cb));
        assert_eq!(out, FadeStartOutcome::InProgress);
        assert_eq!(p.volumes, vec![0.8]);
        assert!(c.is_fading_volume());
        assert!(c.has_timer());
        assert_eq!(*count.borrow(), 0);
        // 立即使定时器误触发：因 active_generation 与 generation 相等，继续写下一帧属于正常 tick
        for expected in [0.6, 0.4, 0.2] {
            match c.tick(&mut p) {
                FadeTickOutcome::Wrote { volume, next_delay_ms } => {
                    assert!((volume - expected).abs() < 1e-9, "volume {volume} != {expected}");
                    assert_eq!(next_delay_ms, 60.0);
                }
                other => panic!("unexpected {other:?}"),
            }
        }
        assert_eq!(c.tick(&mut p), FadeTickOutcome::Completed { volume: 0.0 });
        let expected_volumes = [0.8, 0.6, 0.4, 0.2, 0.0];
        assert_eq!(p.volumes.len(), expected_volumes.len());
        for (actual, expected) in p.volumes.iter().zip(expected_volumes) {
            assert!((actual - expected).abs() < 1e-9);
        }
        assert_eq!(*count.borrow(), 1);
        assert!(!c.is_fading_volume());
        assert!(!c.has_timer());
    }

    #[test]
    fn new_fade_cancels_old_chain_and_releases_old_waiter() {
        let mut c = VolumeFadeController::new();
        let mut p = FakeFadePlatform::new();
        let (count1, cb1) = counter();
        c.fade_volume_to(&mut p, 1.0, 0.0, 300.0, Some(cb1));
        assert_eq!(*count1.borrow(), 0);
        let (count2, cb2) = counter();
        let out = c.fade_volume_to(&mut p, 0.0, 1.0, 150.0, Some(cb2));
        assert_eq!(out, FadeStartOutcome::InProgress);
        assert_eq!(*count1.borrow(), 1);
        assert_eq!(*count2.borrow(), 0);
        // 150ms 三步：首帧 1/3，之后 2/3，1
        assert_eq!(p.volumes, vec![0.8, 1.0 / 3.0]);
        assert_eq!(
            c.tick(&mut p),
            FadeTickOutcome::Wrote { volume: 2.0 / 3.0, next_delay_ms: 60.0 }
        );
        assert_eq!(c.tick(&mut p), FadeTickOutcome::Completed { volume: 1.0 });
        assert_eq!(*count2.borrow(), 1);
        assert!(!c.is_fading_volume());
    }

    #[test]
    fn cancel_releases_waiter_once_and_stale_ticks_do_nothing() {
        let mut c = VolumeFadeController::new();
        let mut p = FakeFadePlatform::new();
        assert!(!c.cancel_volume_fade());
        let (count, cb) = counter();
        c.fade_volume_to(&mut p, 1.0, 0.0, 300.0, Some(cb));
        assert!(c.cancel_volume_fade());
        assert_eq!(*count.borrow(), 1);
        assert!(!c.is_fading_volume());
        assert!(!c.has_timer());
        assert!(!c.cancel_volume_fade());
        let before = p.volumes.len();
        assert_eq!(c.tick(&mut p), FadeTickOutcome::Stale);
        assert_eq!(p.volumes.len(), before);
    }

    #[test]
    fn not_ready_mid_fade_cancels_without_writing_and_resolves() {
        let mut c = VolumeFadeController::new();
        let mut p = FakeFadePlatform::new();
        let (count, cb) = counter();
        c.fade_volume_to(&mut p, 1.0, 0.0, 300.0, Some(cb));
        p.ready = false;
        let before = p.volumes.len();
        assert_eq!(c.tick(&mut p), FadeTickOutcome::CancelledNotReady);
        assert_eq!(p.volumes.len(), before);
        assert_eq!(*count.borrow(), 1);
        assert!(!c.is_fading_volume());
        assert!(!c.has_timer());
    }

    #[test]
    fn fade_out_for_sleep_respects_zero_and_readiness() {
        let mut c = VolumeFadeController::new();
        let mut p = FakeFadePlatform::new();
        assert_eq!(c.fade_out_for_sleep(&mut p, 0.0, 1.0), None);
        p.ready = false;
        assert_eq!(c.fade_out_for_sleep(&mut p, 150.0, 1.0), None);
        assert!(p.volumes.is_empty());
        p.ready = true;
        let out = c.fade_out_for_sleep(&mut p, 150.0, 1.0).unwrap();
        assert_eq!(out, FadeStartOutcome::InProgress);
        assert_eq!(p.volumes, vec![1.0 - 1.0 / 3.0]);
        // 无等待回调也能正常完成
        assert!(matches!(c.tick(&mut p), FadeTickOutcome::Wrote { .. }));
        assert_eq!(c.tick(&mut p), FadeTickOutcome::Completed { volume: 0.0 });
        assert!(!c.is_fading_volume());
    }

    #[test]
    fn zero_length_fade_single_step_even_not_on_integer_grid() {
        let mut c = VolumeFadeController::new();
        let mut p = FakeFadePlatform::new();
        let (count, cb) = counter();
        // 负时长按 buildFadeSteps 归 0 -> 单帧直接写 to
        let out = c.fade_volume_to(&mut p, 0.2, 0.9, -10.0, Some(cb));
        match out {
            FadeStartOutcome::CompletedSingleStep { volume } => assert!((volume - 0.9).abs() < 1e-9),
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(p.volumes.len(), 1);
        assert!((p.volumes[0] - 0.9).abs() < 1e-9);
        assert_eq!(*count.borrow(), 1);
    }
}
