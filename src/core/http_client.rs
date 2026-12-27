//! 对应原 `request.js` / `userApi/request.js` 的 fetch 行为：15s/13s 超时、响应头/文本/JSON 回退、
//! 二进制 Buffer 与媒体信封、错误文案映射。基于 reqwest + rustls-webpki-roots，可供 Android 使用。

use std::sync::OnceLock;
use std::time::Duration;

use reqwest::header::{HeaderName, HeaderValue};
use reqwest::Method;
use serde_json::{json, Map, Value};

use crate::core::http_request::{prepare_request, PreparedRequest, RequestProfile};
use crate::core::user_api_media::{encode_media_body, MEDIA_CHUNK_BYTES};

pub const REQUEST_MSG_FAIL: &str = "请求异常😮，可以多试几次，若还是不行就换一首吧。。。";
pub const REQUEST_MSG_UNACHIEVABLE: &str = "哦No😱...接口无法访问了！";
pub const REQUEST_MSG_TIMEOUT: &str = "请求超时";
pub const REQUEST_MSG_NOT_CONNECT_NETWORK: &str = "无法连接到服务器";
pub const REQUEST_MSG_CANCEL_REQUEST: &str = "取消http请求";
pub const REQUEST_MSG_TOO_MANY_REQUESTS: &str = "服务器繁忙";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpErrorKind {
    Unachievable,
    Timeout,
    NotConnectNetwork,
    Canceled,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpError {
    pub kind: HttpErrorKind,
    pub message: String,
}

impl HttpError {
    pub fn new(kind: HttpErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn unachievable() -> Self {
        Self::new(HttpErrorKind::Unachievable, REQUEST_MSG_UNACHIEVABLE)
    }

    pub fn timeout() -> Self {
        Self::new(HttpErrorKind::Timeout, REQUEST_MSG_TIMEOUT)
    }

    pub fn not_connect_network() -> Self {
        Self::new(HttpErrorKind::NotConnectNetwork, REQUEST_MSG_NOT_CONNECT_NETWORK)
    }
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for HttpError {}

#[derive(Debug, Clone, PartialEq)]
pub struct HttpResponse {
    pub headers: Map<String, Value>,
    pub body: Value,
    pub status_code: u16,
    pub status_message: String,
    pub url: String,
    pub ok: bool,
}

impl HttpResponse {
    /// 与原版 `fetchData` 返回对象同形（供脚本桥/调试输出）。
    pub fn to_json(&self) -> Value {
        json!({
            "headers": Value::Object(self.headers.clone()),
            "body": self.body,
            "statusCode": self.status_code,
            "statusMessage": self.status_message,
            "url": self.url,
            "ok": self.ok
        })
    }
}

/// 按原版 `httpFetch` 的 catch 分支映射错误文案。
pub fn map_fetch_error_message(msg: &str) -> HttpError {
    match msg {
        "socket hang up" => HttpError::unachievable(),
        "Aborted" => HttpError::timeout(),
        "Network request failed" => HttpError::not_connect_network(),
        other => HttpError::new(HttpErrorKind::Other, other),
    }
}

fn map_reqwest_error(err: reqwest::Error) -> HttpError {
    if err.is_timeout() {
        return HttpError::timeout();
    }
    if err.is_connect() {
        return HttpError::not_connect_network();
    }
    let text = err.to_string();
    if text.contains("connection closed before message completed")
        || text.contains("connection reset")
    {
        return HttpError::unachievable();
    }
    HttpError::new(HttpErrorKind::Other, text)
}

/// 发送已准备请求（对应 `fetchData(...).request` 最终 resolve 的 response）。
pub async fn send_request(prepared: &PreparedRequest) -> Result<HttpResponse, HttpError> {
    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_millis(prepared.timeout_ms));
    // 云主机/测试网关可注入额外 CA 根证书；Android 生产环境不设置该变量，行为不变。
    if let Ok(ca_path) = std::env::var("LX_EXTRA_CA_BUNDLE") {
        if let Ok(pem) = std::fs::read(&ca_path) {
            if let Ok(certs) = reqwest::Certificate::from_pem_bundle(&pem) {
                for cert in certs {
                    builder = builder.add_root_certificate(cert);
                }
            }
        }
    }
    let client = builder.build().map_err(map_reqwest_error)?;
    let method = Method::from_bytes(prepared.method.to_uppercase().as_bytes())
        .map_err(|e| HttpError::new(HttpErrorKind::Other, e.to_string()))?;
    let mut req = client.request(method, &prepared.url);
    for (key, value) in &prepared.headers {
        let name = HeaderName::from_bytes(key.as_bytes())
            .map_err(|e| HttpError::new(HttpErrorKind::Other, e.to_string()))?;
        let val = HeaderValue::from_str(value)
            .map_err(|e| HttpError::new(HttpErrorKind::Other, e.to_string()))?;
        req = req.header(name, val);
    }
    if let Some(body) = &prepared.body {
        req = req.body(body.clone());
    }
    let resp = req.send().await.map_err(map_reqwest_error)?;
    let status = resp.status();
    let status_code = status.as_u16();
    let status_message = status.canonical_reason().unwrap_or("").to_string();
    let ok = status.is_success();
    let url = resp.url().to_string();
    let mut headers = Map::new();
    for (name, value) in resp.headers() {
        let value_str = value
            .to_str()
            .map(str::to_string)
            .unwrap_or_else(|_| String::from_utf8_lossy(value.as_bytes()).to_string());
        headers.insert(name.as_str().to_string(), Value::String(value_str));
    }

    let body = if prepared.binary {
        let bytes = resp.bytes().await.map_err(map_reqwest_error)?;
        if prepared.media_envelope {
            encode_media_body(&bytes, MEDIA_CHUNK_BYTES)
                .map_err(|e| HttpError::new(HttpErrorKind::Other, e))?
        } else {
            // Node Buffer JSON.stringify 形态：{ type: 'Buffer', data: number[] }
            json!({"type": "Buffer", "data": bytes.to_vec()})
        }
    } else {
        let text = resp.text().await.map_err(map_reqwest_error)?;
        serde_json::from_str::<Value>(&text).unwrap_or(Value::String(text))
    };

    Ok(HttpResponse {
        headers,
        body,
        status_code,
        status_message,
        url,
        ok,
    })
}

/// 便捷入口：按标准/自定义音源配置准备请求并发送（async）。
pub async fn fetch_data(
    url: &str,
    options: &Value,
    profile: RequestProfile,
    app_version: &str,
) -> Result<HttpResponse, HttpError> {
    let prepared = prepare_request(url, options, profile, app_version);
    send_request(&prepared).await
}

/// 17.x `checkUrl`：HEAD 请求仅 200 视为成功，否则以 statusCode 文本报错。
pub async fn check_url(
    url: &str,
    options: &Value,
    app_version: &str,
) -> Result<(), HttpError> {
    let mut merged = options.as_object().cloned().unwrap_or_default();
    merged.insert("method".to_string(), Value::String("head".to_string()));
    let prepared = prepare_request(
        url,
        &Value::Object(merged),
        RequestProfile::Standard,
        app_version,
    );
    let resp = send_request(&prepared).await?;
    if resp.status_code == 200 {
        Ok(())
    } else {
        Err(HttpError::new(
            HttpErrorKind::Other,
            resp.status_code.to_string(),
        ))
    }
}

static HTTP_RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

fn http_runtime() -> Result<&'static tokio::runtime::Runtime, HttpError> {
    if let Some(rt) = HTTP_RUNTIME.get() {
        return Ok(rt);
    }
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .thread_name("lx-http")
        .build()
        .map_err(|e| HttpError::new(HttpErrorKind::Other, e.to_string()))?;
    let _ = HTTP_RUNTIME.set(rt);
    Ok(HTTP_RUNTIME.get().expect("http runtime initialized"))
}

/// 在共享 Tokio 运行时上执行异步任务（Android 层可从后台线程调用）。

/// 在共享 HTTP 运行时上派发后台任务，返回可取消句柄（供 QuickJS 宿主定时器/脚本 HTTP 请求使用）。
pub fn spawn_background<F>(future: F) -> Result<tokio::task::AbortHandle, HttpError>
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    let runtime = http_runtime()?;
    Ok(runtime.spawn(future).abort_handle())
}

pub fn block_on<F: std::future::Future>(future: F) -> Result<F::Output, HttpError> {
    Ok(http_runtime()?.block_on(future))
}

/// 同步便利入口：在当前线程阻塞等待结果。
pub fn fetch_data_sync(
    url: &str,
    options: &Value,
    profile: RequestProfile,
    app_version: &str,
) -> Result<HttpResponse, HttpError> {
    block_on(fetch_data(url, options, profile, app_version))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::http_request::prepare_request;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn spawn_one_shot_server(response_bytes: &'static [u8]) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf);
                let _ = stream.write_all(response_bytes);
                let _ = stream.flush();
            }
        });
        format!("http://{}", addr)
    }

    #[test]
    fn maps_fetch_error_messages_and_json_response() {
        assert_eq!(map_fetch_error_message("Aborted").kind, HttpErrorKind::Timeout);
        assert_eq!(
            map_fetch_error_message("Network request failed").kind,
            HttpErrorKind::NotConnectNetwork
        );
        assert_eq!(
            map_fetch_error_message("socket hang up").message,
            REQUEST_MSG_UNACHIEVABLE
        );
        assert_eq!(map_fetch_error_message("weird").message, "weird");

        static RESP: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 12\r\nConnection: close\r\n\r\n{\"code\":200}";
        let base = spawn_one_shot_server(RESP);
        let prepared = prepare_request(
            &format!("{base}/api"),
            &json!({"method": "get"}),
            RequestProfile::Standard,
            "1.9.4-b24",
        );
        let resp = block_on(send_request(&prepared)).unwrap().unwrap();
        assert_eq!(resp.status_code, 200);
        assert!(resp.ok);
        assert_eq!(resp.body, json!({"code": 200}));
        assert!(resp.headers.contains_key("content-type"));
    }

    #[test]
    fn parses_plain_text_fallback_and_binary_buffer() {
        static TEXT_RESP: &[u8] = b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello";
        let base = spawn_one_shot_server(TEXT_RESP);
        let prepared = prepare_request(
            &format!("{base}/t"),
            &json!({}),
            RequestProfile::UserApi,
            "1.9.4-b24",
        );
        let resp = block_on(send_request(&prepared)).unwrap().unwrap();
        assert_eq!(resp.status_code, 502);
        assert!(!resp.ok);
        assert_eq!(resp.body, json!("hello"));

        static BIN_RESP: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: 3\r\nConnection: close\r\n\r\nabc";
        let base = spawn_one_shot_server(BIN_RESP);
        let prepared = prepare_request(
            &format!("{base}/b"),
            &json!({"binary": true, "mediaEnvelope": true}),
            RequestProfile::UserApi,
            "1.9.4-b24",
        );
        let resp = block_on(send_request(&prepared)).unwrap().unwrap();
        assert_eq!(resp.body["__lxMedia"], json!(2));
        assert_eq!(resp.body["byteLength"], json!(3));
        assert_eq!(resp.body["body"], json!("YWJj"));
    }
}