//! 对应原 `src/utils/dislikeManage.ts`：屏蔽规则解析与内存态（纯逻辑，不依赖存储）。
//!
//! 规则格式：每行 `歌名@歌手` / `歌名` / `@歌手`；名称里的 `@` 会转义为 `#`。

#[derive(Debug, Clone, Copy)]
pub struct SplitChar;

impl SplitChar {
    pub const DISLIKE_NAME: &'static str = "@";
    pub const DISLIKE_NAME_ALIAS: &'static str = "#";
}

#[derive(Debug, Clone, Default)]
pub struct DislikeInfo {
    pub names: std::collections::HashSet<String>,
    pub music_names: std::collections::HashSet<String>,
    pub singer_names: std::collections::HashSet<String>,
    pub rules: String,
}

#[derive(Debug, Clone, Default)]
pub struct DislikeMusicInfo {
    pub name: Option<String>,
    pub singer: Option<String>,
}

fn normalize_part(part: &str) -> String {
    part.replace('@', "#").to_lowercase().trim().to_string()
}

#[derive(Debug, Clone, Default)]
pub struct DislikeManager {
    info: DislikeInfo,
}

impl DislikeManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn info(&self) -> &DislikeInfo {
        &self.info
    }

    pub fn update_dislike_info(&mut self, rules: &str) {
        self.info.names.clear();
        self.info.music_names.clear();
        self.info.singer_names.clear();
        let mut list: Vec<String> = Vec::new();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        for item in rules.split('\n') {
            if item.is_empty() {
                continue;
            }
            let mut parts = item.split('@');
            let raw_name = parts.next().unwrap_or("");
            let raw_singer = parts.next();
            if !raw_name.is_empty() {
                let name = normalize_part(raw_name);
                if let Some(raw_singer) = raw_singer.filter(|s| !s.is_empty()) {
                    let singer = normalize_part(raw_singer);
                    let rule = format!("{name}@{singer}");
                    self.info.names.insert(rule.clone());
                    if seen.insert(rule.clone()) {
                        list.push(rule);
                    }
                } else {
                    self.info.music_names.insert(name.clone());
                    if seen.insert(name.clone()) {
                        list.push(name);
                    }
                }
            } else if let Some(raw_singer) = raw_singer.filter(|s| !s.is_empty()) {
                let singer = normalize_part(raw_singer);
                let rule = format!("@{singer}");
                self.info.singer_names.insert(singer);
                if seen.insert(rule.clone()) {
                    list.push(rule);
                }
            }
        }
        self.info.rules = list.join("\n");
    }

    pub fn add_dislike_info(&mut self, infos: &[DislikeMusicInfo]) -> &DislikeInfo {
        let appended = infos
            .iter()
            .map(|info| {
                format!(
                    "{}{}{}",
                    info.name.as_deref().unwrap_or(""),
                    SplitChar::DISLIKE_NAME,
                    info.singer.as_deref().unwrap_or("")
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let next = format!("{}\n{}", self.info.rules, appended);
        self.update_dislike_info(&next);
        &self.info
    }

    pub fn overwrite_dislike_info(&mut self, rules: &str) -> &DislikeInfo {
        self.update_dislike_info(rules);
        &self.info
    }

    pub fn clear_dislike_info(&mut self) -> &DislikeInfo {
        self.update_dislike_info("");
        &self.info
    }

    pub fn has_dislike(&self, name: Option<&str>, singer: Option<&str>) -> bool {
        let name = normalize_part(name.unwrap_or(""));
        let singer = normalize_part(singer.unwrap_or(""));
        self.info.music_names.contains(&name)
            || self.info.singer_names.contains(&singer)
            || self.info.names.contains(&format!("{name}@{singer}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dedupes_and_matches() {
        let mut mgr = DislikeManager::new();
        mgr.update_dislike_info("A@Singer\nA@Singer\n@bad\ntrack\nName@x@y");
        assert_eq!(mgr.info().rules, "a@singer\n@bad\ntrack\nname@x");
        assert!(mgr.has_dislike(Some("a"), Some("Singer")));
        assert!(mgr.has_dislike(Some("TRACK"), None));
        assert!(mgr.has_dislike(None, Some("bad")));
        assert!(mgr.has_dislike(Some("a"), Some("singer")));
        assert!(!mgr.has_dislike(Some("other"), Some("singer")));
        mgr.add_dislike_info(&[DislikeMusicInfo { name: Some("new".into()), singer: Some("man".into()) }]);
        assert!(mgr.has_dislike(Some("new"), Some("man")));
        mgr.clear_dislike_info();
        assert!(mgr.info().rules.is_empty());
        assert!(!mgr.has_dislike(Some("new"), Some("man")));
    }
}