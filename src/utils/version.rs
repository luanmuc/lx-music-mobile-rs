//! 对应原 `src/utils/index.ts` 中 `compareVer` 的等价实现。

fn fix_non_numeric(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        if ch.is_ascii_digit() || ch == '.' {
            out.push(ch);
        } else {
            let lowered = ch.to_lowercase().next().unwrap_or(ch);
            let code = (lowered as i64) - 2_147_483_647_i64;
            out.push('.');
            out.push_str(&code.to_string());
            out.push('.');
        }
    }
    out
}

/// JS `~~x`（ToInt32）的等价实现，用于 `compareVer` 对版本片段的取整。
fn js_to_int32(text: &str) -> i32 {
    let t = text.trim();
    if t.is_empty() {
        return 0;
    }
    let n = t.parse::<f64>().unwrap_or(0.0);
    if !n.is_finite() {
        return 0;
    }
    let trunc = n.trunc();
    // ToUint32：模 2^32，再按有符号解释。
    let wrapped = trunc.rem_euclid(4_294_967_296.0) as u64;
    wrapped as u32 as i32
}

/// 与原 `compareVer(currentVer, targetVer)` 完全一致的版本比较：
/// 非数字字符转为基于 charCode 的负数段，再逐段 int32 比较。
pub fn compare_ver(current_ver: &str, target_ver: &str) -> i32 {
    let current_arr: Vec<String> = fix_non_numeric(current_ver).split('.').map(|s| s.to_string()).collect();
    let target_arr: Vec<String> = fix_non_numeric(target_ver).split('.').map(|s| s.to_string()).collect();
    let c = current_arr.len().max(target_arr.len());
    for i in 0..c {
        let current = current_arr.get(i).map(|s| js_to_int32(s)).unwrap_or(0);
        let target = target_arr.get(i).map(|s| js_to_int32(s)).unwrap_or(0);
        if current > target {
            return 1;
        } else if current < target {
            return -1;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_baseline_semantics() {
        assert_eq!(compare_ver("2.0", "2.0"), 0);
        assert_eq!(compare_ver("1.9.4-b24", "1.9.4-b24"), 0);
        assert_eq!(compare_ver("1.9.4-b24", "1.9.4-b23"), 1);
        assert_eq!(compare_ver("1.9.1-b31", "1.9.1-b32"), -1);
        assert_eq!(compare_ver("2.0", "1.9.4"), 1);
        assert_eq!(compare_ver("1.9.4", "1.10.0"), -1);
        assert_eq!(compare_ver("2.1", "2.1"), 0);
        assert_eq!(compare_ver("2.0", "2.1"), -1);
        assert_eq!(compare_ver("2.4", "2.4"), 0);
        // 原版把非数字字符编译成负段，因此前缀 v 会被视为更低的版本
        assert_eq!(compare_ver("v1.0.0", "1.0.0"), -1);
    }
}