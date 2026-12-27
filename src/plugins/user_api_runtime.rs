//! 自定义音源 QuickJS 运行时（对应原版 `core/init/userApi/index.ts` + Android `JavaScriptThread`/`UserApiModule`）：
//! 独占线程持有 QuickJS 上下文，处理原生桥 action、宿主 HTTP 代理、超时/取消、setTimeout 与事件输出。

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde_json::{json, Map, Value};
use tokio::task::AbortHandle;

use crate::core::http_client::{
    send_request, spawn_background, HttpError, HttpErrorKind, HttpResponse,
};
use crate::core::http_request::{prepare_request, RequestProfile};
use crate::plugins::user_api_js::{BridgeAction, UserApiJsHost};
use crate::utils::js::js_truthy;

#[derive(Debug, Clone, PartialEq)]
pub struct InitEvent {
    pub status: bool,
    pub error_message: Option<String>,
    /// 与原版 JS `onScriptAction` 合并后的 info：`{...loadScriptInfo, ...scriptInfo}`。
    pub info: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResponseEvent {
    pub status: bool,
    pub error_message: Option<String>,
    pub request_key: String,
    pub result: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ShowUpdateAlertEvent {
    pub name: String,
    pub log: String,
    pub update_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum UserApiEvent {
    Init(InitEvent),
    Response(ResponseEvent),
    ShowUpdateAlert(ShowUpdateAlertEvent),
    Log { level: String, message: String },
}

enum WorkerCmd {
    Load { meta: Value, script: String },
    UserRequest { data: Value },
    Destroy,
    Shutdown,
}

enum WorkerMsg {
    Command(WorkerCmd),
    ScriptHttpDone {
        generation: u64,
        request_key: String,
        result: Result<HttpResponse, HttpError>,
    },
    TimerFired {
        generation: u64,
        id: i64,
    },
}

/// 外部持有的运行时句柄；Drop 时销毁上下文并回收工作线程。
pub struct UserApiRuntime {
    tx: Sender<WorkerMsg>,
    join: Option<JoinHandle<()>>,
}

impl UserApiRuntime {
    /// 创建运行时；事件通过 `events` 发送（与工作线程解耦）。
    pub fn spawn(events: Sender<UserApiEvent>) -> Result<Self, String> {
        let (tx, rx) = mpsc::channel::<WorkerMsg>();
        let worker_tx = tx.clone();
        let join = thread::Builder::new()
            .name("lx-user-api".to_string())
            .spawn(move || {
                let mut worker = Worker::new(worker_tx, events);
                worker.run(rx);
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            tx,
            join: Some(join),
        })
    }

    /// 对应原版 `UserApiModule.loadScript`：销毁旧上下文并加载新脚本。
    pub fn load_script(&self, meta: Value, script: impl Into<String>) {
        let _ = self.tx.send(WorkerMsg::Command(WorkerCmd::Load {
            meta,
            script: script.into(),
        }));
    }

    /// 对应原版 JS `sendAction('request', data)`：向正在运行的音源发送 App 侧业务请求。
    /// `data` 形如 `{requestKey, data:{source, action, info}}`；脚本响应通过 `UserApiEvent::Response` 返回。
    pub fn send_user_request(&self, data: Value) {
        let _ = self
            .tx
            .send(WorkerMsg::Command(WorkerCmd::UserRequest { data }));
    }

    /// 对应原版 `UserApiModule.destroy`：仅销毁当前 JS 上下文，不终止工作线程。
    pub fn destroy(&self) {
        let _ = self.tx.send(WorkerMsg::Command(WorkerCmd::Destroy));
    }

    /// 关闭工作线程（会等待其退出）。
    pub fn shutdown(&mut self) {
        let _ = self.tx.send(WorkerMsg::Command(WorkerCmd::Shutdown));
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for UserApiRuntime {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct Worker {
    tx: Sender<WorkerMsg>,
    events: Sender<UserApiEvent>,
    host: Option<UserApiJsHost>,
    meta: Value,
    allow_show_update_alert: bool,
    generation: u64,
    http_tasks: HashMap<String, AbortHandle>,
    /// 对应 `global.lx.mediaEnvelopes[sourceId] = info.mediaEnvelope === 2`
    media_envelopes: HashMap<String, bool>,
}

impl Worker {
    fn new(tx: Sender<WorkerMsg>, events: Sender<UserApiEvent>) -> Self {
        Self {
            tx,
            events,
            host: None,
            meta: Value::Null,
            allow_show_update_alert: false,
            generation: 0,
            http_tasks: HashMap::new(),
            media_envelopes: HashMap::new(),
        }
    }

    fn run(&mut self, rx: Receiver<WorkerMsg>) {
        while let Ok(msg) = rx.recv() {
            if self.handle_message(msg) {
                break;
            }
        }
        self.destroy_current();
    }

    fn handle_message(&mut self, msg: WorkerMsg) -> bool {
        match msg {
            WorkerMsg::Command(cmd) => match cmd {
                WorkerCmd::Load { meta, script } => {
                    self.load_script(meta, script);
                    false
                }
                WorkerCmd::UserRequest { data } => {
                    self.deliver_user_request(data);
                    false
                }
                WorkerCmd::Destroy => {
                    self.destroy_current();
                    false
                }
                WorkerCmd::Shutdown => true,
            },
            WorkerMsg::ScriptHttpDone {
                generation,
                request_key,
                result,
            } => {
                if generation == self.generation {
                    self.handle_http_done(request_key, result);
                }
                false
            }
            WorkerMsg::TimerFired { generation, id } => {
                if generation == self.generation {
                    self.handle_timer(id);
                }
                false
            }
        }
    }

    fn destroy_current(&mut self) {
        for (_, handle) in self.http_tasks.drain() {
            handle.abort();
        }
        if let Some(mut host) = self.host.take() {
            host.destroy();
        }
        self.meta = Value::Null;
        self.allow_show_update_alert = false;
        self.generation = self.generation.wrapping_add(1);
    }

    fn emit(&self, event: UserApiEvent) {
        let _ = self.events.send(event);
    }

    fn emit_log(&self, level: &str, message: &str) {
        self.emit(UserApiEvent::Log {
            level: level.to_string(),
            message: message.to_string(),
        });
    }

    fn emit_load_failed(&self) {
        self.emit(UserApiEvent::Init(InitEvent {
            status: false,
            error_message: Some("Create JavaScript Env Failed".to_string()),
            info: self.meta.clone(),
        }));
    }

    fn load_script(&mut self, meta: Value, script: String) {
        self.destroy_current();
        self.meta = meta.clone();
        self.allow_show_update_alert = meta
            .get("allowShowUpdateAlert")
            .map(js_truthy)
            .unwrap_or(false);
        let host_meta = normalize_host_meta(&meta);
        let key = UserApiJsHost::new_session_key();
        match UserApiJsHost::load_detailed(&host_meta, &script, &key) {
            Err(err) => {
                // 原版 createJSEnv 失败 / 基础设施异常：先输出 init 失败事件，再输出错误日志。
                self.emit_load_failed();
                self.emit_log("error", &err);
            }
            Ok(outcome) => {
                let script_error = outcome.script_error.clone();
                let init_emitted = outcome.host.init_was_emitted();
                self.host = Some(outcome.host);
                if let Some(err) = script_error {
                    if let Some(host) = &self.host {
                        host.mark_init_blocked();
                    }
                    // 先处理脚本抛错前已经通过桥发出的动作（例如 init）。
                    self.flush_host();
                    if !init_emitted {
                        // 原版 JsHandler.sendInitFailedEvent：固定文案 init 事件 + 实际异常日志。
                        self.emit_load_failed();
                        self.emit_log("error", &err);
                    }
                } else {
                    self.flush_host();
                }
            }
        }
    }

    fn deliver_user_request(&mut self, data: Value) {
        let Some(host) = &self.host else {
            return;
        };
        let data_str = serde_json::to_string(&data).unwrap_or_else(|_| "{}".to_string());
        if let Err(err) = host.call_native_fn("request", Value::String(data_str)) {
            self.handle_js_call_error(err);
        }
        self.flush_host();
    }

    fn handle_js_call_error(&mut self, msg: String) {
        self.emit_log("error", &format!("Call script error: {msg}"));
        let should_fail = self
            .host
            .as_ref()
            .map(|h| !h.init_was_emitted() && !h.is_init_blocked())
            .unwrap_or(false);
        if should_fail {
            if let Some(host) = &self.host {
                host.mark_init_blocked();
            }
            self.emit_load_failed();
            self.emit_log("error", &msg);
        }
    }

    fn flush_host(&mut self) {
        loop {
            let job_err = self.host.as_ref().and_then(|h| h.drain_jobs().err());
            if let Some(err) = job_err {
                self.handle_js_call_error(err);
            }
            let Some(host) = &self.host else {
                break;
            };
            let actions = host.drain_actions();
            let logs = host.take_console_entries();
            let timers = host.take_timers();
            for (level, msg) in logs {
                self.emit_log(&level, &msg);
            }
            for (id, timeout) in timers {
                self.schedule_timer(id, timeout);
            }
            if actions.is_empty() {
                break;
            }
            for action in actions {
                self.handle_action(action);
            }
            if self.host.is_none() {
                break;
            }
        }
    }

    fn schedule_timer(&self, id: i64, timeout_ms: i64) {
        let delay = timeout_ms.max(0) as u64;
        let tx = self.tx.clone();
        let generation = self.generation;
        let _ = spawn_background(async move {
            tokio::time::sleep(Duration::from_millis(delay)).await;
            let _ = tx.send(WorkerMsg::TimerFired { generation, id });
        });
    }

    fn handle_timer(&mut self, id: i64) {
        if let Some(host) = &self.host {
            if let Err(err) = host.fire_timeout(id) {
                self.handle_js_call_error(err);
            }
        }
        self.flush_host();
    }

    fn handle_action(&mut self, action: BridgeAction) {
        let data = action.data_json().unwrap_or_else(|| json!({}));
        match action.action.as_str() {
            "init" => self.handle_init_action(&data),
            "response" => self.handle_response_action(&data),
            "request" => self.handle_script_http_request(&data),
            "cancelRequest" => self.handle_cancel_request(&data),
            "showUpdateAlert" => self.handle_show_update_alert(&data),
            "log" => {
                let level = data.get("type").and_then(Value::as_str).unwrap_or("log");
                let message = data.get("log").and_then(Value::as_str).unwrap_or("");
                self.emit_log(level, message);
            }
            _ => {}
        }
    }

    fn handle_init_action(&mut self, data: &Value) {
        let status = data.get("status").and_then(Value::as_bool).unwrap_or(false);
        let error_message = data
            .get("errorMessage")
            .and_then(Value::as_str)
            .map(str::to_string);
        let info = merge_script_info(&self.meta, data.get("info"));
        if status && info.get("sources").map(js_truthy).unwrap_or(false) {
            let id = info.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            let envelope = info.get("mediaEnvelope").and_then(Value::as_u64) == Some(2);
            self.media_envelopes.insert(id, envelope);
        }
        self.emit(UserApiEvent::Init(InitEvent {
            status,
            error_message,
            info,
        }));
    }

    fn handle_response_action(&mut self, data: &Value) {
        let status = data.get("status").and_then(Value::as_bool).unwrap_or(false);
        let error_message = data
            .get("errorMessage")
            .and_then(Value::as_str)
            .map(str::to_string);
        let request_key = data
            .get("requestKey")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let result = data.get("result").cloned().unwrap_or(Value::Null);
        self.emit(UserApiEvent::Response(ResponseEvent {
            status,
            error_message,
            request_key,
            result,
        }));
    }

    fn handle_script_http_request(&mut self, data: &Value) {
        let request_key = data
            .get("requestKey")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let url = data.get("url").and_then(Value::as_str).unwrap_or("");
        if url.is_empty() {
            self.respond_script_http_error(&request_key, "Network request failed");
            return;
        }
        let source_id = data.get("sourceId").and_then(Value::as_str);
        let media_envelope = source_id
            .and_then(|id| self.media_envelopes.get(id))
            .copied()
            .unwrap_or(false);
        let mut options = data.get("options").cloned().unwrap_or_else(|| json!({}));
        match options.as_object_mut() {
            Some(obj) => {
                obj.insert("mediaEnvelope".to_string(), json!(media_envelope));
            }
            None => options = json!({"mediaEnvelope": media_envelope}),
        }
        let prepared = prepare_request(url, &options, RequestProfile::UserApi, "");
        let generation = self.generation;
        let key = request_key.clone();
        let tx = self.tx.clone();
        let spawned = spawn_background(async move {
            let result = send_request(&prepared).await;
            let _ = tx.send(WorkerMsg::ScriptHttpDone {
                generation,
                request_key: key,
                result,
            });
        });
        match spawned {
            Ok(handle) => {
                self.http_tasks.insert(request_key, handle);
            }
            Err(err) => self.respond_script_http_error(&request_key, &err.message),
        }
    }

    fn handle_cancel_request(&mut self, data: &Value) {
        let request_key = match data {
            Value::String(s) => s.clone(),
            other => other.as_str().map(str::to_string).unwrap_or_default(),
        };
        if request_key.is_empty() {
            return;
        }
        if let Some(handle) = self.http_tasks.remove(&request_key) {
            handle.abort();
            self.respond_script_http_error(&request_key, "Aborted");
        }
    }

    fn respond_script_http_error(&mut self, request_key: &str, error: &str) {
        let payload = json!({
            "error": error,
            "requestKey": request_key,
            "response": Value::Null,
        });
        self.send_script_http_payload(payload);
    }

    fn send_script_http_payload(&mut self, payload: Value) {
        let Some(host) = &self.host else {
            return;
        };
        if let Err(err) = host.call_native_fn("response", Value::String(payload.to_string())) {
            self.handle_js_call_error(err);
        }
        self.flush_host();
    }

    fn handle_http_done(&mut self, request_key: String, result: Result<HttpResponse, HttpError>) {
        // 被取消/已过期的请求不再回包（原版 preload requestQueue 也会忽略未知 key）。
        if self.http_tasks.remove(&request_key).is_none() {
            return;
        }
        let payload = match result {
            Ok(response) => json!({
                "error": Value::Null,
                "requestKey": request_key,
                "response": response.to_json(),
            }),
            Err(err) => json!({
                "error": user_api_http_error_message(&err),
                "requestKey": request_key,
                "response": Value::Null,
            }),
        };
        self.send_script_http_payload(payload);
    }

    fn handle_show_update_alert(&mut self, data: &Value) {
        // 原版 `onScriptAction`：`if (!loadScriptInfo?.allowShowUpdateAlert) return`。
        if !self.allow_show_update_alert {
            return;
        }
        let name = data
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let log = data
            .get("log")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let update_url = data
            .get("updateUrl")
            .and_then(Value::as_str)
            .map(str::to_string);
        self.emit(UserApiEvent::ShowUpdateAlert(ShowUpdateAlertEvent {
            name,
            log,
            update_url,
        }));
    }
}

/// 对应原版 `userApi/request.js` 未映射错误的 fetch reject：脚本拿到的是原始 Error.message。
fn user_api_http_error_message(err: &HttpError) -> String {
    match err.kind {
        HttpErrorKind::Timeout | HttpErrorKind::Canceled => "Aborted".to_string(),
        HttpErrorKind::NotConnectNetwork => "Network request failed".to_string(),
        HttpErrorKind::Unachievable => "socket hang up".to_string(),
        HttpErrorKind::Other => err.message.clone(),
    }
}

fn normalize_host_meta(meta: &Value) -> Value {
    let get = |key: &str, default: &str| -> String {
        meta.get(key)
            .and_then(Value::as_str)
            .unwrap_or(default)
            .to_string()
    };
    json!({
        "id": get("id", ""),
        "name": get("name", "Unknown"),
        "description": get("description", ""),
        "version": get("version", ""),
        "author": get("author", ""),
        "homepage": get("homepage", ""),
    })
}

/// 对应原版 `event.data.info = event.data.info ? { ...loadScriptInfo, ...event.data.info } : { ...loadScriptInfo }`。
fn merge_script_info(meta: &Value, script_info: Option<&Value>) -> Value {
    let mut out: Map<String, Value> = meta.as_object().cloned().unwrap_or_default();
    if let Some(Value::Object(info)) = script_info {
        for (k, v) in info {
            out.insert(k.clone(), v.clone());
        }
    }
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    fn test_meta() -> Value {
        json!({
            "id": "test_source",
            "name": "测试源",
            "description": "desc",
            "version": "1.0.0",
            "author": "tester",
            "homepage": "https://example.com",
            "allowShowUpdateAlert": true
        })
    }

    fn start_runtime() -> (UserApiRuntime, Receiver<UserApiEvent>) {
        let (tx, rx) = mpsc::channel();
        let rt = UserApiRuntime::spawn(tx).expect("spawn runtime");
        (rt, rx)
    }

    fn recv_until<F>(rx: &Receiver<UserApiEvent>, timeout: Duration, mut pred: F) -> Option<UserApiEvent>
    where
        F: FnMut(&UserApiEvent) -> bool,
    {
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return None;
            }
            match rx.recv_timeout(remaining) {
                Ok(ev) => {
                    if pred(&ev) {
                        return Some(ev);
                    }
                }
                Err(_) => return None,
            }
        }
    }

    fn spawn_json_server(body: &'static str) -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf);
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.flush();
            }
        });
        (format!("http://{addr}"), handle)
    }

    #[test]
    fn init_filters_sources_and_records_media_envelope() {
        let (mut rt, rx) = start_runtime();
        let script = r#"
            lx.on('request', async () => ({ url: 'https://example.com/x', type: '128k' }))
            lx.send('inited', {
                sources: {
                    kw: { type: 'music', actions: ['musicUrl'], qualitys: ['128k', '999k'] },
                    bad: { type: 'video', actions: ['musicUrl'], qualitys: ['128k'] }
                },
                mediaEnvelope: 2
            })
        "#;
        let mut meta = test_meta();
        meta["mediaEnvelope"] = json!(2);
        rt.load_script(meta, script);
        let ev = recv_until(&rx, Duration::from_secs(3), |e| matches!(e, UserApiEvent::Init(_)))
            .expect("init event");
        match ev {
            UserApiEvent::Init(init) => {
                assert!(init.status);
                assert_eq!(init.info["id"], json!("test_source"));
                assert_eq!(init.info["name"], json!("测试源"));
                // preload 只保留支持平台(allSources 内)且类型为 music 的源，并按 supportQualitys 过滤
                assert!(init.info["sources"].get("kw").is_some());
                assert!(init.info["sources"].get("bad").is_none());
                assert_eq!(
                    init.info["sources"]["kw"]["qualitys"],
                    json!(["128k"])
                );
            }
            _ => unreachable!(),
        }
        rt.shutdown();
    }

    #[test]
    fn script_load_failure_emits_fixed_init_failed_and_error_log() {
        let (mut rt, rx) = start_runtime();
        rt.load_script(test_meta(), "throw new Error('boom')");
        let events = collect_events_until(&rx, Duration::from_secs(3), |e| {
            matches!(e, UserApiEvent::Log { level, message } if level == "error" && message.contains("boom"))
        });
        let init = events
            .iter()
            .find_map(|e| match e {
                UserApiEvent::Init(i) => Some(i.clone()),
                _ => None,
            })
            .expect("init failed event");
        assert!(!init.status);
        assert_eq!(init.error_message.as_deref(), Some("Create JavaScript Env Failed"));
        assert_eq!(init.info["id"], json!("test_source"));
        assert!(events.iter().any(|e| matches!(
            e,
            UserApiEvent::Log { level, message } if level == "error" && message.contains("boom")
        )));
        rt.shutdown();
    }

    #[test]
    fn init_before_throw_is_accepted_like_java_host() {
        let (mut rt, rx) = start_runtime();
        let script = r#"
            lx.send('inited', { sources: { kw: { type: 'music', actions: ['musicUrl'], qualitys: ['128k'] } } })
            throw new Error('after-init')
        "#;
        rt.load_script(test_meta(), script);
        let ev = recv_until(&rx, Duration::from_secs(3), |e| matches!(e, UserApiEvent::Init(_)))
            .expect("init event");
        match ev {
            UserApiEvent::Init(init) => assert!(init.status),
            _ => unreachable!(),
        }
        // Java inited=true 后吞掉脚本异常，不应再出现失败 init
        let extra = recv_until(&rx, Duration::from_millis(300), |e| matches!(e, UserApiEvent::Init(_)));
        assert!(extra.is_none());
        rt.shutdown();
    }

    #[test]
    fn user_request_round_trip_with_script_http_and_async_handler() {
        let (base, server) = spawn_json_server(r#"{"value":"ok"}"#);
        let (mut rt, rx) = start_runtime();
        let script = format!(
            r#"
            lx.on('request', async (data) => {{
                const resp = await new Promise((resolve, reject) => {{
                    lx.request('{base}/hello', {{ method: 'get' }}, (err, resp) => err ? reject(err) : resolve(resp))
                }})
                return {{ url: 'https://music.example/' + resp.body.value, type: '128k', subSource: data.source }}
            }})
            lx.send('inited', {{ sources: {{ kw: {{ type: 'music', actions: ['musicUrl'], qualitys: ['128k'] }} }} }})
        "#
        );
        rt.load_script(test_meta(), script);
        let _ = recv_until(&rx, Duration::from_secs(3), |e| matches!(e, UserApiEvent::Init(_)))
            .expect("init event");

        rt.send_user_request(json!({
            "requestKey": "r1",
            "data": {
                "source": "kw",
                "action": "musicUrl",
                "info": {"type": "128k", "musicInfo": {"name": "x", "singer": "y"}}
            }
        }));
        let ev = recv_until(&rx, Duration::from_secs(5), |e| matches!(e, UserApiEvent::Response(_)))
            .expect("response event");
        match ev {
            UserApiEvent::Response(resp) => {
                assert!(resp.status, "err={:?}", resp.error_message);
                assert_eq!(resp.request_key, "r1");
                assert_eq!(resp.result["source"], json!("kw"));
                assert_eq!(resp.result["action"], json!("musicUrl"));
                assert_eq!(resp.result["data"]["url"], json!("https://music.example/ok"));
                assert_eq!(resp.result["data"]["type"], json!("128k"));
            }
            _ => unreachable!(),
        }
        let _ = server.join();
        rt.shutdown();
    }

    #[test]
    fn timer_can_delay_init_and_update_alert_respects_flag() {
        let (mut rt, rx) = start_runtime();
        let script = r#"
            setTimeout(() => {
                lx.send('inited', { sources: { kw: { type: 'music', actions: ['musicUrl'], qualitys: ['128k'] } } })
                lx.send('updateAlert', { log: 'new version', updateUrl: 'https://example.com/new' }).catch(() => {})
            }, 20)
        "#;
        rt.load_script(test_meta(), script);
        let ev = recv_until(&rx, Duration::from_secs(3), |e| matches!(e, UserApiEvent::Init(_)))
            .expect("delayed init");
        assert!(matches!(ev, UserApiEvent::Init(ref i) if i.status));
        let alert = recv_until(&rx, Duration::from_secs(3), |e| {
            matches!(e, UserApiEvent::ShowUpdateAlert(_))
        })
        .expect("update alert");
        match alert {
            UserApiEvent::ShowUpdateAlert(a) => {
                assert_eq!(a.name, "测试源");
                assert_eq!(a.log, "new version");
                assert_eq!(a.update_url.as_deref(), Some("https://example.com/new"));
            }
            _ => unreachable!(),
        }
        rt.shutdown();

        // allowShowUpdateAlert=false 时静默忽略
        let (mut rt2, rx2) = start_runtime();
        let mut meta = test_meta();
        meta["allowShowUpdateAlert"] = json!(false);
        let script2 = r#"
            lx.send('inited', { sources: { kw: { type: 'music', actions: ['musicUrl'], qualitys: ['128k'] } } })
            lx.send('updateAlert', { log: 'new version' }).catch(() => {})
        "#;
        rt2.load_script(meta, script2);
        let _ = recv_until(&rx2, Duration::from_secs(3), |e| matches!(e, UserApiEvent::Init(_)));
        let alert = recv_until(&rx2, Duration::from_millis(300), |e| {
            matches!(e, UserApiEvent::ShowUpdateAlert(_))
        });
        assert!(alert.is_none());
        rt2.shutdown();
    }

    fn collect_events_until<F>(
        rx: &Receiver<UserApiEvent>,
        timeout: Duration,
        mut pred: F,
    ) -> Vec<UserApiEvent>
    where
        F: FnMut(&UserApiEvent) -> bool,
    {
        let deadline = Instant::now() + timeout;
        let mut out = Vec::new();
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return out;
            }
            match rx.recv_timeout(remaining) {
                Ok(ev) => {
                    let done = pred(&ev);
                    out.push(ev);
                    if done {
                        return out;
                    }
                }
                Err(_) => return out,
            }
        }
    }
}