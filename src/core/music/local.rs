//! 对应原 `src/core/music/local.ts`：本地歌曲播放、封面与歌词链路。
//!
//! 平台文件/媒体元数据读取通过 [`LocalMediaProvider`] 注入；网络取链与缓存统一复用
//! [`OnlineMusicService`]，保持与在线链路相同的音源初始化门禁、缓存形态校验与换源规则。

use serde_json::{json, Map, Value};

use crate::core::music::online::{OnlineCallbacks, OnlineError, OnlineMusicService};
use crate::utils::music::get_local_file_path_with;

/// 平台侧本地媒体能力（Android 由原生模块/文件系统实现，测试用内存实现）。
pub trait LocalMediaProvider: Send + Sync {
    fn exists_file(&self, path: &str) -> bool;
    /// 对应 `stat(filePath).name`；无法 stat 返回 `None`，由调用方回退路径末段。
    fn stat_name(&self, path: &str) -> Option<String>;
    /// 对应 `readPic(filePath)`：失败或没有返回 `None`。
    fn read_pic(&self, path: &str) -> Option<String>;
    /// 对应 `readLyric(filePath)`：失败或没有返回 `None`。
    fn read_lyric(&self, path: &str) -> Option<String>;
}

/// 生产环境文件系统本地媒体 provider（标签读写复用 `core::local_media_tags`）。
pub struct FsLocalMediaProvider {
    pub pic_cache_dir: String,
}

impl LocalMediaProvider for FsLocalMediaProvider {
    fn exists_file(&self, path: &str) -> bool {
        !path.is_empty() && std::path::Path::new(path).is_file()
    }

    fn stat_name(&self, path: &str) -> Option<String> {
        std::path::Path::new(path)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
    }

    fn read_pic(&self, path: &str) -> Option<String> {
        crate::core::local_media_tags::read_pic_to_cache(path, &self.pic_cache_dir)
    }

    fn read_lyric(&self, path: &str) -> Option<String> {
        let lyric = crate::core::local_media_tags::read_lyric_tag(path);
        if lyric.is_empty() { None } else { Some(lyric) }
    }
}

pub struct NoopLocalMediaProvider;

impl LocalMediaProvider for NoopLocalMediaProvider {
    fn exists_file(&self, _path: &str) -> bool {
        false
    }
    fn stat_name(&self, _path: &str) -> Option<String> {
        None
    }
    fn read_pic(&self, _path: &str) -> Option<String> {
        None
    }
    fn read_lyric(&self, _path: &str) -> Option<String> {
        None
    }
}

fn js_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

fn file_path(music_info: &Value) -> &str {
    music_info
        .pointer("/meta/filePath")
        .and_then(Value::as_str)
        .unwrap_or("")
}

fn name_of(music_info: &Value) -> &str {
    music_info.get("name").and_then(Value::as_str).unwrap_or("")
}

fn basename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or("")
}

/// 对应 `const parts = name.split('-').map(v => v.trim()); name=parts[0]; singer=parts.slice(1).join('-')`。
fn split_name_and_singer(name: &str) -> (String, String) {
    let mut parts = name.split('-').map(js_trim);
    let first = parts.next().unwrap_or("").to_string();
    let rest: Vec<&str> = parts.collect();
    (first, rest.join("-"))
}

/// 对应 `const [name, singer] = fileName.split('-').map(v => v.trim())`（保留原版丢弃第三段的写法）。
fn split_file_name_legacy(file_name: &str) -> (String, String) {
    let mut parts = file_name.split('-').map(js_trim);
    let first = parts.next().unwrap_or("").to_string();
    let second = parts.next().unwrap_or("").to_string();
    (first, second)
}

fn with_name_singer(music_info: &Value, name: &str, singer: &str) -> Value {
    let mut updated = music_info.clone();
    if let Some(obj) = updated.as_object_mut() {
        obj.insert("name".to_string(), Value::String(name.to_string()));
        obj.insert("singer".to_string(), Value::String(singer.to_string()));
    }
    updated
}

fn try_handler<T>(
    result: Vec<Value>,
    handler: &mut dyn FnMut(Vec<Value>) -> Result<T, OnlineError>,
) -> Option<T> {
    if result.is_empty() {
        return None;
    }
    handler(result).ok()
}

/// 对应原 `local.ts getOtherSourceByLocal`：多轮名称拆分搜索，并用 handler 试取。
fn get_other_source_by_local<T, F>(
    service: &OnlineMusicService,
    media: &dyn LocalMediaProvider,
    music_info: &Value,
    mut handler: F,
) -> Result<T, OnlineError>
where
    F: FnMut(Vec<Value>) -> Result<T, OnlineError>,
{
    let mut result = service.get_other_source_for_local(music_info, false)?;
    if let Some(value) = try_handler(result.clone(), &mut handler) {
        return Ok(value);
    }

    let original_name = name_of(music_info);
    if original_name.contains('-') {
        let (name, singer) = split_name_and_singer(original_name);
        let query = with_name_singer(music_info, &name, &singer);
        result = service.get_other_source_for_local(&query, true)?;
        if let Some(value) = try_handler(result.clone(), &mut handler) {
            return Ok(value);
        }
        let swapped = with_name_singer(music_info, &singer, &name);
        result = service.get_other_source_for_local(&swapped, true)?;
        if let Some(value) = try_handler(result.clone(), &mut handler) {
            return Ok(value);
        }
    }

    let raw_path = file_path(music_info);
    let stat_name = media.stat_name(raw_path).or_else(|| {
        if raw_path.is_empty() {
            None
        } else {
            Some(basename(raw_path).to_string())
        }
    });
    let mut file_name = stat_name.unwrap_or_default();
    if !file_name.is_empty() {
        // JS: fileName.substring(0, fileName.lastIndexOf('.')); 无扩展名时 lastIndexOf = -1，substring(0,-1) === ''
        file_name = match file_name.rfind('.') {
            Some(index) => file_name[..index].to_string(),
            None => String::new(),
        };
        if !file_name.is_empty() && file_name != original_name {
            if file_name.contains('-') {
                let (name, singer) = split_file_name_legacy(&file_name);
                let query = with_name_singer(music_info, &name, &singer);
                result = service.get_other_source_for_local(&query, true)?;
                if let Some(value) = try_handler(result.clone(), &mut handler) {
                    return Ok(value);
                }
                let swapped = with_name_singer(music_info, &singer, &name);
                result = service.get_other_source_for_local(&swapped, true)?;
                if let Some(value) = try_handler(result.clone(), &mut handler) {
                    return Ok(value);
                }
            } else {
                let query = with_name_singer(music_info, &file_name, "");
                result = service.get_other_source_for_local(&query, true)?;
                if let Some(value) = try_handler(result.clone(), &mut handler) {
                    return Ok(value);
                }
            }
        }
    }

    Err(OnlineError::new("source not found"))
}

/// 对应原 `local.ts getMusicUrl`。
pub fn get_music_url(
    service: &OnlineMusicService,
    media: &dyn LocalMediaProvider,
    music_info: &Value,
    is_refresh: bool,
    allow_toggle_source: bool,
    callbacks: &dyn OnlineCallbacks,
) -> Result<String, OnlineError> {
    if !is_refresh {
        let path = get_local_file_path_with(music_info, |p| media.exists_file(p));
        if !path.is_empty() {
            return Ok(path);
        }
    }

    if let Ok(resolved) = service.get_online_other_source_music_url_by_local(music_info, is_refresh) {
        if !resolved.is_from_cache {
            service.save_cached_music_url(music_info, &resolved.quality, &resolved.url);
        }
        return Ok(resolved.url);
    }

    if !allow_toggle_source {
        return Err(OnlineError::new("failed"));
    }

    callbacks.on_toggle_source(None);
    get_other_source_by_local(service, media, music_info, |other_source| {
        let resolved = service.get_online_other_source_music_url_candidates(
            "",
            other_source,
            None,
            is_refresh,
            callbacks,
        )?;
        if !resolved.is_from_cache {
            service.save_cached_music_url(&resolved.music_info, &resolved.quality, &resolved.url);
        }
        Ok(resolved.url)
    })
}

fn update_pic_in_list(
    music_info: &Value,
    list_id: Option<&str>,
    url: &str,
    callbacks: &dyn OnlineCallbacks,
) {
    let Some(list_id) = list_id.filter(|s| !s.is_empty()) else {
        return;
    };
    let mut updated = music_info.clone();
    if let Some(obj) = updated.as_object_mut() {
        if !obj.get("meta").map(Value::is_object).unwrap_or(false) {
            obj.insert("meta".to_string(), json!({}));
        }
    }
    if let Some(meta) = updated.get_mut("meta").and_then(Value::as_object_mut) {
        meta.insert("picUrl".to_string(), Value::String(url.to_string()));
    }
    callbacks.on_list_music_update(list_id, &updated);
}

/// 对应原 `local.ts getPicUrl`。
pub fn get_pic_url(
    service: &OnlineMusicService,
    media: &dyn LocalMediaProvider,
    music_info: &Value,
    list_id: Option<&str>,
    is_refresh: bool,
    skip_file_pic: bool,
    callbacks: &dyn OnlineCallbacks,
) -> Result<String, OnlineError> {
    if !is_refresh && !skip_file_pic {
        if let Some(mut pic) = media.read_pic(file_path(music_info)) {
            if !pic.is_empty() {
                if pic.starts_with('/') {
                    pic = format!("file://{pic}");
                }
                return Ok(pic);
            }
        }
        if let Some(pic_url) = music_info.pointer("/meta/picUrl").and_then(Value::as_str) {
            if !pic_url.is_empty() {
                return Ok(pic_url.to_string());
            }
        }
    }

    if let Ok(url) = service.get_online_other_source_pic_by_local(music_info) {
        return Ok(url);
    }

    callbacks.on_toggle_source(None);
    get_other_source_by_local(service, media, music_info, |other_source| {
        let mut retryed = Vec::new();
        let url = service.get_online_other_source_pic_url_from_candidates(
            other_source,
            is_refresh,
            &mut retryed,
            callbacks,
        )?;
        update_pic_in_list(music_info, list_id, &url, callbacks);
        Ok(url)
    })
}

fn verify_awlrc(text: &str) -> bool {
    use regex::Regex;
    use std::sync::OnceLock;
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?m)(?:^|\s*)\[\d+:\d+(?:\.\d+)]<\d+,\d+>.+$").expect("valid awlrc verify regex")
    })
    .is_match(text)
}

fn verify_lrc(text: &str) -> bool {
    use regex::Regex;
    use std::sync::OnceLock;
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?m)(?:^|\s*)\[\d+:\d+(?:\.\d+)].+$").expect("valid lrc verify regex")
    })
    .is_match(text)
}

fn parse_lrc_fields(content: &str) -> Map<String, Value> {
    use base64::Engine;
    use regex::Regex;
    use std::sync::OnceLock;
    static LRC_RXP: OnceLock<Regex> = OnceLock::new();
    let rxp = LRC_RXP.get_or_init(|| {
        Regex::new(r"(?i)^(lrc|awlrc|tlrc|rlrc):([^,]+)$").expect("valid lrc field regex")
    });
    let mut out = Map::new();
    for part in js_trim(content).split(',') {
        let Some(caps) = rxp.captures(js_trim(part)) else {
            continue;
        };
        let tag = caps[1].to_ascii_lowercase();
        let raw = &caps[2];
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(raw)
            .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(raw));
        let Ok(bytes) = decoded else {
            continue;
        };
        let data = String::from_utf8_lossy(&bytes);
        let data = js_trim(&data);
        let field = match tag.as_str() {
            "awlrc" => ("lxlyric", verify_awlrc(data)),
            "lrc" => ("lyric", verify_lrc(data)),
            "tlrc" => ("tlyric", verify_lrc(data)),
            "rlrc" => ("rlyric", verify_lrc(data)),
            _ => continue,
        };
        if field.1 {
            out.insert(field.0.to_string(), Value::String(data.to_string()));
        }
    }
    out
}

/// 对应原 `local.ts parseLyric`：解析文件内嵌 `[awlrc:...]` 标签中的 base64 分字段歌词。
pub fn parse_lyric(lrc: &str) -> Value {
    use regex::Regex;
    use std::sync::OnceLock;
    static TAG_RXP: OnceLock<Regex> = OnceLock::new();
    let tag_rxp = TAG_RXP.get_or_init(|| {
        Regex::new(r"(?i)(?:^|\n\s*)\[awlrc:([^\]]+)]").expect("valid awlrc tag regex")
    });
    let mut parsed = Map::new();
    let mut lyric = lrc.to_string();
    if let Some(caps) = tag_rxp.captures(lrc) {
        parsed = parse_lrc_fields(&caps[1]);
        if let Some(matched) = caps.get(0) {
            let mut without = String::with_capacity(lrc.len());
            without.push_str(&lrc[..matched.start()]);
            without.push_str(&lrc[matched.end()..]);
            lyric = without;
        }
    }
    let lyric = js_trim(&lyric).to_string();
    let mut out = Map::new();
    out.insert("lyric".to_string(), Value::String(lyric));
    for (key, value) in parsed {
        out.insert(key, value);
    }
    Value::Object(out)
}

fn get_music_file_lyric(media: &dyn LocalMediaProvider, path: &str) -> Option<Value> {
    let lyric = media.read_lyric(path)?;
    if lyric.is_empty() {
        return None;
    }
    Some(parse_lyric(&lyric))
}

/// 对应原 `local.ts getLyricInfo`。
pub fn get_lyric_info(
    service: &OnlineMusicService,
    media: &dyn LocalMediaProvider,
    music_info: &Value,
    is_refresh: bool,
    skip_file_lyric: bool,
    callbacks: &dyn OnlineCallbacks,
) -> Result<Value, OnlineError> {
    if !is_refresh && !skip_file_lyric {
        if let Some(rawlrc_info) = get_music_file_lyric(media, file_path(music_info)) {
            return Ok(service.build_lyric_info_with_setting(&rawlrc_info));
        }
        if let Some(lyric_info) = service.get_cached_lyric_info(music_info) {
            if lyric_info.get("lyric").and_then(Value::as_str).map(|s| !s.is_empty()).unwrap_or(false) {
                return Ok(service.build_lyric_info_with_setting(&lyric_info));
            }
        }
    }

    if let Ok(resolved) = service.get_online_other_source_lyric_by_local(music_info, is_refresh) {
        if !resolved.is_from_cache {
            service.save_cached_lyric(music_info, &resolved.lyric_info);
        }
        return Ok(service.build_lyric_info_with_setting(&resolved.lyric_info));
    }

    callbacks.on_toggle_source(None);
    get_other_source_by_local(service, media, music_info, |other_source| {
        let mut retryed = Vec::new();
        let resolved = service.get_online_other_source_lyric_info_from_candidates(
            other_source,
            is_refresh,
            &mut retryed,
            callbacks,
        )?;
        service.save_cached_lyric(music_info, &resolved.lyric_info);
        if resolved.is_from_cache {
            return Ok(service.build_lyric_info_with_setting(&resolved.lyric_info));
        }
        service.save_cached_lyric(&resolved.music_info, &resolved.lyric_info);
        Ok(service.build_lyric_info_with_setting(&resolved.lyric_info))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::data_store::DataStore;
    use crate::core::health_log_runtime::HealthLogRuntime;
    use crate::core::music::online::MusicSdk;
    use crate::plugins::storage::{MemoryStorage, Storage};
    use std::collections::{HashMap, HashSet, VecDeque};
    use std::sync::{Arc, Mutex};

    struct MockSdk {
        url_responses: Mutex<HashMap<String, VecDeque<Result<Value, OnlineError>>>>,
        pic_responses: Mutex<HashMap<String, VecDeque<Result<String, OnlineError>>>>,
        lyric_responses: Mutex<HashMap<String, VecDeque<Result<Value, OnlineError>>>>,
        other_responses: Mutex<VecDeque<Result<Vec<Value>, OnlineError>>>,
        searches: Mutex<Vec<Value>>,
        url_calls: Mutex<Vec<(String, Option<String>)>>,
        pic_sources: Mutex<Vec<String>>,
    }

    impl MockSdk {
        fn new() -> Self {
            Self {
                url_responses: Mutex::new(HashMap::new()),
                pic_responses: Mutex::new(HashMap::new()),
                lyric_responses: Mutex::new(HashMap::new()),
                other_responses: Mutex::new(VecDeque::new()),
                searches: Mutex::new(Vec::new()),
                url_calls: Mutex::new(Vec::new()),
                pic_sources: Mutex::new(Vec::new()),
            }
        }

        fn push_url(&self, source: &str, result: Result<Value, OnlineError>) {
            self.url_responses
                .lock()
                .unwrap()
                .entry(source.to_string())
                .or_default()
                .push_back(result);
        }

        fn push_pic(&self, source: &str, result: Result<String, OnlineError>) {
            self.pic_responses
                .lock()
                .unwrap()
                .entry(source.to_string())
                .or_default()
                .push_back(result);
        }

        fn push_lyric(&self, source: &str, result: Result<Value, OnlineError>) {
            self.lyric_responses
                .lock()
                .unwrap()
                .entry(source.to_string())
                .or_default()
                .push_back(result);
        }

        fn push_other(&self, result: Result<Vec<Value>, OnlineError>) {
            self.other_responses.lock().unwrap().push_back(result);
        }
    }

    impl MusicSdk for MockSdk {
        fn get_music_url(
            &self,
            source: &str,
            _old_music_info: &Value,
            quality: Option<&str>,
            _trace_id: Option<&str>,
        ) -> Result<Value, OnlineError> {
            self.url_calls
                .lock()
                .unwrap()
                .push((source.to_string(), quality.map(str::to_string)));
            self.url_responses
                .lock()
                .unwrap()
                .get_mut(source)
                .and_then(|q| q.pop_front())
                .unwrap_or_else(|| Err(OnlineError::new("no url")))
        }

        fn get_pic(&self, source: &str, _old_music_info: &Value) -> Result<String, OnlineError> {
            self.pic_sources.lock().unwrap().push(source.to_string());
            self.pic_responses
                .lock()
                .unwrap()
                .get_mut(source)
                .and_then(|q| q.pop_front())
                .unwrap_or_else(|| Err(OnlineError::new("no pic")))
        }

        fn get_lyric(&self, source: &str, _old_music_info: &Value) -> Result<Value, OnlineError> {
            self.lyric_responses
                .lock()
                .unwrap()
                .get_mut(source)
                .and_then(|q| q.pop_front())
                .unwrap_or_else(|| Err(OnlineError::new("no lyric")))
        }

        fn find_other_source(&self, search_info: &Value) -> Result<Vec<Value>, OnlineError> {
            self.searches.lock().unwrap().push(search_info.clone());
            self.other_responses
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| Ok(Vec::new()))
        }

        fn supports_source(&self, _source: &str) -> bool {
            true
        }

        fn has_get_music_url(&self, source: &str) -> bool {
            source == "local"
        }
    }

    #[derive(Default)]
    struct MemoryMedia {
        exists: HashSet<String>,
        stat_names: HashMap<String, String>,
        pics: HashMap<String, String>,
        lyrics: HashMap<String, String>,
    }

    impl LocalMediaProvider for MemoryMedia {
        fn exists_file(&self, path: &str) -> bool {
            self.exists.contains(path)
        }
        fn stat_name(&self, path: &str) -> Option<String> {
            self.stat_names.get(path).cloned()
        }
        fn read_pic(&self, path: &str) -> Option<String> {
            self.pics.get(path).cloned()
        }
        fn read_lyric(&self, path: &str) -> Option<String> {
            self.lyrics.get(path).cloned()
        }
    }

    #[derive(Default)]
    struct RecordCallbacks {
        toggles: Mutex<Vec<Option<Value>>>,
        updates: Mutex<Vec<(String, Value)>>,
        warns: Mutex<Vec<String>>,
    }

    impl OnlineCallbacks for RecordCallbacks {
        fn on_toggle_source(&self, music_info: Option<&Value>) {
            self.toggles.lock().unwrap().push(music_info.cloned());
        }
        fn on_warn(&self, _scope: &str, message: &str) {
            self.warns.lock().unwrap().push(message.to_string());
        }
        fn on_list_music_update(&self, list_id: &str, music_info: &Value) {
            self.updates
                .lock()
                .unwrap()
                .push((list_id.to_string(), music_info.clone()));
        }
    }

    fn make_service(sdk: Arc<MockSdk>, name: &str) -> (OnlineMusicService, DataStore) {
        let data = DataStore::new(Storage::new(MemoryStorage::new()));
        let dir = std::env::temp_dir().join(format!(
            "lx-local-{name}-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let runtime = HealthLogRuntime::new(dir);
        let service = OnlineMusicService::new(
            data.clone(),
            sdk,
            runtime,
            json!({"player.playQuality": "flac", "player.isS2t": false}),
            json!({"kw": ["flac", "320k", "128k"], "wy": ["flac", "320k", "128k"]}),
            json!({}),
            Arc::new(|| true),
        );
        (service, data)
    }

    fn local_music(id: &str, name: &str, path: &str) -> Value {
        json!({
            "id": id,
            "source": "local",
            "name": name,
            "singer": "原唱歌手",
            "meta": {"filePath": path, "picUrl": ""}
        })
    }

    fn candidate(source: &str, id: &str, extra: Value) -> Value {
        let mut base = json!({
            "id": id,
            "source": source,
            "name": "晴天",
            "singer": "周杰伦",
            "interval": "04:29",
            "meta": {
                "_qualitys": {"128k": true},
                "albumName": "叶惠美",
                "picUrl": ""
            }
        });
        if let Some(extra_obj) = extra.as_object() {
            for (k, v) in extra_obj {
                if k == "meta" {
                    if let (Some(meta), Some(extra_meta)) = (
                        base.get_mut("meta").and_then(Value::as_object_mut),
                        v.as_object(),
                    ) {
                        for (mk, mv) in extra_meta {
                            meta.insert(mk.clone(), mv.clone());
                        }
                    }
                } else {
                    base.as_object_mut().unwrap().insert(k.clone(), v.clone());
                }
            }
        }
        base
    }

    fn base64_str(s: &str) -> String {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(s.as_bytes())
    }

    #[test]
    fn parse_lyric_extracts_and_verifies_embedded_fields() {
        let lrc = base64_str("[00:01.00]正文");
        let tlrc = base64_str("[00:02.00]翻译");
        let rlrc = base64_str("[00:03.00]罗马音");
        let awlrc = base64_str("[00:01.00]<1,2>逐字");
        let bad = base64_str("没有时间轴");
        let raw = format!(
            "[AWLRC:lrc:{lrc},tlrc:{tlrc},rlrc:{rlrc},awlrc:{awlrc},lrc:{bad}]\n[00:01.00]正文\n"
        );
        let parsed = parse_lyric(&raw);
        assert_eq!(parsed["lyric"], "[00:01.00]正文");
        assert_eq!(parsed["lyric"], "[00:01.00]正文");
        assert_eq!(parsed["tlyric"], "[00:02.00]翻译");
        assert_eq!(parsed["rlyric"], "[00:03.00]罗马音");
        assert_eq!(parsed["lxlyric"], "[00:01.00]<1,2>逐字");
        // 无效的 lrc 字段不覆盖前面已通过校验的同名字段。
        assert_eq!(parsed["lyric"], "[00:01.00]正文");
        // 普通文本没有 awlrc 标签时只保留正文。
        assert_eq!(parse_lyric(" [00:10.00]纯文本 "), json!({"lyric": "[00:10.00]纯文本"}));
    }

    #[test]
    fn local_music_url_prefers_existing_file_and_intent_numeric_path() {
        let sdk = Arc::new(MockSdk::new());
        let (service, _data) = make_service(sdk.clone(), "file");
        let mut media = MemoryMedia::default();
        media.exists.insert("/music/song.mp3".to_string());
        let cb = RecordCallbacks::default();
        let m = local_music("l1", "晴天", "/music/song.mp3");
        assert_eq!(
            get_music_url(&service, &media, &m, false, true, &cb).unwrap(),
            "/music/song.mp3"
        );
        assert!(sdk.url_calls.lock().unwrap().is_empty());

        let intent = local_music("l2", "外链", "/12345");
        assert_eq!(
            get_music_url(&service, &media, &intent, false, true, &cb).unwrap(),
            "/12345"
        );
    }

    #[test]
    fn local_music_url_uses_local_sdk_cache_and_failed_without_toggle() {
        let sdk = Arc::new(MockSdk::new());
        let (service, data) = make_service(sdk.clone(), "sdk");
        let media = MemoryMedia::default();
        let cb = RecordCallbacks::default();
        let m = local_music("l3", "晴天", "/missing/a.mp3");

        sdk.push_url("local", Ok(json!({"url": "https://cdn.example.com/l3.mp3"})));
        assert_eq!(
            get_music_url(&service, &media, &m, false, true, &cb).unwrap(),
            "https://cdn.example.com/l3.mp3"
        );
        assert_eq!(
            data.get_music_url(&m, "128k", chrono::Utc::now().timestamp_millis()),
            "https://cdn.example.com/l3.mp3"
        );
        assert_eq!(
            sdk.url_calls.lock().unwrap()[0],
            ("local".to_string(), None)
        );

        // 第二次命中 128k 缓存，不再调用 local 音源。
        assert_eq!(
            get_music_url(&service, &media, &m, false, true, &cb).unwrap(),
            "https://cdn.example.com/l3.mp3"
        );
        assert_eq!(sdk.url_calls.lock().unwrap().len(), 1);

        // local 音源失败且禁止换源：抛 failed，不触发 onToggleSource。
        let err = get_music_url(&service, &media, &m, true, false, &cb).unwrap_err();
        assert_eq!(err.message, "failed");
        assert!(cb.toggles.lock().unwrap().is_empty());
    }

    #[test]
    fn local_music_url_switches_source_with_name_split_and_continues_after_handler_failure() {
        let sdk = Arc::new(MockSdk::new());
        let (service, data) = make_service(sdk.clone(), "switch");
        let media = MemoryMedia::default();
        let cb = RecordCallbacks::default();
        let m = local_music("l4", "A-B-C", "/missing/a.mp3");
        let kw = candidate("kw", "kw1", json!({}));
        let wy = candidate("wy", "wy1", json!({}));

        // 第一次原样搜索返回候选，但取链失败；handler 失败应吞掉并继续搜索。
        sdk.push_other(Ok(vec![kw.clone()]));
        sdk.push_url("kw", Err(OnlineError::new("kw failed")));
        // 拆分为 name=A, singer=B-C，命中成功。
        sdk.push_other(Ok(vec![wy.clone()]));
        sdk.push_url("wy", Ok(json!({"url": "https://cdn.example.com/wy1.mp3", "type": "128k"})));

        assert_eq!(
            get_music_url(&service, &media, &m, false, true, &cb).unwrap(),
            "https://cdn.example.com/wy1.mp3"
        );
        let searches = sdk.searches.lock().unwrap().clone();
        assert_eq!(searches.len(), 2);
        assert_eq!(searches[0]["name"], "A-B-C");
        assert_eq!(searches[1]["name"], "A");
        assert_eq!(searches[1]["singer"], "B-C");
        assert_eq!(
            data.get_music_url(&wy, "128k", chrono::Utc::now().timestamp_millis()),
            "https://cdn.example.com/wy1.mp3"
        );
        // 本地歌曲自身的 128k 缓存不应写入目标候选 URL。
        assert_eq!(
            data.get_music_url(&m, "128k", chrono::Utc::now().timestamp_millis()),
            ""
        );
        let toggles = cb.toggles.lock().unwrap().clone();
        assert_eq!(toggles.first().cloned().flatten(), None);
        assert!(toggles.iter().skip(1).any(|item| item.is_some()));
    }

    #[test]
    fn local_music_url_uses_file_name_queries_with_legacy_split() {
        let sdk = Arc::new(MockSdk::new());
        let (service, _data) = make_service(sdk.clone(), "filename");
        let media = MemoryMedia::default();
        let cb = RecordCallbacks::default();
        let m = local_music("l5", "短名", "/dir/X-Y-Z.mp3");
        let kw = candidate("kw", "kw2", json!({}));

        sdk.push_other(Ok(Vec::new())); // 原样搜索
        sdk.push_other(Ok(Vec::new())); // 文件名 X / Y
        sdk.push_other(Ok(vec![kw.clone()])); // 交换 Y / X 命中
        sdk.push_url("kw", Ok(json!({"url": "https://cdn.example.com/kw2.mp3", "type": "128k"})));

        assert_eq!(
            get_music_url(&service, &media, &m, false, true, &cb).unwrap(),
            "https://cdn.example.com/kw2.mp3"
        );
        let searches = sdk.searches.lock().unwrap().clone();
        assert_eq!(searches.len(), 3);
        assert_eq!(searches[1]["name"], "X");
        // 与原版一致：文件名拆分保留旧 destructuring，第三段 Z 被丢弃。
        assert_eq!(searches[1]["singer"], "Y");
        assert_eq!(searches[2]["name"], "Y");
        assert_eq!(searches[2]["singer"], "X");
    }

    #[test]
    fn local_pic_reads_file_pic_then_meta_then_local_sdk_and_falls_back_with_list_update() {
        let sdk = Arc::new(MockSdk::new());
        let (service, _data) = make_service(sdk.clone(), "pic");
        let mut media = MemoryMedia::default();
        let cb = RecordCallbacks::default();
        let mut m = local_music("l6", "晴天", "/music/l6.mp3");
        m["meta"]["picUrl"] = json!("https://meta.example.com/p.jpg");

        media.pics.insert("/music/l6.mp3".to_string(), "/cache/p.jpg".to_string());
        assert_eq!(
            get_pic_url(&service, &media, &m, Some("list1"), false, false, &cb).unwrap(),
            "file:///cache/p.jpg"
        );
        assert!(sdk.pic_sources.lock().unwrap().is_empty());

        media.pics.clear();
        assert_eq!(
            get_pic_url(&service, &media, &m, Some("list1"), false, false, &cb).unwrap(),
            "https://meta.example.com/p.jpg"
        );

        // skipFilePic 跳过文件封面与 meta.picUrl，走 local 音源。
        sdk.push_pic("local", Ok("https://local.example.com/p.jpg".to_string()));
        assert_eq!(
            get_pic_url(&service, &media, &m, None, false, true, &cb).unwrap(),
            "https://local.example.com/p.jpg"
        );
        assert_eq!(sdk.pic_sources.lock().unwrap()[0], "local");

        // local 音源失败：搜索换源，候选 meta.picUrl 在 !isRefresh 时直接使用并回写列表。
        let mut kw = candidate("kw", "kw3", json!({}));
        kw["meta"]["picUrl"] = json!("https://cand.example.com/p.jpg");
        sdk.push_other(Ok(vec![kw.clone()]));
        let pic = get_pic_url(&service, &media, &m, Some("list9"), false, true, &cb).unwrap();
        assert_eq!(pic, "https://cand.example.com/p.jpg");
        let updates = cb.updates.lock().unwrap().clone();
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].0, "list9");
        assert_eq!(updates[0].1["meta"]["picUrl"], "https://cand.example.com/p.jpg");
        // 候选 meta 命中不调用 sdk.get_pic；仅出现两次 local（成功一次 + 回退前失败一次）。
        let pic_sources = sdk.pic_sources.lock().unwrap().clone();
        assert_eq!(pic_sources, vec!["local".to_string(), "local".to_string()]);
    }

    #[test]
    fn local_lyric_reads_file_then_cache_then_local_sdk_then_fallback_saves_both_sides() {
        let sdk = Arc::new(MockSdk::new());
        let (service, data) = make_service(sdk.clone(), "lyric");
        let mut media = MemoryMedia::default();
        let cb = RecordCallbacks::default();
        let m = local_music("l7", "晴天", "/music/l7.mp3");
        media.exists.insert("/music/l7.mp3".to_string());
        media.lyrics.insert(
            "/music/l7.mp3".to_string(),
            format!("[awlrc:lrc:{}]\n[00:01.00]文件词", base64_str("[00:01.00]文件词")),
        );
        let out = get_lyric_info(&service, &media, &m, false, false, &cb).unwrap();
        assert_eq!(out["lyric"], "[00:01.00]文件词");
        assert_eq!(out["rawlrcInfo"]["lyric"], "[00:01.00]文件词");

        // 无文件歌词时命中已保存缓存。
        media.lyrics.clear();
        let cached = json!({"lyric": "[00:02.00]缓存词", "tlyric": "", "rawlrcInfo": {"lyric": "[00:02.00]缓存词"}});
        data.save_lyric(&m, &cached).unwrap();
        let out = get_lyric_info(&service, &media, &m, false, false, &cb).unwrap();
        assert_eq!(out["lyric"], "[00:02.00]缓存词");
        assert_eq!(out["rawlrcInfo"]["lyric"], "[00:02.00]缓存词");

        // local 音源成功且未命中缓存时写回本地歌曲缓存。
        media.lyrics.clear();
        data.clear_lyric(None).unwrap();
        sdk.push_lyric("local", Ok(json!({"lyric": "[00:03.00]本地音源词", "tlyric": ""})));
        let out = get_lyric_info(&service, &media, &m, false, false, &cb).unwrap();
        assert_eq!(out["lyric"], "[00:03.00]本地音源词");
        assert_eq!(data.get_lyric(&m)["lyric"], "[00:03.00]本地音源词");

        // local 音源失败并清空缓存：换源到 kw，同时写本地歌曲与目标候选缓存。
        data.clear_lyric(None).unwrap();
        let kw = candidate("kw", "kw4", json!({}));
        sdk.push_other(Ok(vec![kw.clone()]));
        sdk.push_lyric("kw", Ok(json!({"lyric": "[00:04.00]换源词", "tlyric": ""})));
        let out = get_lyric_info(&service, &media, &m, false, false, &cb).unwrap();
        assert_eq!(out["lyric"], "[00:04.00]换源词");
        assert_eq!(data.get_lyric(&m)["lyric"], "[00:04.00]换源词");
        assert_eq!(data.get_lyric(&kw)["lyric"], "[00:04.00]换源词");
    }
}
