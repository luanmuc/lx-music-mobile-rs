//! 启动诊断：Android logcat 日志桥、启动阶段追踪文件与 panic 记录。
//!
//! 定位原则：只在启动关键节点写轻量文本，不参与业务状态机，也不改变任何原版行为。
//! Android 上 Rust `log` 输出会转发到 logcat（tag `lx-music-rs`），启动节点同时追加到
//! `files/logs/startup.log`，panic 记录写到 `files/logs/rust-panic.log`，方便无 adb 环境取证。

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static LOG_DIR: OnceLock<PathBuf> = OnceLock::new();
static PANIC_HOOK_SET: OnceLock<()> = OnceLock::new();

#[cfg(target_os = "android")]
mod android_log {
    use std::ffi::CString;
    use std::os::raw::{c_char, c_int};

    extern "C" {
        fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    }

    const TAG: &[u8] = b"lx-music-rs\0";

    struct AndroidLogger;

    impl log::Log for AndroidLogger {
        fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
            metadata.level() <= log::Level::Debug
        }

        fn log(&self, record: &log::Record<'_>) {
            if !self.enabled(record.metadata()) {
                return;
            }
            let prio: c_int = match record.level() {
                log::Level::Error => 6, // ANDROID_LOG_ERROR
                log::Level::Warn => 5,  // ANDROID_LOG_WARN
                log::Level::Info => 4,  // ANDROID_LOG_INFO
                log::Level::Debug => 3, // ANDROID_LOG_DEBUG
                log::Level::Trace => 2, // ANDROID_LOG_VERBOSE
            };
            let message = record.args().to_string().replace('\0', " ");
            if let Ok(message) = CString::new(message) {
                let tag = TAG.as_ptr() as *const c_char;
                unsafe {
                    __android_log_write(prio, tag, message.as_ptr());
                }
            }
        }

        fn flush(&self) {}
    }

    static LOGGER: AndroidLogger = AndroidLogger;

    pub fn init() {
        if log::set_logger(&LOGGER).is_ok() {
            log::set_max_level(log::LevelFilter::Debug);
        }
    }
}

/// Android 上尽早安装 logcat 日志转发，让 `log::info!` / JNI 告警进入 logcat。
pub fn init_android_logging() {
    #[cfg(target_os = "android")]
    android_log::init();
}

fn append_line(file_name: &str, line: &str) {
    let Some(dir) = LOG_DIR.get() else {
        return;
    };
    let path = dir.join(file_name);
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = file.write_all(line.as_bytes());
        if !line.ends_with('\n') {
            let _ = file.write_all(b"\n");
        }
    }
}

/// 设置诊断目录（`files/logs`）并安装 panic hook；每个进程只生效一次。
pub fn init(files_dir: Option<&Path>) {
    install_panic_hook();
    let Some(files_dir) = files_dir else {
        return;
    };
    let dir = files_dir.join("logs");
    let _ = std::fs::create_dir_all(&dir);
    if LOG_DIR.set(dir).is_ok() {
        // 启动日志只保留本次进程，避免多次启动后无限增长。
        let startup = LOG_DIR.get().map(|d| d.join("startup.log"));
        if let Some(path) = startup {
            let _ = std::fs::write(path, b"");
        }
    }
    trace("bootstrap", "startup diagnostics ready");
}

/// 记录启动阶段节点；同时写入 logcat（经 `log::info!`）和 `startup.log`。
pub fn trace(step: &str, detail: &str) {
    log::info!(target: "lx_startup", "{step}: {detail}");
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    append_line("startup.log", &format!("{millis} [{step}] {detail}\n"));
}

/// 记录 panic（`panic = "abort"` 下 hook 仍会在 abort 前执行）。
pub fn install_panic_hook() {
    if PANIC_HOOK_SET.set(()).is_err() {
        return;
    }
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = format!("RUST PANIC: {info}\n");
        log::error!(target: "lx_startup", "{}", message.trim_end());
        append_line("rust-panic.log", &message);
        default_hook(info);
    }));
}

/// 写一条非 panic 的致命错误（例如 Slint 初始化失败），便于无 logcat 场景取证。
pub fn record_fatal(context: &str, detail: &str) {
    let message = format!("FATAL [{context}] {detail}\n");
    log::error!(target: "lx_startup", "{}", message.trim_end());
    append_line("rust-panic.log", &message);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trace_writes_startup_log() {
        let dir = std::env::temp_dir().join(format!(
            "lx-startup-diag-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        // LOG_DIR 是进程级 OnceLock；仅验证目录写入 helper 不 panic。
        init(Some(&dir));
        trace("test", "hello");
        // 其他测试可能已初始化 LOG_DIR；无论命中哪次初始化，这里只要求不产生副作用失败。
        let _ = std::fs::remove_dir_all(&dir);
    }
}
