//! 对应原 `src/utils/music.ts`：本地歌曲可用文件路径判定。

use serde_json::Value;

/// 对应原 `getLocalFilePath`：文件存在返回原路径；外部 intent 打开的纯数字路径（`/123`）即使无法 stat 也返回。
pub fn get_local_file_path_with<F>(music_info: &Value, exists_file: F) -> String
where
    F: Fn(&str) -> bool,
{
    let file_path = music_info
        .pointer("/meta/filePath")
        .and_then(Value::as_str)
        .unwrap_or("");
    if file_path.is_empty() {
        return String::new();
    }
    if exists_file(file_path) {
        return file_path.to_string();
    }
    // 对应 /\/\d+$/
    if let Some((_, tail)) = file_path.rsplit_once('/') {
        if !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()) {
            return file_path.to_string();
        }
    }
    String::new()
}
