//! 对应原 `src/lang/{index.ts,i18n.ts}`：
//! 三语消息表（原样复用基线 JSON）、语言元数据、占位符替换、回退到简体中文与切换语言。

use std::collections::HashMap;
use std::sync::OnceLock;

use serde_json::{Map, Value};

use crate::utils::js::js_string;

const ZH_CN_JSON: &str = include_str!("zh-cn.json");
const ZH_TW_JSON: &str = include_str!("zh-tw.json");
const EN_US_JSON: &str = include_str!("en-us.json");

pub const FALLBACK_LOCALE: &str = "zh_cn";
pub const AVAILABLE_LOCALES: [&str; 3] = ["zh_cn", "zh_tw", "en_us"];

fn parse_locale(json: &str) -> Map<String, Value> {
    serde_json::from_str::<Map<String, Value>>(json).expect("embedded locale JSON must be valid")
}

fn messages_store() -> &'static HashMap<String, Map<String, Value>> {
    static STORE: OnceLock<HashMap<String, Map<String, Value>>> = OnceLock::new();
    STORE.get_or_init(|| {
        let mut map = HashMap::new();
        map.insert("zh_cn".to_string(), parse_locale(ZH_CN_JSON));
        map.insert("zh_tw".to_string(), parse_locale(ZH_TW_JSON));
        map.insert("en_us".to_string(), parse_locale(EN_US_JSON));
        map
    })
}


/// 反向查找：简体中文文案值对应的 i18n 键列表（用于把历史硬编码中文界面迁移为 key 驱动）。
pub fn keys_for_zh_cn_text(value: &str) -> Vec<&'static str> {
    messages_store()
        .get("zh_cn")
        .into_iter()
        .flat_map(|table| table.iter())
        .filter_map(|(key, val)| {
            (val.as_str() == Some(value)).then(|| {
                messages_store()
                    .get("zh_cn")
                    .and_then(|t| t.get_key_value(key))
                    .map(|(k, _)| k.as_str())
            })
        })
        .flatten()
        .collect()
}

/// 对应 `langList`（`index.ts` 去掉 `message`/`fallback` 后的展示元数据）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LangInfo {
    pub name: &'static str,
    pub locale: &'static str,
}

pub fn lang_list() -> Vec<LangInfo> {
    vec![
        LangInfo {
            name: "简体中文",
            locale: "zh_cn",
        },
        LangInfo {
            name: "繁體中文",
            locale: "zh_tw",
        },
        LangInfo {
            name: "English",
            locale: "en_us",
        },
    ]
}

pub fn messages() -> &'static HashMap<String, Map<String, Value>> {
    messages_store()
}

pub fn get_messages(locale: &str) -> Option<&'static Map<String, Value>> {
    messages_store().get(locale)
}

/// 对应 `I18n` 对象；`locale` 可经 `set_language` 切换，消息表来自静态基线 JSON。
#[derive(Debug, Clone)]
pub struct I18n {
    pub locale: String,
    pub fallback_locale: String,
    pub available_locales: Vec<String>,
}

impl I18n {
    pub fn new(locale: &str) -> Self {
        Self {
            locale: locale.to_string(),
            fallback_locale: FALLBACK_LOCALE.to_string(),
            available_locales: AVAILABLE_LOCALES
                .iter()
                .map(|s| s.to_string())
                .collect(),
        }
    }

    pub fn set_language(&mut self, locale: &str) {
        self.locale = locale.to_string();
    }

    /// 对应 `fillMessage(message, vals)`：按 vals 键顺序全局替换 `{key}` 为 JS 字符串值。
    pub fn fill_message(&self, message: &str, vals: Option<&Map<String, Value>>) -> String {
        let mut out = message.to_string();
        if let Some(vals) = vals {
            for (key, val) in vals {
                let text = match val {
                    Value::String(s) => s.clone(),
                    other => js_string(Some(other)),
                };
                out = out.replace(&format!("{{{key}}}"), &text);
            }
        }
        out
    }

    /// 对应 `getMessage(key, val?)`：当前语言缺键时回退 zh_cn，再缺失返回空串。
    pub fn get_message(&self, key: &str, vals: Option<&Map<String, Value>>) -> String {
        let current = get_messages(&self.locale);
        let fallback = get_messages(&self.fallback_locale);
        let raw = current
            .and_then(|m| m.get(key))
            .or_else(|| fallback.and_then(|m| m.get(key)))
            .and_then(Value::as_str)
            .unwrap_or("");
        self.fill_message(raw, vals)
    }

    pub fn t(&self, key: &str) -> String {
        self.get_message(key, None)
    }

    pub fn t_with(&self, key: &str, vals: &Map<String, Value>) -> String {
        self.get_message(key, Some(vals))
    }
}

/// 对应 `createI18n(_locale = locale)`，默认 `zh_cn`。
pub fn create_i18n(locale: &str) -> I18n {
    I18n::new(locale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn locale_files_have_identical_keys_and_string_values() {
        let store = messages_store();
        let zh_cn = &store["zh_cn"];
        // B27 移除 list_name_default 后三语表同为 1099 键。
        assert_eq!(zh_cn.len(), 1099);
        assert!(!zh_cn.contains_key("list_name_default"));
        assert_eq!(zh_cn.get("list_name_temp").and_then(Value::as_str), Some("播放列表"));
        assert_eq!(zh_cn.get("add_to").and_then(Value::as_str), Some("添加列表"));
        for locale in AVAILABLE_LOCALES {
            let table = &store[locale];
            assert_eq!(table.len(), zh_cn.len(), "{locale}");
            for (key, value) in table {
                assert!(value.is_string(), "{locale} {key} must be string");
            }
            for key in zh_cn.keys() {
                assert!(table.contains_key(key), "{locale} missing {key}");
            }
        }
        assert_eq!(lang_list().len(), 3);
        assert_eq!(lang_list().iter().map(|l| l.locale).collect::<Vec<_>>(), AVAILABLE_LOCALES);
    }

    #[test]
    fn reverse_lookup_finds_b27_keys_for_legacy_zh_text() {
        assert!(keys_for_zh_cn_text("取消").contains(&"cancel"));
        assert!(keys_for_zh_cn_text("当前版本：").contains(&"setting_about_current_version"));
        assert!(keys_for_zh_cn_text("绿意盎然").contains(&"theme_green"));
        assert!(keys_for_zh_cn_text("").is_empty());
        assert!(keys_for_zh_cn_text("B27 不存在的硬编码文案").is_empty());
    }

    #[test]
    fn translates_fills_placeholders_and_falls_back() {
        let mut i18n = create_i18n("en_us");
        assert_eq!(i18n.t("agree"), "Sure");
        assert_eq!(i18n.t("missing_key_xyz"), "");

        i18n.set_language("zh_cn");
        let message = i18n.t("dl_error_status_detail");
        let mut vals = Map::new();
        vals.insert("status".into(), json!("下载失败"));
        vals.insert("reason".into(), json!("网络错误"));
        vals.insert("detail".into(), json!(404));
        let filled = i18n.get_message("dl_error_status_detail", Some(&vals));
        assert!(!filled.contains('{'));
        assert!(filled.contains("下载失败"));
        assert!(filled.contains("404"));
        assert!(message.len() > 0);

        // 当前语言表缺失时回退 zh_cn（手动构造仅含 zh_cn 缺失键场景通过不存在键验证空串，
        // 并用 zh_tw 与 en_us 取同键确认两边均有对应文案）。
        let en = create_i18n("en_us");
        assert_eq!(en.get_message("agree", None), "Sure");
        let mut m = Map::new();
        m.insert("a".into(), json!(true));
        m.insert("b".into(), json!("中"));
        assert_eq!(
            en.fill_message("x={a} y={b} z={a}", Some(&m)),
            "x=true y=中 z=true"
        );
    }
}