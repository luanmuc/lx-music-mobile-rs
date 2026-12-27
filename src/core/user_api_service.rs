//! 对应原 `core/init/userApi/index.ts` 的运行时服务部分：
//! - 维护音源状态、已注册平台能力（qualityList/apis/fallbackOwners/mediaEnvelopes）
//! - 业务请求 requestKey → 响应/23s 超时/apiSourceUpdated 取消
//! - 源健康启动恢复（等所有健康相关调用）与 health 成功后的保存/事件回传
//! - 各平台动作包装：musicUrl/lyric/pic/health/toggle/probe/probeSource/reportPlayback/
//!   config/trend/healthEvents/exportHealthState/restoreHealthState/forceQualityProbe

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Map, Value};

use crate::core::source_contract::{normalize_source_info, unwrap_source_result};
use crate::core::source_health_persistence::{
    restore_source_health, save_source_health, SourceHealthApi,
};
use crate::core::user_api::UserApiStatus;
use crate::plugins::storage::Storage;
use crate::plugins::user_api_runtime::{
    InitEvent, ResponseEvent, ShowUpdateAlertEvent, UserApiEvent, UserApiRuntime,
};

const DEFAULT_REQUEST_TIMEOUT_MS: u64 = 23_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserApiCallError {
    /// 与原版 Error.code 一致：本地超时/切源错误带 code；脚本返回的 errorMessage
    /// 只生成 `new Error(errorMessage)`，其 code 为 None（原版行为）。
    pub code: Option<String>,
    pub message: String,
}

impl UserApiCallError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            code: None,
            message: message.into(),
        }
    }

    pub fn with_code(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: Some(code.into()),
            message: message.into(),
        }
    }

    fn timeout() -> Self {
        Self::with_code("NETWORK_TIMEOUT", "NETWORK_TIMEOUT: request timeout")
    }

    fn source_updated() -> Self {
        Self::with_code("NETWORK_ERROR", "NETWORK_ERROR: request failed")
    }

    /// 原版 `String(err?.message || err)`。
    pub fn reason(&self) -> String {
        if self.message.is_empty() {
            "Error".to_string()
        } else {
            self.message.clone()
        }
    }
}

impl std::fmt::Display for UserApiCallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for UserApiCallError {}

#[derive(Debug, Clone, PartialEq)]
pub enum UserApiServiceEvent {
    Init(InitEvent),
    ApiSourceUpdated { api_source: String },
    ShowUpdateAlert(ShowUpdateAlertEvent),
    /// 脚本通过 log 动作/console 输出的日志（受 isEnableUserApiLog 开关控制）。
    SourceLog { level: String, message: String },
    /// 宿主侧警告（对应 logger.warn('userApi', ...)），不随源日志开关关闭。
    HostLog { level: String, message: String },
    /// 初始化失败弹窗（`user_api__init_failed_alert` + errorMessage；文案由 UI 层本地化）。
    InitFailedTip { name: String, error_message: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ApiDescriptor {
    pub source: String,
    pub name: String,
    pub actions: Vec<String>,
    pub qualitys: Vec<String>,
    pub fallback_owner: String,
}

impl ApiDescriptor {
    pub fn has_action(&self, action: &str) -> bool {
        self.actions.iter().any(|a| a == action)
    }
}

#[derive(Debug, Clone)]
pub struct UserApiSnapshot {
    pub status: UserApiStatus,
    pub active_source_id: Option<String>,
    pub active_source_version: String,
    pub apis: HashMap<String, ApiDescriptor>,
    pub quality_list: Value,
    pub fallback_owners: Value,
    pub media_envelopes: HashMap<String, bool>,
}

impl Default for UserApiSnapshot {
    fn default() -> Self {
        Self {
            status: UserApiStatus::default(),
            active_source_id: None,
            active_source_version: String::new(),
            apis: HashMap::new(),
            quality_list: json!({}),
            fallback_owners: json!({}),
            media_envelopes: HashMap::new(),
        }
    }
}

struct ServiceShared {
    snapshot: UserApiSnapshot,
    active_source_id: String,
    restore_gates: HashMap<String, Arc<(Mutex<bool>, Condvar)>>,
    health_apis: HashMap<String, Arc<dyn SourceHealthApi>>,
    enable_source_log: bool,
}

pub struct UserApiServiceOptions {
    pub active_source_id: String,
    pub storage: Option<Storage>,
    pub now_fn: Arc<dyn Fn() -> i64 + Send + Sync>,
    pub probe_recorder: Option<Arc<dyn Fn(Vec<Value>) + Send + Sync>>,
    pub request_timeout_ms: u64,
}

impl UserApiServiceOptions {
    pub fn new(active_source_id: impl Into<String>) -> Self {
        Self {
            active_source_id: active_source_id.into(),
            storage: None,
            now_fn: Arc::new(|| chrono::Utc::now().timestamp_millis()),
            probe_recorder: None,
            request_timeout_ms: DEFAULT_REQUEST_TIMEOUT_MS,
        }
    }

    pub fn with_storage(mut self, storage: Storage) -> Self {
        self.storage = Some(storage);
        self
    }

    pub fn with_now(mut self, now_ms: i64) -> Self {
        self.now_fn = Arc::new(move || now_ms);
        self
    }

    pub fn with_now_fn(mut self, now_fn: Arc<dyn Fn() -> i64 + Send + Sync>) -> Self {
        self.now_fn = now_fn;
        self
    }

    pub fn with_probe_recorder(
        mut self,
        recorder: Arc<dyn Fn(Vec<Value>) + Send + Sync>,
    ) -> Self {
        self.probe_recorder = Some(recorder);
        self
    }

    /// 原版固定 23s；仅测试用更短值，生产不调用。
    pub fn with_request_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.request_timeout_ms = timeout_ms;
        self
    }
}

enum ServiceCmd {
    Load {
        meta: Value,
        script: String,
    },
    Destroy,
    SetActiveSource {
        id: String,
    },
    SetEnableSourceLog {
        enable: bool,
    },
    HostWarning {
        level: String,
        message: String,
    },
    Request {
        source: String,
        action: String,
        info: Value,
        request_key: String,
        reply: Sender<Result<Value, UserApiCallError>>,
    },
    Shutdown,
}

struct PendingRequest {
    reply: Sender<Result<Value, UserApiCallError>>,
    deadline: Instant,
}

/// 轻量可克隆句柄：用于业务调用、健康适配器与后台 healthEvents 记录。
#[derive(Clone)]
pub struct UserApiClient {
    cmd_tx: Sender<ServiceCmd>,
    shared: Arc<Mutex<ServiceShared>>,
    options: Arc<UserApiServiceOptions>,
}

static REQUEST_KEY_COUNTER: AtomicU64 = AtomicU64::new(0);

fn random_request_key() -> String {
    let n = REQUEST_KEY_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    format!("request__{nanos:016x}{n:08x}")
}

impl UserApiClient {
    fn new(
        cmd_tx: Sender<ServiceCmd>,
        shared: Arc<Mutex<ServiceShared>>,
        options: Arc<UserApiServiceOptions>,
    ) -> Self {
        Self {
            cmd_tx,
            shared,
            options,
        }
    }

    pub fn snapshot(&self) -> UserApiSnapshot {
        self.shared.lock().unwrap().snapshot.clone()
    }

    pub fn has_action(&self, source: &str, action: &str) -> bool {
        self.shared
            .lock()
            .unwrap()
            .snapshot
            .apis
            .get(source)
            .map(|api| api.has_action(action))
            .unwrap_or(false)
    }

    pub fn set_active_source(&self, id: impl Into<String>) {
        let _ = self
            .cmd_tx
            .send(ServiceCmd::SetActiveSource { id: id.into() });
    }

    pub fn set_enable_source_log(&self, enable: bool) {
        let _ = self
            .cmd_tx
            .send(ServiceCmd::SetEnableSourceLog { enable });
    }

    /// 对应 `setUserApiStatus(status, message)`（原版是同步写 `userApi.status.status`）。
    pub fn set_status(&self, status: bool, message: Option<&str>) {
        let mut shared = self.shared.lock().unwrap();
        shared.snapshot.status.status = status;
        shared.snapshot.status.message = message.map(str::to_string);
    }

    /// 对应 `loadScript({ ...meta, script })`：销毁旧上下文并加载脚本。
    pub fn load_script(&self, meta: Value, script: impl Into<String>) {
        let _ = self.cmd_tx.send(ServiceCmd::Load {
            meta,
            script: script.into(),
        });
    }

    /// 对应 `destroyUserApi`：销毁当前脚本上下文（保留服务线程）。
    pub fn destroy_script(&self) {
        let _ = self.cmd_tx.send(ServiceCmd::Destroy);
    }

    /// 非脚本音源切换时同步 `qualityList`（原版同步写 `global.lx.qualityList`）。
    pub fn set_quality_list(&self, quality_list: Value) {
        self.shared.lock().unwrap().snapshot.quality_list = quality_list;
    }

    fn wait_health_restore(&self, source: &str) {
        let gate = self
            .shared
            .lock()
            .unwrap()
            .restore_gates
            .get(source)
            .cloned();
        if let Some(gate) = gate {
            let (lock, cvar) = &*gate;
            let mut done = lock.lock().unwrap();
            while !*done {
                done = cvar.wait(done).unwrap();
            }
        }
    }

    fn request_raw(
        &self,
        source: &str,
        action: &str,
        info: Value,
        wait_restore: bool,
        check_action: bool,
    ) -> Result<Value, UserApiCallError> {
        if check_action && !self.has_action(source, action) {
            return Err(UserApiCallError::new(format!(
                "{source}.{action} is not available"
            )));
        }
        if wait_restore {
            self.wait_health_restore(source);
        }
        let request_key = random_request_key();
        let (reply_tx, reply_rx) = mpsc::channel();
        if self
            .cmd_tx
            .send(ServiceCmd::Request {
                source: source.to_string(),
                action: action.to_string(),
                info,
                request_key,
                reply: reply_tx,
            })
            .is_err()
        {
            return Err(UserApiCallError::new("service stopped"));
        }
        reply_rx
            .recv()
            .unwrap_or_else(|_| Err(UserApiCallError::new("service stopped")))
    }

    fn unwrap_action_result(result: &Value) -> Result<Value, UserApiCallError> {
        let data = result.get("data").cloned().unwrap_or(Value::Null);
        unwrap_source_result(data).map_err(|e| UserApiCallError {
            code: Some(e.code.clone()),
            message: e.display_message(),
        })
    }

    fn call_unwrapped(
        &self,
        source: &str,
        action: &str,
        info: Value,
        wait_restore: bool,
    ) -> Result<Value, UserApiCallError> {
        let result = self.request_raw(source, action, info, wait_restore, true)?;
        Self::unwrap_action_result(&result)
    }

    fn emit_host_warn(&self, message: String) {
        let _ = self.cmd_tx.send(ServiceCmd::HostWarning {
            level: "warn".to_string(),
            message,
        });
    }

    pub fn get_music_url(
        &self,
        source: &str,
        music_info: &Value,
        quality: Option<&str>,
        trace_id: Option<&str>,
    ) -> Result<Value, UserApiCallError> {
        let mut info = Map::new();
        info.insert(
            "type".to_string(),
            quality.map(|q| Value::String(q.to_string())).unwrap_or(Value::Null),
        );
        info.insert("musicInfo".to_string(), music_info.clone());
        if let Some(trace) = trace_id {
            info.insert("traceId".to_string(), Value::String(trace.to_string()));
        }
        let result = self
            .request_raw(source, "musicUrl", Value::Object(info), true, true)
            .and_then(|r| Self::unwrap_action_result(&r));
        match result {
            Ok(data) => {
                let obj = data.as_object().cloned().unwrap_or_default();
                let actual_type = obj
                    .get("type")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| quality.unwrap_or("").to_string());
                let url = obj.get("url").cloned().unwrap_or(Value::Null);
                let sub_source = obj
                    .get("subSource")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let sub_source_name = obj
                    .get("subSourceName")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let source_platform = obj
                    .get("sourcePlatform")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let fragment = obj.get("fragment") == Some(&Value::Bool(true));
                let low_bitrate = obj.get("lowBitrate") == Some(&Value::Bool(true));
                let quality_ceiling_applied =
                    obj.get("qualityCeilingApplied") == Some(&Value::Bool(true));
                let mut out = Map::new();
                out.insert("type".to_string(), Value::String(actual_type));
                out.insert("url".to_string(), url);
                out.insert("subSource".to_string(), Value::String(sub_source));
                out.insert("subSourceName".to_string(), Value::String(sub_source_name));
                out.insert(
                    "sourcePlatform".to_string(),
                    Value::String(source_platform),
                );
                out.insert("fragment".to_string(), Value::Bool(fragment));
                out.insert("lowBitrate".to_string(), Value::Bool(low_bitrate));
                out.insert(
                    "qualityCeilingApplied".to_string(),
                    Value::Bool(quality_ceiling_applied),
                );
                if let Some(qc) = obj.get("qualityConfidence").filter(|v| v.is_string()) {
                    out.insert("qualityConfidence".to_string(), qc.clone());
                }
                Ok(Value::Object(out))
            }
            Err(err) => {
                self.emit_host_warn(format!("musicUrl 失败: {}", err.reason()));
                Err(err)
            }
        }
    }

    pub fn get_lyric(&self, source: &str, music_info: &Value) -> Result<Value, UserApiCallError> {
        let info = json!({"type": "music", "musicInfo": music_info});
        let result = self
            .request_raw(source, "lyric", info, false, true)
            .and_then(|r| Self::unwrap_action_result(&r));
        result.map_err(|err| {
            self.emit_host_warn(format!("lyric 失败: {}", err.reason()));
            err
        })
    }

    pub fn get_pic(&self, source: &str, music_info: &Value) -> Result<Value, UserApiCallError> {
        let info = json!({"type": "music", "musicInfo": music_info});
        let result = self
            .request_raw(source, "pic", info, false, true)
            .and_then(|r| Self::unwrap_action_result(&r));
        result.map_err(|err| {
            self.emit_host_warn(format!("pic 失败: {}", err.reason()));
            err
        })
    }

    fn save_health_side_effect(&self, source: &str) {
        let (apis, storage) = {
            let shared = self.shared.lock().unwrap();
            (shared.health_apis.clone(), self.options.storage.clone())
        };
        if let Some(storage) = storage {
            let now = (self.options.now_fn)();
            let _ = save_source_health(&apis, source, &storage, now);
        }
    }

    fn schedule_health_events_record(&self, source: &str) {
        let Some(recorder) = self.options.probe_recorder.clone() else {
            return;
        };
        if !self.has_action(source, "healthEvents") {
            return;
        }
        let client = self.clone();
        let source = source.to_string();
        let _ = thread::Builder::new()
            .name("lx-health-events".to_string())
            .spawn(move || {
                if let Ok(res) =
                    client.call_unwrapped(&source, "healthEvents", json!({"limit": 50}), true)
                {
                    let events = res
                        .get("events")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    recorder(events);
                }
            });
    }

    pub fn get_health(&self, source: &str) -> Result<Value, UserApiCallError> {
        let result = self
            .request_raw(source, "health", json!({}), true, true)
            .and_then(|r| Self::unwrap_action_result(&r));
        match result {
            Ok(snapshot) => {
                self.save_health_side_effect(source);
                self.schedule_health_events_record(source);
                Ok(snapshot)
            }
            Err(err) => {
                self.emit_host_warn(format!("health 失败: {}", err.reason()));
                Err(err)
            }
        }
    }

    pub fn toggle(&self, source: &str, id: &str, enabled: bool) -> Result<Value, UserApiCallError> {
        let result = self
            .request_raw(
                source,
                "toggle",
                json!({"id": id, "enabled": enabled}),
                true,
                true,
            )
            .and_then(|r| Self::unwrap_action_result(&r));
        result.map_err(|err| {
            self.emit_host_warn(format!("toggle 失败: {}", err.reason()));
            err
        })
    }

    pub fn probe(&self, source: &str) -> Result<Value, UserApiCallError> {
        let result = self
            .request_raw(source, "probe", json!({}), true, true)
            .and_then(|r| Self::unwrap_action_result(&r));
        result.map_err(|err| {
            self.emit_host_warn(format!("probe 失败: {}", err.reason()));
            err
        })
    }

    pub fn probe_source(
        &self,
        source: &str,
        id: &str,
        apply: bool,
    ) -> Result<Value, UserApiCallError> {
        let result = self
            .request_raw(
                source,
                "probeSource",
                json!({"id": id, "apply": apply}),
                true,
                true,
            )
            .and_then(|r| Self::unwrap_action_result(&r));
        result.map_err(|err| {
            self.emit_host_warn(format!("probeSource 失败: {}", err.reason()));
            err
        })
    }

    pub fn report_playback(
        &self,
        source: &str,
        id: &str,
        info: Option<&Value>,
    ) -> Result<Value, UserApiCallError> {
        let mut payload = Map::new();
        payload.insert("sourceId".to_string(), Value::String(id.to_string()));
        if let Some(Value::Object(extra)) = info {
            for (k, v) in extra {
                payload.insert(k.clone(), v.clone());
            }
        }
        let result = self
            .request_raw(source, "reportPlayback", Value::Object(payload), true, true)
            .and_then(|r| Self::unwrap_action_result(&r));
        match result {
            Ok(v) => Ok(v),
            Err(err) => {
                if err.code.as_deref() == Some("UNSUPPORTED_ACTION") {
                    return Ok(json!({
                        "ok": false,
                        "code": "UNSUPPORTED_ACTION",
                        "reason": err.message,
                    }));
                }
                self.emit_host_warn(format!("reportPlayback 失败: {}", err.reason()));
                Err(err)
            }
        }
    }

    pub fn config(
        &self,
        source: &str,
        updates: Option<&Value>,
    ) -> Result<Value, UserApiCallError> {
        let info = updates.cloned().unwrap_or_else(|| json!({}));
        let result = self
            .request_raw(source, "config", info, true, true)
            .and_then(|r| Self::unwrap_action_result(&r));
        result.map_err(|err| {
            self.emit_host_warn(format!("config 失败: {}", err.reason()));
            err
        })
    }

    pub fn trend(&self, source: &str) -> Result<Value, UserApiCallError> {
        let result = self
            .request_raw(source, "trend", json!({}), true, true)
            .and_then(|r| Self::unwrap_action_result(&r));
        result.map_err(|err| {
            self.emit_host_warn(format!("trend 失败: {}", err.reason()));
            err
        })
    }

    pub fn health_events(
        &self,
        source: &str,
        query: Option<&Value>,
    ) -> Result<Value, UserApiCallError> {
        let info = query.cloned().unwrap_or_else(|| json!({}));
        let result = self
            .request_raw(source, "healthEvents", info, true, true)
            .and_then(|r| Self::unwrap_action_result(&r));
        result.map_err(|err| {
            self.emit_host_warn(format!("healthEvents 失败: {}", err.reason()));
            err
        })
    }

    pub fn export_health(&self, source: &str) -> Result<Value, UserApiCallError> {
        self.request_raw(source, "exportHealthState", json!({}), false, true)
            .and_then(|r| Self::unwrap_action_result(&r))
    }

    pub fn restore_health(&self, source: &str, state: &Value) -> Result<Value, UserApiCallError> {
        match self
            .request_raw(
                source,
                "restoreHealthState",
                state.clone(),
                false,
                true,
            )
            .and_then(|r| Self::unwrap_action_result(&r))
        {
            Ok(v) => Ok(v),
            Err(err) => Ok(json!({"ok": false, "reason": err.reason()})),
        }
    }

    pub fn force_quality_probe(
        &self,
        source: &str,
        id: &str,
        quality: Option<&str>,
    ) -> Result<Value, UserApiCallError> {
        let mut info = Map::new();
        info.insert("id".to_string(), Value::String(id.to_string()));
        if let Some(q) = quality {
            info.insert("quality".to_string(), Value::String(q.to_string()));
        }
        let result = self
            .request_raw(
                source,
                "forceQualityProbe",
                Value::Object(info),
                true,
                true,
            )
            .and_then(|r| Self::unwrap_action_result(&r));
        match result {
            Ok(v) => Ok(v),
            Err(err) => {
                let mut out = Map::new();
                out.insert("ok".to_string(), Value::Bool(false));
                if let Some(code) = &err.code {
                    out.insert("code".to_string(), Value::String(code.clone()));
                }
                out.insert("reason".to_string(), Value::String(err.reason()));
                Ok(Value::Object(out))
            }
        }
    }
}

pub struct UserApiService {
    client: UserApiClient,
    join: Option<JoinHandle<()>>,
}

impl std::ops::Deref for UserApiService {
    type Target = UserApiClient;
    fn deref(&self) -> &Self::Target {
        &self.client
    }
}

impl UserApiService {
    pub fn spawn(
        options: UserApiServiceOptions,
    ) -> Result<(Self, Receiver<UserApiServiceEvent>), String> {
        let (cmd_tx, cmd_rx) = mpsc::channel::<ServiceCmd>();
        let (event_tx, event_rx) = mpsc::channel::<UserApiServiceEvent>();
        let options = Arc::new(options);
        let shared = Arc::new(Mutex::new(ServiceShared {
            snapshot: UserApiSnapshot::default(),
            active_source_id: options.active_source_id.clone(),
            restore_gates: HashMap::new(),
            health_apis: HashMap::new(),
            enable_source_log: true,
        }));
        let client = UserApiClient::new(cmd_tx.clone(), shared.clone(), options.clone());
        let worker_client = client.clone();
        let join = thread::Builder::new()
            .name("lx-user-api-service".to_string())
            .spawn(move || {
                let mut dispatcher = Dispatcher::new(
                    cmd_rx,
                    event_tx,
                    worker_client,
                    shared,
                    options,
                );
                dispatcher.run();
            })
            .map_err(|e| e.to_string())?;
        Ok((
            Self {
                client,
                join: Some(join),
            },
            event_rx,
        ))
    }

    pub fn client(&self) -> UserApiClient {
        self.client.clone()
    }

    pub fn shutdown(&mut self) {
        let _ = self.client.cmd_tx.send(ServiceCmd::Shutdown);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for UserApiService {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct Dispatcher {
    cmd_rx: Receiver<ServiceCmd>,
    event_tx: Sender<UserApiServiceEvent>,
    client: UserApiClient,
    shared: Arc<Mutex<ServiceShared>>,
    options: Arc<UserApiServiceOptions>,
    event_rx: Option<Receiver<UserApiEvent>>,
    runtime: Option<UserApiRuntime>,
    pending: HashMap<String, PendingRequest>,
}

impl Dispatcher {
    fn new(
        cmd_rx: Receiver<ServiceCmd>,
        event_tx: Sender<UserApiServiceEvent>,
        client: UserApiClient,
        shared: Arc<Mutex<ServiceShared>>,
        options: Arc<UserApiServiceOptions>,
    ) -> Self {
        Self {
            cmd_rx,
            event_tx,
            client,
            shared,
            options,
            event_rx: None,
            runtime: None,
            pending: HashMap::new(),
        }
    }

    fn send_event(&self, event: UserApiServiceEvent) {
        let _ = self.event_tx.send(event);
    }

    fn run(&mut self) {
        let (ev_tx, ev_rx) = mpsc::channel::<UserApiEvent>();
        self.event_rx = Some(ev_rx);
        self.runtime = UserApiRuntime::spawn(ev_tx).ok();
        loop {
            let mut shutdown = false;
            loop {
                match self.cmd_rx.try_recv() {
                    Ok(cmd) => {
                        if self.handle_cmd(cmd) {
                            shutdown = true;
                            break;
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        shutdown = true;
                        break;
                    }
                }
            }
            if shutdown {
                break;
            }
            let timeout = if self.pending.is_empty() {
                Duration::from_millis(10)
            } else {
                Duration::from_millis(2)
            };
            let received = match self.event_rx.as_ref() {
                Some(rx) => rx.recv_timeout(timeout),
                None => Err(mpsc::RecvTimeoutError::Timeout),
            };
            match received {
                Ok(event) => self.handle_runtime_event(event),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            self.expire_pending();
        }
        self.reject_all_pending();
        if let Some(mut runtime) = self.runtime.take() {
            runtime.shutdown();
        }
    }

    fn handle_cmd(&mut self, cmd: ServiceCmd) -> bool {
        match cmd {
            ServiceCmd::Load { meta, script } => {
                if let Some(runtime) = &self.runtime {
                    runtime.load_script(meta, script);
                }
            }
            ServiceCmd::Destroy => {
                if let Some(runtime) = &self.runtime {
                    runtime.destroy();
                }
            }
            ServiceCmd::SetActiveSource { id } => {
                self.shared.lock().unwrap().active_source_id = id;
            }
            ServiceCmd::SetEnableSourceLog { enable } => {
                self.shared.lock().unwrap().enable_source_log = enable;
            }
            ServiceCmd::HostWarning { level, message } => {
                self.send_event(UserApiServiceEvent::HostLog { level, message });
            }
            ServiceCmd::Request {
                source,
                action,
                info,
                request_key,
                reply,
            } => {
                let Some(runtime) = &self.runtime else {
                    let _ = reply.send(Err(UserApiCallError::new("service stopped")));
                    return false;
                };
                let deadline =
                    Instant::now() + Duration::from_millis(self.options.request_timeout_ms);
                self.pending
                    .insert(request_key.clone(), PendingRequest { reply, deadline });
                runtime.send_user_request(json!({
                    "requestKey": request_key,
                    "data": {
                        "source": source,
                        "action": action,
                        "info": info,
                    },
                }));
            }
            ServiceCmd::Shutdown => return true,
        }
        false
    }

    fn handle_runtime_event(&mut self, event: UserApiEvent) {
        match event {
            UserApiEvent::Init(ev) => self.handle_init(ev),
            UserApiEvent::Response(ev) => self.handle_response(ev),
            UserApiEvent::ShowUpdateAlert(ev) => {
                self.send_event(UserApiServiceEvent::ShowUpdateAlert(ev));
            }
            UserApiEvent::Log { level, message } => {
                if self.shared.lock().unwrap().enable_source_log {
                    self.send_event(UserApiServiceEvent::SourceLog { level, message });
                }
            }
        }
    }

    fn handle_response(&mut self, ev: ResponseEvent) {
        let Some(pending) = self.pending.remove(&ev.request_key) else {
            return;
        };
        if ev.status {
            let _ = pending.reply.send(Ok(ev.result));
        } else {
            let _ = pending.reply.send(Err(UserApiCallError::new(
                ev.error_message.unwrap_or_else(|| "failed".to_string()),
            )));
        }
    }

    fn expire_pending(&mut self) {
        let now = Instant::now();
        let expired: Vec<String> = self
            .pending
            .iter()
            .filter(|(_, p)| p.deadline <= now)
            .map(|(k, _)| k.clone())
            .collect();
        for key in expired {
            if let Some(p) = self.pending.remove(&key) {
                let _ = p.reply.send(Err(UserApiCallError::timeout()));
            }
        }
    }

    fn reject_all_pending(&mut self) {
        for (_, p) in self.pending.drain() {
            let _ = p.reply.send(Err(UserApiCallError::source_updated()));
        }
    }

    fn handle_init(&mut self, ev: InitEvent) {
        let status_message = ev.error_message.clone();
        {
            let mut shared = self.shared.lock().unwrap();
            shared.snapshot.status = UserApiStatus {
                status: ev.status,
                message: status_message.clone(),
            };
        }
        let info = ev.info.clone();
        let info_id = info
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let active_source = self.shared.lock().unwrap().active_source_id.clone();
        let matches_active = js_truthy(&info) && info_id == active_source;

        let mut api_updated: Option<String> = None;
        let mut failed_tip: Option<(String, String)> = None;

        if matches_active && ev.status {
            let version = info
                .get("version")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if !version.is_empty() {
                if let Some(storage) = &self.options.storage {
                    let _ = storage.save_data("active_source_version", &json!(version));
                }
                let mut shared = self.shared.lock().unwrap();
                shared.snapshot.active_source_version = version.clone();
            }
            {
                let mut shared = self.shared.lock().unwrap();
                shared.snapshot.active_source_id = Some(info_id.clone());
            }
            if info.get("sources").map(js_truthy).unwrap_or(false) {
                let normalized =
                    normalize_source_info(info.get("sources").unwrap_or(&Value::Null));
                let mut descriptors = HashMap::new();
                let mut quality_list = Map::new();
                let mut fallback_owners = Map::new();
                let mut health_apis: HashMap<String, Arc<dyn SourceHealthApi>> = HashMap::new();
                let mut restore_ids: Vec<String> = Vec::new();
                for (source, item) in normalized.iter() {
                    let actions: Vec<String> = item
                        .get("actions")
                        .and_then(Value::as_array)
                        .map(|arr| {
                            arr.iter()
                                .filter_map(Value::as_str)
                                .map(str::to_string)
                                .collect()
                        })
                        .unwrap_or_default();
                    let qualitys: Vec<String> = item
                        .get("qualitys")
                        .and_then(Value::as_array)
                        .map(|arr| {
                            arr.iter()
                                .filter_map(Value::as_str)
                                .map(str::to_string)
                                .collect()
                        })
                        .unwrap_or_default();
                    let fallback_owner = item
                        .get("fallbackOwner")
                        .and_then(Value::as_str)
                        .unwrap_or("host")
                        .to_string();
                    let name = item
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let action_set: HashSet<String> = actions.iter().cloned().collect();
                    descriptors.insert(
                        source.clone(),
                        ApiDescriptor {
                            source: source.clone(),
                            name,
                            actions: actions.clone(),
                            qualitys: qualitys.clone(),
                            fallback_owner: fallback_owner.clone(),
                        },
                    );
                    quality_list.insert(
                        source.clone(),
                        Value::Array(
                            qualitys
                                .iter()
                                .map(|q| Value::String(q.clone()))
                                .collect(),
                        ),
                    );
                    fallback_owners.insert(
                        source.clone(),
                        Value::String(fallback_owner.clone()),
                    );
                    health_apis.insert(
                        source.clone(),
                        Arc::new(RuntimeHealthApi {
                            source: source.clone(),
                            actions: action_set,
                            client: self.client.clone(),
                        }) as Arc<dyn SourceHealthApi>,
                    );
                    restore_ids.push(source.clone());
                    self.send_event(UserApiServiceEvent::HostLog {
                        level: "info".to_string(),
                        message: format!(
                            "[debug] {} actions = {}",
                            source,
                            actions.join(",")
                        ),
                    });
                }
                let media_envelope = info
                    .get("mediaEnvelope")
                    .and_then(Value::as_f64)
                    .map(|v| v == 2.0)
                    .unwrap_or(false);
                let gates = if self.options.storage.is_some() && !restore_ids.is_empty() {
                    let mut gates: HashMap<String, Arc<(Mutex<bool>, Condvar)>> = HashMap::new();
                    for id in &restore_ids {
                        gates.insert(id.clone(), Arc::new((Mutex::new(false), Condvar::new())));
                    }
                    gates
                } else {
                    HashMap::new()
                };
                {
                    let mut shared = self.shared.lock().unwrap();
                    shared.snapshot.apis = descriptors;
                    shared.snapshot.quality_list = Value::Object(quality_list);
                    shared.snapshot.fallback_owners = Value::Object(fallback_owners);
                    shared
                        .snapshot
                        .media_envelopes
                        .insert(info_id.clone(), media_envelope);
                    shared.restore_gates = gates.clone();
                    shared.health_apis = health_apis.clone();
                }
                if !gates.is_empty() {
                    if let Some(storage) = self.options.storage.clone() {
                        let apis_for_restore = health_apis.clone();
                        let first_id = restore_ids[0].clone();
                        let version = info
                            .get("version")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let now = (self.options.now_fn)();
                        let gates_for_thread = gates.clone();
                        let spawn_result = thread::Builder::new()
                            .name("lx-health-restore".to_string())
                            .spawn(move || {
                                let _ = restore_source_health(
                                    &apis_for_restore,
                                    &first_id,
                                    &version,
                                    &storage,
                                    now,
                                );
                                for gate in gates_for_thread.values() {
                                    let (lock, cvar) = &**gate;
                                    *lock.lock().unwrap() = true;
                                    cvar.notify_all();
                                }
                            });
                        if spawn_result.is_err() {
                            for gate in gates.values() {
                                let (lock, cvar) = &**gate;
                                *lock.lock().unwrap() = true;
                                cvar.notify_all();
                            }
                        }
                    }
                }
                self.reject_all_pending();
                api_updated = Some(active_source.clone());
            }
        } else if matches_active && !ev.status {
            if let Some(error_message) = ev
                .error_message
                .clone()
                .filter(|m| !m.is_empty())
            {
                let name = info
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                failed_tip = Some((name, error_message));
            }
        }

        self.send_event(UserApiServiceEvent::Init(ev));
        if let Some(api_source) = api_updated {
            self.send_event(UserApiServiceEvent::ApiSourceUpdated { api_source });
        }
        if let Some((name, error_message)) = failed_tip {
            self.send_event(UserApiServiceEvent::InitFailedTip {
                name,
                error_message,
            });
        }
    }
}

fn js_truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n
            .as_f64()
            .map(|x| x != 0.0 && !x.is_nan())
            .unwrap_or(false),
        Value::String(s) => !s.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

struct RuntimeHealthApi {
    source: String,
    actions: HashSet<String>,
    client: UserApiClient,
}

impl SourceHealthApi for RuntimeHealthApi {
    fn restore_health(&self, state: &Value) -> Option<Result<Value, String>> {
        if !self.actions.contains("restoreHealthState") {
            return None;
        }
        Some(
            self.client
                .restore_health(&self.source, state)
                .map_err(|e| e.reason()),
        )
    }

    fn export_health(&self) -> Option<Result<Value, String>> {
        if !self.actions.contains("exportHealthState") {
            return None;
        }
        Some(
            self.client
                .export_health(&self.source)
                .map_err(|e| e.reason()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::source_health_persistence::{
        source_health_state_key, HEALTH_STATE_CANONICAL_KEY,
    };
    use crate::plugins::storage::{MemoryStorage, Storage};
    use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};
    use std::time::{Duration, Instant};

    fn meta(id: &str) -> Value {
        json!({
            "id": id,
            "name": "测试源",
            "description": "d",
            "version": "10.0.0",
            "author": "t",
            "homepage": "https://example.com",
            "allowShowUpdateAlert": true,
            "mediaEnvelope": 2
        })
    }

    const SCRIPT: &str = r#"
var restoredState = null
lx.send('inited', {
  sources: {
    kw: {
      name: 'kw',
      type: 'music',
      actions: ['musicUrl','lyric','pic','health','restoreHealthState','reportPlayback','forceQualityProbe','healthEvents'],
      qualitys: ['128k','flac'],
      fallbackOwner: 'source'
    }
  }
})
lx.on('request', async ({ source, action, info }) => {
  if (action === 'musicUrl') {
    return {
      url: 'https://example.com/m/' + info.musicInfo.id,
      type: 'flac',
      subSource: 'sub',
      subSourceName: '子源',
      sourcePlatform: 'wy',
      fragment: true,
      lowBitrate: false,
      qualityConfidence: 'exact',
      qualityCeilingApplied: true
    }
  }
  if (action === 'lyric') return { lyric: '[00:00.00]hello' }
  if (action === 'pic') return 'https://example.com/p.jpg'
  if (action === 'restoreHealthState') { restoredState = info; return { ok: true, data: { ok: true, restored: 1 } } }
  if (action === 'health') return { note: restoredState ? restoredState.sourceVersion : 'none' }
  if (action === 'reportPlayback') return { ok: true, data: { ok: true, id: info.sourceId } }
  if (action === 'forceQualityProbe') return { ok: true, data: { ok: true, id: info.id, quality: info.quality || '' } }
  if (action === 'healthEvents') return { events: [] }
  return { ok: true }
})
"#;

    fn wait_until<F: Fn() -> bool>(condition: F, timeout_ms: u64) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(timeout_ms) {
            if condition() {
                return true;
            }
            thread::sleep(Duration::from_millis(5));
        }
        condition()
    }

    fn start_service(
        options: UserApiServiceOptions,
    ) -> (UserApiService, Receiver<UserApiServiceEvent>) {
        UserApiService::spawn(options).unwrap()
    }

    #[test]
    fn init_builds_descriptors_quality_and_calls_actions() {
        let storage = Storage::new(MemoryStorage::new());
        let (mut service, events) = start_service(
            UserApiServiceOptions::new("api1")
                .with_storage(storage.clone())
                .with_now(1_700_000_000_000),
        );
        service.load_script(meta("api1"), SCRIPT);
        assert!(wait_until(
            || service.snapshot().apis.contains_key("kw")
                && service.snapshot().status.status,
            3000
        ));
        let snap = service.snapshot();
        assert_eq!(snap.active_source_id.as_deref(), Some("api1"));
        assert_eq!(snap.active_source_version, "10.0.0");
        let kw = snap.apis.get("kw").unwrap();
        assert_eq!(kw.qualitys, vec!["128k", "flac"]);
        assert_eq!(kw.fallback_owner, "source");
        assert_eq!(snap.quality_list["kw"], json!(["128k", "flac"]));
        assert_eq!(snap.fallback_owners["kw"], json!("source"));
        assert_eq!(snap.media_envelopes.get("api1"), Some(&true));
        assert_eq!(
            storage.get_data_raw("active_source_version"),
            Some(json!("10.0.0"))
        );

        let url = service
            .get_music_url("kw", &json!({"id": "m1", "name": "n"}), Some("flac"), Some("tr"))
            .unwrap();
        assert_eq!(url["type"], json!("flac"));
        assert_eq!(url["url"], json!("https://example.com/m/m1"));
        assert_eq!(url["subSource"], json!("sub"));
        assert_eq!(url["subSourceName"], json!("子源"));
        assert_eq!(url["sourcePlatform"], json!("wy"));
        assert_eq!(url["fragment"], json!(true));
        assert_eq!(url["lowBitrate"], json!(false));
        assert_eq!(url["qualityCeilingApplied"], json!(true));
        assert_eq!(url["qualityConfidence"], json!("exact"));

        let lyric = service.get_lyric("kw", &json!({"id": "m1"})).unwrap();
        assert_eq!(lyric["lyric"], json!("[00:00.00]hello"));
        let pic = service.get_pic("kw", &json!({"id": "m1"})).unwrap();
        assert_eq!(pic, json!("https://example.com/p.jpg"));

        let health = service.get_health("kw").unwrap();
        assert_eq!(health["note"], json!("none"));

        let rp = service
            .report_playback("kw", "s1", Some(&json!({"ok": true, "quality": "flac"})))
            .unwrap();
        assert_eq!(rp["id"], json!("s1"));
        let fq = service
            .force_quality_probe("kw", "s1", Some("flac"))
            .unwrap();
        assert_eq!(fq["quality"], json!("flac"));

        // 未声明的能力拒绝
        assert!(service.toggle("kw", "s1", true).is_err());

        drop(events);
        service.shutdown();
    }

    #[test]
    fn health_restore_runs_before_health_related_calls() {
        let storage = Storage::new(MemoryStorage::new());
        let now = 1_700_000_000_000i64;
        let state = json!({
            "v": 2,
            "sourceVersion": "10.0.0",
            "savedAt": now - 1000,
            "sources": {
                "kw": {
                    "breaker": {},
                    "byQuality": {},
                    "playDead": {}
                }
            },
            "qualityShortCircuit": {}
        });
        storage
            .save_data(HEALTH_STATE_CANONICAL_KEY, &state)
            .unwrap();
        let (mut service, events) = start_service(
            UserApiServiceOptions::new("api1")
                .with_storage(storage.clone())
                .with_now(now),
        );
        service.load_script(meta("api1"), SCRIPT);
        assert!(wait_until(
            || service.snapshot().apis.contains_key("kw"),
            3000
        ));
        let url = service
            .get_music_url("kw", &json!({"id": "m1"}), Some("128k"), None)
            .unwrap();
        assert_eq!(url["url"], json!("https://example.com/m/m1"));
        // 恢复完成后的 health 调用应看到脚本已执行过 restoreHealthState（sourceVersion 由当前版本注入）
        let health = service.get_health("kw").unwrap();
        assert_eq!(health["note"], json!("10.0.0"));
        assert!(data_was_touched(&storage));
        drop(events);
        service.shutdown();
    }

    fn data_was_touched(storage: &Storage) -> bool {
        storage.get_data_raw(HEALTH_STATE_CANONICAL_KEY).is_some()
            || storage
                .get_data_raw(&source_health_state_key("kw"))
                .is_some()
    }

    #[test]
    fn request_timeout_and_source_switch_rejection() {
        let storage = Storage::new(MemoryStorage::new());
        let script = r#"
lx.send('inited', { sources: { kw: { name: 'kw', type: 'music', actions: ['musicUrl'], qualitys: ['128k'], fallbackOwner: 'host' } } })
lx.on('request', ({ source, action, info }) => new Promise(resolve => {}))
"#;
        let (mut service, events) = start_service(
            UserApiServiceOptions::new("api1")
                .with_storage(storage.clone())
                .with_request_timeout_ms(60),
        );
        service.load_script(meta("api1"), script);
        assert!(wait_until(
            || service.snapshot().apis.contains_key("kw"),
            3000
        ));
        let err = service
            .get_music_url("kw", &json!({"id": "m1"}), Some("128k"), None)
            .unwrap_err();
        assert_eq!(err.code.as_deref(), Some("NETWORK_TIMEOUT"));
        assert!(err.message.starts_with("NETWORK_TIMEOUT:"));

        // 切源：旧 pending 应该以 NETWORK_ERROR: request failed 拒绝
        let (mut service2, _events2) = start_service(
            UserApiServiceOptions::new("api1").with_storage(storage.clone()),
        );
        let client2 = service2.client();
        let script_wait = r#"
lx.send('inited', { sources: { kw: { name: 'kw', type: 'music', actions: ['musicUrl'], qualitys: ['128k'], fallbackOwner: 'host' } } })
lx.on('request', ({ source, action, info }) => new Promise(resolve => {}))
"#;
        client2.load_script(meta("api1"), script_wait);
        assert!(wait_until(
            || service2.snapshot().apis.contains_key("kw"),
            3000
        ));
        let handle = {
            let client = client2.clone();
            thread::spawn(move || client.get_music_url("kw", &json!({"id": "m"}), Some("128k"), None))
        };
        thread::sleep(Duration::from_millis(50));
        // 触发新脚本加载（active id 仍 api1）：新 init 成功时旧 pending 被拒绝
        client2.load_script(
            meta("api1"),
            r#"
lx.send('inited', { sources: { kw: { name: 'kw', type: 'music', actions: ['musicUrl'], qualitys: ['128k'], fallbackOwner: 'host' } } })
"#,
        );
        let err = handle.join().unwrap().unwrap_err();
        assert_eq!(err.code.as_deref(), Some("NETWORK_ERROR"));
        assert_eq!(err.message, "NETWORK_ERROR: request failed");
        let _ = events;
        let _ = _events2;
        service.shutdown();
        service2.shutdown();
    }

    #[test]
    fn init_failure_emits_tip_and_keeps_old_apis() {
        let storage = Storage::new(MemoryStorage::new());
        let (mut service, events) =
            start_service(UserApiServiceOptions::new("api1").with_storage(storage));
        service.load_script(meta("api1"), SCRIPT);
        assert!(wait_until(
            || service.snapshot().apis.contains_key("kw"),
            3000
        ));
        service.load_script(meta("api1"), "lx.send('inited', null)");
        let found = wait_until(
            || {
                while let Ok(ev) = events.try_recv() {
                    if matches!(ev, UserApiServiceEvent::InitFailedTip { .. }) {
                        return true;
                    }
                }
                false
            },
            3000,
        );
        assert!(found);
        assert!(!service.snapshot().status.status);
        assert!(service.snapshot().apis.contains_key("kw"));
        service.shutdown();
    }

    #[test]
    fn probe_recorder_receives_health_events() {
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        let script = r#"
lx.send('inited', { sources: { kw: { name: 'kw', type: 'music', actions: ['health','healthEvents'], qualitys: ['128k'], fallbackOwner: 'host' } } })
lx.on('request', async ({ source, action, info }) => {
  if (action === 'health') return { status: 'ok' }
  if (action === 'healthEvents') return { events: [{ event: 'probe', ok: true }] }
  return { ok: true }
})
"#;
        let (mut service, events) = start_service(
            UserApiServiceOptions::new("api1").with_probe_recorder(Arc::new(move |events| {
                if !events.is_empty() {
                    counter_clone.fetch_add(1, AtomicOrdering::SeqCst);
                }
            })),
        );
        service.load_script(meta("api1"), script);
        assert!(wait_until(
            || service.snapshot().apis.contains_key("kw"),
            3000
        ));
        service.get_health("kw").unwrap();
        assert!(wait_until(
            || counter.load(AtomicOrdering::SeqCst) == 1,
            3000
        ));
        drop(events);
        service.shutdown();
    }
}