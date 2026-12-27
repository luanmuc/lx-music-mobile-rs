//! 对应原 `src/core/player/pitch.ts`：音高（pitch）取值域与夹取。

use serde_json::Value;

use crate::utils::js::parse_float;

pub const PITCH_MIN: f64 = 0.5;
pub const PITCH_MAX: f64 = 2.0;
pub const PITCH_DEFAULT: f64 = 1.0;

/// 非法值（NaN / 非数字 / 字符串脏值）一律回落到 1.0，绝不把 NaN 写进原生。
pub fn normalize_pitch(value: &Value) -> f64 {
    let num = match value {
        Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
        Value::String(s) => parse_float(s),
        _ => f64::NAN,
    };
    if !num.is_finite() {
        return PITCH_DEFAULT;
    }
    if num < PITCH_MIN {
        return PITCH_MIN;
    }
    if num > PITCH_MAX {
        return PITCH_MAX;
    }
    num
}

/// 是否为默认音高（面板上用来判断要不要显示「重置」的高亮态）
pub fn is_default_pitch(value: &Value) -> bool {
    normalize_pitch(value) == PITCH_DEFAULT
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn clamps_and_falls_back() {
        assert_eq!(normalize_pitch(&json!(0.1)), 0.5);
        assert_eq!(normalize_pitch(&json!(3)), 2.0);
        assert_eq!(normalize_pitch(&json!("1.25")), 1.25);
        assert_eq!(normalize_pitch(&json!("bad")), 1.0);
        assert_eq!(normalize_pitch(&json!(null)), 1.0);
        assert!(is_default_pitch(&json!(1)));
        assert!(!is_default_pitch(&json!(1.5)));
    }
}