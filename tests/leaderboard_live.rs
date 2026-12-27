//! 真实网络真源验证（默认忽略）：`cargo test --test leaderboard_live -- --ignored --nocapture`。
//! 对 kw/kg/tx/wy/mg 逐一拉取榜单目录与第 1 页歌曲，验证适配器与真实接口契约。
//! 注：云主机出网经证书替换网关，默认 webpki 根证书会 TLS 失败，因此测试 SdkHttp 额外加载
//! 系统根证书（`SSL_CERT_FILE`）；请求准备/解析链路仍复用生产 `prepare_request`/`LeaderboardCore`。

use std::time::Duration;

use lx_music_mobile_rs::core::http_client::{block_on, HttpResponse};
use lx_music_mobile_rs::core::http_request::{prepare_request, RequestProfile};
use lx_music_mobile_rs::core::leaderboard::LeaderboardCore;
use lx_music_mobile_rs::utils::music_sdk::SdkHttp;
use serde_json::{Map, Value};

struct NativeCaHttp {
    app_version: String,
    client: reqwest::Client,
}

impl NativeCaHttp {
    fn new(app_version: &str) -> Self {
        let ca_path = std::env::var("SSL_CERT_FILE")
            .unwrap_or_else(|_| "/etc/ssl/certs/ca-certificates.crt".to_string());
        let pem = std::fs::read(ca_path).expect("read system CA bundle");
        let certs = reqwest::Certificate::from_pem_bundle(&pem).expect("parse CA bundle");
        let mut builder = reqwest::Client::builder().timeout(Duration::from_secs(20));
        for cert in certs {
            builder = builder.add_root_certificate(cert);
        }
        let client = builder.build().expect("build reqwest client");
        Self { app_version: app_version.to_string(), client }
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
                url: prepared.url.clone(),
                ok: status.is_success(),
            })
        })
        .map_err(|e| e.message)?
    }
}

#[test]
#[ignore = "requires real network"]
fn leaderboard_real_sources_return_boards_and_first_page() {
    let http = NativeCaHttp::new("1.2.3");
    let mut failures = Vec::new();
    for source in ["kw", "kg", "tx", "wy", "mg"] {
        let mut core = LeaderboardCore::new();
        let boards = match core.get_boards_list(source) {
            Ok(b) => b,
            Err(e) => {
                println!("[{source}] get_boards_list failed: {e}");
                failures.push(format!("{source}: boards: {e}"));
                continue;
            }
        };
        let list = boards.as_array().cloned().unwrap_or_default();
        assert!(!list.is_empty(), "[{source}] boards list empty");
        let board = &list[0];
        let id = board.get("id").and_then(|v| v.as_str()).unwrap_or_default();
        assert!(!id.is_empty(), "[{source}] board id empty: {board}");
        let page = match core.get_list_detail(&http, id, 1, false) {
            Ok(p) => p,
            Err(e) => {
                println!("[{source}] get_list_detail({id}) failed: {e}");
                failures.push(format!("{source}: detail({id}): {e}"));
                continue;
            }
        };
        let songs = page.get("list").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        let total = page.get("total").and_then(|v| v.as_i64()).unwrap_or(0);
        let first = songs.first().cloned().unwrap_or_default();
        println!(
            "[{source}] boards={} first_id={} first_name={} songs_page1={} total={} first_song={} first_singer={}",
            list.len(),
            id,
            board.get("name").and_then(|v| v.as_str()).unwrap_or(""),
            songs.len(),
            total,
            first.get("name").and_then(|v| v.as_str()).unwrap_or(""),
            first.get("singer").and_then(|v| v.as_str()).unwrap_or(""),
        );
        if songs.is_empty() {
            failures.push(format!("{source}: page 1 songs empty for {id}"));
        }
    }
    assert!(failures.is_empty(), "live leaderboard failures: {failures:?}");
}
