//! 对应原 `src/core/music/index.ts`：下载项 / 本地歌曲 / 在线歌曲统一入口分派。

use serde_json::Value;

use crate::core::music::download::{self, ExistsFileProvider};
use crate::core::music::local::{self, LocalMediaProvider};
use crate::core::music::online::{OnlineCallbacks, OnlineError, OnlineMusicService};

fn is_download_item(music_info: &Value) -> bool {
    music_info.get("progress").is_some()
}

fn is_local_music(music_info: &Value) -> bool {
    music_info.get("source").and_then(Value::as_str) == Some("local")
}

pub struct MediaFileProvider;

impl ExistsFileProvider for MediaFileProvider {
    fn exists_file(&self, path: &str) -> bool {
        std::path::Path::new(path).exists()
    }
}

/// 统一播放取链入口：`musicInfo` 含 `progress` 走下载项，`source=local` 走本地，否则在线。
/// 回调与返回语义与原版 `core/music/index.ts getMusicUrl` 一致（在线路径透传 onSource）。
#[allow(clippy::too_many_arguments)]
pub fn get_music_url(
    service: &OnlineMusicService,
    media: &dyn LocalMediaProvider,
    files: &dyn ExistsFileProvider,
    music_info: &Value,
    quality: Option<&str>,
    is_refresh: bool,
    allow_toggle_source: bool,
    record_play: bool,
    callbacks: &dyn OnlineCallbacks,
) -> Result<String, OnlineError> {
    if is_download_item(music_info) {
        download::get_music_url(
            service,
            files,
            music_info,
            is_refresh,
            allow_toggle_source,
            callbacks,
        )
    } else if is_local_music(music_info) {
        local::get_music_url(
            service,
            media,
            music_info,
            is_refresh,
            allow_toggle_source,
            callbacks,
        )
    } else {
        service
            .get_music_url(
                music_info,
                quality,
                is_refresh,
                allow_toggle_source,
                record_play,
                None,
                callbacks,
            )
            .map(|outcome| outcome.url)
    }
}

pub fn get_pic_path(
    service: &OnlineMusicService,
    media: &dyn LocalMediaProvider,
    music_info: &Value,
    is_refresh: bool,
    list_id: Option<&str>,
    callbacks: &dyn OnlineCallbacks,
) -> Result<String, OnlineError> {
    if is_download_item(music_info) {
        download::get_pic_url(service, music_info, is_refresh, list_id, callbacks)
    } else if is_local_music(music_info) {
        local::get_pic_url(
            service,
            media,
            music_info,
            list_id,
            is_refresh,
            false,
            callbacks,
        )
    } else {
        service.get_pic_url(music_info, list_id, is_refresh, true, callbacks)
    }
}

pub fn get_lyric_info(
    service: &OnlineMusicService,
    media: &dyn LocalMediaProvider,
    music_info: &Value,
    is_refresh: bool,
    callbacks: &dyn OnlineCallbacks,
) -> Result<Value, OnlineError> {
    if is_download_item(music_info) {
        download::get_lyric_info(service, music_info, is_refresh, callbacks)
    } else if is_local_music(music_info) {
        local::get_lyric_info(service, media, music_info, is_refresh, false, callbacks)
    } else {
        service.get_lyric_info(music_info, is_refresh, true, callbacks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::data_store::DataStore;
    use crate::core::health_log_runtime::HealthLogRuntime;
    use crate::core::music::online::{MusicSdk, OnlineCallbacks};
    use crate::plugins::storage::{MemoryStorage, Storage};
    use serde_json::json;
    use std::collections::{HashMap, HashSet, VecDeque};
    use std::sync::{Arc, Mutex};

    struct MockSdk {
        url: Mutex<VecDeque<Result<Value, OnlineError>>>,
        pic: Mutex<VecDeque<Result<String, OnlineError>>>,
        lyric: Mutex<VecDeque<Result<Value, OnlineError>>>,
    }

    impl MusicSdk for MockSdk {
        fn get_music_url(
            &self,
            _source: &str,
            _old_music_info: &Value,
            _quality: Option<&str>,
            _trace_id: Option<&str>,
        ) -> Result<Value, OnlineError> {
            self.url
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| Err(OnlineError::new("no url")))
        }
        fn get_pic(&self, _source: &str, _old_music_info: &Value) -> Result<String, OnlineError> {
            self.pic
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| Err(OnlineError::new("no pic")))
        }
        fn get_lyric(&self, _source: &str, _old_music_info: &Value) -> Result<Value, OnlineError> {
            self.lyric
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

    struct MemoryMedia {
        files: HashSet<String>,
        pics: HashMap<String, String>,
        lyrics: HashMap<String, String>,
    }

    impl LocalMediaProvider for MemoryMedia {
        fn exists_file(&self, path: &str) -> bool {
            self.files.contains(path)
        }
        fn stat_name(&self, _path: &str) -> Option<String> {
            None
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
        sources: Mutex<Vec<Option<Value>>>,
        updates: Mutex<Vec<(String, Value)>>,
    }

    impl OnlineCallbacks for RecordCallbacks {
        fn on_source(&self, source: Option<&Value>) {
            self.sources.lock().unwrap().push(source.cloned());
        }
        fn on_list_music_update(&self, list_id: &str, music_info: &Value) {
            self.updates
                .lock()
                .unwrap()
                .push((list_id.to_string(), music_info.clone()));
        }
    }

    fn make_service(sdk: Arc<MockSdk>, name: &str) -> OnlineMusicService {
        let data = DataStore::new(Storage::new(MemoryStorage::new()));
        let dir = std::env::temp_dir().join(format!(
            "lx-music-index-{name}-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        OnlineMusicService::new(
            data,
            sdk,
            HealthLogRuntime::new(dir),
            json!({"player.playQuality": "128k", "player.isS2t": false}),
            json!({"kw": ["128k"]}),
            json!({}),
            Arc::new(|| true),
        )
    }

    fn online_music() -> Value {
        json!({
            "id": "kw1",
            "source": "kw",
            "name": "晴天",
            "singer": "周杰伦",
            "meta": {"_qualitys": {"128k": true}, "picUrl": ""}
        })
    }

    #[test]
    fn music_url_routes_download_local_and_online_and_forwards_on_source() {
        let sdk = Arc::new(MockSdk {
            url: Mutex::new(VecDeque::from([Ok(json!({
                "url": "https://cdn.example.com/kw1.mp3",
                "type": "128k",
                "subSource": "suyin",
                "subSourceName": "苏音",
                "sourcePlatform": "kw"
            }))])),
            pic: Mutex::new(VecDeque::new()),
            lyric: Mutex::new(VecDeque::new()),
        });
        let service = make_service(sdk, "route-url");
        let media = MemoryMedia {
            files: ["/music/local.mp3".to_string()].into_iter().collect(),
            pics: HashMap::new(),
            lyrics: HashMap::new(),
        };
        let files = MemoryFiles {
            existing: ["/downloads/done.mp3".to_string()].into_iter().collect(),
        };
        let cb = RecordCallbacks::default();

        let download = json!({
            "id": "kw1",
            "progress": 50,
            "isComplate": true,
            "metadata": {
                "musicInfo": online_music(),
                "filePath": "/downloads/done.mp3",
                "quality": "128k"
            }
        });
        assert_eq!(
            get_music_url(&service, &media, &files, &download, None, false, true, true, &cb).unwrap(),
            "file:///downloads/done.mp3"
        );

        let local = json!({
            "id": "l1",
            "source": "local",
            "name": "本地",
            "singer": "",
            "meta": {"filePath": "/music/local.mp3"}
        });
        assert_eq!(
            get_music_url(&service, &media, &files, &local, None, false, true, true, &cb).unwrap(),
            "/music/local.mp3"
        );

        let online = online_music();
        assert_eq!(
            get_music_url(&service, &media, &files, &online, Some("128k"), false, true, true, &cb).unwrap(),
            "https://cdn.example.com/kw1.mp3"
        );
        let sources = cb.sources.lock().unwrap().clone();
        // 下载项本地回放与在线播放都会回传 onSource；最后一次必须是在线透传的子源。
        assert_eq!(sources.len(), 2);
        assert_eq!(sources[1].as_ref().unwrap()["id"], "suyin");
    }

    struct MemoryFiles {
        existing: HashSet<String>,
    }

    impl ExistsFileProvider for MemoryFiles {
        fn exists_file(&self, path: &str) -> bool {
            self.existing.contains(path)
        }
    }

    #[test]
    fn pic_and_lyric_route_to_download_local_and_online() {
        let sdk = Arc::new(MockSdk {
            url: Mutex::new(VecDeque::new()),
            pic: Mutex::new(VecDeque::from([Ok("https://online.example.com/p.jpg".to_string())])),
            lyric: Mutex::new(VecDeque::from([Ok(json!({"lyric": "[00:01.00]在线", "tlyric": ""}))])),
        });
        let service = make_service(sdk, "route-aux");
        let local_with_files = MemoryMedia {
            files: HashSet::new(),
            pics: HashMap::from([("/music/local.mp3".to_string(), "/img/local.jpg".to_string())]),
            lyrics: HashMap::from([(
                "/music/local.mp3".to_string(),
                "[00:01.00]本地文件".to_string(),
            )]),
        };
        let cb = RecordCallbacks::default();

        let mut download = json!({
            "id": "kw1",
            "progress": 1,
            "metadata": {
                "musicInfo": online_music(),
                "filePath": "/downloads/done.mp3"
            }
        });
        download["metadata"]["musicInfo"]["meta"]["picUrl"] = json!("https://meta.example.com/p.jpg");
        assert_eq!(
            get_pic_path(&service, &local_with_files, &download, false, Some("list1"), &cb).unwrap(),
            "https://meta.example.com/p.jpg"
        );

        let local = json!({
            "id": "l1",
            "source": "local",
            "name": "本地",
            "singer": "",
            "meta": {"filePath": "/music/local.mp3", "picUrl": ""}
        });
        assert_eq!(
            get_pic_path(&service, &local_with_files, &local, false, None, &cb).unwrap(),
            "file:///img/local.jpg"
        );
        let local_lyric = get_lyric_info(&service, &local_with_files, &local, false, &cb).unwrap();
        assert_eq!(local_lyric["lyric"], "[00:01.00]本地文件");

        let online = online_music();
        assert_eq!(
            get_pic_path(&service, &local_with_files, &online, false, None, &cb).unwrap(),
            "https://online.example.com/p.jpg"
        );
        let online_lyric = get_lyric_info(&service, &local_with_files, &online, false, &cb).unwrap();
        assert_eq!(online_lyric["lyric"], "[00:01.00]在线");
        // 下载项无缓存歌词 -> 在线取词当前队列为空应转 failed，确认走下载分支。
        let empty_media = MemoryMedia {
            files: HashSet::new(),
            pics: HashMap::new(),
            lyrics: HashMap::new(),
        };
        let err = get_lyric_info(&service, &empty_media, &download, true, &cb).unwrap_err();
        assert_eq!(err.message, "failed");
    }
}
