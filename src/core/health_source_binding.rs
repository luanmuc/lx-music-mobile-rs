//! 对应原 `src/core/healthSourceBinding.ts`：健康页 API 绑定（F19/F60）。
//! 按 provider 的 platforms 顺序优先绑定；没有匹配才回退第一个声明者。纯函数。

use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HealthSourceAction {
    GetHealth,
    Toggle,
    Probe,
    ProbeSource,
    Config,
    Trend,
    HealthEvents,
    ForceQualityProbe,
}

impl HealthSourceAction {
    pub fn as_str(self) -> &'static str {
        match self {
            HealthSourceAction::GetHealth => "getHealth",
            HealthSourceAction::Toggle => "toggle",
            HealthSourceAction::Probe => "probe",
            HealthSourceAction::ProbeSource => "probeSource",
            HealthSourceAction::Config => "config",
            HealthSourceAction::Trend => "trend",
            HealthSourceAction::HealthEvents => "healthEvents",
            HealthSourceAction::ForceQualityProbe => "forceQualityProbe",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindingMatched {
    Platform,
    Explicit,
    Fallback,
}

impl BindingMatched {
    pub fn as_str(self) -> &'static str {
        match self {
            BindingMatched::Platform => "platform",
            BindingMatched::Explicit => "explicit",
            BindingMatched::Fallback => "fallback",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HealthSourceBinding {
    pub source_id: String,
    pub action: HealthSourceAction,
    pub matched: BindingMatched,
}

/// 以「API 键顺序 + 是否导出某 action」的查询闭包做绑定，等价于原版 `Object.keys(apis).find(...)`。
pub fn bind_health_source_with<F>(
    api_order: Option<&[String]>,
    action: HealthSourceAction,
    source_id: Option<&str>,
    platforms: Option<&[String]>,
    has_action: F,
) -> Option<HealthSourceBinding>
where
    F: Fn(&str, &str) -> bool,
{
    let api_order = api_order?;
    let action_name = action.as_str();
    if let Some(id) = source_id.filter(|id| !id.is_empty()) {
        if has_action(id, action_name) {
            return Some(HealthSourceBinding {
                source_id: id.to_string(),
                action,
                matched: BindingMatched::Explicit,
            });
        }
    }
    if let Some(platforms) = platforms {
        for platform in platforms {
            if !platform.is_empty() && has_action(platform, action_name) {
                return Some(HealthSourceBinding {
                    source_id: platform.clone(),
                    action,
                    matched: BindingMatched::Platform,
                });
            }
        }
    }
    api_order
        .iter()
        .find(|id| has_action(id, action_name))
        .map(|id| HealthSourceBinding {
            source_id: id.clone(),
            action,
            matched: BindingMatched::Fallback,
        })
}

/// 以序列化后的 API 表（对象含 action 键表示已导出；null 表示未导出）做绑定。
pub fn bind_health_source(
    apis: Option<&Map<String, Value>>,
    action: HealthSourceAction,
    source_id: Option<&str>,
    platforms: Option<&[String]>,
) -> Option<HealthSourceBinding> {
    let apis = apis?;
    let order: Vec<String> = apis.keys().cloned().collect();
    bind_health_source_with(Some(&order), action, source_id, platforms, |id, action| {
        apis.get(id)
            .and_then(Value::as_object)
            .map(|obj| matches!(obj.get(action), Some(v) if !v.is_null()))
            .unwrap_or(false)
    })
}

/// 原生 Rust 侧常用形态：`apis[source_id]` 是它导出的 action 集合。
pub fn bind_health_source_actions(
    apis: Option<&HashMap<String, HashSet<HealthSourceAction>>>,
    action: HealthSourceAction,
    source_id: Option<&str>,
    platforms: Option<&[String]>,
) -> Option<HealthSourceBinding> {
    let apis = apis?;
    // HashMap 无稳定插入顺序：原版回退依赖 Object.keys 的声明顺序，原生调用方若需严格
    // fallback 顺序应改用 bind_health_source_with 显式传 api_order。
    let mut keys: Vec<&String> = apis.keys().collect();
    keys.sort();
    let order: Vec<String> = keys.into_iter().cloned().collect();
    bind_health_source_with(Some(&order), action, source_id, platforms, |id, _| {
        apis.get(id).map(|set| set.contains(&action)).unwrap_or(false)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn binding_priority_explicit_platform_fallback() {
        let apis = Map::new();
        let mut apis = apis;
        apis.insert("a".into(), json!({"toggle": true}));
        apis.insert("b".into(), json!({"toggle": true, "probe": true}));
        let platforms = vec!["missing".to_string(), "b".to_string()];
        let r = bind_health_source(Some(&apis), HealthSourceAction::Toggle, Some("a"), Some(&platforms)).unwrap();
        assert_eq!(r.source_id, "a");
        assert_eq!(r.matched, BindingMatched::Explicit);
        let r = bind_health_source(Some(&apis), HealthSourceAction::Probe, Some("a"), Some(&platforms)).unwrap();
        assert_eq!(r.source_id, "b");
        assert_eq!(r.matched, BindingMatched::Platform);
        let r = bind_health_source(Some(&apis), HealthSourceAction::Config, None, None);
        assert!(r.is_none());
        let r = bind_health_source(Some(&apis), HealthSourceAction::Toggle, None, None).unwrap();
        assert_eq!(r.source_id, "a");
        assert_eq!(r.matched, BindingMatched::Fallback);
        assert!(bind_health_source(None, HealthSourceAction::Toggle, Some("a"), None).is_none());
    }
}