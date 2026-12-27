//! 对应原 `src/utils/fileNameTemplate.ts`：下载文件名模板（结构化占位符 + 旧中文模板迁移）。

pub const DEFAULT_FILE_NAME_TEMPLATE: &str = "{title} - {artist}";

fn convert_legacy(raw: &str) -> String {
    raw.replace("歌名", "{title}").replace("歌手", "{artist}")
}

fn has_token_raw(raw: &str) -> bool {
    raw.contains("{title}") || raw.contains("{artist}")
}

pub fn normalize_file_name_template(template: Option<&str>) -> String {
    let raw = template.unwrap_or("").trim();
    if raw.is_empty() {
        return DEFAULT_FILE_NAME_TEMPLATE.to_string();
    }
    let converted = convert_legacy(raw);
    if has_token_raw(&converted) {
        converted
    } else {
        DEFAULT_FILE_NAME_TEMPLATE.to_string()
    }
}

pub fn has_file_name_token(template: Option<&str>) -> bool {
    let raw = template.unwrap_or("").trim();
    has_token_raw(&convert_legacy(raw))
}

/// `name` / `singer` 传 None 对应 JS `?? ''`（null/undefined 都变空串）。
pub fn format_file_name_template(
    template: Option<&str>,
    name: Option<&str>,
    singer: Option<&str>,
) -> String {
    normalize_file_name_template(template)
        .replace("{title}", name.unwrap_or(""))
        .replace("{artist}", singer.unwrap_or(""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_and_formats() {
        assert_eq!(normalize_file_name_template(None), DEFAULT_FILE_NAME_TEMPLATE);
        assert_eq!(normalize_file_name_template(Some("  ")), DEFAULT_FILE_NAME_TEMPLATE);
        assert_eq!(normalize_file_name_template(Some("歌名-歌手")), "{title}-{artist}");
        assert_eq!(normalize_file_name_template(Some("fixed")), DEFAULT_FILE_NAME_TEMPLATE);
        assert!(has_file_name_token(Some("{artist}")));
        assert!(has_file_name_token(Some("歌名")));
        assert!(!has_file_name_token(Some("fixed")));
        assert_eq!(format_file_name_template(Some("歌名 - 歌手"), Some("晴天"), Some("周杰伦")), "晴天 - 周杰伦");
        assert_eq!(format_file_name_template(Some("{title}"), None, None), "");
    }
}