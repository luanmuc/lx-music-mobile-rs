//! `utils/request.js` 的同步 HTTP 适配层：搜索适配器只依赖 `SdkHttp`，生产走 `HttpSdkClient`，测试可注入 mock。

use serde_json::Value;

use crate::core::http_client::{fetch_data_sync, HttpResponse};
use crate::core::http_request::RequestProfile;

pub trait SdkHttp: Send + Sync {
    fn fetch(&self, url: &str, options: &Value) -> Result<HttpResponse, String>;
}

pub struct HttpSdkClient {
    app_version: String,
}

impl HttpSdkClient {
    pub fn new(app_version: impl Into<String>) -> Self {
        Self {
            app_version: app_version.into(),
        }
    }
}

impl SdkHttp for HttpSdkClient {
    fn fetch(&self, url: &str, options: &Value) -> Result<HttpResponse, String> {
        fetch_data_sync(url, options, RequestProfile::Standard, &self.app_version)
            .map_err(|err| err.message)
    }
}
