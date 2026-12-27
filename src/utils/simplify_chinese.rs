//! 对应原 `utils/simplify-chinese-main/index.js`：简繁映射逐字符转换。
//! 映射表由基线 `chinese.js` 原样导出到 `simplify_chinese_data.txt`，保持 1:1 等价。

use std::collections::HashMap;
use std::sync::OnceLock;

static ST_MAP: OnceLock<HashMap<char, char>> = OnceLock::new();

fn st_map() -> &'static HashMap<char, char> {
    ST_MAP.get_or_init(|| {
        let mut map = HashMap::new();
        for line in include_str!("simplify_chinese_data.txt").lines() {
            let mut parts = line.split('\t');
            if let (Some(src), Some(dst)) = (parts.next(), parts.next()) {
                if let (Some(s), Some(d)) = (src.chars().next(), dst.chars().next()) {
                    map.insert(s, d);
                }
            }
        }
        map
    })
}

/// 对应原 `tranditionalize(source)`（原名拼写保留）。
/// JS `for (const char of source)` 按 Unicode 码点遍历；`stMap[char] || char` 未命中保留原字符。
pub fn tranditionalize(source: &str) -> String {
    let map = st_map();
    let mut result = String::with_capacity(source.len());
    for ch in source.chars() {
        result.push(*map.get(&ch).unwrap_or(&ch));
    }
    result
}

/// 原 `utils/index.ts` 以 `langS2T` 名称导出同一函数。
pub fn lang_s2t(source: &str) -> String {
    tranditionalize(source)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_and_keeps_unknown_chars() {
        assert_eq!(tranditionalize("汉字音乐"), "漢字音樂");
        assert_eq!(tranditionalize("abc 123，。"), "abc 123，。");
        assert_eq!(lang_s2t("后来"), "後來");
    }
}
