//! 对应原 `src/utils/index.ts` 中音乐信息结构转换与过滤函数：
//! `toNewMusicInfo` / `toOldMusicInfo` / `fixNewMusicInfoQuality` / `filterMusicList` / `deduplicationList`。

use std::collections::HashSet;
use std::sync::OnceLock;

use regex::Regex;
use serde_json::{json, Map, Value};

use crate::utils::js::js_string;

fn copy_opt(from: &Map<String, Value>, from_key: &str, to: &mut Map<String, Value>, to_key: &str) {
    if let Some(value) = from.get(from_key) {
        to.insert(to_key.to_string(), value.clone());
    }
}

fn nullish_or<'a>(obj: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    obj.get(key).filter(|v| !v.is_null())
}

fn is_truthy(v: Option<&Value>) -> bool {
    v.map(crate::utils::js::js_truthy).unwrap_or(false)
}

/// 把 v1 旧音乐信息结构迁移为新 `MusicInfo` 结构（含 A07-012 脏数据防御）。
pub fn to_new_music_info(old_music_info: &Value) -> Value {
    let Some(old) = old_music_info.as_object() else {
        return Value::Object(Map::new());
    };
    let mut meta = Map::new();
    copy_opt(old, "songmid", &mut meta, "songId");
    copy_opt(old, "albumName", &mut meta, "albumName");
    copy_opt(old, "img", &mut meta, "picUrl");

    let mut new_info = Map::new();
    new_info.insert(
        "id".to_string(),
        Value::String(format!(
            "{}_{}",
            js_string(old.get("source")),
            js_string(old.get("songmid"))
        )),
    );
    copy_opt(old, "name", &mut new_info, "name");
    copy_opt(old, "singer", &mut new_info, "singer");
    copy_opt(old, "source", &mut new_info, "source");
    copy_opt(old, "interval", &mut new_info, "interval");

    let source = old.get("source").and_then(Value::as_str);
    if source == Some("local") {
        let file_path = nullish_or(old, "filePath")
            .or_else(|| nullish_or(old, "songmid"))
            .cloned()
            .unwrap_or_else(|| Value::String(String::new()));
        meta.insert("filePath".to_string(), file_path.clone());

        let ext = match nullish_or(old, "ext") {
            Some(v) => v.clone(),
            None => {
                static EXT_RE: OnceLock<Regex> = OnceLock::new();
                let re = EXT_RE.get_or_init(|| Regex::new(r"\.([A-Za-z0-9_]+)$").unwrap());
                let path_text = js_string(Some(&file_path));
                match re.captures(&path_text) {
                    Some(caps) => Value::String(caps[1].to_string()),
                    None => Value::String(String::new()),
                }
            }
        };
        meta.insert("ext".to_string(), ext);
    } else {
        copy_opt(old, "types", &mut meta, "qualitys");
        copy_opt(old, "_types", &mut meta, "_qualitys");
        copy_opt(old, "albumId", &mut meta, "albumId");
        let needs_migrate = meta
            .get("_qualitys")
            .and_then(Value::as_object)
            .map(|q| is_truthy(q.get("flac32bit")) && !is_truthy(q.get("flac24bit")))
            .unwrap_or(false);
        if needs_migrate {
            if let Some(q) = meta.get_mut("_qualitys").and_then(Value::as_object_mut) {
                if let Some(flac32) = q.remove("flac32bit") {
                    q.insert("flac24bit".to_string(), flac32);
                }
            }
            if let Some(Value::Array(qualitys)) = meta.get_mut("qualitys") {
                for quality in qualitys {
                    if let Some(obj) = quality.as_object_mut() {
                        if js_string(obj.get("type")) == "flac32bit" {
                            obj.insert("type".to_string(), Value::String("flac24bit".to_string()));
                        }
                    }
                }
            }
        }
        match source {
            Some("kg") => {
                copy_opt(old, "hash", &mut meta, "hash");
                new_info.insert(
                    "id".to_string(),
                    Value::String(format!(
                        "{}_{}",
                        js_string(old.get("songmid")),
                        js_string(old.get("hash"))
                    )),
                );
            }
            Some("tx") => {
                copy_opt(old, "strMediaMid", &mut meta, "strMediaMid");
                copy_opt(old, "albumMid", &mut meta, "albumMid");
                if let Some(v) = old.get("songId") {
                    meta.insert("id".to_string(), v.clone());
                }
            }
            Some("mg") => {
                copy_opt(old, "copyrightId", &mut meta, "copyrightId");
                copy_opt(old, "lrcUrl", &mut meta, "lrcUrl");
                copy_opt(old, "mrcUrl", &mut meta, "mrcUrl");
                copy_opt(old, "trcUrl", &mut meta, "trcUrl");
            }
            _ => {}
        }
    }
    new_info.insert("meta".to_string(), Value::Object(meta));
    Value::Object(new_info)
}

/// 新 `MusicInfo` → 旧音乐信息结构（原 `toOldMusicInfo`）。
pub fn to_old_music_info(minfo: &Value) -> Value {
    let Some(info) = minfo.as_object() else {
        return Value::Object(Map::new());
    };
    let meta = info.get("meta").and_then(Value::as_object);
    let meta_get = |key: &str| meta.and_then(|m| m.get(key));
    let mut out = Map::new();
    copy_opt(info, "name", &mut out, "name");
    copy_opt(info, "singer", &mut out, "singer");
    copy_opt(info, "source", &mut out, "source");
    if let Some(v) = meta_get("songId") {
        out.insert("songmid".to_string(), v.clone());
    }
    copy_opt(info, "interval", &mut out, "interval");
    if let Some(v) = meta_get("albumName") {
        out.insert("albumName".to_string(), v.clone());
    }
    let img = meta_get("picUrl").filter(|v| !v.is_null()).cloned().unwrap_or_else(|| Value::String(String::new()));
    out.insert("img".to_string(), img);
    out.insert("typeUrl".to_string(), Value::Object(Map::new()));
    if info.get("source").and_then(Value::as_str) == Some("local") {
        if let Some(v) = meta_get("filePath") {
            out.insert("filePath".to_string(), v.clone());
        }
        if let Some(v) = meta_get("ext") {
            out.insert("ext".to_string(), v.clone());
        }
        out.insert("albumId".to_string(), Value::String(String::new()));
        out.insert("types".to_string(), Value::Array(Vec::new()));
        out.insert("_types".to_string(), Value::Object(Map::new()));
    } else {
        if let Some(v) = meta_get("albumId") {
            out.insert("albumId".to_string(), v.clone());
        }
        if let Some(v) = meta_get("qualitys") {
            out.insert("types".to_string(), v.clone());
        }
        if let Some(v) = meta_get("_qualitys") {
            out.insert("_types".to_string(), v.clone());
        }
        match info.get("source").and_then(Value::as_str) {
            Some("kg") => {
                if let Some(v) = meta_get("hash") {
                    out.insert("hash".to_string(), v.clone());
                }
            }
            Some("tx") => {
                if let Some(v) = meta_get("strMediaMid") {
                    out.insert("strMediaMid".to_string(), v.clone());
                }
                if let Some(v) = meta_get("albumMid") {
                    out.insert("albumMid".to_string(), v.clone());
                }
                if let Some(v) = meta_get("id") {
                    out.insert("songId".to_string(), v.clone());
                }
            }
            Some("mg") => {
                for key in ["copyrightId", "lrcUrl", "mrcUrl", "trcUrl"] {
                    if let Some(v) = meta_get(key) {
                        out.insert(key.to_string(), v.clone());
                    }
                }
            }
            _ => {}
        }
    }
    Value::Object(out)
}

/// 修复 2.0.0-dev.8 之前的新列表数据音质（flac32bit → flac24bit）。
pub fn fix_new_music_info_quality(music_info: &Value) -> Value {
    let Some(info_obj) = music_info.as_object() else {
        return music_info.clone();
    };
    if info_obj.get("source").and_then(Value::as_str) == Some("local") {
        return music_info.clone();
    }
    let mut mutated = music_info.clone();
    if let Some(meta) = mutated.get_mut("meta").and_then(Value::as_object_mut) {
        let needs = meta
            .get("_qualitys")
            .and_then(Value::as_object)
            .map(|q| is_truthy(q.get("flac32bit")) && !is_truthy(q.get("flac24bit")))
            .unwrap_or(false);
        if needs {
            if let Some(q) = meta.get_mut("_qualitys").and_then(Value::as_object_mut) {
                if let Some(flac32) = q.remove("flac32bit") {
                    q.insert("flac24bit".to_string(), flac32);
                }
            }
            if let Some(Value::Array(qualitys)) = meta.get_mut("qualitys") {
                for quality in qualitys {
                    if let Some(obj) = quality.as_object_mut() {
                        if obj.get("type").and_then(Value::as_str) == Some("flac32bit") {
                            obj.insert("type".to_string(), Value::String("flac24bit".to_string()));
                        }
                    }
                }
            }
        }
    }
    mutated
}

/// 过滤无效条目并按 id 去重；`singer == null` 归一为 ''。
pub fn filter_music_list(list: Vec<Value>) -> Vec<Value> {
    let mut ids: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for mut item in list {
        let Some(obj) = item.as_object_mut() else { continue };
        let id_ok = is_truthy(obj.get("id"));
        let name_ok = is_truthy(obj.get("name"));
        let id_key = js_string(obj.get("id"));
        if !id_ok || ids.contains(&id_key) || !name_ok {
            continue;
        }
        if obj.get("singer").map(|v| v.is_null()).unwrap_or(true) {
            obj.insert("singer".to_string(), Value::String(String::new()));
        }
        ids.insert(id_key);
        out.push(item);
    }
    out
}

/// 仅按 id 去重（原 `deduplicationList`）。
pub fn deduplication_list(list: Vec<Value>) -> Vec<Value> {
    let mut ids: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for item in list {
        let id_key = match item.as_object() {
            Some(obj) => js_string(obj.get("id")),
            None => js_string(Some(&item)),
        };
        if ids.contains(&id_key) {
            continue;
        }
        ids.insert(id_key);
        out.push(item);
    }
    out
}

#[allow(dead_code)]
fn _json_macro_used() -> Value {
    json!(null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn converts_old_music_info_for_each_source() {
        let local = to_new_music_info(&json!({
            "source": "local", "songmid": "/music/a.mp3", "name": "Song", "singer": "Singer", "interval": "03:20",
            "albumName": "Album", "img": null
        }));
        assert_eq!(local["id"], json!("local_/music/a.mp3"));
        assert_eq!(local["meta"]["filePath"], json!("/music/a.mp3"));
        assert_eq!(local["meta"]["ext"], json!("mp3"));

        let kg = to_new_music_info(&json!({
            "source": "kg", "songmid": "abc", "hash": "h1", "name": "N", "singer": "S",
            "types": [{"type": "flac32bit", "size": "1"}],
            "_types": {"flac32bit": {"size": "1"}}
        }));
        assert_eq!(kg["id"], json!("abc_h1"));
        assert_eq!(kg["meta"]["_qualitys"]["flac24bit"], json!({"size": "1"}));
        assert!(kg["meta"]["_qualitys"].get("flac32bit").is_none());
        assert_eq!(kg["meta"]["qualitys"][0]["type"], json!("flac24bit"));

        let tx = to_new_music_info(&json!({"source": "tx", "songmid": "m", "songId": "txid", "strMediaMid": "mid"}));
        assert_eq!(tx["meta"]["id"], json!("txid"));
        assert_eq!(tx["meta"]["strMediaMid"], json!("mid"));

        let old = to_old_music_info(&kg);
        assert_eq!(old["songmid"], json!("abc"));
        assert_eq!(old["hash"], json!("h1"));
        assert_eq!(old["typeUrl"], json!({}));
        assert_eq!(old["img"], json!(""));
    }

    #[test]
    fn filters_and_dedupes() {
        let out = filter_music_list(vec![
            json!({"id": "1", "name": "a", "singer": null}),
            json!({"id": "1", "name": "dup"}),
            json!({"id": "2", "name": ""}),
            json!({"id": "", "name": "x"}),
            json!({"id": "3", "name": "c"}),
        ]);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0]["singer"], json!(""));
        assert_eq!(out[1]["id"], json!("3"));
        let dedup = deduplication_list(vec![json!({"id": "a"}), json!({"id": "a"}), json!({"id": "b"})]);
        assert_eq!(dedup.len(), 2);
        assert_eq!(fix_new_music_info_quality(&out[0]), out[0]);
        let repaired = fix_new_music_info_quality(&json!({
            "source": "kw", "meta": {"_qualitys": {"flac32bit": {"s": 1}}, "qualitys": [{"type": "flac32bit"}]}
        }));
        assert!(repaired["meta"]["_qualitys"].get("flac32bit").is_none());
        assert_eq!(repaired["meta"]["qualitys"][0]["type"], json!("flac24bit"));
    }
}