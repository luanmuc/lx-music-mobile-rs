//! 对应原 `src/core/apiSource.ts` + 用户音源状态/事件/初始化等待协调：
//! - `ApiInitGate` 等价 `global.lx.apiInitPromise = [Promise, settled, resolve]`
//! - `UserApiController` 持有 `UserApiService`、`UserApiStore`、设置与事件泵，
//!   完成 `setApiSource`（user_api 加载/缺失回退/非脚本源销毁）、设置持久化与启动导入。

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::config::constant::STORAGE_DATA_PREFIX;
use crate::core::user_api::{UserApiStore, UserApiStoreEvent};
use crate::core::user_api_init::{init_user_apis, UserApiInitOutcome};
use crate::core::user_api_service::{
    UserApiService, UserApiServiceEvent, UserApiServiceOptions,
};
use crate::core::data_store::DataStore;

/// 原版 `utils/musicSdk/api-source-info.ts` 当前为空数组（无内置原生 API 源）。
pub struct ApiSourceInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub disabled: bool,
}

pub const API_SOURCE_INFO: &[ApiSourceInfo] = &[];

/// 原版 `musicSdk.supportQuality[apiId] ?? {}`；当前无内置 API 源，恒为空对象。
pub fn support_quality_for(_api_id: &str) -> Value {
    json!({})
}

struct ApiInitPromiseInner {
    result: Mutex<Option<bool>>,
    cvar: Condvar,
}

impl ApiInitPromiseInner {
    fn new(resolved: Option<bool>) -> Self {
        Self {
            result: Mutex::new(resolved),
            cvar: Condvar::new(),
        }
    }

    fn resolve(&self, result: bool) {
        let mut slot = self.result.lock().unwrap();
        if slot.is_none() {
            *slot = Some(result);
            self.cvar.notify_all();
        }
    }

    fn wait_timeout(&self, timeout: Duration) -> Option<bool> {
        let start = Instant::now();
        let mut slot = self.result.lock().unwrap();
        loop {
            if let Some(value) = *slot {
                return Some(value);
            }
            let elapsed = start.elapsed();
            if elapsed >= timeout {
                return None;
            }
            let (guard, _) = self.cvar.wait_timeout(slot, timeout - elapsed).unwrap();
            slot = guard;
        }
    }

    fn wait(&self) -> bool {
        let mut slot = self.result.lock().unwrap();
        loop {
            if let Some(value) = *slot {
                return value;
            }
            slot = self.cvar.wait(slot).unwrap();
        }
    }
}

/// 等价原版 `global.lx.apiInitPromise[0]`（可被多调用方等待的 Promise<boolean>）。
#[derive(Clone)]
pub struct ApiInitPromiseWaiter {
    inner: Arc<ApiInitPromiseInner>,
}

impl ApiInitPromiseWaiter {
    pub fn wait(&self) -> bool {
        self.inner.wait()
    }

    pub fn wait_timeout(&self, timeout: Duration) -> Option<bool> {
        self.inner.wait_timeout(timeout)
    }

    pub fn is_resolved(&self) -> bool {
        self.inner.result.lock().unwrap().is_some()
    }
}

struct ApiInitGateSlot {
    settled: bool,
    current: Arc<ApiInitPromiseInner>,
}

/// 等价 `global.lx.apiInitPromise[1]`（settled）与 `[2]`（resolve callback）。
pub struct ApiInitGate {
    slot: Mutex<ApiInitGateSlot>,
}

impl Default for ApiInitGate {
    fn default() -> Self {
        Self::new()
    }
}

impl ApiInitGate {
    pub fn new() -> Self {
        Self {
            slot: Mutex::new(ApiInitGateSlot {
                settled: true,
                current: Arc::new(ApiInitPromiseInner::new(Some(false))),
            }),
        }
    }

    /// `if (apiInitPromise[1]) { 新建 pending promise }`，否则复用当前未完成 promise。
    pub fn acquire(&self) -> ApiInitPromiseWaiter {
        let mut slot = self.slot.lock().unwrap();
        if slot.settled {
            slot.settled = false;
            slot.current = Arc::new(ApiInitPromiseInner::new(None));
        }
        ApiInitPromiseWaiter {
            inner: slot.current.clone(),
        }
    }

    /// `if (!apiInitPromise[1]) apiInitPromise[2](result)`。
    pub fn resolve_if_pending(&self, result: bool) {
        let promise = {
            let mut slot = self.slot.lock().unwrap();
            if slot.settled {
                return;
            }
            slot.settled = true;
            slot.current.clone()
        };
        promise.resolve(result);
    }

    pub fn is_settled(&self) -> bool {
        self.slot.lock().unwrap().settled
    }

    /// 只读获取当前 `apiInitPromise[0]` 的等待器，不新建 Promise。
    /// 初始状态与 `Promise.resolve(false)` 一致；`acquire()` 后为 pending 等待器。
    pub fn current_waiter(&self) -> ApiInitPromiseWaiter {
        ApiInitPromiseWaiter {
            inner: self.slot.lock().unwrap().current.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum UserApiControllerEvent {
    StoreStatusChanged {
        status: bool,
        message: Option<String>,
    },
    StoreListChanged(Vec<Value>),
    Service(UserApiServiceEvent),
    ApiSourceSwitchFailed {
        api_id: String,
        error: String,
    },
}

pub struct UserApiController {
    data: DataStore,
    store: Arc<Mutex<UserApiStore>>,
    setting: Arc<Mutex<Value>>,
    gate: Arc<ApiInitGate>,
    service: UserApiService,
    external_tx: Sender<UserApiControllerEvent>,
    pump: Option<JoinHandle<()>>,
}

impl UserApiController {
    pub fn new(
        data: DataStore,
        store: Arc<Mutex<UserApiStore>>,
        setting: Arc<Mutex<Value>>,
        mut service_options: UserApiServiceOptions,
    ) -> Result<(Self, Receiver<UserApiControllerEvent>), String> {
        let initial_active = current_api_source(&setting.lock().unwrap());
        service_options.active_source_id = initial_active;
        let (mut service, service_events) = UserApiService::spawn(service_options)?;
        let gate = Arc::new(ApiInitGate::new());
        let (external_tx, external_rx) = mpsc::channel();
        let store_for_pump = store.clone();
        let gate_for_pump = gate.clone();
        let client_for_pump = service.client();
        let tx_for_pump = external_tx.clone();
        let pump = thread::Builder::new()
            .name("lx-user-api-controller".to_string())
            .spawn(move || {
                pump_events(
                    service_events,
                    store_for_pump,
                    gate_for_pump,
                    client_for_pump,
                    tx_for_pump,
                );
            })
            .map_err(|e| e.to_string())?;
        // service 在闭包中由 service_events 断开感知；仅保留 shutdown 控制
        let _ = &mut service;
        Ok((
            Self {
                data,
                store,
                setting,
                gate,
                service,
                external_tx,
                pump: Some(pump),
            },
            external_rx,
        ))
    }

    pub fn service_client(&self) -> crate::core::user_api_service::UserApiClient {
        self.service.client()
    }

    pub fn store(&self) -> Arc<Mutex<UserApiStore>> {
        self.store.clone()
    }

    pub fn setting(&self) -> Arc<Mutex<Value>> {
        self.setting.clone()
    }

    pub fn gate(&self) -> Arc<ApiInitGate> {
        self.gate.clone()
    }

    fn send_event(&self, event: UserApiControllerEvent) {
        let _ = self.external_tx.send(event);
    }

    fn forward_store_events(&self, events: Vec<UserApiStoreEvent>) {
        for event in events {
            match event {
                UserApiStoreEvent::StatusChanged { status, message } => {
                    self.send_event(UserApiControllerEvent::StoreStatusChanged { status, message });
                }
                UserApiStoreEvent::ListChanged(list) => {
                    self.send_event(UserApiControllerEvent::StoreListChanged(list));
                }
            }
        }
    }

    pub fn current_api_source(&self) -> String {
        current_api_source(&self.setting.lock().unwrap())
    }

    /// 执行原 `core/init/userApi/index.ts` 启动编排（授权门禁、内置源导入等）。
    /// 授权通过时按原版 fire-and-forget 调用 `setApiSource(setting['common.apiSource'])`。
    pub fn startup_user_apis(
        &self,
        builtin_script: Option<&str>,
        current_app_version: &str,
        is_unlocked: bool,
        now_ms: i64,
        locale_string: &str,
        random_3: &str,
    ) -> UserApiInitOutcome {
        let (outcome, store_events) = {
            let mut store = self.store.lock().unwrap();
            let mut setting = self.setting.lock().unwrap();
            let outcome = init_user_apis(
                &self.data,
                &mut store,
                &mut setting,
                builtin_script,
                current_app_version,
                is_unlocked,
                now_ms,
                locale_string,
                random_3,
            );
            let events = store.drain_events();
            (outcome, events)
        };
        self.forward_store_events(store_events);
        if is_unlocked {
            let active = self.current_api_source();
            let _ = self.set_api_source(&active, 0);
        }
        outcome
    }

    /// 对应 `setApiSource(apiId, retryDepth = 0)`；返回的 waiter 对应函数返回的 Promise<boolean>。
    pub fn set_api_source(&self, api_id: &str, retry_depth: u8) -> ApiInitPromiseWaiter {
        let waiter = self.gate.acquire();
        let mut switch_error: Option<String> = None;
        let mut is_user_api = false;

        if api_id.starts_with("user_api") {
            is_user_api = true;
            // 等价 setUserApi 开头：清空 qualityList、状态置 initing
            self.service.set_quality_list(json!({}));
            self.service.set_status(false, Some("initing"));
            let (target, store_events) = {
                let mut store = self.store.lock().unwrap();
                store.quality_list = json!({});
                store.set_status(false, Some("initing"));
                let target = store.find_api(api_id).cloned();
                let events = store.drain_events();
                (target, events)
            };
            self.forward_store_events(store_events);
            match target {
                None => {
                    switch_error = Some("api not found".to_string());
                }
                Some(meta) => {
                    let script = self.data.get_user_api_script(api_id);
                    self.service.set_active_source(api_id);
                    self.service.load_script(meta, script);
                }
            }
        } else {
            // 非脚本音源：qualityList = supportQuality[apiId] ?? {}；destroyUserApi()
            let quality_list = support_quality_for(api_id);
            {
                let mut store = self.store.lock().unwrap();
                store.quality_list = quality_list.clone();
            }
            self.service.set_quality_list(quality_list);
            self.service.set_active_source(api_id);
            self.service.destroy_script();
        }

        let changed = self.apply_setting_api_source(api_id);

        if let Some(error) = switch_error {
            self.send_event(UserApiControllerEvent::ApiSourceSwitchFailed {
                api_id: api_id.to_string(),
                error: error.clone(),
            });
            // 原版 catch 先 resolve(false)，再尝试第一个未禁用 API 源（当前表为空）。
            self.gate.resolve_if_pending(false);
            if let Some(fallback) = API_SOURCE_INFO.iter().find(|api| !api.disabled) {
                if fallback.id != self.current_api_source() && retry_depth < 3 {
                    let _ = self.set_api_source(fallback.id, retry_depth + 1);
                }
            }
        } else if !is_user_api {
            self.gate.resolve_if_pending(true);
        }
        if changed {
            // 原版 rAF 派发 apiSourceUpdated(apiId)；设置已同步落库。
            self.send_event(UserApiControllerEvent::Service(
                UserApiServiceEvent::ApiSourceUpdated {
                    api_source: api_id.to_string(),
                },
            ));
        }
        waiter
    }

    fn apply_setting_api_source(&self, api_id: &str) -> bool {
        let to_save = {
            let mut setting = self.setting.lock().unwrap();
            let current = current_api_source(&setting);
            if current == api_id {
                return false;
            }
            if !setting.is_object() {
                *setting = Value::Object(Default::default());
            }
            if let Some(obj) = setting.as_object_mut() {
                obj.insert("common.apiSource".to_string(), Value::String(api_id.to_string()));
            }
            setting.clone()
        };
        if let Err(err) = self
            .data
            .storage
            .save_data(STORAGE_DATA_PREFIX.setting, &to_save)
        {
            log::warn!("save setting failed: {err}");
        }
        true
    }
}

impl Drop for UserApiController {
    fn drop(&mut self) {
        self.service.shutdown();
        if let Some(pump) = self.pump.take() {
            let _ = pump.join();
        }
    }
}

fn current_api_source(setting: &Value) -> String {
    setting
        .as_object()
        .and_then(|o| o.get("common.apiSource"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn pump_events(
    service_events: Receiver<UserApiServiceEvent>,
    store: Arc<Mutex<UserApiStore>>,
    gate: Arc<ApiInitGate>,
    client: crate::core::user_api_service::UserApiClient,
    external_tx: Sender<UserApiControllerEvent>,
) {
    let send = |event: UserApiControllerEvent| {
        let _ = external_tx.send(event);
    };
    while let Ok(event) = service_events.recv() {
        match event {
            UserApiServiceEvent::Init(init_ev) => {
                let (store_events, should_sync_quality, quality_list) = {
                    let mut store_guard = store.lock().unwrap();
                    store_guard.set_status(init_ev.status, init_ev.error_message.as_deref());
                    let snap = client.snapshot();
                    let active_id = init_ev
                        .info
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let sync = init_ev.status
                        && snap.status.status
                        && snap.active_source_id.as_deref() == Some(active_id)
                        && init_ev
                            .info
                            .get("sources")
                            .map(js_truthy)
                            .unwrap_or(false);
                    if sync {
                        store_guard.quality_list = snap.quality_list.clone();
                    }
                    let events = store_guard.drain_events();
                    (events, sync, snap.quality_list)
                };
                for ev in store_events {
                    match ev {
                        UserApiStoreEvent::StatusChanged { status, message } => {
                            send(UserApiControllerEvent::StoreStatusChanged { status, message });
                        }
                        UserApiStoreEvent::ListChanged(list) => {
                            send(UserApiControllerEvent::StoreListChanged(list));
                        }
                    }
                }
                let _ = should_sync_quality;
                let _ = quality_list;
                // 先派发 Init 事件，再 resolve apiInitPromise，保证等待方醒来时事件已入队。
                send(UserApiControllerEvent::Service(UserApiServiceEvent::Init(
                    init_ev.clone(),
                )));
                gate.resolve_if_pending(init_ev.status);
            }
            UserApiServiceEvent::ApiSourceUpdated { api_source } => {
                // 仅转发事件；qualityList 已在 Init 成功 / 非脚本源切换处同步，避免旧事件回写。
                send(UserApiControllerEvent::Service(
                    UserApiServiceEvent::ApiSourceUpdated { api_source },
                ));
            }
            other => send(UserApiControllerEvent::Service(other)),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::default_setting::default_setting;
    use crate::plugins::storage::{MemoryStorage, Storage};
    use crate::core::user_api::UserApiStore;
    use std::time::Duration;

    fn script_with_name(name: &str, version: &str) -> String {
        format!(
            "/**\n * @name {name}\n * @description d\n * @author t\n * @homepage https://example.com\n * @version {version}\n */\nlx.send('inited', {{ sources: {{ kw: {{ type: 'music', actions: ['musicUrl'], qualitys: ['128k'], fallbackOwner: 'host' }} }} }})\n"
        )
    }

    fn builtin_script() -> String {
        let header = "/**\n * @name 豆包定制[聚合音源]\n * @description d\n * @author luanmuc\n * @homepage https://example.com\n * @version 10.0.0\n */\n";
        let body = "lx.send('inited', { sources: { kw: { type: 'music', actions: ['musicUrl'], qualitys: ['128k'], fallbackOwner: 'host' } } })\n";
        format!("{header}{body}\n{}", "// padding\n".repeat(120))
    }

    fn setup() -> (
        DataStore,
        Arc<Mutex<UserApiStore>>,
        Arc<Mutex<Value>>,
        UserApiController,
        Receiver<UserApiControllerEvent>,
    ) {
        let storage = Storage::new(MemoryStorage::new());
        let data = DataStore::new(storage.clone());
        let default_setting = Value::Object(default_setting());
        storage
            .save_data(STORAGE_DATA_PREFIX.setting, &default_setting)
            .unwrap();
        let store = Arc::new(Mutex::new(UserApiStore::new()));
        let setting = Arc::new(Mutex::new(default_setting));
        let options = UserApiServiceOptions::new("").with_storage(storage);
        let (controller, events) =
            UserApiController::new(data.clone(), store.clone(), setting.clone(), options).unwrap();
        (data, store, setting, controller, events)
    }

    fn wait_until<F: FnMut() -> bool>(mut condition: F, timeout_ms: u64) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(timeout_ms) {
            if condition() {
                return true;
            }
            thread::sleep(Duration::from_millis(5));
        }
        condition()
    }

    #[test]
    fn startup_imports_and_loads_builtin_source() {
        let (data, store, setting, controller, events) = setup();
        let outcome = controller.startup_user_apis(
            Some(&builtin_script()),
            "1.9.4-b24",
            true,
            1000,
            "loc",
            "123",
        );
        assert!(outcome.imported);
        let active_id = controller.current_api_source();
        assert!(active_id.starts_with("user_api_"));
        assert_eq!(setting.lock().unwrap()["common.apiSource"], json!(active_id));
        assert_eq!(store.lock().unwrap().list.len(), 1);
        assert!(wait_until(
            || controller
                .service_client()
                .snapshot()
                .apis
                .contains_key("kw")
                && controller.service_client().snapshot().status.status,
            3000
        ));
        assert_eq!(controller.service_client().snapshot().active_source_version, "10.0.0");
        // 设置已持久化
        let stored = data
            .storage
            .get_data_raw(STORAGE_DATA_PREFIX.setting)
            .unwrap();
        assert_eq!(stored["common.apiSource"], json!(active_id));
        // 收集事件：应包含列表变更、状态变更、Init 与 ApiSourceUpdated。
        // 快照字段先于事件泵落地，需等待事件泵把对应事件送到通道，避免时序抖动。
        let mut seen = Vec::new();
        let has_all = |seen: &[UserApiControllerEvent]| {
            seen.iter().any(|e| matches!(e, UserApiControllerEvent::StoreListChanged(l) if l.len() == 1))
                && seen.iter().any(|e| matches!(e, UserApiControllerEvent::StoreStatusChanged { status: true, .. }))
                && seen.iter().any(|e| matches!(e, UserApiControllerEvent::Service(UserApiServiceEvent::Init(_))))
                && seen.iter().any(|e| matches!(e, UserApiControllerEvent::Service(UserApiServiceEvent::ApiSourceUpdated { .. })))
        };
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(3000) {
            while let Ok(ev) = events.try_recv() {
                seen.push(ev);
            }
            if has_all(&seen) {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert!(seen.iter().any(|e| matches!(e, UserApiControllerEvent::StoreListChanged(l) if l.len() == 1)));
        assert!(seen.iter().any(|e| matches!(e, UserApiControllerEvent::StoreStatusChanged { status: true, .. })));
        assert!(seen.iter().any(|e| matches!(e, UserApiControllerEvent::Service(UserApiServiceEvent::Init(_)))));
        assert!(seen.iter().any(|e| matches!(e, UserApiControllerEvent::Service(UserApiServiceEvent::ApiSourceUpdated { .. }))));
    }

    #[test]
    fn switch_between_user_apis_and_missing_target() {
        let (data, store, setting, controller, _events) = setup();
        let a = data
            .add_user_api(&script_with_name("A", "1.0.0"), 1000, "loc", "111")
            .unwrap();
        let b = data
            .add_user_api(&script_with_name("B", "2.0.0"), 2000, "loc", "222")
            .unwrap();
        let id_a = a["id"].as_str().unwrap().to_string();
        let id_b = b["id"].as_str().unwrap().to_string();
        store.lock().unwrap().set_list(data.get_user_api_list());

        let waiter = controller.set_api_source(&id_a, 0);
        assert_eq!(waiter.wait_timeout(Duration::from_secs(5)), Some(true));
        assert!(wait_until(
            || controller.service_client().snapshot().apis.contains_key("kw"),
            3000
        ));
        assert_eq!(controller.service_client().snapshot().active_source_version, "1.0.0");
        assert_eq!(setting.lock().unwrap()["common.apiSource"], json!(id_a));
        assert_eq!(store.lock().unwrap().quality_list["kw"], json!(["128k"]));

        let waiter = controller.set_api_source(&id_b, 0);
        assert_eq!(waiter.wait_timeout(Duration::from_secs(5)), Some(true));
        assert!(wait_until(
            || controller.service_client().snapshot().active_source_version == "2.0.0",
            3000
        ));
        assert_eq!(setting.lock().unwrap()["common.apiSource"], json!(id_b));
        let stored = data.storage.get_data_raw(STORAGE_DATA_PREFIX.setting).unwrap();
        assert_eq!(stored["common.apiSource"], json!(id_b));

        // 缺失目标：Promise resolve false，状态停在 initing，qualityList 清空，设置仍更新
        let waiter = controller.set_api_source("user_api_missing", 0);
        assert_eq!(waiter.wait_timeout(Duration::from_secs(5)), Some(false));
        let status = store.lock().unwrap().status.clone();
        assert!(!status.status);
        assert_eq!(status.message.as_deref(), Some("initing"));
        assert_eq!(store.lock().unwrap().quality_list, json!({}));
        assert_eq!(setting.lock().unwrap()["common.apiSource"], json!("user_api_missing"));
        // 旧脚本 API 仍保留（原版 setUserApi 在查找失败前未调用 loadScript/destroy）
        assert!(controller.service_client().snapshot().apis.contains_key("kw"));
    }

    #[test]
    fn non_user_source_destroys_script_and_resolves_true() {
        let (data, store, setting, controller, _events) = setup();
        let a = data
            .add_user_api(&script_with_name("A", "1.0.0"), 1000, "loc", "111")
            .unwrap();
        let id_a = a["id"].as_str().unwrap().to_string();
        store.lock().unwrap().set_list(data.get_user_api_list());
        let waiter = controller.set_api_source(&id_a, 0);
        assert_eq!(waiter.wait_timeout(Duration::from_secs(5)), Some(true));
        assert!(wait_until(
            || controller.service_client().snapshot().apis.contains_key("kw"),
            3000
        ));

        let waiter = controller.set_api_source("", 0);
        assert_eq!(waiter.wait_timeout(Duration::from_secs(5)), Some(true));
        assert_eq!(store.lock().unwrap().quality_list, json!({}));
        assert_eq!(controller.service_client().snapshot().quality_list, json!({}));
        assert_eq!(setting.lock().unwrap()["common.apiSource"], json!(""));
    }

    #[test]
    fn failing_script_initialization_resolves_false_and_emits_tip() {
        let (data, store, _setting, controller, events) = setup();
        let bad = data
            .add_user_api(
                "/**\n * @name Bad\n * @description d\n * @author t\n * @homepage https://e.com\n * @version 1.0.0\n */\nthrow new Error('boom')\n",
                1000,
                "loc",
                "333",
            )
            .unwrap();
        let id = bad["id"].as_str().unwrap().to_string();
        store.lock().unwrap().set_list(data.get_user_api_list());
        let waiter = controller.set_api_source(&id, 0);
        assert_eq!(waiter.wait_timeout(Duration::from_secs(5)), Some(false));
        let mut saw_tip = false;
        let mut saw_init_failed = false;
        let _ = wait_until(
            || {
                while let Ok(ev) = events.try_recv() {
                    match ev {
                        UserApiControllerEvent::Service(UserApiServiceEvent::InitFailedTip { .. }) => {
                            saw_tip = true;
                        }
                        UserApiControllerEvent::Service(UserApiServiceEvent::Init(init)) => {
                            if !init.status {
                                saw_init_failed = true;
                            }
                        }
                        _ => {}
                    }
                }
                saw_tip && saw_init_failed
            },
            3000,
        );
        assert!(saw_init_failed);
        assert!(saw_tip);
        assert!(!store.lock().unwrap().status.status);
    }

    #[test]
    fn unauthorized_startup_does_not_load_or_write_builtin() {
        let (data, store, setting, controller, _events) = setup();
        let outcome = controller.startup_user_apis(
            Some(&builtin_script()),
            "1.9.4-b24",
            false,
            1000,
            "loc",
            "999",
        );
        assert!(outcome.skipped_unauthorized);
        assert!(store.lock().unwrap().list.is_empty());
        assert!(data.get_user_api_list().is_empty());
        assert_eq!(setting.lock().unwrap()["common.apiSource"], json!(""));
        assert!(!controller.service_client().snapshot().status.status);
    }

    #[test]
    fn api_init_gate_matches_global_promise_semantics() {
        let gate = ApiInitGate::new();
        assert!(gate.is_settled());
        let p1 = gate.acquire();
        assert!(!gate.is_settled());
        let p2 = gate.acquire();
        gate.resolve_if_pending(true);
        assert!(gate.is_settled());
        assert_eq!(p1.wait_timeout(Duration::from_millis(50)), Some(true));
        assert_eq!(p2.wait_timeout(Duration::from_millis(50)), Some(true));
        let p3 = gate.acquire();
        assert_ne!(p1.wait_timeout(Duration::from_millis(50)), None);
        assert_eq!(p3.wait_timeout(Duration::from_millis(20)), None);
        gate.resolve_if_pending(false);
        assert_eq!(p3.wait_timeout(Duration::from_millis(50)), Some(false));
    }
}