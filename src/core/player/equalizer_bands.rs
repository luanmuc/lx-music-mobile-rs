//! 对应原 `src/core/player/equalizerBands.ts`：均衡器档位的纯计算层。
//! 存储格式：逗号分隔的毫贝值，如 `"-300,0,0,200,500"`。

use serde_json::Value;

use crate::utils::js::{math_round, parse_float};

pub const EQ_BAND_COUNT: usize = 5;
pub const EQ_LEVEL_MIN: f64 = -1500.0;
pub const EQ_LEVEL_MAX: f64 = 1500.0;
pub const EQ_BANDS_DEFAULT: &str = "0,0,0,0,0";

fn clamp_level(value: &Value) -> i32 {
    let num = match value {
        Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
        Value::String(s) => parse_float(s),
        _ => f64::NAN,
    };
    if !num.is_finite() {
        return 0;
    }
    if num < EQ_LEVEL_MIN {
        return EQ_LEVEL_MIN as i32;
    }
    if num > EQ_LEVEL_MAX {
        return EQ_LEVEL_MAX as i32;
    }
    math_round(num) as i32
}

/// 解析成固定 EQ_BAND_COUNT 项（不足补 0，非法项归 0）；非字符串输入视为空。
pub fn parse_bands(csv: Option<&str>) -> [i32; EQ_BAND_COUNT] {
    let raw: Vec<&str> = csv.map(|s| s.split(',').collect()).unwrap_or_default();
    let mut res = [0i32; EQ_BAND_COUNT];
    for (i, slot) in res.iter_mut().enumerate() {
        *slot = raw.get(i).map(|s| clamp_level(&Value::String((*s).to_string()))).unwrap_or(0);
    }
    res
}

/// 归一化成可直接写进原生的 CSV（恒为 EQ_BAND_COUNT 项、恒在合法区间）。
pub fn normalize_bands_csv(csv: Option<&str>) -> String {
    parse_bands(csv).iter().map(|v| v.to_string()).collect::<Vec<_>>().join(",")
}

/// 由电平数组生成 CSV（UI 保存时用）。
pub fn serialize_bands(levels: &[Value]) -> String {
    let mut out = Vec::with_capacity(EQ_BAND_COUNT);
    for i in 0..EQ_BAND_COUNT {
        let level = levels.get(i).map(clamp_level).unwrap_or(0);
        out.push(level.to_string());
    }
    out.join(",")
}

/// 是否全部归零（UI 用来判断「重置」是否可用）。
pub fn is_flat_bands(csv: Option<&str>) -> bool {
    parse_bands(csv).iter().all(|&v| v == 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_clamps_and_serializes() {
        assert_eq!(parse_bands(Some("-300, 2000, bad, 1.5")), [-300, 1500, 0, 2, 0]);
        assert_eq!(normalize_bands_csv(Some("")), EQ_BANDS_DEFAULT);
        assert_eq!(serialize_bands(&[json!("-300"), json!(0), json!(0), json!(200), json!(500)]), "-300,0,0,200,500");
        assert!(is_flat_bands(Some("0,0,0,0,0")));
        assert!(!is_flat_bands(Some("0,1,0,0,0")));
        assert!(is_flat_bands(None));
    }
}