//! 对应原 `src/core/music/download.ts`：下载列表项播放、封面与歌词链路。

use serde_json::{json, Value};

use crate::core::music::online::{OnlineCallbacks, OnlineError, OnlineMusicService};
use crate::utils::js::js_truthy;

pub trait ExistsFileProvider: Send + Sync {
    fn exists_file(&self, path: &str) -> bool;
}

fn metadata_music_info(music_info: &Value) -> Value {
    music_info
        .pointer("/metadata/musicInfo")
        .cloned()
        .unwrap_or_else(|| json!({}))
}

fn stored_source<'a>(metadata: &'a Value) -> Option<&'a Value> {
    metadata.get("source").filter(|value| !value.is_null())
}

fn stored_str(source: Option<&Value>, key: &str) -> String {
    source
        .and_then(|s| s.get(key))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

/// 对应原 `download.ts getMusicUrl`。
pub fn get_music_url(
    service: &OnlineMusicService,
    files: &dyn ExistsFileProvider,
    music_info: &Value,
    is_refresh: bool,
    allow_toggle_source: bool,
    callbacks: &dyn OnlineCallbacks,
) -> Result<String, OnlineError> {
    let completed = music_info.get("isComplate").map(js_truthy).unwrap_or(false);
    let metadata = music_info.get("metadata").cloned().unwrap_or_else(|| json!({}));
    let file_path = metadata
        .get("filePath")
        .and_then(Value::as_str)
        .unwrap_or("");
    if !is_refresh && completed && !file_path.is_empty() && files.exists_file(file_path) {
        let source = stored_source(&metadata);
        let metadata_music = metadata_music_info(music_info);
        let fragment = metadata.get("fragment").and_then(Value::as_bool) == Some(true)
            || source
                .and_then(|s| s.get("fragment"))
                .and_then(Value::as_bool)
                == Some(true);
        let confidence = match source
            .and_then(|s| s.get("qualityConfidence"))
            .and_then(Value::as_str)
        {
            Some(value @ ("exact" | "estimated" | "unknown")) => value.to_string(),
            _ => "exact".to_string(),
        };
        let low_bitrate = source
            .and_then(|s| s.get("lowBitrate"))
            .and_then(Value::as_bool);
        let quality = metadata
            .get("quality")
            .and_then(Value::as_str)
            .unwrap_or("");
        callbacks.on_quality(quality, low_bitrate.unwrap_or(false), &confidence);
        callbacks.on_fragment(fragment);
        let platform = source
            .and_then(|s| s.get("platform"))
            .filter(|value| !value.is_null())
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| {
                metadata_music
                    .get("source")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string()
            });
        let source_payload = json!({
            "id": stored_str(source, "id"),
            "name": stored_str(source, "name"),
            "platform": platform,
            "fragment": fragment,
            "lowBitrate": low_bitrate.map(Value::Bool).unwrap_or(Value::Null),
            "qualityConfidence": confidence,
        });
        callbacks.on_source(Some(&source_payload));
        return Ok(format!("file://{file_path}"));
    }

    let music = metadata_music_info(music_info);
    service
        .get_music_url(
            &music,
            None,
            is_refresh,
            allow_toggle_source,
            true,
            None,
            callbacks,
        )
        .map(|outcome| outcome.url)
}

/// 对应原 `download.ts getPicUrl`。
pub fn get_pic_url(
    service: &OnlineMusicService,
    music_info: &Value,
    is_refresh: bool,
    _list_id: Option<&str>,
    callbacks: &dyn OnlineCallbacks,
) -> Result<String, OnlineError> {
    let music = metadata_music_info(music_info);
    if !is_refresh {
        if let Some(pic_url) = music.pointer("/meta/picUrl").and_then(Value::as_str) {
            if !pic_url.is_empty() {
                return Ok(pic_url.to_string());
            }
        }
    }
    service.get_pic_url(&music, None, is_refresh, true, callbacks)
}

/// 对应原 `download.ts getLyricInfo`。
pub fn get_lyric_info(
    service: &OnlineMusicService,
    music_info: &Value,
    is_refresh: bool,
    callbacks: &dyn OnlineCallbacks,
) -> Result<Value, OnlineError> {
    let music = metadata_music_info(music_info);
    if !is_refresh {
        if let Some(lyric_info) = service.get_cached_lyric_info(&music) {
            return Ok(service.build_lyric_info_with_setting(&lyric_info));
        }
    }
    service
        .get_lyric_info(&music, is_refresh, true, callbacks)
        .map_err(|_| OnlineError::new("failed"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::data_store::DataStore;
    use crate::core::health_log_runtime::HealthLogRuntime;
    use crate::core::music::online::{MusicSdk, OnlineCallbacks};
    use crate::plugins::storage::{MemoryStorage, Storage};
    use std::collections::{HashMap, VecDeque};
    use std::sync::{Arc, Mutex};

    struct MockSdk {
        url_responses: Mutex<HashMap<String, VecDeque<Result<Value, OnlineError>>>>,
        pic_responses: Mutex<VecDeque<Result<String, OnlineError>>>,
        lyric_responses: Mutex<VecDeque<Result<Value, OnlineError>>>,
        url_calls: Mutex<Vec<String>>,
    }

    impl MockSdk {
        fn new() -> Self {
            Self {
                url_responses: Mutex::new(HashMap::new()),
                pic_responses: Mutex::new(VecDeque::new()),
                lyric_responses: Mutex::new(VecDeque::new()),
                url_calls: Mutex::new(Vec::new()),
            }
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
                .push(format!("{source}:{}", quality.unwrap_or("null")));
            self.url_responses
                .lock()
                .unwrap()
                .get_mut(source)
                .and_then(|q| q.pop_front())
                .unwrap_or_else(|| Err(OnlineError::with_code("NETWORK_ERROR", "no url")))
        }
        fn get_pic(&self, _source: &str, _old_music_info: &Value) -> Result<String, OnlineError> {
            self.pic_responses
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| Err(OnlineError::new("no pic")))
        }
        fn get_lyric(&self, _source: &str, _old_music_info: &Value) -> Result<Value, OnlineError> {
            self.lyric_responses
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| Err(OnlineError::new("no lyric")))
        }
        fn supports_source(&self, _source: &str) -> bool {
            true
        }
        fn has_get_music_url(&self, _source: &str) -> bool {
            false
        }
    }

    struct MemoryFiles {
        existing: std::collections::HashSet<String>,
    }

    impl ExistsFileProvider for MemoryFiles {
        fn exists_file(&self, path: &str) -> bool {
            self.existing.contains(path)
        }
    }

    #[derive(Default)]
    struct RecordCallbacks {
        qualities: Mutex<Vec<(String, bool, String)>>,
        fragments: Mutex<Vec<bool>>,
        sources: Mutex<Vec<Option<Value>>>,
        toggles: Mutex<Vec<Option<Value>>>,
    }

    impl OnlineCallbacks for RecordCallbacks {
        fn on_toggle_source(&self, music_info: Option<&Value>) {
            self.toggles.lock().unwrap().push(music_info.cloned());
        }
        fn on_quality(&self, quality: &str, low_bitrate: bool, quality_confidence: &str) {
            self.qualities.lock().unwrap().push((
                quality.to_string(),
                low_bitrate,
                quality_confidence.to_string(),
            ));
        }
        fn on_source(&self, source: Option<&Value>) {
            self.sources.lock().unwrap().push(source.cloned());
        }
        fn on_fragment(&self, fragment: bool) {
            self.fragments.lock().unwrap().push(fragment);
        }
    }

    fn make_service(sdk: Arc<MockSdk>, name: &str) -> (OnlineMusicService, DataStore) {
        let data = DataStore::new(Storage::new(MemoryStorage::new()));
        let dir = std::env::temp_dir().join(format!(
            "lx-download-{name}-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let runtime = HealthLogRuntime::new(dir);
        let service = OnlineMusicService::new(
            data.clone(),
            sdk,
            runtime,
            json!({"player.playQuality": "128k", "player.isS2t": false}),
            json!({"kw": ["flac", "320k", "128k"]}),
            json!({}),
            Arc::new(|| true),
        );
        (service, data)
    }

    fn online_music() -> Value {
        json!({
            "id": "kw1",
            "source": "kw",
            "name": "晴天",
            "singer": "周杰伦",
            "interval": "04:29",
            "meta": {
                "_qualitys": {"128k": true, "320k": true, "flac": true},
                "albumName": "叶惠美",
                "picUrl": ""
            }
        })
    }

    fn download_item() -> Value {
        json!({
            "id": "kw1",
            "progress": 1,
            "isComplate": true,
            "metadata": {
                "musicInfo": online_music(),
                "filePath": "/downloads/qingtian.mp3",
                "quality": "320k",
                "fragment": false,
                "source": {
                    "id": "suyinKuwo",
                    "name": "苏音酷我",
                    "fragment": true,
                    "lowBitrate": true,
                    "qualityConfidence": "estimated"
                }
            }
        })
    }

    #[test]
    fn completed_download_plays_local_file_with_source_quality_and_fragment_callbacks() {
        let sdk = Arc::new(MockSdk::new());
        let (service, _data) = make_service(sdk.clone(), "complete");
        let files = MemoryFiles {
            existing: ["/downloads/qingtian.mp3".to_string()].into_iter().collect(),
        };
        let cb = RecordCallbacks::default();
        let item = download_item();
        let url = get_music_url(&service, &files, &item, false, true, &cb).unwrap();
        assert_eq!(url, "file:///downloads/qingtian.mp3");
        assert!(sdk.url_calls.lock().unwrap().is_empty());
        assert_eq!(
            cb.qualities.lock().unwrap()[0],
            ("320k".to_string(), true, "estimated".to_string())
        );
        assert_eq!(cb.fragments.lock().unwrap()[0], true);
        let source = cb.sources.lock().unwrap()[0].clone().unwrap();
        assert_eq!(source["id"], "suyinKuwo");
        assert_eq!(source["name"], "苏音酷我");
        // storedSource 无 platform 时回退 metadata.musicInfo.source。
        assert_eq!(source["platform"], "kw");
        assert_eq!(source["fragment"], true);
        assert_eq!(source["lowBitrate"], true);
        assert_eq!(source["qualityConfidence"], "estimated");
    }

    #[test]
    fn completed_download_fallbacks_confidence_and_platform_and_missing_file() {
        let sdk = Arc::new(MockSdk::new());
        let (service, data) = make_service(sdk.clone(), "fallback");
        let files = MemoryFiles { existing: Default::default() };
        let cb = RecordCallbacks::default();
        let mut item = download_item();
        item["metadata"].as_object_mut().unwrap().remove("source");
        item["metadata"]["fragment"] = json!(true);

        // 本地文件不存在 -> 回退在线取链（不是读本地文件）。
        sdk.url_responses.lock().unwrap().insert(
            "kw".to_string(),
            VecDeque::from([Ok(json!({"url": "https://cdn.example.com/kw1.mp3", "type": "128k"}))]),
        );
        let url = get_music_url(&service, &files, &item, false, true, &cb).unwrap();
        assert_eq!(url, "https://cdn.example.com/kw1.mp3");
        assert_eq!(sdk.url_calls.lock().unwrap()[0], "kw:128k");
        // 在线回退回调的是在线真实音质（128k），不是下载元数据里的 320k。
        assert_eq!(cb.qualities.lock().unwrap()[0].0, "128k");

        let cb2 = RecordCallbacks::default();
        // 文件存在：无 storedSource 时缺省源信息、置信度回退 exact。
        let url = get_music_url(
            &service,
            &MemoryFiles { existing: ["/downloads/qingtian.mp3".to_string()].into_iter().collect() },
            &item,
            false,
            true,
            &cb2,
        )
        .unwrap();
        assert_eq!(url, "file:///downloads/qingtian.mp3");
        assert_eq!(
            cb2.qualities.lock().unwrap()[0],
            ("320k".to_string(), false, "exact".to_string())
        );
        let source = cb2.sources.lock().unwrap()[0].clone().unwrap();
        assert_eq!(source["id"], "");
        assert_eq!(source["name"], "");
        assert_eq!(source["platform"], "kw");
        assert_eq!(source["fragment"], true);
        assert_eq!(source["lowBitrate"], Value::Null);
        assert_eq!(source["qualityConfidence"], "exact");

        // metadata.fragment false / 缺失时由 storedSource.fragment 决定；非法置信度回落 exact。
        let mut item2 = download_item();
        item2["metadata"]["fragment"] = json!(false);
        item2["metadata"]["source"]["fragment"] = json!(false);
        item2["metadata"]["source"]["qualityConfidence"] = json!("unknown-x");
        let _ = get_music_url(
            &service,
            &MemoryFiles { existing: ["/downloads/qingtian.mp3".to_string()].into_iter().collect() },
            &item2,
            false,
            true,
            &cb2,
        )
        .unwrap();
        assert_eq!(cb2.fragments.lock().unwrap().last().copied(), Some(false));
        assert_eq!(
            cb2.qualities.lock().unwrap().last().cloned().unwrap(),
            ("320k".to_string(), true, "exact".to_string())
        );
        // 在线回退成功后按在线链路写入 128k URL 缓存，本地文件回放本身不覆盖元数据音质。
        assert_eq!(
            data.get_music_url(&online_music(), "128k", chrono::Utc::now().timestamp_millis()),
            "https://cdn.example.com/kw1.mp3"
        );
    }

    #[test]
    fn download_pic_and_lyric_prefer_cached_metadata_then_online() {
        let sdk = Arc::new(MockSdk::new());
        let (service, data) = make_service(sdk.clone(), "pic-lyric");
        let cb = RecordCallbacks::default();
        let mut item = download_item();
        item["metadata"]["musicInfo"]["meta"]["picUrl"] = json!("https://meta.example.com/p.jpg");

        assert_eq!(
            get_pic_url(&service, &item, false, Some("list1"), &cb).unwrap(),
            "https://meta.example.com/p.jpg"
        );
        sdk.pic_responses
            .lock()
            .unwrap()
            .push_back(Ok("https://online.example.com/p.jpg".to_string()));
        assert_eq!(
            get_pic_url(&service, &item, true, None, &cb).unwrap(),
            "https://online.example.com/p.jpg"
        );

        let music = online_music();
        let cached_lyric = json!({"lyric": "[00:01.00]缓存词", "tlyric": "", "rawlrcInfo": {"lyric": "[00:01.00]缓存词"}});
        data.save_lyric(&music, &cached_lyric).unwrap();
        let out = get_lyric_info(&service, &item, false, &cb).unwrap();
        assert_eq!(out["lyric"], "[00:01.00]缓存词");
        assert_eq!(out["rawlrcInfo"]["lyric"], "[00:01.00]缓存词");

        // 无缓存 -> 在线取词成功，且写入实际来源歌曲缓存。
        data.clear_lyric(None).unwrap();
        sdk.lyric_responses
            .lock()
            .unwrap()
            .push_back(Ok(json!({"lyric": "[00:02.00]新词", "tlyric": ""})));
        let out = get_lyric_info(&service, &item, false, &cb).unwrap();
        assert_eq!(out["lyric"], "[00:02.00]新词");
        assert_eq!(data.get_lyric(&music)["lyric"], "[00:02.00]新词");

        // 在线取词失败统一转成 failed。
        data.clear_lyric(None).unwrap();
        let err = get_lyric_info(&service, &item, true, &cb).unwrap_err();
        assert_eq!(err.message, "failed");
    }
}
