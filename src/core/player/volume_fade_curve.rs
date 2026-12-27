//! 对应原 `src/core/player/volumeFadeCurve.ts`：音量渐变的纯计算层。
//! 本文件只回答「第几帧该是多少音量」，控制器（定时器/取消/generation）在 volumeFade。

use serde_json::Value;

use crate::utils::js::value_to_number;

pub const FADE_STEP_MS: f64 = 60.0;
pub const FADE_DEFAULT_MS: f64 = 300.0;
pub const FADE_CHOICES_MS: [f64; 3] = [150.0, 300.0, 500.0];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FadeStep {
    /// 距渐变开始的毫秒数
    pub at: f64,
    /// 该帧应写入的音量（0–1）
    pub volume: f64,
}

/// 把设置项里的值收敛到合法档位；数字字符串也接受。
pub fn normalize_fade_ms(value: &Value) -> f64 {
    let n = match value {
        Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
        _ => value_to_number(Some(value)),
    };
    if FADE_CHOICES_MS.iter().any(|&choice| choice == n) {
        n
    } else {
        FADE_DEFAULT_MS
    }
}

/// 线性插值；progress 夹在 [0,1]，越界不抛错。
pub fn compute_fade_volume(from: f64, to: f64, progress: f64) -> f64 {
    let p = if progress < 0.0 {
        0.0
    } else if progress > 1.0 {
        1.0
    } else {
        progress
    };
    from + (to - from) * p
}

/// 生成渐变帧序列：末帧精确等于 to；帧数 = ceil(ms / step)，至少 1。
pub fn build_fade_steps(from: f64, to: f64, ms: f64) -> Vec<FadeStep> {
    let total = if ms > 0.0 { ms } else { 0.0 };
    let steps = ((total / FADE_STEP_MS).ceil()).max(1.0);
    let mut out = Vec::new();
    let count = steps as usize;
    for i in 1..=count {
        let i_f = i as f64;
        out.push(FadeStep {
            at: total.min(i_f * FADE_STEP_MS),
            volume: compute_fade_volume(from, to, i_f / steps),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn steps_and_normalization() {
        assert_eq!(normalize_fade_ms(&json!(300)), 300.0);
        assert_eq!(normalize_fade_ms(&json!("150")), 150.0);
        assert_eq!(normalize_fade_ms(&json!(37)), 300.0);
        assert_eq!(normalize_fade_ms(&json!(null)), 300.0);
        let steps = build_fade_steps(0.0, 1.0, 300.0);
        assert_eq!(steps.len(), 5);
        assert_eq!(steps[0].at, 60.0);
        assert_eq!(steps[4].volume, 1.0);
        assert_eq!(build_fade_steps(1.0, 0.0, 0.0), vec![FadeStep { at: 0.0, volume: 0.0 }]);
    }
}