//! 对应原 `src/core/init/i18n.ts`：
//! 初始化多语言（无效/缺省语言按设备语言或 en_us 回退并写回设置），随后应用语言。

use crate::core::common::{CommonCore, CommonPlatform};
use crate::core::data_store::DataStore;
use crate::lang::{create_i18n, I18n, AVAILABLE_LOCALES};
use serde_json::{Map, Value};

/// 对应 `initI18n(setting)`：
/// 1. 取 `common.langId`；空或不在可用语言列表时读取设备语言小写，匹配则采用，否则 `en_us`，并写回设置；
/// 2. 调用 `clampLanguage` 同等的设置持久化与平台语言应用（`core/common.setLanguage`）；
/// 3. 返回已切到最终语言的 `I18n` 实例（对应 `global.i18n`）。
pub fn init_i18n(
    common: &mut CommonCore,
    store: &DataStore,
    platform: &mut dyn CommonPlatform,
) -> Result<I18n, String> {
    let mut lang = common
        .setting
        .setting
        .get("common.langId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let is_available = |locale: &str| AVAILABLE_LOCALES.contains(&locale);
    if lang.is_empty() || !is_available(&lang) {
        let device_language = platform
            .get_device_language()
            .unwrap_or_default()
            .to_lowercase();
        lang = if !device_language.is_empty() && is_available(&device_language) {
            device_language
        } else {
            "en_us".to_string()
        };
        let mut patch = Map::new();
        patch.insert("common.langId".to_string(), Value::String(lang.clone()));
        common.update_setting(store, &patch)?;
    }
    common.set_language(store, &lang, platform)?;
    let mut i18n = create_i18n(&lang);
    i18n.set_language(&lang);
    Ok(i18n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::common::CommonPlatform;
    use crate::plugins::storage::{MemoryStorage, Storage};
    use serde_json::json;

    struct FakePlatform {
        device: Option<String>,
        applied: Vec<String>,
    }

    impl CommonPlatform for FakePlatform {
        fn apply_language(&mut self, locale: &str) {
            self.applied.push(locale.to_string());
        }
        fn get_device_language(&mut self) -> Option<String> {
            self.device.clone()
        }
    }

    fn make_store() -> DataStore {
        DataStore::new(Storage::new(MemoryStorage::new()))
    }

    #[test]
    fn uses_valid_saved_language_and_applies_it() {
        let store = make_store();
        let mut common = CommonCore::new();
        let mut patch = Map::new();
        patch.insert("common.langId".into(), json!("zh_tw"));
        common.update_setting(&store, &patch).unwrap();
        let mut platform = FakePlatform {
            device: Some("en_us".into()),
            applied: vec![],
        };
        let i18n = init_i18n(&mut common, &store, &mut platform).unwrap();
        assert_eq!(i18n.locale, "zh_tw");
        assert_eq!(platform.applied, vec!["zh_tw"]);
        assert_eq!(common.setting.setting["common.langId"], "zh_tw");
    }

    #[test]
    fn invalid_language_uses_device_then_en_us_fallback() {
        let store = make_store();
        let mut common = CommonCore::new();
        let mut platform = FakePlatform {
            device: Some("ZH_TW".into()),
            applied: vec![],
        };
        let i18n = init_i18n(&mut common, &store, &mut platform).unwrap();
        assert_eq!(i18n.locale, "zh_tw");
        assert_eq!(common.setting.setting["common.langId"], "zh_tw");
        assert_eq!(platform.applied.last().map(String::as_str), Some("zh_tw"));

        let store2 = make_store();
        let mut common = CommonCore::new();
        let mut platform = FakePlatform {
            device: Some("fr_fr".into()),
            applied: vec![],
        };
        let i18n = init_i18n(&mut common, &store2, &mut platform).unwrap();
        assert_eq!(i18n.locale, "en_us");
        assert_eq!(common.setting.setting["common.langId"], "en_us");
    }
}
