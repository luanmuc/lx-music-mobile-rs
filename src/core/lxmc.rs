//! 对应原版 `utils/tools.ts` 的 `handleReadFile`/`handleSaveFile` 与
//! `Mylist/MyList/listAction.ts` 的 `readListData`/`exportList` 文件格式部分。
//!
//! 桌面版与移动版列表文件 `.lxmc` 为 gzip 压缩的 JSON；`.json` 为未压缩 JSON。
//! 读取时兼容历史上被序列化两次的字符串形式。

use std::fs;
use std::io::{Read, Write};

use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use serde_json::Value;

use crate::utils::music_info::{filter_music_list, to_new_music_info};

/// 原版 `handleSaveFile(path, data)`：JSON 序列化 → gzip 写入目标路径。
pub fn write_lxmc_file(path: &str, data: &Value) -> Result<(), String> {
    let json_text = serde_json::to_string(data).map_err(|e| e.to_string())?;
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(json_text.as_bytes())
        .map_err(|e| e.to_string())?;
    let compressed = encoder.finish().map_err(|e| e.to_string())?;
    fs::write(path, compressed).map_err(|e| e.to_string())
}

/// 原版 `handleReadFile(path)`：`.json` 直接读文本，其余按 gzip 解压后 JSON.parse；
/// 若解析结果不是对象则再尝试一次 JSON.parse（修复旧版双重序列化）。
pub fn read_lxmc_file(path: &str) -> Result<Value, String> {
    let is_json = path.to_lowercase().ends_with(".json");
    let raw = fs::read(path).map_err(|e| e.to_string())?;
    let text = if is_json {
        String::from_utf8(raw).map_err(|e| e.to_string())?
    } else {
        let mut decoder = GzDecoder::new(&raw[..]);
        let mut text = String::new();
        decoder
            .read_to_string(&mut text)
            .map_err(|e| e.to_string())?;
        text
    };
    let mut data: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    if !data.is_object() {
        if let Value::String(inner) = &data {
            if let Ok(parsed) = serde_json::from_str::<Value>(inner) {
                data = parsed;
            }
        }
    }
    Ok(data)
}

/// 原版 `readListData` 的返回：允许的单列表数据或需要提示的文件类型。
#[derive(Debug, Clone, PartialEq)]
pub enum ListPartRead {
    Data(Value),
    UnsupportedType(String),
}

/// 对应 `Mylist/MyList/listAction.ts readListData(path)`：
/// - `playListPart`：旧版结构，歌曲逐条 `toNewMusicInfo` 后 `filterMusicList`；
/// - `playListPart_v2`：新版结构，原样返回 `data`；
/// - 其他类型：返回类型名供 `showImportTip` 弹提示，不导入。
pub fn read_list_part(path: &str) -> Result<ListPartRead, String> {
    let mut config_data = read_lxmc_file(path)?;
    let file_type = config_data
        .get("type")
        .map(|v| match v {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        })
        .unwrap_or_else(|| "undefined".to_string());
    match file_type.as_str() {
        "playListPart" => {
            let Some(data) = config_data.get_mut("data") else {
                return Ok(ListPartRead::Data(Value::Null));
            };
            if let Some(list) = data.get_mut("list").and_then(Value::as_array_mut) {
                let migrated: Vec<Value> = list.iter().map(to_new_music_info).collect();
                *list = filter_music_list(migrated);
            }
            Ok(ListPartRead::Data(data.clone()))
        }
        "playListPart_v2" => Ok(ListPartRead::Data(
            config_data.get("data").cloned().unwrap_or(Value::Null),
        )),
        _ => Ok(ListPartRead::UnsupportedType(file_type)),
    }
}

/// 对应原版 `showImportTip(type)` 的类型分类，返回 i18n key；未知类型返回 `list_import_tip__unknown`。
pub fn import_tip_key(file_type: &str) -> &'static str {
    match file_type {
        "defautlList" | "playList" | "playList_v2" => "list_import_tip__playlist",
        "setting" | "setting_v2" => "list_import_tip__setting",
        "allData" | "allData_v2" => "list_import_tip__alldata",
        "playListPart" | "playListPart_v2" => "list_import_tip__playlist_part",
        _ => "list_import_tip__unknown",
    }
}

/// 对应 `exportList`：`{ type: 'playListPart_v2', data: { ...listInfo, list: 列表歌曲 } }`。
pub fn build_export_list_payload(list_info: &Value, songs: Vec<Value>) -> Value {
    let mut data = list_info.as_object().cloned().unwrap_or_default();
    data.insert("list".to_string(), Value::Array(songs));
    serde_json::json!({
        "type": "playListPart_v2",
        "data": Value::Object(data),
    })
}

/// 对应原版导出文件名 `lx_list_part_${filterFileName(listInfo.name)}.lxmc`。
pub fn export_list_file_path(dir: &str, list_name: &str) -> String {
    let filtered = crate::utils::common::filter_file_name(list_name);
    format!(
        "{}/lx_list_part_{}.lxmc",
        dir.trim_end_matches('/'),
        filtered
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_path(name: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let (stem, ext) = name.rsplit_once('.').unwrap_or((name, "tmp"));
        std::env::temp_dir().join(format!("lxmc_{stem}_{stamp}.{ext}"))
    }

    #[test]
    fn write_and_read_lxmc_roundtrip_and_json_double_serialize() {
        let path = temp_path("roundtrip.lxmc");
        let payload = json!({"type": "playListPart_v2", "data": {"id": "u1", "name": "列表", "list": []}});
        write_lxmc_file(path.to_str().unwrap(), &payload).unwrap();
        assert_eq!(read_lxmc_file(path.to_str().unwrap()).unwrap(), payload);
        let _ = fs::remove_file(&path);

        let json_path = temp_path("double.json");
        let inner = json!({"type": "playListPart_v2", "data": {"id": "u2", "name": "旧", "list": []}});
        fs::write(&json_path, serde_json::to_string(&Value::String(serde_json::to_string(&inner).unwrap())).unwrap()).unwrap();
        assert_eq!(read_lxmc_file(json_path.to_str().unwrap()).unwrap(), inner);
        let _ = fs::remove_file(&json_path);
    }

    #[test]
    fn read_list_part_handles_legacy_and_v2_and_unknown_type() {
        let dir = std::env::temp_dir();
        let legacy_path = temp_path("legacy.json");
        fs::write(
            &legacy_path,
            serde_json::to_string(&json!({
                "type": "playListPart",
                "data": {
                    "id": "u1",
                    "name": "旧列表",
                    "list": [
                        {"songmid": "m1", "name": "A", "singer": null, "source": "kw", "interval": "03:00"},
                        {"songmid": "m1", "name": "重复", "source": "kw"},
                        {"songmid": "m2", "name": "", "source": "kw"},
                        {"songmid": "m3", "name": "本地", "source": "local", "filePath": "/a/b.mp3", "singer": "S"}
                    ]
                }
            }))
            .unwrap(),
        )
        .unwrap();
        let ListPartRead::Data(data) = read_list_part(legacy_path.to_str().unwrap()).unwrap() else {
            panic!("expected data");
        };
        let list = data["list"].as_array().unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0]["id"], "kw_m1");
        assert_eq!(list[0]["singer"], "");
        assert_eq!(list[1]["meta"]["ext"], "mp3");
        let _ = fs::remove_file(&legacy_path);

        let v2_path = temp_path("v2.json");
        let v2_data = json!({"id": "u2", "name": "新", "list": [{"id": "x", "name": "B", "source": "kw"}]});
        fs::write(&v2_path, serde_json::to_string(&json!({"type": "playListPart_v2", "data": v2_data})).unwrap()).unwrap();
        assert_eq!(read_list_part(v2_path.to_str().unwrap()).unwrap(), ListPartRead::Data(v2_data));
        let _ = fs::remove_file(&v2_path);

        let other_path = temp_path("other.json");
        fs::write(&other_path, serde_json::to_string(&json!({"type": "setting", "data": {}})).unwrap()).unwrap();
        assert_eq!(
            read_list_part(other_path.to_str().unwrap()).unwrap(),
            ListPartRead::UnsupportedType("setting".to_string())
        );
        assert_eq!(import_tip_key("setting"), "list_import_tip__setting");
        assert_eq!(import_tip_key("xxx"), "list_import_tip__unknown");
        let _ = fs::remove_file(&other_path);
        let _ = dir;
    }

    #[test]
    fn export_payload_and_human_readable_path() {
        let info = json!({"id": "u1", "name": "a/b:c", "source": "kw", "sourceListId": "1"});
        let payload = build_export_list_payload(&info, vec![json!({"id": "s1"})]);
        assert_eq!(payload["type"], "playListPart_v2");
        assert_eq!(payload["data"]["id"], "u1");
        assert_eq!(payload["data"]["list"][0]["id"], "s1");
        assert_eq!(export_list_file_path("/tmp/out/", "a/b:c"), "/tmp/out/lx_list_part_abc.lxmc");
    }
}
