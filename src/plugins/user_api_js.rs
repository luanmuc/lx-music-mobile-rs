//! 自定义音源 QuickJS 宿主第一层：加载原版 `user-api-preload.js`、执行用户/内置源脚本、
//! 提供原生桥基础回调（nativeCall/console/timers/utils.buffer/md5/str2b64/b642buf）。
//! AES/RSA 原生工具暂返回空串（待移植 Java AES/RSA 实现）；上层请求/健康动作转发由 runtime 编排。

use std::cell::RefCell;
use std::rc::Rc;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use md5::{Digest, Md5};
use rquickjs::function::Rest;
use rquickjs::function::Args;
use rquickjs::{CaughtError, Context, Ctx, Function, Object, Runtime, Value};
use serde_json::{json, Value as JsonValue};

pub const PRELOAD_SCRIPT: &str = include_str!("../../assets/script/user-api-preload.js");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeAction {
    pub action: String,
    /// 原版 `nativeCall` 传入的 JSON.stringify(data) 字符串。
    pub data: String,
}

impl BridgeAction {
    pub fn data_json(&self) -> Option<JsonValue> {
        serde_json::from_str(&self.data).ok()
    }
}

#[derive(Default)]
struct EngineState {
    key: String,
    actions: Vec<BridgeAction>,
    console_logs: Vec<(String, String)>,
    timers: Vec<(i64, i64)>,
    /// 原版 Java `QuickJS.inited`：第一条 `init` 原生动作被接受后置真，后续 init 丢弃。
    init_accepted: bool,
    /// 脚本加载失败后原版会把 inited 置真，之后的 init 动作也被丢弃。
    init_blocked: bool,
}

/// `load_detailed` 的结果：即使脚本执行抛错也保留宿主上下文，便于按 Java 语义处理已发出的动作。
pub struct HostLoadOutcome {
    pub host: UserApiJsHost,
    pub script_error: Option<String>,
}

pub struct UserApiJsHost {
    ctx: Option<Context>,
    state: Rc<RefCell<EngineState>>,
}


fn format_js_value<'js>(ctx: &Ctx<'js>, v: &Value<'js>) -> String {
    if let Some(obj) = v.as_object() {
        if let Some(ex) = rquickjs::Exception::from_object(obj.clone()) {
            let msg = ex.message().unwrap_or_default();
            let stack = ex.stack().unwrap_or_default();
            return if stack.is_empty() { msg } else { format!("{msg}\n{stack}") };
        }
    }
    ctx.json_stringify(v.clone())
        .ok()
        .flatten()
        .and_then(|s| s.to_string().ok())
        .unwrap_or_else(|| "JS exception".to_string())
}

fn format_js_error(ctx: &Ctx<'_>, err: rquickjs::Error) -> String {
    match CaughtError::from_error(ctx, err) {
        CaughtError::Exception(ex) => {
            let msg = ex.message().unwrap_or_default();
            let stack = ex.stack().unwrap_or_default();
            if stack.is_empty() {
                msg
            } else {
                format!("{msg}\n{stack}")
            }
        }
        CaughtError::Value(v) => ctx
            .json_stringify(v)
            .ok()
            .flatten()
            .and_then(|s| s.to_string().ok())
            .unwrap_or_else(|| "JS non-Error exception".to_string()),
        CaughtError::Error(e) => e.to_string(),
    }
}

fn uuid_like() -> String {
    let mut bytes = [0u8; 16];
    let _ = getrandom::getrandom(&mut bytes);
    let h = hex::encode(bytes);
    format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    )
}

fn js_value_to_string<'js>(ctx: &Ctx<'js>, v: &Value<'js>) -> String {
    if let Some(s) = v.as_string() {
        return s.to_string().unwrap_or_default();
    }
    if v.is_undefined() {
        return "undefined".to_string();
    }
    if v.is_null() {
        return "null".to_string();
    }
    ctx.json_stringify(v.clone())
        .ok()
        .flatten()
        .and_then(|s| s.to_string().ok())
        .unwrap_or_else(|| "undefined".to_string())
}

fn js_rest_to_string<'js>(ctx: &Ctx<'js>, args: &Rest<Value<'js>>) -> String {
    args.0
        .iter()
        .map(|v| js_value_to_string(ctx, v))
        .collect::<Vec<_>>()
        .join(" ")
}

fn percent_decode_url_component(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' => {
                if i + 2 >= bytes.len() {
                    return None;
                }
                let hi = (bytes[i + 1] as char).to_digit(16)?;
                let lo = (bytes[i + 2] as char).to_digit(16)?;
                out.push(((hi << 4) | lo) as u8);
                i += 3;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    Some(String::from_utf8_lossy(&out).into_owned())
}

/// 对应 Java `__lx_native_call__utils_str2md5`：URL 解码 + UTF-8 MD5 小写 hex。
pub fn native_str2md5(input: &str) -> String {
    let Some(decoded) = percent_decode_url_component(input) else {
        return String::new();
    };
    let mut hasher = Md5::new();
    hasher.update(decoded.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn native_str2b64(input: &str) -> String {
    STANDARD.encode(input.as_bytes())
}

pub fn native_b642buf(input: &str) -> String {
    match STANDARD.decode(input.as_bytes()) {
        Ok(bytes) => {
            let signed: Vec<i8> = bytes.iter().map(|b| *b as i8).collect();
            serde_json::to_string(&signed).unwrap_or_default()
        }
        Err(_) => String::new(),
    }
}

impl UserApiJsHost {
    /// 对应原版 `createJSEnv` + `evaluate(script)`：加载预加载脚本、lx_setup、执行音源脚本。
    /// `meta` 需含 id/name/description/version/author/homepage（缺省按原版默认值）。
    pub fn load(meta: &JsonValue, script: &str) -> Result<Self, String> {
        let key = uuid_like();
        Self::load_with_key(meta, script, &key)
    }

    pub fn load_with_key(meta: &JsonValue, script: &str, key: &str) -> Result<Self, String> {
        let outcome = Self::load_detailed(meta, script, key)?;
        if let Some(err) = outcome.script_error {
            // 原版 Java loadScript：若脚本先发出了 init（Java inited=true）则吞掉脚本异常。
            if !outcome.host.init_was_emitted() {
                return Err(err);
            }
            return Ok(outcome.host);
        }
        Ok(outcome.host)
    }

    /// 对应原版 Java `QuickJS.loadScript`：基础设施错误返回 Err；脚本执行异常记录在
    /// `HostLoadOutcome.script_error`，并已按原版调用 `__run_error__`。
    pub fn load_detailed(meta: &JsonValue, script: &str, key: &str) -> Result<HostLoadOutcome, String> {
        let runtime = Runtime::new().map_err(|e| e.to_string())?;
        let ctx = Context::full(&runtime).map_err(|e| e.to_string())?;
        let state = Rc::new(RefCell::new(EngineState {
            key: key.to_string(),
            ..Default::default()
        }));
        let mut script_error: Option<String> = None;
        {
            let state_for_native = state.clone();
            let key_owned = key.to_string();
            ctx.with(|ctx| -> Result<(), String> {
                install_bridge(&ctx, state_for_native, &key_owned).map_err(|e| e.to_string())?;
                ctx.eval::<(), _>(PRELOAD_SCRIPT)
                    .map_err(|e| format_js_error(&ctx, e))?;
                let setup: Function = ctx
                    .globals()
                    .get("lx_setup")
                    .map_err(|e| e.to_string())?;
                let id = meta.get("id").and_then(JsonValue::as_str).unwrap_or("");
                let name = meta
                    .get("name")
                    .and_then(JsonValue::as_str)
                    .unwrap_or("Unknown");
                let desc = meta
                    .get("description")
                    .and_then(JsonValue::as_str)
                    .unwrap_or("");
                let version = meta
                    .get("version")
                    .and_then(JsonValue::as_str)
                    .unwrap_or("");
                let author = meta
                    .get("author")
                    .and_then(JsonValue::as_str)
                    .unwrap_or("");
                let homepage = meta
                    .get("homepage")
                    .and_then(JsonValue::as_str)
                    .unwrap_or("");
                let mut setup_args = Args::new(ctx.clone(), 8);
                for arg in [key, id, name, desc, version, author, homepage, script] {
                    setup_args.push_arg(arg).map_err(|e| e.to_string())?;
                }
                setup
                    .call_arg::<()>(setup_args)
                    .map_err(|e| format_js_error(&ctx, e))?;
                if let Err(err) = ctx.eval::<(), _>(script) {
                    let msg = format_js_error(&ctx, err);
                    // 与原版一致：脚本加载异常通知预加载脚本标记运行错误（若函数仍存在）。
                    if let Ok(run_error) = ctx.globals().get::<_, Function>("__lx_native__") {
                        let _ = run_error.call::<_, Value>((key, "__run_error__", ()));
                    }
                    script_error = Some(msg);
                } else if let Err(job_err) = ctx.drain_jobs() {
                    let msg = match job_err.into_value(&ctx) {
                        Ok(v) => format_js_value(&ctx, &v),
                        Err(e) => e.to_string(),
                    };
                    if let Ok(run_error) = ctx.globals().get::<_, Function>("__lx_native__") {
                        let _ = run_error.call::<_, Value>((key, "__run_error__", ()));
                    }
                    script_error = Some(msg);
                }
                Ok(())
            })?;
        }
        let host = Self {
            ctx: Some(ctx),
            state,
        };
        Ok(HostLoadOutcome { host, script_error })
    }

    pub fn init_was_emitted(&self) -> bool {
        self.state.borrow().init_accepted
    }

    pub fn is_init_blocked(&self) -> bool {
        self.state.borrow().init_blocked
    }

    /// 生成原版 Java `UUID.randomUUID().toString()` 形态的新会话 key。
    pub fn new_session_key() -> String {
        uuid_like()
    }

    /// 原版 `inited = true`：脚本加载失败后阻断后续 init 动作。
    pub fn mark_init_blocked(&self) {
        self.state.borrow_mut().init_blocked = true;
    }

    pub fn key(&self) -> String {
        self.state.borrow().key.clone()
    }

    pub fn drain_actions(&self) -> Vec<BridgeAction> {
        std::mem::take(&mut self.state.borrow_mut().actions)
    }

    pub fn take_console_logs(&self) -> Vec<String> {
        self.take_console_entries()
            .into_iter()
            .map(|(_, msg)| msg)
            .collect()
    }

    /// 返回 (level, message)，level 为 log/info/warn/error（与原版 Console 回调对应）。
    pub fn take_console_entries(&self) -> Vec<(String, String)> {
        std::mem::take(&mut self.state.borrow_mut().console_logs)
    }

    /// 原生 `__lx_native_call__set_timeout(id, timeout)` 登记、待宿主到点后调用 `fire_timeout`。
    pub fn take_timers(&self) -> Vec<(i64, i64)> {
        std::mem::take(&mut self.state.borrow_mut().timers)
    }

    /// 到点触发脚本内 setTimeout 回调（对应 Java `callJS("__set_timeout__", id)`）。
    pub fn fire_timeout(&self, id: i64) -> Result<(), String> {
        self.call_native_fn("__set_timeout__", json!(id))
    }

    /// 宿主回传事件给 JS `__lx_native__`（如 action="response"）。
    pub fn call_native_fn(&self, action: &str, data: JsonValue) -> Result<(), String> {
        let Some(ctx) = &self.ctx else {
            return Err("context destroyed".to_string());
        };
        let key = self.key();
        let data_arg = match data {
            JsonValue::String(s) => s,
            other => other.to_string(),
        };
        ctx.with(|ctx| -> Result<(), String> {
            let func: Function = ctx
                .globals()
                .get("__lx_native__")
                .map_err(|e| e.to_string())?;
            func.call::<_, Value>((key.as_str(), action, data_arg.as_str()))
                .map_err(|e| format_js_error(&ctx, e))?;
            Ok(())
        })
    }

    /// 在上下文中执行表达式并返回 JSON 值（调试/测试与后续上层调用）。
    pub fn eval_json(&self, code: &str) -> Result<JsonValue, String> {
        let Some(ctx) = &self.ctx else {
            return Err("context destroyed".to_string());
        };
        ctx.with(|ctx| -> Result<JsonValue, String> {
            let value: Value = ctx.eval(code).map_err(|e| format_js_error(&ctx, e))?;
            let text = ctx
                .json_stringify(value)
                .map_err(|e| e.to_string())?
                .map(|s| s.to_string().map_err(|e| e.to_string()))
                .transpose()
                .map_err(|e| e.to_string())?;
            let Some(text) = text else {
                return Ok(JsonValue::Null);
            };
            serde_json::from_str(&text).map_err(|e| e.to_string())
        })
    }

    /// 执行并清空 QuickJS 微任务队列（Promise.then / async 函数续体）。
    pub fn drain_jobs(&self) -> Result<(), String> {
        let Some(ctx) = &self.ctx else {
            return Ok(());
        };
        ctx.with(|ctx| {
            ctx.drain_jobs().map_err(|err| match err.into_value(&ctx) {
                Ok(v) => {
                    if let Some(obj) = v.as_object() {
                        if let Some(ex) = rquickjs::Exception::from_object(obj.clone()) {
                            let msg = ex.message().unwrap_or_default();
                            let stack = ex.stack().unwrap_or_default();
                            if stack.is_empty() {
                                return msg;
                            }
                            return format!("{msg}\n{stack}");
                        }
                    }
                    ctx.json_stringify(v)
                        .ok()
                        .flatten()
                        .and_then(|s| s.to_string().ok())
                        .unwrap_or_else(|| "JS microtask error".to_string())
                }
                Err(e) => e.to_string(),
            })
        })
    }

    /// 对应原版 QuickJS.destroy()：释放上下文。
    pub fn destroy(&mut self) {
        self.ctx = None;
    }
}

fn install_bridge<'js>(
    ctx: &Ctx<'js>,
    state: Rc<RefCell<EngineState>>,
    key: &str,
) -> rquickjs::Result<()> {
    // __lx_native_call__(key, action, data)
    let state_native = state.clone();
    let key_expected = key.to_string();
    let native_call = Function::new(
        ctx.clone(),
        move |ctx: Ctx<'js>, args: Rest<Value<'js>>| -> rquickjs::Result<()> {
            let vals: Vec<String> = args
                .0
                .iter()
                .map(|v| js_value_to_string(&ctx, v))
                .collect();
            if vals.len() >= 3 && vals[0] == key_expected {
                let mut st = state_native.borrow_mut();
                if vals[1] == "init" {
                    if st.init_accepted || st.init_blocked {
                        return Ok(());
                    }
                    st.init_accepted = true;
                }
                st.actions.push(BridgeAction {
                    action: vals[1].clone(),
                    data: vals[2].clone(),
                });
            }
            Ok(())
        },
    )?;
    ctx.globals().set("__lx_native_call__", native_call)?;

    let str2b64 = Function::new(ctx.clone(), |input: String| -> String {
        native_str2b64(&input)
    })?;
    ctx.globals()
        .set("__lx_native_call__utils_str2b64", str2b64)?;

    let b642buf = Function::new(ctx.clone(), |input: String| -> String {
        native_b642buf(&input)
    })?;
    ctx.globals()
        .set("__lx_native_call__utils_b642buf", b642buf)?;

    let str2md5 = Function::new(ctx.clone(), |input: String| -> String {
        native_str2md5(&input)
    })?;
    ctx.globals()
        .set("__lx_native_call__utils_str2md5", str2md5)?;

    // 原版 crypto/AES.java 与 crypto/RSA.java 的等价实现。
    let aes_encrypt = Function::new(
        ctx.clone(),
        |data: String, key: String, iv: String, mode: String| -> String {
            crate::plugins::user_api_crypto::native_aes_encrypt(&data, &key, &iv, &mode)
        },
    )?;
    ctx.globals()
        .set("__lx_native_call__utils_aes_encrypt", aes_encrypt)?;
    let rsa_encrypt = Function::new(
        ctx.clone(),
        |data: String, key: String, padding: String| -> String {
            crate::plugins::user_api_crypto::native_rsa_encrypt(&data, &key, &padding)
        },
    )?;
    ctx.globals()
        .set("__lx_native_call__utils_rsa_encrypt", rsa_encrypt)?;

    let state_timer = state.clone();
    let set_timeout = Function::new(
        ctx.clone(),
        move |id: f64, timeout: f64| -> rquickjs::Result<()> {
            state_timer
                .borrow_mut()
                .timers
                .push((id as i64, timeout as i64));
            Ok(())
        },
    )?;
    ctx.globals()
        .set("__lx_native_call__set_timeout", set_timeout)?;

    // console 对象：QuickJS 默认无 console，预加载脚本与音源日志依赖它。
    let console = Object::new(ctx.clone())?;
    let state_log = state.clone();
    let make_console_fn = |level: &'static str,
                           state: Rc<RefCell<EngineState>>|
     -> rquickjs::Result<Function<'js>> {
        Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, args: Rest<Value<'js>>| -> rquickjs::Result<()> {
                let msg = js_rest_to_string(&ctx, &args);
                state
                    .borrow_mut()
                    .console_logs
                    .push((level.to_string(), msg));
                Ok(())
            },
        )
    };
    console.set("log", make_console_fn("log", state_log.clone())?)?;
    console.set("info", make_console_fn("info", state_log.clone())?)?;
    console.set("warn", make_console_fn("warn", state_log.clone())?)?;
    console.set("error", make_console_fn("error", state_log)?)?;
    ctx.globals().set("console", console)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn meta() -> JsonValue {
        json!({
            "id": "user_api_test",
            "name": "测试源",
            "description": "desc",
            "version": "1.0.0",
            "author": "tester",
            "homepage": "https://example.com"
        })
    }

    #[test]
    fn loads_preload_and_captures_init_action() {
        let script = r#"
            lx.send('inited', {
                sources: {
                    kw: { type: 'music', actions: ['musicUrl', 'lyric'], qualitys: ['128k', '320k'] }
                }
            })
        "#;
        let host = UserApiJsHost::load_with_key(&meta(), script, "test-key").unwrap();
        let actions = host.drain_actions();
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].action, "init");
        let data = actions[0].data_json().unwrap();
        assert_eq!(data["status"], json!(true));
        assert_eq!(
            data["info"]["sources"]["kw"]["actions"],
            json!(["musicUrl", "lyric"])
        );
        assert_eq!(
            data["info"]["sources"]["kw"]["qualitys"],
            json!(["128k", "320k"])
        );
        // 生命周期内可再次调用，确认上下文保留
        assert_eq!(host.eval_json("lx.currentScriptInfo.name").unwrap(), json!("测试源"));
    }

    #[test]
    fn native_utils_buffer_and_md5() {
        let script = r#"
            globalThis.__result = {
                md5: lx.utils.crypto.md5('abc'),
                b64: lx.utils.buffer.bufToString(lx.utils.buffer.from([97, 98, 99]), 'base64'),
                bytes: Array.from(lx.utils.buffer.from('AH//', 'base64')),
                timeout: setTimeout(() => {}, 1234),
            }
        "#;
        let host = UserApiJsHost::load_with_key(&meta(), script, "k").unwrap();
        assert_eq!(host.take_timers(), vec![(0, 1234)]);
        let result = host.eval_json("globalThis.__result").unwrap();
        assert_eq!(result["md5"], json!("900150983cd24fb0d6963f7d28e17f72"));
        assert_eq!(result["b64"], json!("YWJj"));
        assert_eq!(result["bytes"], json!([0, 127, 255]));
        assert_eq!(result["timeout"], json!(0));
        let logs = host.take_console_logs();
        assert!(logs.iter().any(|l| l.contains("Preload finished.")));
    }

    #[test]
    fn request_and_response_bridge_loop() {
        let script = r#"
            globalThis.__cbResult = null
            lx.request('https://example.com/a', { method: 'get' }, (err, resp, body) => {
                globalThis.__cbResult = { err: err ? err.message : null, resp, body }
            })
            lx.send('inited', { sources: {} })
        "#;
        let host = UserApiJsHost::load_with_key(&meta(), script, "bridge-key").unwrap();
        let actions = host.drain_actions();
        let req = actions.iter().find(|a| a.action == "request").expect("request action");
        let data = req.data_json().unwrap();
        assert_eq!(data["url"], json!("https://example.com/a"));
        let request_key = data["requestKey"].as_str().unwrap().to_string();
        // 原生响应回传（data 必须是 JSON 字符串，符合预加载脚本约定）
        let response = json!({
            "requestKey": request_key,
            "error": null,
            "response": {"statusCode": 200, "statusMessage": "OK", "headers": {}, "body": {"ok": 1}}
        });
        host.call_native_fn("response", JsonValue::String(response.to_string()))
            .unwrap();
        let result = host.eval_json("globalThis.__cbResult").unwrap();
        assert_eq!(result["err"], JsonValue::Null);
        assert_eq!(result["resp"]["statusCode"], json!(200));
        assert_eq!(result["body"], json!({"ok": 1}));
    }

    #[test]
    fn bad_script_returns_error() {
        let err = UserApiJsHost::load_with_key(&meta(), "throw new Error('boom')", "k")
            .err()
            .expect("script error");
        assert!(err.contains("boom"));
        let err = UserApiJsHost::load_with_key(&meta(), "const x = ;", "k")
            .err()
            .expect("syntax error");
        assert!(!err.is_empty());
    }
}