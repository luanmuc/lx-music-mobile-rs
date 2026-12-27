//! 对应原 `src/utils/request.js` 与 `src/core/init/userApi/request.js` 的请求参数准备：
//! 默认头/Content-Type 推断/form 与 JSON body 编码/二进制标记/标准请求的 lxm 版本签名头。

use std::io::Write;
use std::sync::OnceLock;

use flate2::write::DeflateEncoder;
use flate2::Compression;
use regex::Regex;
use serde_json::{Map, Value};

use crate::utils::js::js_truthy;

pub const DEFAULT_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; WOW64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/69.0.3497.100 Safari/537.36";
pub const LXM_HEADER_KEY: &str = "624868746c";
pub const STANDARD_TIMEOUT_MS: u64 = 15_000;
pub const USER_API_TIMEOUT_MS: u64 = 13_000;
pub const USER_API_BRIDGE_TIMEOUT_MS: u64 = 23_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestProfile {
    /// `src/utils/request.js`（内置源/通用网络请求）
    Standard,
    /// `src/core/init/userApi/request.js`（自定义音源桥）
    UserApi,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PreparedRequest {
    pub url: String,
    pub method: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    pub cache: String,
    pub credentials: Option<String>,
    pub binary: bool,
    pub media_envelope: bool,
    pub timeout_ms: u64,
}

impl PreparedRequest {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn header_ci(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// JavaScript `encodeURIComponent` 等价实现（空格为 `%20`，保留 `!'()*-._~`）。
pub fn encode_uri_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        let c = b as char;
        if c.is_ascii_alphanumeric()
            || matches!(c, '-' | '_' | '.' | '!' | '~' | '*' | '\'' | '(' | ')')
        {
            out.push(c);
        } else {
            out.push('%');
            out.push_str(&format!("{b:02X}"));
        }
    }
    out
}

/// 根据 `process.versions.app` 生成签名用的版本串：`1.9.4-b24` → (`001009004`, `b24`)。
pub fn app_version_components(app_version: &str) -> (String, String) {
    let mut split = app_version.splitn(2, '-');
    let base = split.next().unwrap_or("");
    let build = split.next().and_then(|s| s.split('-').next()).unwrap_or("");
    let v: String = base
        .split('.')
        .map(|part| {
            if part.len() < 3 {
                format!("{part:0>3}")
            } else {
                part.to_string()
            }
        })
        .collect();
    (v, build.to_string())
}

/// `JSON.stringify(urlVersion.match(regex), null, 1)`（数组元素仅字符串，1 空格缩进）。
fn stringify_matches_indent1(url: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?:\d[A-Za-z0-9_])+").unwrap());
    let matches: Vec<String> = re
        .find_iter(url)
        .map(|m| m.as_str().to_string())
        .collect();
    if matches.is_empty() {
        return "null".to_string();
    }
    let items: Vec<String> = matches
        .iter()
        .map(|m| serde_json::to_string(m).unwrap_or_default())
        .collect();
    format!("[\n {}\n]", items.join(",\n "))
}

/// 标准请求在存在 `headers[bHh]` 时生成头名 `lxm` 与压缩签名值，并移除占位键。
pub fn lxm_auth_header(url: &str, app_version: &str) -> (String, String, String) {
    let (v, v2) = app_version_components(app_version);
    let url_version = format!("{url}{v}");
    let json = stringify_matches_indent1(&url_version);
    let payload = format!("{json}{v}");
    let b64 = {
        use base64::engine::general_purpose::STANDARD;
        use base64::Engine;
        STANDARD.encode(payload.as_bytes())
    };
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
    let _ = encoder.write_all(b64.as_bytes());
    let compressed = encoder.finish().unwrap_or_default();
    let hex_value = hex::encode(compressed);
    let parsed_v = v.trim_start_matches('0');
    let parsed_v = if parsed_v.is_empty() { "0" } else { parsed_v };
    let value = format!("{hex_value}&{parsed_v}{v2}");
    // 原版：hex "624868746c" → "bHhtl" → 去掉最后 l → "bHht" → base64 解码 → "lxm"
    let header_name = "lxm".to_string();
    (header_name, value, LXM_HEADER_KEY.to_string())
}

fn value_to_header_string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(true) => "true".to_string(),
        Value::Bool(false) => "false".to_string(),
        Value::Null => "null".to_string(),
        other => other.to_string(),
    }
}

fn set_header(headers: &mut Vec<(String, String)>, key: &str, value: String) {
    if let Some(entry) = headers.iter_mut().find(|(k, _)| k == key) {
        entry.1 = value;
    } else {
        headers.push((key.to_string(), value));
    }
}

fn get_header<'a>(headers: &'a Vec<(String, String)>, key: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

fn remove_header(headers: &mut Vec<(String, String)>, key: &str) {
    headers.retain(|(k, _)| k != key);
}

fn js_value_to_form_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(true) => "true".to_string(),
        Value::Bool(false) => "false".to_string(),
        Value::Null => "null".to_string(),
        Value::Array(arr) => arr
            .iter()
            .map(|x| {
                if x.is_null() {
                    String::new()
                } else {
                    js_value_to_form_string(x)
                }
            })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".to_string(),
    }
}

fn build_form_body(form: &Map<String, Value>) -> String {
    let mut pairs: Vec<String> = Vec::new();
    for (key, value) in form {
        let encoded_key = encode_uri_component(key);
        let encoded_value = encode_uri_component(&js_value_to_form_string(value));
        pairs.push(format!("{encoded_key}={encoded_value}"));
    }
    pairs.join("&")
}

fn body_to_text_after_rules(body: Option<&Value>, headers: &Vec<(String, String)>) -> Option<String> {
    let body = body?;
    if body.is_null() {
        return None;
    }
    if get_header(headers, "Content-Type") == Some("application/json") && js_truthy(body) {
        return serde_json::to_string(body).ok();
    }
    match body {
        Value::String(s) => Some(s.clone()),
        other => Some(value_to_header_string(other)),
    }
}

/// 准备一次请求。`options` 对应原版传给 `fetchData` 的 options（不含 timeout 由调用方记录）。
pub fn prepare_request(
    url: &str,
    options: &Value,
    profile: RequestProfile,
    app_version: &str,
) -> PreparedRequest {
    let obj = options.as_object().cloned().unwrap_or_default();
    let method = obj
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or("get")
        .to_string();
    let mut headers: Vec<(String, String)> = vec![("Accept".to_string(), "application/json".to_string())];
    if let Some(Value::Object(opt_headers)) = obj.get("headers") {
        for (k, v) in opt_headers {
            set_header(&mut headers, k, value_to_header_string(v));
        }
    }
    let binary = obj.get("binary").map(js_truthy).unwrap_or(false);
    let media_envelope = obj.get("mediaEnvelope").map(js_truthy).unwrap_or(false);
    let timeout_ms = obj
        .get("timeout")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| v as u64)
        .unwrap_or(match profile {
            RequestProfile::Standard => STANDARD_TIMEOUT_MS,
            RequestProfile::UserApi => USER_API_TIMEOUT_MS,
        });
    let cache = obj
        .get("cache")
        .and_then(Value::as_str)
        .unwrap_or(match profile {
            RequestProfile::Standard => "no-store",
            RequestProfile::UserApi => "default",
        })
        .to_string();
    let credentials = match profile {
        RequestProfile::Standard => None,
        RequestProfile::UserApi => Some(
            obj.get("credentials")
                .and_then(Value::as_str)
                .unwrap_or("omit")
                .to_string(),
        ),
    };

    // POST 且未指定 Content-Type 时按 form / formData / JSON 推断。
    if method.to_lowercase() == "post" && get_header(&headers, "Content-Type").is_none() {
        if let Some(Value::Object(form)) = obj.get("form") {
            set_header(
                &mut headers,
                "Content-Type",
                "application/x-www-form-urlencoded".to_string(),
            );
            let form_body = build_form_body(form);
            let mut request = finalize_request(
                url,
                &method,
                headers,
                Some(Value::String(form_body.clone())),
                cache,
                credentials,
                binary,
                media_envelope,
                timeout_ms,
                profile,
                app_version,
            );
            request.body = Some(form_body);
            return request;
        } else if let Some(form_data) = obj.get("formData") {
            set_header(
                &mut headers,
                "Content-Type",
                "multipart/form-data".to_string(),
            );
            let body_value = form_data.clone();
            return finalize_request(
                url,
                &method,
                headers,
                Some(body_value),
                cache,
                credentials,
                binary,
                media_envelope,
                timeout_ms,
                profile,
                app_version,
            );
        } else {
            set_header(&mut headers, "Content-Type", "application/json".to_string());
        }
    }

    let body = body_to_text_after_rules(obj.get("body"), &headers);
    let mut request = finalize_request(
        url,
        &method,
        headers,
        None,
        cache,
        credentials,
        binary,
        media_envelope,
        timeout_ms,
        profile,
        app_version,
    );
    request.body = body;
    request
}

#[allow(clippy::too_many_arguments)]
fn finalize_request(
    url: &str,
    method: &str,
    mut headers: Vec<(String, String)>,
    form_body_override: Option<Value>,
    cache: String,
    credentials: Option<String>,
    binary: bool,
    media_envelope: bool,
    timeout_ms: u64,
    profile: RequestProfile,
    app_version: &str,
) -> PreparedRequest {
    let mut body: Option<String> = None;
    if let Some(value) = form_body_override {
        match value {
            Value::String(s) => body = Some(s),
            other => {
                if get_header(&headers, "Content-Type") == Some("application/json")
                    && js_truthy(&other)
                {
                    body = serde_json::to_string(&other).ok();
                } else {
                    body = Some(value_to_header_string(&other));
                }
            }
        }
    }

    if profile == RequestProfile::Standard && get_header(&headers, LXM_HEADER_KEY).is_some() {
        let (name, value, placeholder) = lxm_auth_header(url, app_version);
        set_header(&mut headers, &name, value);
        remove_header(&mut headers, &placeholder);
    }

    let mut final_headers: Vec<(String, String)> = vec![(
        "User-Agent".to_string(),
        DEFAULT_USER_AGENT.to_string(),
    )];
    for (k, v) in headers {
        set_header(&mut final_headers, &k, v);
    }

    PreparedRequest {
        url: url.to_string(),
        method: method.to_string(),
        headers: final_headers,
        body,
        cache,
        credentials,
        binary,
        media_envelope,
        timeout_ms,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn encodes_uri_components_like_js() {
        assert_eq!(encode_uri_component("a b&c=d/中文"), "a%20b%26c%3Dd%2F%E4%B8%AD%E6%96%87");
        assert_eq!(encode_uri_component("!'()*-._~"), "!'()*-._~");
    }

    #[test]
    fn prepares_standard_get_with_json_body_and_lxm_header() {
        let prepared = prepare_request(
            "https://example.com/api?rid=347230",
            &json!({
                "method": "get",
                "headers": {"X-Test": "1", LXM_HEADER_KEY: [LXM_HEADER_KEY]}
            }),
            RequestProfile::Standard,
            "1.9.4-b24",
        );
        assert_eq!(prepared.method, "get");
        assert_eq!(prepared.cache, "no-store");
        assert_eq!(prepared.credentials, None);
        assert_eq!(prepared.timeout_ms, 15_000);
        assert_eq!(prepared.header("User-Agent"), Some(DEFAULT_USER_AGENT));
        assert_eq!(prepared.header("Accept"), Some("application/json"));
        assert_eq!(prepared.header("X-Test"), Some("1"));
        assert!(prepared.header(LXM_HEADER_KEY).is_none());
        let value = prepared.header("lxm").expect("lxm header generated");
        assert!(value.contains("&1009004b24"), "value={value}");
        assert!(value.chars().take_while(|c| *c != '&').all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn prepares_post_bodies_and_user_api_profile() {
        let form = prepare_request(
            "https://x/api",
            &json!({"method": "POST", "form": {"a b": "c&d", "n": 2}}),
            RequestProfile::UserApi,
            "1.9.4-b24",
        );
        assert_eq!(form.header_ci("Content-Type"), Some("application/x-www-form-urlencoded"));
        assert_eq!(form.body.as_deref(), Some("a%20b=c%26d&n=2"));
        assert_eq!(form.cache, "default");
        assert_eq!(form.credentials.as_deref(), Some("omit"));
        assert_eq!(form.timeout_ms, 13_000);

        let json_body = prepare_request(
            "https://x/api",
            &json!({"method": "post", "body": {"k": 1}}),
            RequestProfile::Standard,
            "1.9.4-b24",
        );
        assert_eq!(json_body.header_ci("Content-Type"), Some("application/json"));
        assert_eq!(json_body.body.as_deref(), Some("{\"k\":1}"));

        let plain = prepare_request(
            "https://x/api",
            &json!({"method": "post", "headers": {"Content-Type": "text/plain"}, "body": "hi", "binary": true}),
            RequestProfile::Standard,
            "1.9.4-b24",
        );
        assert_eq!(plain.body.as_deref(), Some("hi"));
        assert!(plain.binary);
        assert!(!plain.media_envelope);

        let empty = prepare_request("https://x/api", &json!({}), RequestProfile::Standard, "1.9.4-b24");
        assert_eq!(empty.method, "get");
        assert_eq!(empty.body, None);
        assert_eq!(empty.header("Content-Type"), None);
    }

    #[test]
    fn version_components_and_lxm_payload_variants() {
        assert_eq!(app_version_components("1.9.4-b24"), ("001009004".to_string(), "b24".to_string()));
        assert_eq!(app_version_components("1.9"), ("001009".to_string(), String::new()));
        let (name, value, placeholder) = lxm_auth_header("https://x/?rid=347230", "1.9.4-b24");
        assert_eq!(name, "lxm");
        assert_eq!(placeholder, LXM_HEADER_KEY);
        assert!(value.ends_with("&1009004b24"));
    }
}