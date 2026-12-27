//! `MusicSdk` 的用户音源桥实现：将 `UserApiClient` 的 musicUrl 与快照能力接入在线取链服务；
//! 内置封面/歌词/跨源搜索走六平台内置适配器（`kw/kg/tx/wy/mg/au`），`local` 等仍走用户音源脚本。

use std::sync::Arc;

use serde_json::Value;

use crate::core::music::online::{MusicSdk, OnlineError};
use crate::core::user_api_service::{UserApiCallError, UserApiClient};
use crate::utils::music_sdk::{find_music_for_info, HttpSdkClient, SdkHttp};

pub type OtherSourceFinder =
    Arc<dyn Fn(&Value) -> Result<Vec<Value>, OnlineError> + Send + Sync>;

pub struct UserApiMusicSdk {
    client: UserApiClient,
    other_source_finder: Option<OtherSourceFinder>,
    builtin_http: Option<Arc<dyn SdkHttp>>,
}

impl UserApiMusicSdk {
    pub fn new(client: UserApiClient) -> Self {
        Self {
            client,
            other_source_finder: None,
            builtin_http: None,
        }
    }

    pub fn with_other_source_finder(mut self, finder: OtherSourceFinder) -> Self {
        self.other_source_finder = Some(finder);
        self
    }

    /// 接入内置六平台搜索（`searchMusic` + `findMusic`）、内置封面与内置歌词，
    /// 替换默认空候选 finder。
    pub fn with_builtin_other_source_finder(mut self, app_version: impl Into<String>) -> Self {
        let http: Arc<dyn SdkHttp> = Arc::new(HttpSdkClient::new(app_version));
        self.builtin_http = Some(http.clone());
        self.other_source_finder = Some(builtin_other_source_finder(http));
        self
    }

    /// 与 `with_builtin_other_source_finder` 等价，但允许注入自定义 HTTP 实现（测试/离线回放）。
    pub fn with_other_source_http(mut self, http: Arc<dyn SdkHttp>) -> Self {
        self.builtin_http = Some(http.clone());
        self.other_source_finder = Some(builtin_other_source_finder(http));
        self
    }

    /// 显式接入内置平台适配器（搜索/封面/歌词共享同一 HTTP 客户端）。
    pub fn with_builtin_platform_adapters(self, app_version: impl Into<String>) -> Self {
        self.with_builtin_other_source_finder(app_version)
    }
}

/// 构造内置跨源 finder：按原版 `findMusic(musicInfo)` 先并发搜索再筛选排序。
pub fn builtin_other_source_finder(http: Arc<dyn SdkHttp>) -> OtherSourceFinder {
    Arc::new(move |search_info: &Value| Ok(find_music_for_info(&http, search_info)))
}

fn map_call_error(err: UserApiCallError) -> OnlineError {
    OnlineError {
        code: err.code,
        message: err.message,
        source_id: None,
        attempts: None,
    }
}

impl MusicSdk for UserApiMusicSdk {
    fn get_music_url(
        &self,
        source: &str,
        old_music_info: &Value,
        quality: Option<&str>,
        trace_id: Option<&str>,
    ) -> Result<Value, OnlineError> {
        self.client
            .get_music_url(source, old_music_info, quality, trace_id)
            .map_err(map_call_error)
    }

    fn get_pic(&self, source: &str, old_music_info: &Value) -> Result<String, OnlineError> {
        if let Some(http) = &self.builtin_http {
            if matches!(source, "kw" | "kg" | "tx" | "wy" | "mg" | "au") {
                let value = crate::utils::music_sdk::pic::get_pic(&**http, source, old_music_info)
                    .map_err(OnlineError::new)?;
                return Ok(match value {
                    Value::String(s) => s,
                    Value::Null => String::new(),
                    other => crate::utils::js::js_string(Some(&other)),
                });
            }
        }
        let value = self
            .client
            .get_pic(source, old_music_info)
            .map_err(map_call_error)?;
        match value {
            Value::String(s) => Ok(s),
            other => Ok(crate::utils::js::js_string(Some(&other))),
        }
    }

    fn get_lyric(&self, source: &str, old_music_info: &Value) -> Result<Value, OnlineError> {
        if let Some(http) = &self.builtin_http {
            if matches!(source, "kw" | "kg" | "tx" | "wy" | "mg") {
                return crate::utils::music_sdk::lyric::get_lyric(source, http, old_music_info)
                    .map_err(OnlineError::new);
            }
            if source == "au" {
                return Ok(serde_json::json!({ "lyric": "", "rawlrc": "" }));
            }
        }
        self.client
            .get_lyric(source, old_music_info)
            .map_err(map_call_error)
    }

    fn find_other_source(&self, search_info: &Value) -> Result<Vec<Value>, OnlineError> {
        match &self.other_source_finder {
            Some(finder) => finder(search_info),
            None => Ok(Vec::new()),
        }
    }

    fn supports_source(&self, source: &str) -> bool {
        self.client.snapshot().apis.contains_key(source)
    }

    fn has_get_music_url(&self, source: &str) -> bool {
        self.client.has_action(source, "musicUrl")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::user_api_service::{UserApiService, UserApiServiceOptions};
    use crate::plugins::storage::{MemoryStorage, Storage};
    use serde_json::json;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    #[test]
    fn adapter_reports_snapshot_capabilities_and_music_url() {
        let storage = Storage::new(MemoryStorage::new());
        let script = r#"/**
 * @name A
 * @description d
 * @author t
 * @homepage https://e.com
 * @version 1.0.0
 */
lx.send('inited', {
  sources: {
    kw: {
      type: 'music',
      actions: ['musicUrl', 'pic', 'lyric'],
      qualitys: ['128k', '320k'],
      fallbackOwner: 'host'
    }
  }
})
lx.on('request', async(req) => {
  if (req.action === 'musicUrl') {
    return { url: 'https://cdn.example.com/a.mp3', type: req.info.type, subSource: 's1', subSourceName: '子源', sourcePlatform: 'kw' }
  }
  if (req.action === 'pic') return 'https://cdn.example.com/p.jpg'
  throw new Error('no')
})
"#;
        let (mut service, _events) =
            UserApiService::spawn(UserApiServiceOptions::new("api1").with_storage(storage)).unwrap();
        let meta = json!({
            "id": "api1",
            "name": "A",
            "description": "d",
            "author": "t",
            "homepage": "https://e.com",
            "version": "1.0.0"
        });
        let client = service.client();
        // 使用运行时加载脚本；等待 Init 完成使 api 描述符进入快照
        service.load_script(meta, script);
        let deadline = Instant::now() + Duration::from_secs(3);
        while !client.snapshot().apis.contains_key("kw") && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(client.snapshot().apis.contains_key("kw"));
        let sdk = UserApiMusicSdk::new(client.clone());
        assert!(sdk.supports_source("kw"));
        assert!(sdk.has_get_music_url("kw"));
        let info = json!({"source": "kw", "songmid": "1"});
        let url = sdk.get_music_url("kw", &info, Some("320k"), Some("t")).unwrap();
        assert_eq!(url["url"], "https://cdn.example.com/a.mp3");
        assert_eq!(url["type"], "320k");
        assert_eq!(url["subSource"], "s1");
        let pic = sdk.get_pic("kw", &info).unwrap();
        assert_eq!(pic, "https://cdn.example.com/p.jpg");
        assert!(sdk.find_other_source(&json!({})).unwrap().is_empty());
        service.shutdown();
    }

    struct BuiltinMockHttp {
        calls: Mutex<Vec<String>>,
    }

    impl BuiltinMockHttp {
        fn new() -> Self {
            Self { calls: Mutex::new(Vec::new()) }
        }
        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl SdkHttp for BuiltinMockHttp {
        fn fetch(
            &self,
            url: &str,
            _options: &Value,
        ) -> Result<crate::core::http_client::HttpResponse, String> {
            self.calls.lock().unwrap().push(url.to_string());
            let body = if url.contains("artistpicserver") {
                json!("https://img.example.com/kw.jpg")
            } else {
                json!({})
            };
            Ok(crate::core::http_client::HttpResponse {
                headers: serde_json::Map::new(),
                body,
                status_code: 200,
                status_message: "OK".to_string(),
                url: url.to_string(),
                ok: true,
            })
        }
    }

    #[test]
    fn builtin_adapters_override_pic_and_lyric_and_local_stays_on_script() {
        let storage = Storage::new(MemoryStorage::new());
        let script = r#"/**
 * @name A
 * @description d
 * @author t
 * @homepage https://e.com
 * @version 1.0.0
 */
lx.send('inited', {
  sources: {
    kw: { type: 'music', actions: ['musicUrl', 'pic', 'lyric'], qualitys: ['128k'] },
    local: { type: 'music', actions: ['pic', 'lyric'], qualitys: ['128k'] }
  }
})
lx.on('request', async(req) => {
  if (req.action === 'pic' && req.source === 'local') return 'https://local.example.com/p.jpg'
  if (req.action === 'pic') return 'https://script.example.com/p.jpg'
  throw new Error('no')
})
"#;
        let (mut service, _events) =
            UserApiService::spawn(UserApiServiceOptions::new("api1").with_storage(storage)).unwrap();
        let meta = json!({"id":"api1","name":"A","description":"d","author":"t","homepage":"https://e.com","version":"1.0.0"});
        let client = service.client();
        service.load_script(meta, script);
        let deadline = Instant::now() + Duration::from_secs(3);
        while !client.snapshot().apis.contains_key("kw") && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        let http = Arc::new(BuiltinMockHttp::new());
        let sdk = UserApiMusicSdk::new(client).with_other_source_http(http.clone());
        let info = json!({"source": "kw", "songmid": "1", "id": 1, "meta": {"picUrl": "https://x/p.jpg"}});
        assert_eq!(sdk.get_pic("kw", &info).unwrap(), "https://img.example.com/kw.jpg");
        assert!(http.calls().iter().any(|u| u.contains("artistpicserver")));
        let local_info = json!({"source": "local", "songmid": "1"});
        assert_eq!(sdk.get_pic("local", &local_info).unwrap(), "https://local.example.com/p.jpg");
        let au_lyric = sdk.get_lyric("au", &json!({"source": "au"})).unwrap();
        assert_eq!(au_lyric["lyric"], json!(""));
        assert_eq!(au_lyric["rawlrc"], json!(""));
        service.shutdown();
    }
}
