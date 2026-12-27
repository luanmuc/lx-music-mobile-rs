//! 对应 B27 `src/screens/PlayDetail/components/PlayLine.tsx` 与
//! `src/screens/PlayDetail/{Vertical,Horizontal}/Lyric.tsx` 的歌词拖动进度线状态机：
//! - 用户拖动/滚动歌词时暂停自动滚动并显示 40% 高度处的虚线进度线；
//! - 停止拖动后 3 秒隐藏进度线；若正在播放则重新滚动回当前歌词行；
//! - 进度线文案使用原版 `formatPlayTime2`（分钟不折小时、向下取整）。

/// 原版 `setTimeout(..., 3000)`：停止拖动后进度线保留 3 秒再隐藏。
pub const PLAY_LINE_HIDE_DELAY_MS: i64 = 3000;
/// Slint Flickable 只暴露 `flicked`（每次滚动变化）而没有拖动结束事件；
/// 以连续滚动停止 250ms 作为一次拖动结束的判定窗口。
pub const DRAG_END_IDLE_MS: i64 = 250;
/// 原版 PlayLine 目标行取 `contentOffset.y + viewportHeight * 0.4`。
pub const PLAY_LINE_VIEWPORT_RATIO: f32 = 0.4;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LyricRowBox {
    /// 行顶部在滚动内容坐标系中的 y（已包含顶部占位 space）。
    pub y: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LyricPlayLineTick {
    None,
    /// 3 秒隐藏计时到期：进度线隐藏、恢复自动滚动；调用方在播放中时触发滚回当前行。
    ResumeScroll,
}

#[derive(Debug, Default)]
pub struct LyricPlayLineState {
    pub generation: u64,
    pub rows: Vec<Option<LyricRowBox>>,
    pub dragging: bool,
    pub last_scroll_ms: i64,
    pub hide_at_ms: i64,
    pub visible: bool,
    pub target_line: Option<usize>,
    pub target_ms: i64,
}

impl LyricPlayLineState {
    /// 换歌/歌词内容更新时清空布局信息与拖动状态（对应 Lyric.tsx lyricLines 变更 effect）。
    pub fn reset_lyrics(&mut self, row_count: usize, generation: u64) {
        self.generation = generation;
        self.rows.clear();
        self.rows.resize(row_count, None);
        self.dragging = false;
        self.last_scroll_ms = 0;
        self.hide_at_ms = 0;
        self.visible = false;
        self.target_line = None;
        self.target_ms = 0;
    }

    /// Slint 歌词行布局回报（行 y/height，逻辑像素）。
    pub fn set_row_metrics(&mut self, index: usize, y: f32, height: f32) {
        if index >= self.rows.len() {
            self.rows.resize(index + 1, None);
        }
        self.rows[index] = Some(LyricRowBox { y, height });
    }

    /// 自动滚动暂停区间：拖动中或停止拖动后的 3 秒等待期（原版 `isPauseScrollRef`）。
    pub fn is_scroll_paused(&self) -> bool {
        self.dragging || self.hide_at_ms > 0
    }

    /// 用户滚动/拖动歌词（Slint `flicked`）：暂停自动滚动、显示进度线并计算目标行。
    /// 返回目标行时间（毫秒）；无歌词时对应原版 `?? 0`。
    pub fn on_user_scroll(
        &mut self,
        now_ms: i64,
        content_y: f32,
        viewport_height: f32,
        line_times_ms: &[f64],
        progress_enabled: bool,
    ) -> i64 {
        self.dragging = true;
        self.last_scroll_ms = now_ms;
        self.hide_at_ms = 0;
        self.visible = progress_enabled;
        self.target_line = target_line_for_scroll(&self.rows, content_y, viewport_height)
            .filter(|idx| *idx < line_times_ms.len());
        self.target_ms = self
            .target_line
            .and_then(|idx| line_times_ms.get(idx))
            .map(|ms| ms.max(0.0).round() as i64)
            .unwrap_or(0);
        self.target_ms
    }

    /// 主循环 120ms 驱动：拖动停止 250ms 后开始 3 秒隐藏计时；到期返回 ResumeScroll。
    pub fn tick(&mut self, now_ms: i64) -> LyricPlayLineTick {
        if self.dragging {
            if now_ms - self.last_scroll_ms >= DRAG_END_IDLE_MS {
                self.dragging = false;
                self.hide_at_ms = now_ms + PLAY_LINE_HIDE_DELAY_MS;
            }
            return LyricPlayLineTick::None;
        }
        if self.hide_at_ms > 0 && now_ms >= self.hide_at_ms {
            self.hide_at_ms = 0;
            self.visible = false;
            return LyricPlayLineTick::ResumeScroll;
        }
        LyricPlayLineTick::None
    }

    /// 点击进度线播放按钮：隐藏进度线并返回目标时间毫秒。
    /// 原版仅 `playLineRef.current?.setVisible(false)`，暂停计时仍继续到 3 秒结束。
    pub fn on_playline_click(&mut self) -> i64 {
        self.visible = false;
        self.target_ms.max(0)
    }
}

/// 原版 PlayLine：`offset = contentOffset.y + layoutMeasurement.height * 0.4`，
/// 从顶部 space 起累加行高，首个 `lineOffset >= offset` 的行即目标行；都没有则取最后一行。
/// 这里行 y 已包含顶部 space，等价比较 `row.y + row.height >= offset`。
pub fn target_line_for_scroll(
    rows: &[Option<LyricRowBox>],
    content_y: f32,
    viewport_height: f32,
) -> Option<usize> {
    let offset = content_y.max(0.0) + viewport_height.max(0.0) * PLAY_LINE_VIEWPORT_RATIO;
    let mut last_measured = None;
    for (idx, row) in rows.iter().enumerate() {
        let Some(row) = row else { continue };
        last_measured = Some(idx);
        if row.y + row.height >= offset {
            return Some(idx);
        }
    }
    last_measured
}

/// 原版 `formatPlayTime2`：`Math.trunc(time/60)` 分钟 + `Math.trunc(time%60)` 秒，
/// 小时不单独折叠（3600 秒显示 `60:00`）。
pub fn format_play_line_time(seconds: f64) -> String {
    let seconds = if seconds.is_finite() && seconds > 0.0 { seconds } else { 0.0 };
    let m = (seconds / 60.0).trunc() as u64;
    let s = (seconds % 60.0).trunc() as u64;
    format!("{m:02}:{s:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_line_uses_40_percent_viewport_and_row_boxes() {
        let rows = vec![
            Some(LyricRowBox { y: 100.0, height: 50.0 }),
            Some(LyricRowBox { y: 150.0, height: 50.0 }),
            Some(LyricRowBox { y: 200.0, height: 50.0 }),
        ];
        // offset = 0 + 400 * 0.4 = 160 -> 第二行 (150+50=200 >= 160)
        assert_eq!(target_line_for_scroll(&rows, 0.0, 400.0), Some(1));
        // offset = 50 + 160 = 210 -> 第三行 (200+50=250 >= 210)
        assert_eq!(target_line_for_scroll(&rows, 50.0, 400.0), Some(2));
        // 超过所有行 -> 最后一行
        assert_eq!(target_line_for_scroll(&rows, 500.0, 400.0), Some(2));
        // 空列表 -> None
        assert_eq!(target_line_for_scroll(&[], 0.0, 400.0), None);
        // 跳过未测量行，保持原版按已布局行累加
        let sparse = vec![None, Some(LyricRowBox { y: 100.0, height: 20.0 }), None];
        assert_eq!(target_line_for_scroll(&sparse, 0.0, 100.0), Some(1));
    }

    #[test]
    fn drag_pauses_scroll_shows_playline_then_hides_after_3s() {
        let mut state = LyricPlayLineState::default();
        state.reset_lyrics(3, 7);
        state.set_row_metrics(0, 100.0, 50.0);
        state.set_row_metrics(1, 150.0, 50.0);
        state.set_row_metrics(2, 200.0, 50.0);
        let times = [10_000.0, 20_000.0, 30_000.0];
        let target_ms = state.on_user_scroll(1_000, 50.0, 400.0, &times, true);
        assert_eq!(target_ms, 30_000);
        assert_eq!(state.target_line, Some(2));
        assert!(state.visible);
        assert!(state.dragging);
        assert!(state.is_scroll_paused());

        // 拖动尚未停止 250ms：保持暂停与显示
        assert_eq!(state.tick(1_200), LyricPlayLineTick::None);
        assert!(state.dragging);
        assert!(state.is_scroll_paused());

        // 拖动停止 250ms：开始 3 秒隐藏计时，仍保持暂停
        assert_eq!(state.tick(1_300), LyricPlayLineTick::None);
        assert!(!state.dragging);
        assert_eq!(state.hide_at_ms, 4_300);
        assert!(state.is_scroll_paused());
        assert!(state.visible);

        // 未到 3 秒
        assert_eq!(state.tick(4_299), LyricPlayLineTick::None);
        assert!(state.visible);
        // 到期：隐藏并恢复自动滚动
        assert_eq!(state.tick(4_300), LyricPlayLineTick::ResumeScroll);
        assert!(!state.visible);
        assert!(!state.is_scroll_paused());
        assert_eq!(state.tick(4_500), LyricPlayLineTick::None);
    }

    #[test]
    fn progress_setting_off_keeps_drag_pause_without_showing_playline() {
        let mut state = LyricPlayLineState::default();
        state.reset_lyrics(1, 1);
        state.set_row_metrics(0, 100.0, 50.0);
        let times = [5_000.0];
        let target = state.on_user_scroll(1_000, 0.0, 400.0, &times, false);
        assert_eq!(target, 5_000);
        assert!(!state.visible);
        assert!(state.is_scroll_paused());
        assert_eq!(state.tick(1_300), LyricPlayLineTick::None);
        assert_eq!(state.tick(4_300), LyricPlayLineTick::ResumeScroll);
    }

    #[test]
    fn playline_click_hides_and_returns_target_time() {
        let mut state = LyricPlayLineState::default();
        state.reset_lyrics(2, 1);
        state.set_row_metrics(0, 100.0, 50.0);
        state.set_row_metrics(1, 150.0, 50.0);
        let times = [1_500.0, 65_900.0];
        let target = state.on_user_scroll(1_000, 100.0, 400.0, &times, true);
        assert_eq!(target, 65_900);
        assert!(state.visible);
        assert_eq!(state.on_playline_click(), 65_900);
        assert!(!state.visible);
        // 3 秒暂停计时仍保留，到期恢复自动滚动
        assert_eq!(state.tick(1_300), LyricPlayLineTick::None);
        assert!(state.is_scroll_paused());
        assert_eq!(state.tick(4_300), LyricPlayLineTick::ResumeScroll);
    }

    #[test]
    fn format_play_time2_matches_b27_truncation() {
        assert_eq!(format_play_line_time(0.0), "00:00");
        assert_eq!(format_play_line_time(5.9), "00:05");
        assert_eq!(format_play_line_time(65.9), "01:05");
        assert_eq!(format_play_line_time(3600.5), "60:00");
        assert_eq!(format_play_line_time(-3.0), "00:00");
        // 无歌词时目标时间回落 0（原版 lyricLines[target]?.time ?? 0）
        let mut state = LyricPlayLineState::default();
        state.reset_lyrics(0, 1);
        assert_eq!(state.on_user_scroll(1_000, 0.0, 400.0, &[], true), 0);
        assert_eq!(state.target_line, None);
    }
}
