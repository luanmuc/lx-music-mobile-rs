//! 对应原 `src/config/sourceAvailability.ts`：音源可用性开关（R89）。
//! Audius（au）上游不稳定，默认在搜索与播放链路均下线；适配器与开关保留。

pub const AUDIUS_SEARCH_ENABLED: bool = false;
pub const AUDIUS_PLAYBACK_ENABLED: bool = false;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceCapability {
    Search,
    Playback,
}

pub fn is_source_enabled(source: &str, capability: SourceCapability) -> bool {
    if source != "au" {
        return true;
    }
    match capability {
        SourceCapability::Search => AUDIUS_SEARCH_ENABLED,
        SourceCapability::Playback => AUDIUS_PLAYBACK_ENABLED,
    }
}

pub fn is_search_source_enabled(source: &str) -> bool {
    is_source_enabled(source, SourceCapability::Search)
}

pub fn is_playback_source_enabled(source: &str) -> bool {
    is_source_enabled(source, SourceCapability::Playback)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audius_is_disabled_and_others_enabled() {
        assert!(!is_search_source_enabled("au"));
        assert!(!is_playback_source_enabled("au"));
        assert!(is_search_source_enabled("kw"));
        assert!(is_playback_source_enabled("wy"));
    }
}