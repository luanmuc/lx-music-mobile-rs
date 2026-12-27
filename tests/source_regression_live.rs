//! G-03 真实网络真源回归（默认忽略）：
//! `LX_EXTRA_CA_BUNDLE=/etc/ssl/certs/ca-certificates.crt cargo test --test source_regression_live -- --ignored --nocapture`
//! 覆盖：内置平台搜索/歌词/歌单、内置聚合音源（以用户音源方式导入）取链/封面/歌词/健康，
//! 以及用户 `lx-source.js` 动作契约（musicUrl/lyric/pic/health）。搜索与歌单按当前架构走内置平台 SDK，
//! 自定义/内置聚合脚本按 `UserApiService` 的用户音源契约走 request 动作。

use std::time::{Duration, Instant};

use lx_music_mobile_rs::config::constant::STORAGE_DATA_PREFIX;
use lx_music_mobile_rs::config::default_setting::default_setting;
use lx_music_mobile_rs::app_controller::builtin_source_script;
use lx_music_mobile_rs::core::api_source::UserApiController;
use lx_music_mobile_rs::core::data_store::DataStore;
use lx_music_mobile_rs::core::http_client::{block_on, HttpResponse};
use lx_music_mobile_rs::core::http_request::{prepare_request, RequestProfile};
use lx_music_mobile_rs::core::leaderboard::LeaderboardCore;
use lx_music_mobile_rs::core::songlist::SonglistCore;
use lx_music_mobile_rs::core::user_api::UserApiStore;
use lx_music_mobile_rs::core::user_api_service::UserApiServiceOptions;
use lx_music_mobile_rs::plugins::storage::{MemoryStorage, Storage};
use lx_music_mobile_rs::utils::music_info::to_old_music_info;
use lx_music_mobile_rs::utils::music_sdk::{search_platform, SdkHttp};
use serde_json::{json, Map, Value};
use std::sync::{Arc, Mutex};

struct NativeCaHttp {
    app_version: String,
    client: reqwest::Client,
}

impl NativeCaHttp {
    fn new(app_version: &str) -> Self {
        let ca_path = std::env::var("LX_EXTRA_CA_BUNDLE")
            .or_else(|_| std::env::var("SSL_CERT_FILE"))
            .unwrap_or_else(|_| "/etc/ssl/certs/ca-certificates.crt".to_string());
        let pem = std::fs::read(ca_path).expect("read CA bundle");
        let certs = reqwest::Certificate::from_pem_bundle(&pem).expect("parse CA bundle");
        let mut builder = reqwest::Client::builder().timeout(Duration::from_secs(25));
        for cert in certs {
            builder = builder.add_root_certificate(cert);
        }
        Self {
            app_version: app_version.to_string(),
            client: builder.build().expect("build reqwest client"),
        }
    }
}

impl SdkHttp for NativeCaHttp {
    fn fetch(&self, url: &str, options: &Value) -> Result<HttpResponse, String> {
        let prepared = prepare_request(url, options, RequestProfile::Standard, &self.app_version);
        let client = self.client.clone();
        block_on(async move {
            let method = reqwest::Method::from_bytes(prepared.method.to_uppercase().as_bytes())
                .map_err(|e| e.to_string())?;
            let mut req = client.request(method, &prepared.url);
            for (key, value) in &prepared.headers {
                req = req.header(key, value);
            }
            if let Some(body) = &prepared.body {
                req = req.body(body.clone());
            }
            let resp = req.send().await.map_err(|e| format!("{e:#}"))?;
            let status = resp.status();
            let mut headers = Map::new();
            for (name, value) in resp.headers() {
                headers.insert(
                    name.as_str().to_string(),
                    Value::String(value.to_str().unwrap_or("").to_string()),
                );
            }
            let text = resp.text().await.map_err(|e| e.to_string())?;
            let body = serde_json::from_str::<Value>(&text).unwrap_or(Value::String(text));
            Ok(HttpResponse {
                headers,
                body,
                status_code: status.as_u16(),
                status_message: status.canonical_reason().unwrap_or("").to_string(),
                url: prepared.url,
                ok: status.is_success(),
            })
        })
        .map_err(|e| e.message)?
    }
}

fn setup_controller() -> (DataStore, UserApiController) {
    let storage = Storage::new(MemoryStorage::new());
    let data = DataStore::new(storage.clone());
    let default_setting = Value::Object(default_setting());
    storage
        .save_data(STORAGE_DATA_PREFIX.setting, &default_setting)
        .unwrap();
    let store = Arc::new(Mutex::new(UserApiStore::new()));
    let setting = Arc::new(Mutex::new(default_setting));
    let options = UserApiServiceOptions::new("").with_storage(storage);
    let (controller, _events) =
        UserApiController::new(data.clone(), store, setting, options).unwrap();
    (data, controller)
}

fn wait_until<F: FnMut() -> bool>(mut condition: F, timeout_ms: u64) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(timeout_ms) {
        if condition() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    condition()
}

fn song_url(result: &Value) -> String {
    result
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

#[test]
#[ignore = "requires real network"]
fn real_sources_cover_search_songlist_url_lyric_health() {
    let http = NativeCaHttp::new("1.9.4-b27");

    // 1) 搜索：内置平台适配器真实联网（kw / wy）。
    let kw_search = search_platform(&http, "kw", "周深", 1, Some(5)).expect("kw search");
    let kw_list = kw_search["list"].as_array().cloned().unwrap_or_default();
    assert!(!kw_list.is_empty(), "kw search empty: {kw_search}");
    let kw_song = kw_list[0].clone(); // kw 搜索适配器直接输出旧版 musicInfo
    println!(
        "[search kw] count={} first={} singer={}",
        kw_list.len(),
        kw_song["name"], kw_song["singer"]
    );

    // wy 搜索走 eapi，云主机网关下可能触发接口重试；歌词回归改用 wy 榜单首曲（真实接口已覆盖）。
    let mut leaderboard = LeaderboardCore::new();
    let wy_boards = leaderboard.get_boards_list("wy").expect("wy boards");
    let wy_board_id = wy_boards
        .as_array()
        .and_then(|a| a.first())
        .and_then(|b| b.get("id"))
        .and_then(Value::as_str)
        .expect("wy board id")
        .to_string();
    let wy_page = leaderboard
        .get_list_detail(&http, &wy_board_id, 1, false)
        .expect("wy leaderboard page");
    let wy_songs = wy_page["list"].as_array().cloned().unwrap_or_default();
    let wy_song = wy_songs
        .first()
        .cloned()
        .expect("wy leaderboard first song");
    println!(
        "[wy leaderboard] board={} count={} first={} singer={}",
        wy_board_id, wy_songs.len(), wy_song["name"], wy_song["singer"]
    );

    // 2) 歌单：标签 + 首屏列表（kw）。
    let mut songlist = SonglistCore::new();
    let tags = songlist.get_tags(&http, "kw").expect("kw songlist tags");
    println!(
        "[songlist kw] hotBranches={} tagGroups={}",
        tags["hotTag"].as_array().map(Vec::len).unwrap_or(0),
        tags["tags"].as_array().map(Vec::len).unwrap_or(0)
    );
    let hot_id = tags["hotTag"]
        .as_array()
        .and_then(|a| a.iter().find_map(|item| item.get("id").and_then(Value::as_str)))
        .or_else(|| {
            tags["tags"].as_array().and_then(|groups| {
                groups.iter().find_map(|group| {
                    group
                        .get("list")
                        .and_then(Value::as_array)
                        .and_then(|l| l.iter().find_map(|item| item.get("id").and_then(Value::as_str)))
                })
            })
        })
        .unwrap_or_default();
    println!("[songlist kw] picked hot id={hot_id}");
    let page = songlist
        .get_list(&http, "kw", hot_id, "new", 1, false)
        .expect("kw songlist list");
    let songs = page["list"].as_array().cloned().unwrap_or_default();
    assert!(!songs.is_empty(), "kw songlist list empty: {page}");
    println!(
        "[songlist kw] songs_page1={} total={} first={}",
        songs.len(), page["total"], songs[0]["name"]
    );

    // 3) 内置聚合音源以用户音源方式导入，真实联网取链/封面/歌词/健康。
    let (_data, controller) = setup_controller();
    let outcome = controller.startup_user_apis(
        Some(builtin_source_script()),
        "1.9.4-b27",
        true,
        chrono::Utc::now().timestamp_millis(),
        "zh_cn",
        "123",
    );
    assert!(outcome.imported, "builtin source not imported");
    let client = controller.service_client();
    assert!(
        wait_until(
            || client.snapshot().apis.contains_key("kw")
                && client.snapshot().apis.contains_key("wy")
                && client.snapshot().status.status,
            5000
        ),
        "builtin source did not become ready: {:?}",
        client.snapshot().status
    );
    println!(
        "[builtin] apis={:?} version={}",
        client.snapshot().apis.keys().collect::<Vec<_>>(),
        client.snapshot().active_source_version
    );

    let mut url_attempt: Option<(Value, Value)> = None;
    'queries: for query in ["稻香", "起风了"] {
        let search = search_platform(&http, "kw", query, 1, Some(5)).expect("kw url search");
        for candidate in search["list"].as_array().cloned().unwrap_or_default() {
            match client.get_music_url("kw", &candidate, Some("128k"), Some("g03-live")) {
                Ok(result) if !song_url(&result).is_empty() => {
                    println!(
                        "[builtin kw] musicUrl candidate query={query} name={} songmid={}",
                        candidate["name"], candidate["songmid"]
                    );
                    url_attempt = Some((candidate, result));
                    break 'queries;
                }
                Ok(result) => println!(
                    "[builtin kw] musicUrl empty query={query} name={}: {result}",
                    candidate["name"]
                ),
                Err(err) => println!(
                    "[builtin kw] musicUrl failed query={query} name={} songmid={}: {}",
                    candidate["name"], candidate["songmid"], err.message
                ),
            }
        }
    }
    let (url_song, url_result) = url_attempt.expect("builtin kw musicUrl for classic catalog");
    let url = song_url(&url_result);
    assert!(!url.is_empty(), "builtin kw url empty: {url_result}");
    println!(
        "[builtin kw] musicUrl type={} subSource={} urlHost={}",
        url_result["type"],
        url_result["subSource"],
        url.split('/').nth(2).unwrap_or("")
    );

    let mut pic_ok: Option<String> = None;
    let mut pic_candidates = kw_list.clone();
    if !pic_candidates.iter().any(|s| s["songmid"] == url_song["songmid"]) {
        pic_candidates.push(url_song.clone());
    }
    for candidate in pic_candidates {
        match client.get_pic("kw", &candidate) {
            Ok(pic) => {
                let pic_url = crate::value_to_string(&pic);
                if !pic_url.is_empty() {
                    println!(
                        "[builtin kw] pic ok name={} host={}",
                        candidate["name"],
                        pic_url.split('/').nth(2).unwrap_or("")
                    );
                    pic_ok = Some(pic_url);
                    break;
                }
                println!("[builtin kw] pic empty name={}", candidate["name"]);
            }
            Err(err) => println!(
                "[builtin kw] pic failed name={}: {}",
                candidate["name"], err.message
            ),
        }
    }
    assert!(pic_ok.is_some(), "builtin kw pic all candidates failed");

    let mut lyric_ok: Option<(String, Value)> = None;
    let mut lyric_errors = Vec::new();
    for candidate in wy_songs.iter().take(12) {
        let old_candidate = to_old_music_info(candidate);
        match client.get_lyric("wy", &old_candidate) {
            Ok(lyric) => {
                let text = lyric["lyric"].as_str().unwrap_or_default().to_string();
                if !text.is_empty() {
                    println!(
                        "[builtin wy] lyric ok song={} chars={}",
                        candidate["name"],
                        text.chars().count()
                    );
                    lyric_ok = Some((text, lyric));
                    break;
                }
                lyric_errors.push(format!("{}: empty", candidate["name"]));
            }
            Err(e) => {
                lyric_errors.push(format!("{}: {}", candidate["name"], e.message));
            }
        }
    }
    let (lyric_text, lyric) = lyric_ok.unwrap_or_else(|| {
        panic!("builtin wy lyric failed for first 12 leaderboard songs: {lyric_errors:?}")
    });
    assert!(!lyric_text.is_empty(), "builtin wy lyric empty: {lyric}");

    let health = client.get_health("kw").expect("builtin kw health");
    assert!(health.is_object(), "builtin kw health not object: {health}");
    println!(
        "[builtin kw] health keys={:?}",
        health.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>())
    );

    // 4) 用户 lx-source.js 动作契约：独立加载一段带 songList/search 无关动作的最小用户脚本。
    let script = r#"/**
 * @name G03 Live User Source
 * @description 用户音源动作契约实测
 * @author test
 * @homepage https://example.com
 * @version 1.0.0
 */
lx.send('inited', {
  sources: {
    kw: {
      name: '测试源',
      type: 'music',
      actions: ['musicUrl', 'lyric', 'pic', 'health'],
      qualitys: ['128k'],
      fallbackOwner: 'host'
    }
  }
})
lx.on('request', async (req) => {
  if (req.action === 'musicUrl') {
    return {
      url: 'https://cdn.example.com/g03-user-source.mp3',
      type: req.info.type || '128k',
      subSource: 'user',
      subSourceName: '用户源',
      sourcePlatform: 'kw'
    }
  }
  if (req.action === 'lyric') {
    return { lyric: '[00:00.00]用户音源歌词', rawlrc: '[00:00.00]用户音源歌词' }
  }
  if (req.action === 'pic') return 'https://cdn.example.com/g03-user-source.jpg'
  if (req.action === 'health') {
    return { source: 'kw', summary: 'ok', events: [], updatedAt: Date.now() }
  }
  throw new Error('unsupported action: ' + req.action)
})
"#;
    let storage = Storage::new(MemoryStorage::new());
    let data = DataStore::new(storage.clone());
    let default_setting = Value::Object(default_setting());
    storage
        .save_data(STORAGE_DATA_PREFIX.setting, &default_setting)
        .unwrap();
    let api = data.add_user_api(script, 1000, "zh_cn", "456").expect("add user api");
    let api_id = api["id"].as_str().expect("user api id").to_string();
    let store = Arc::new(Mutex::new(UserApiStore::new()));
    store.lock().unwrap().set_list(data.get_user_api_list());
    let setting = Arc::new(Mutex::new(default_setting));
    let options = UserApiServiceOptions::new("").with_storage(storage.clone());
    let (user_controller, _events) =
        UserApiController::new(data, store, setting, options).unwrap();
    let user_client = user_controller.service_client();
    let waiter = user_controller.set_api_source(&api_id, 0);
    assert_eq!(waiter.wait_timeout(Duration::from_secs(5)), Some(true));
    assert!(
        wait_until(
            || user_client.snapshot().apis.contains_key("kw")
                && user_client.snapshot().status.status,
            5000
        ),
        "user source not ready: {:?}",
        user_client.snapshot().status
    );
    let user_info = json!({"source": "kw", "songmid": "1", "name": "user-source-smoke"});
    let url_result = user_client
        .get_music_url("kw", &user_info, Some("128k"), Some("g03-user"))
        .expect("user source musicUrl");
    assert_eq!(url_result["url"], "https://cdn.example.com/g03-user-source.mp3");
    let lyric = user_client.get_lyric("kw", &user_info).expect("user source lyric");
    assert_eq!(lyric["lyric"], "[00:00.00]用户音源歌词");
    let pic = user_client.get_pic("kw", &user_info).expect("user source pic");
    assert_eq!(crate::value_to_string(&pic), "https://cdn.example.com/g03-user-source.jpg");
    let health = user_client.get_health("kw").expect("user source health");
    assert_eq!(health["summary"], "ok");
    println!("[user-source] musicUrl/lyric/pic/health actions ok");
}

fn value_to_string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}
