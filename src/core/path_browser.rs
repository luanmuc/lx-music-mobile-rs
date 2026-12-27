//! 对应原版 `components/common/ChoosePath` 与 `utils/fs.ts` 的内置文件选择器核心：
//! 目录读取/过滤/排序、上级目录栈、新建文件夹、路径校验与文件大小/时间显示。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::utils::common::date_format_ms;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathItem {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub mtime_ms: i64,
    pub desc: String,
    pub size_text: String,
    pub disabled: bool,
}

/// 对应原版 `sizeFormate(size)`（utils/common.ts）：保留两位小数 + KiB/MiB 单位。
pub fn size_formate(size: u64) -> String {
    if size == 0 {
        return "0 B".to_string();
    }
    let units = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut number = (size as f64).log(1024.0).floor() as i32;
    if number < 0 {
        number = 0;
    }
    if number as usize >= units.len() {
        number = (units.len() - 1) as i32;
    }
    format!(
        "{:.2} {}",
        size as f64 / 1024f64.powi(number),
        units[number as usize]
    )
}

fn ext_matches(name: &str, filter: &[String]) -> bool {
    if filter.is_empty() {
        return true;
    }
    let lower = name.to_lowercase();
    filter.iter().any(|ext| {
        let lower_ext = ext.to_lowercase();
        lower.ends_with(&format!(".{lower_ext}"))
    })
}

fn first_char_code(name: &str) -> u32 {
    name.chars().next().map(|c| c as u32).unwrap_or(0)
}

/// 对应 `ChoosePath/List.tsx handleReadDir`：
/// - 文件按 `filter` 扩展名过滤（大小写不敏感）；
/// - 按名称首字符编码升序排序；
/// - 目录在前、文件在后（稳定排序）；
/// - `dirOnly` 时所有文件标 `disabled`。
pub fn browse_dir(
    path: &str,
    dir_only: bool,
    filter: &[String],
) -> Result<Vec<PathItem>, String> {
    let entries = fs::read_dir(path).map_err(|e| e.to_string())?;
    let mut items: Vec<PathItem> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let item_path = entry.path().to_string_lossy().to_string();
        let meta = match fs::metadata(&item_path) {
            Ok(meta) => meta,
            Err(_) => continue,
        };
        let is_dir = meta.is_dir();
        let is_file = meta.is_file();
        if !is_dir && !is_file {
            continue;
        }
        if is_file && !ext_matches(&name, filter) {
            continue;
        }
        let size = if is_dir { 0 } else { meta.len() };
        let mtime_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let desc = if mtime_ms > 0 {
            date_format_ms(mtime_ms, "Y-M-D h:m:s")
        } else {
            String::new()
        };
        items.push(PathItem {
            name,
            path: item_path,
            is_dir,
            size,
            mtime_ms,
            desc,
            size_text: if is_dir {
                String::new()
            } else {
                size_formate(size)
            },
            disabled: dir_only && is_file,
        });
    }
    items.sort_by_key(|item| first_char_code(&item.name));
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    for item in items {
        if item.is_dir {
            dirs.push(item);
        } else {
            files.push(item);
        }
    }
    dirs.extend(files);
    Ok(dirs)
}

/// 打开存储路径弹窗的路径合法性：允许 `content://`，或 `/` 开头且不含非法字符（`/` 除外）。
pub fn validate_storage_path_input(raw: &str) -> Result<(), &'static str> {
    let text = raw.trim();
    if text.is_empty() {
        return Ok(());
    }
    if text.starts_with("content://") {
        return Ok(());
    }
    if !text.starts_with('/')
        || text
            .chars()
            .any(|c| matches!(c, '\\' | ':' | '*' | '?' | '#' | '"' | '<' | '>' | '|'))
    {
        return Err("open_storage_error_tip");
    }
    Ok(())
}

/// 校验路径是否可读（对应 `stat(text).canRead` 的可用性检查）。
pub fn is_readable_path(path: &str) -> bool {
    fs::read_dir(path).is_ok() || fs::File::open(path).is_ok()
}

/// 新建文件夹名称校验：`/[\\/:*?#"<>|]/` 命中即非法。
pub fn validate_new_folder_name(raw: &str) -> Result<String, &'static str> {
    let text = raw.trim();
    if text.is_empty() {
        return Err("empty");
    }
    if text
        .chars()
        .any(|c| matches!(c, '\\' | '/' | ':' | '*' | '?' | '#' | '"' | '<' | '>' | '|'))
    {
        return Err("create_new_folder_error_tip");
    }
    Ok(text.to_string())
}

/// 对应 `NewFolderModal handleConfirmNewFolderAlert` 的 `mkdir(`${path}/${text}`)`。
pub fn create_folder(parent: &str, name: &str) -> Result<String, String> {
    let dir = Path::new(parent).join(name);
    fs::create_dir(&dir).map_err(|e| e.to_string())?;
    Ok(dir.to_string_lossy().to_string())
}

/// 对应原版 `extname`（utils/fs.ts）：末个 `.` 在索引 > 0 时取后缀。
pub fn extname(name: &str) -> String {
    match name.rfind('.') {
        Some(idx) if idx > 0 => name[idx + 1..].to_string(),
        _ => String::new(),
    }
}

/// 对应 `header` 中 `getExternalStoragePaths()`：列出可读的存储根目录。
/// Android 通过平台桥读取；桌面/测试回退到 `LX_EXTERNAL_STORAGE` 或 `$HOME`。
pub fn external_storage_roots() -> Vec<String> {
    #[cfg(target_os = "android")]
    {
        let roots = crate::plugins::permissions::external_storage_roots();
        if !roots.is_empty() {
            return roots;
        }
    }
    if let Ok(custom) = std::env::var("LX_EXTERNAL_STORAGE") {
        if !custom.is_empty() {
            return vec![custom];
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.is_empty() {
            return vec![home];
        }
    }
    vec!["/".to_string()]
}

/// 对应 `RNFS.DownloadDirectoryPath`（下载目录默认根）。
pub fn download_directory_path() -> String {
    #[cfg(target_os = "android")]
    {
        return "/storage/emulated/0/Download".to_string();
    }
    #[cfg(not(target_os = "android"))]
    {
        std::env::var("LX_DOWNLOAD_DIR")
            .ok()
            .filter(|s| !s.is_empty())
            .or_else(|| {
                std::env::var("HOME")
                    .ok()
                    .filter(|s| !s.is_empty())
                    .map(|h| format!("{h}/Download"))
            })
            .unwrap_or_else(|| "/tmp/Download".to_string())
    }
}

/// 对应原版 `scanDownloadDir` 默认目录 `${DownloadDirectoryPath}/lx-music/music`。
pub fn default_download_music_dir() -> String {
    format!("{}/lx-music/music", download_directory_path())
}

/// 返回路径的父目录字符串；根目录无父目录。
pub fn parent_dir(path: &str) -> Option<String> {
    let p = PathBuf::from(path);
    p.parent().map(|parent| {
        if parent.as_os_str().is_empty() {
            "/".to_string()
        } else {
            parent.to_string_lossy().to_string()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("path_browser_{tag}_{stamp}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn browse_filters_sorts_dirs_first_and_marks_disabled_for_dir_only() {
        let dir = temp_dir("browse");
        fs::create_dir_all(dir.join("zDir")).unwrap();
        fs::create_dir_all(dir.join("aDir")).unwrap();
        fs::write(dir.join("b.lxmc"), b"12345").unwrap();
        fs::write(dir.join("a.json"), b"1").unwrap();
        fs::write(dir.join("c.txt"), b"123").unwrap();
        let items = browse_dir(
            dir.to_str().unwrap(),
            true,
            &["json".to_string(), "lxmc".to_string(), "bin".to_string()],
        )
        .unwrap();
        assert_eq!(items.len(), 4);
        assert_eq!(items[0].name, "aDir");
        assert_eq!(items[1].name, "zDir");
        assert_eq!(items[2].name, "a.json");
        assert_eq!(items[3].name, "b.lxmc");
        assert!(items[2].disabled);
        assert!(items[3].disabled);
        assert_eq!(items[3].size_text, "5.00 B");
        let items_file = browse_dir(dir.to_str().unwrap(), false, &[]).unwrap();
        assert!(!items_file[2].disabled);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn folder_creation_and_validation_matches_original_rules() {
        assert_eq!(validate_new_folder_name("  "), Err("empty"));
        assert_eq!(
            validate_new_folder_name("a/b"),
            Err("create_new_folder_error_tip")
        );
        assert_eq!(validate_new_folder_name(" 新文件夹 "), Ok("新文件夹".to_string()));
        let dir = temp_dir("mkdir");
        let created = create_folder(dir.to_str().unwrap(), "新文件夹").unwrap();
        assert!(Path::new(&created).is_dir());
        assert!(create_folder(dir.to_str().unwrap(), "新文件夹").is_err());
        assert_eq!(
            validate_storage_path_input("relative/path"),
            Err("open_storage_error_tip")
        );
        assert_eq!(validate_storage_path_input("/storage/emulated/0"), Ok(()));
        assert_eq!(validate_storage_path_input("content://tree/primary"), Ok(()));
        assert_eq!(validate_storage_path_input(""), Ok(()));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn size_format_and_parent_helpers() {
        assert_eq!(size_formate(0), "0 B");
        assert_eq!(size_formate(1024), "1.00 KiB");
        assert_eq!(size_formate(1536), "1.50 KiB");
        assert_eq!(size_formate(1024 * 1024 * 2), "2.00 MiB");
        assert_eq!(parent_dir("/storage/emulated/0/Download"), Some("/storage/emulated/0".to_string()));
        assert_eq!(parent_dir("/"), None);
        assert_eq!(extname("a.mp3"), "mp3");
        assert_eq!(extname(".hidden"), "");
    }
}
