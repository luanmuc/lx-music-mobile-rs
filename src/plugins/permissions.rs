//! Android 运行时权限 JNI 封装：启动请求通知权限，按需跳悬浮窗/应用详情授权页。

fn local_dir_size_bytes(path: &std::path::Path) -> u64 {
    let mut total = 0u64;
    if let Ok(entries) = std::fs::read_dir(path) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                total = total.saturating_add(local_dir_size_bytes(&p));
            } else if let Ok(meta) = entry.metadata() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

fn clear_dir_children(path: &std::path::Path) {
    if let Ok(entries) = std::fs::read_dir(path) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                let _ = std::fs::remove_dir_all(p);
            } else {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

#[cfg(target_os = "android")]
mod imp {
    use std::sync::OnceLock;

    use jni::objects::{GlobalRef, JClass, JObject, JString, JValue};
    use jni::JavaVM;

    static VM: OnceLock<JavaVM> = OnceLock::new();
    static CLASS: OnceLock<GlobalRef> = OnceLock::new();

    fn with_env<T>(f: impl FnOnce(&mut jni::JNIEnv) -> jni::errors::Result<T>) -> Option<T> {
        let vm = VM.get()?;
        let mut guard = vm.attach_current_thread().ok()?;
        match f(&mut guard) {
            Ok(value) => Some(value),
            Err(err) => {
                log::warn!("permissions JNI call failed: {err:?}");
                None
            }
        }
    }

    fn with_class<T>(f: impl FnOnce(&mut jni::JNIEnv, &JClass) -> jni::errors::Result<T>) -> Option<T> {
        let global = CLASS.get()?;
        with_env(|env| {
            let class = unsafe { JClass::from_raw(global.as_obj().as_raw()) };
            f(env, &class)
        })
    }

    /// 调用返回 `Ljava/lang/String;` 的静态方法；null/空串返回 None。
    fn call_optional_string(
        env: &mut jni::JNIEnv,
        class: &JClass,
        method: &str,
    ) -> jni::errors::Result<Option<String>> {
        let value = env.call_static_method(class, method, "()Ljava/lang/String;", &[])?;
        let obj = value.l()?;
        if obj.is_null() {
            return Ok(None);
        }
        let text: String = env.get_string(&JString::from(obj))?.into();
        Ok(if text.is_empty() { None } else { Some(text) })
    }

    pub fn init_from_app(app: &slint::android::AndroidApp) -> bool {
        let Ok(vm) = (unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) }) else {
            return false;
        };
        let _ = VM.set(vm);
        let activity_raw = app.activity_as_ptr() as jni::sys::jobject;
        with_env(|env| {
            let activity = unsafe { JObject::from_raw(activity_raw) };
            let activity_class = env
                .call_method(&activity, "getClass", "()Ljava/lang/Class;", &[])?
                .l()?;
            let loader = env
                .call_method(&activity_class, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?
                .l()?;
            let name = env.new_string("cn.toside.music.mobile.player.PermissionBridge")?;
            let class_obj = env
                .call_method(
                    &loader,
                    "loadClass",
                    "(Ljava/lang/String;)Ljava/lang/Class;",
                    &[JValue::Object(&name)],
                )?
                .l()?;
            let global = env.new_global_ref(&class_obj)?;
            let _ = CLASS.set(global);
            let class = JClass::from(class_obj);
            env.call_static_method(
                &class,
                "init",
                "(Landroid/app/Activity;)V",
                &[JValue::Object(&activity)],
            )?;
            Ok(())
        })
        .is_some()
    }

    pub fn open_overlay_settings() -> bool {
        with_class(|env, class| {
            env.call_static_method(class, "openOverlaySettings", "()V", &[])?;
            Ok(())
        })
        .is_some()
    }

    /// 对应原版 `UtilsModule.isNotificationsEnabled`：通知总开关开启且无 IMPORTANCE_NONE 通道。
    pub fn is_notifications_enabled() -> bool {
        with_class(|env, class| {
            let value = env.call_static_method(class, "isNotificationsEnabled", "()Z", &[])?;
            Ok(value.z().unwrap_or(false))
        })
        .unwrap_or(false)
    }

    /// 对应原版 `UtilsModule.openNotificationPermissionActivity`：打开应用通知设置页。
    pub fn open_notification_permission_activity() -> bool {
        with_class(|env, class| {
            let value = env.call_static_method(class, "openNotificationPermissionActivity", "()Z", &[])?;
            Ok(value.z().unwrap_or(false))
        })
        .unwrap_or(false)
    }

    /// 对应原版 `UtilsModule.isIgnoringBatteryOptimization`（Android 6.0 以下恒 true）。
    pub fn is_ignoring_battery_optimization() -> bool {
        with_class(|env, class| {
            let value = env.call_static_method(class, "isIgnoringBatteryOptimization", "()Z", &[])?;
            Ok(value.z().unwrap_or(false))
        })
        .unwrap_or(false)
    }

    /// 对应原版 `UtilsModule.requestIgnoreBatteryOptimization`：已忽略或成功拉起系统页返回 true。
    pub fn request_ignore_battery_optimization() -> bool {
        with_class(|env, class| {
            let value = env.call_static_method(class, "requestIgnoreBatteryOptimization", "()Z", &[])?;
            Ok(value.z().unwrap_or(false))
        })
        .unwrap_or(false)
    }

    pub fn open_app_details_settings() -> bool {
        with_class(|env, class| {
            env.call_static_method(class, "openAppDetailsSettings", "()V", &[])?;
            Ok(())
        })
        .is_some()
    }

    pub fn is_night_mode() -> bool {
        with_class(|env, class| {
            let value = env.call_static_method(class, "isNightMode", "()Z", &[])?;
            Ok(value.z().unwrap_or(false))
        })
        .unwrap_or(false)
    }

    pub fn open_url(url: &str) -> bool {
        with_class(|env, class| {
            let url = env.new_string(url)?;
            env.call_static_method(class, "openUrl", "(Ljava/lang/String;)V", &[JValue::Object(&url)])?;
            Ok(())
        })
        .is_some()
    }

    pub fn has_overlay_permission() -> bool {
        with_class(|env, class| {
            let value = env.call_static_method(class, "hasOverlayPermission", "()Z", &[])?;
            Ok(value.z().unwrap_or(false))
        })
        .unwrap_or(false)
    }

    pub fn copy_text(text: &str) -> bool {
        with_class(|env, class| {
            let text = env.new_string(text)?;
            let value = env.call_static_method(
                class,
                "copyToClipboard",
                "(Ljava/lang/String;)Z",
                &[JValue::Object(&text)],
            )?;
            Ok(value.z().unwrap_or(false))
        })
        .unwrap_or(false)
    }




    pub fn start_qr_scan() -> bool {
        with_class(|env, class| {
            let value = env.call_static_method(class, "startQrScan", "()Z", &[])?;
            Ok(value.z().unwrap_or(false))
        })
        .unwrap_or(false)
    }

    pub fn poll_qr_scan() -> Option<Result<String, String>> {
        with_class(|env, class| {
            let Some(text) = call_optional_string(env, class, "pollQrScanResult")? else {
                return Ok(None);
            };
            let out = if let Some(content) = text.strip_prefix("OK:") {
                let _ = env.call_static_method(class, "resetQrScanResult", "()V", &[]);
                Some(Ok(content.to_string()))
            } else if text.trim() == "CANCEL" {
                let _ = env.call_static_method(class, "resetQrScanResult", "()V", &[]);
                Some(Err("CANCEL".to_string()))
            } else if text.trim() == "ERROR" {
                let _ = env.call_static_method(class, "resetQrScanResult", "()V", &[]);
                Some(Err("ERROR".to_string()))
            } else if text.trim() == "PERMISSION_DENIED" {
                let _ = env.call_static_method(class, "resetQrScanResult", "()V", &[]);
                Some(Err("PERMISSION_DENIED".to_string()))
            } else {
                None
            };
            Ok(out)
        })
        .flatten()
    }

    pub fn start_document_picker(exts: &str) -> bool {
        with_class(|env, class| {
            let exts = env.new_string(exts)?;
            let value = env.call_static_method(
                class,
                "startDocumentPicker",
                "(Ljava/lang/String;)Z",
                &[JValue::Object(&exts)],
            )?;
            Ok(value.z().unwrap_or(false))
        })
        .unwrap_or(false)
    }

    pub fn poll_document_picker() -> Option<Result<String, String>> {
        with_class(|env, class| {
            let Some(text) = call_optional_string(env, class, "pollDocumentPickerResult")? else {
                return Ok(None);
            };
            let out = if let Some(content) = text.strip_prefix("OK:") {
                Some(Ok(content.to_string()))
            } else if text.trim() == "CANCEL" {
                Some(Err("CANCEL".to_string()))
            } else if let Some(err) = text.trim().strip_prefix("ERROR:") {
                Some(Err(err.to_string()))
            } else {
                None
            };
            Ok(out)
        })
        .flatten()
    }

    pub fn poll_legacy_storage_permission() -> i32 {
        with_class(|env, class| {
            let value = env.call_static_method(
                class,
                "pollLegacyStoragePermission",
                "()I",
                &[],
            )?;
            Ok(value.i().unwrap_or(0))
        })
        .unwrap_or(0)
    }

    pub fn exit_app() {
        let _ = with_class(|env, class| {
            env.call_static_method(class, "exitApp", "()V", &[])?;
            Ok(())
        });
    }

    pub fn move_task_to_back() -> bool {
        with_class(|env, class| {
            let value = env.call_static_method(class, "moveTaskToBack", "()Z", &[])?;
            Ok(value.z().unwrap_or(false))
        })
        .unwrap_or(false)
    }

    pub fn resolve_content_uri(link: &str) -> Option<String> {
        with_class(|env, class| {
            let link = env.new_string(link)?;
            let value = env.call_static_method(
                class,
                "resolveContentUri",
                "(Ljava/lang/String;)Ljava/lang/String;",
                &[JValue::Object(&link)],
            )?;
            let obj = value.l()?;
            if obj.is_null() {
                return Ok(None);
            }
            let text: String = env.get_string(&JString::from(obj))?.into();
            Ok(if text.is_empty() { None } else { Some(text) })
        })
        .flatten()
    }

    pub fn consume_pending_deeplink() -> Option<String> {
        with_class(|env, class| {
            call_optional_string(env, class, "consumePendingDeeplink")
        })
        .flatten()
    }

    pub fn consume_back_pressed() -> bool {
        with_class(|env, class| {
            let value = env.call_static_method(class, "consumeBackPressed", "()Z", &[])?;
            Ok(value.z().unwrap_or(false))
        })
        .unwrap_or(false)
    }

    pub fn is_keyboard_visible() -> bool {
        with_class(|env, class| {
            let value = env.call_static_method(class, "isKeyboardVisible", "()Z", &[])?;
            Ok(value.z().unwrap_or(false))
        })
        .unwrap_or(false)
    }

    pub fn set_keep_screen_on(on: bool) {
        let _ = with_class(|env, class| {
            env.call_static_method(
                class,
                "setKeepScreenOn",
                "(Z)V",
                &[JValue::Bool(if on { 1 } else { 0 })],
            )?;
            Ok(())
        });
    }

    pub fn public_download_dir() -> Option<String> {
        with_class(|env, class| {
            call_optional_string(env, class, "getPublicDownloadDir")
        })
        .flatten()
    }

    pub fn supported_abis() -> Vec<String> {
        with_class(|env, class| {
            let Some(text) = call_optional_string(env, class, "getSupportedAbis")? else {
                return Ok(Vec::new());
            };
            Ok(text
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect())
        })
        .unwrap_or_default()
    }

    pub fn can_request_package_installs() -> bool {
        with_class(|env, class| {
            let value = env.call_static_method(class, "canRequestPackageInstalls", "()Z", &[])?;
            Ok(value.z().unwrap_or(true))
        })
        .unwrap_or(true)
    }

    pub fn open_unknown_app_sources_settings() -> bool {
        with_class(|env, class| {
            env.call_static_method(class, "openUnknownAppSourcesSettings", "()V", &[])?;
            Ok(())
        })
        .is_some()
    }

    pub fn install_apk(path: &str) -> bool {
        with_class(|env, class| {
            let path = env.new_string(path)?;
            let value = env.call_static_method(
                class,
                "installApk",
                "(Ljava/lang/String;)Z",
                &[JValue::Object(&path)],
            )?;
            Ok(value.z().unwrap_or(false))
        })
        .unwrap_or(false)
    }

    pub fn consume_activity_resumed() -> bool {
        with_class(|env, class| {
            let value = env.call_static_method(class, "consumeActivityResumed", "()Z", &[])?;
            Ok(value.z().unwrap_or(false))
        })
        .unwrap_or(false)
    }

    /// 返回 Android DisplayMetrics（物理宽、高、density、statusBarPx），供 B27 pixelRatio 缩放使用。
    pub fn ui_metrics() -> Option<(f64, f64, f64, f64)> {
        let raw = with_class(|env, class| call_optional_string(env, class, "getUiMetrics")).flatten()?;
        let parts: Vec<f64> = raw.split(',').filter_map(|p| p.trim().parse::<f64>().ok()).collect();
        if parts.len() < 4 { return None; }
        Some((parts[0], parts[1], parts[2], parts[3]))
    }

    pub fn open_file(path: &str) -> bool {
        with_class(|env, class| {
            let path = env.new_string(path)?;
            let value = env.call_static_method(
                class,
                "openFile",
                "(Ljava/lang/String;)Z",
                &[JValue::Object(&path)],
            )?;
            Ok(value.z().unwrap_or(false))
        })
        .unwrap_or(false)
    }

    pub fn share_file(path: &str, title: &str, name: &str) -> bool {
        with_class(|env, class| {
            let path = env.new_string(path)?;
            let title = env.new_string(title)?;
            let name = env.new_string(name)?;
            let value = env.call_static_method(
                class,
                "shareFile",
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Z",
                &[JValue::Object(&path), JValue::Object(&title), JValue::Object(&name)],
            )?;
            Ok(value.z().unwrap_or(false))
        })
        .unwrap_or(false)
    }

    pub fn is_wifi_connected() -> bool {
        with_class(|env, class| {
            let value = env.call_static_method(class, "isWifiConnected", "()Z", &[])?;
            Ok(value.z().unwrap_or(false))
        })
        .unwrap_or(false)
    }

    pub fn notify_download_complete(name: &str) -> bool {
        with_class(|env, class| {
            let name = env.new_string(name)?;
            env.call_static_method(
                class,
                "notifyDownloadComplete",
                "(Ljava/lang/String;)V",
                &[JValue::Object(&name)],
            )?;
            Ok(())
        })
        .is_some()
    }

    pub fn check_storage_permissions() -> bool {
        with_class(|env, class| {
            let value = env.call_static_method(class, "checkStoragePermissions", "()Z", &[])?;
            Ok(value.z().unwrap_or(false))
        })
        .unwrap_or(false)
    }

    pub fn android_id() -> Option<String> {
        with_class(|env, class| {
            let text = call_optional_string(env, class, "getAndroidId")?;
            Ok(text.filter(|value| !value.trim().is_empty()))
        })
        .flatten()
    }

    pub fn app_signature_sha256() -> Option<String> {
        with_class(|env, class| {
            let text = call_optional_string(env, class, "getAppSignatureSha256")?;
            Ok(text.filter(|value| !value.trim().is_empty()))
        })
        .flatten()
    }

    pub fn sdk_int() -> i32 {
        with_class(|env, class| {
            let value = env.call_static_method(class, "getSdkInt", "()I", &[])?;
            Ok(value.i().unwrap_or(0))
        })
        .unwrap_or(0)
    }

    pub fn open_all_files_permission_settings() -> bool {
        with_class(|env, class| {
            env.call_static_method(class, "openAllFilesPermissionSettings", "()V", &[])?;
            Ok(())
        })
        .is_some()
    }

    pub fn request_legacy_storage_permission() -> bool {
        with_class(|env, class| {
            let value = env.call_static_method(class, "requestLegacyStoragePermission", "()Z", &[])?;
            Ok(value.z().unwrap_or(false))
        })
        .unwrap_or(false)
    }

    pub fn external_storage_roots() -> Vec<String> {
        with_class(|env, class| {
            let value = env.call_static_method(class, "getExternalStorageRoots", "()Ljava/lang/String;", &[])?;
            let obj = value.l()?;
            let jstr = JString::from(obj);
            let text: String = env.get_string(&jstr)?.into();
            Ok(text.lines().filter(|line| !line.is_empty()).map(str::to_string).collect())
        })
        .unwrap_or_default()
    }

    pub fn app_cache_size(app_dir: &std::path::Path) -> f64 {
        let native = with_class(|env, class| {
            let value = env.call_static_method(class, "getAppCacheSize", "()J", &[])?;
            Ok(value.j().unwrap_or(0))
        });
        match native {
            Some(size) if size >= 0 => size as f64,
            _ => super::local_dir_size_bytes(&app_dir.join("cache")) as f64,
        }
    }

    pub fn clear_app_cache(app_dir: &std::path::Path) -> bool {
        let ok = with_class(|env, class| {
            env.call_static_method(class, "clearAppCache", "()V", &[])?;
            Ok(())
        })
        .is_some();
        super::clear_dir_children(&app_dir.join("cache"));
        ok
    }

    pub fn share_text(dialog_title: &str, subject: &str, text: &str) -> bool {
        with_class(|env, class| {
            let dialog_title = env.new_string(dialog_title)?;
            let subject = env.new_string(subject)?;
            let text = env.new_string(text)?;
            let value = env.call_static_method(
                class,
                "shareText",
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Z",
                &[
                    JValue::Object(&dialog_title),
                    JValue::Object(&subject),
                    JValue::Object(&text),
                ],
            )?;
            Ok(value.z().unwrap_or(false))
        })
        .unwrap_or(false)
    }
}

#[cfg(not(target_os = "android"))]
mod imp {
    pub fn open_overlay_settings() -> bool { false }
    pub fn open_app_details_settings() -> bool { false }
    pub fn has_overlay_permission() -> bool { false }
    // 桌面开发/单测环境无 Android 系统权限概念，视为已开启以避免弹出 Android 专属提醒。
    pub fn is_notifications_enabled() -> bool { true }
    pub fn open_notification_permission_activity() -> bool { false }
    pub fn is_ignoring_battery_optimization() -> bool { true }
    pub fn request_ignore_battery_optimization() -> bool { false }
    pub fn is_night_mode() -> bool { false }
    pub fn open_url(_: &str) -> bool { false }
    #[allow(dead_code)]
    pub fn android_id() -> Option<String> { None }
    #[allow(dead_code)]
    pub fn app_signature_sha256() -> Option<String> { None }
    pub fn start_qr_scan() -> bool { false }
    pub fn poll_qr_scan() -> Option<Result<String, String>> { None }
    pub fn exit_app() {}
    pub fn move_task_to_back() -> bool { false }
    pub fn resolve_content_uri(link: &str) -> Option<String> {
        if let Some(path) = link.strip_prefix("file://") {
            let decoded = crate::core::init::deeplink::percent_decode_public(path);
            if std::path::Path::new(&decoded).exists() {
                return Some(decoded);
            }
        }
        None
    }
    pub fn consume_pending_deeplink() -> Option<String> { None }
    pub fn consume_back_pressed() -> bool { false }
    pub fn is_keyboard_visible() -> bool { false }
    pub fn set_keep_screen_on(_on: bool) {}
    pub fn start_document_picker(_exts: &str) -> bool { false }
    pub fn poll_document_picker() -> Option<Result<String, String>> { None }
    pub fn poll_legacy_storage_permission() -> i32 { 0 }
    pub fn copy_text(_: &str) -> bool { false }
    pub fn share_text(_: &str, _: &str, _: &str) -> bool { false }
    pub fn check_storage_permissions() -> bool { true }
    pub fn is_wifi_connected() -> bool { true }
    pub fn notify_download_complete(_: &str) -> bool { false }
    pub fn open_file(path: &str) -> bool {
        #[cfg(target_os = "linux")]
        { return std::process::Command::new("xdg-open").arg(path).spawn().is_ok(); }
        #[cfg(target_os = "macos")]
        { return std::process::Command::new("open").arg(path).spawn().is_ok(); }
        #[allow(unreachable_code)]
        { let _ = path; false }
    }
    pub fn share_file(path: &str, _title: &str, _name: &str) -> bool {
        std::process::Command::new("sh")
            .arg("-c")
            .arg(r#"command -v xclip >/dev/null 2>&1 && printf %s "$1" | xclip -selection clipboard"#)
            .arg("sh")
            .arg(path)
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
    pub fn sdk_int() -> i32 { 0 }
    pub fn open_all_files_permission_settings() -> bool { false }
    pub fn request_legacy_storage_permission() -> bool { false }
    pub fn external_storage_roots() -> Vec<String> { Vec::new() }
    pub fn app_cache_size(app_dir: &std::path::Path) -> f64 {
        super::local_dir_size_bytes(&app_dir.join("cache")) as f64
    }
    pub fn clear_app_cache(app_dir: &std::path::Path) -> bool {
        super::clear_dir_children(&app_dir.join("cache"));
        std::fs::create_dir_all(app_dir.join("cache")).is_ok()
    }
    pub fn public_download_dir() -> Option<String> { None }
    pub fn supported_abis() -> Vec<String> { Vec::new() }
    pub fn can_request_package_installs() -> bool { true }
    pub fn open_unknown_app_sources_settings() -> bool { false }
    pub fn install_apk(_: &str) -> bool { false }
    pub fn consume_activity_resumed() -> bool { false }
    pub fn ui_metrics() -> Option<(f64, f64, f64, f64)> { None }
}

#[cfg(target_os = "android")]
pub use imp::init_from_app;
pub use imp::{
    has_overlay_permission, is_night_mode, open_app_details_settings, open_overlay_settings,
    is_notifications_enabled, open_notification_permission_activity,
    is_ignoring_battery_optimization, request_ignore_battery_optimization,
    open_url, copy_text, share_text,
    check_storage_permissions, is_wifi_connected, notify_download_complete,
    open_file, share_file, exit_app, move_task_to_back, set_keep_screen_on, is_keyboard_visible, resolve_content_uri, consume_pending_deeplink, consume_back_pressed, start_qr_scan, poll_qr_scan,
    start_document_picker, poll_document_picker, poll_legacy_storage_permission,
    sdk_int, open_all_files_permission_settings,
    request_legacy_storage_permission, external_storage_roots,
    public_download_dir, supported_abis, can_request_package_installs,
    open_unknown_app_sources_settings, install_apk, consume_activity_resumed,
    app_cache_size, clear_app_cache, ui_metrics,
};

/// 原版 `getAndroidId()` + `getAppSignatureSha256()` 的平台设备身份提供者。
pub struct PlatformDeviceIdentity;

impl crate::core::license::DeviceIdentityProvider for PlatformDeviceIdentity {
    fn android_id(&self) -> Result<String, String> {
        #[cfg(target_os = "android")]
        { Ok(imp::android_id().unwrap_or_default()) }
        #[cfg(not(target_os = "android"))]
        { Ok(String::new()) }
    }
    fn app_signature_sha256(&self) -> Result<String, String> {
        #[cfg(target_os = "android")]
        { Ok(imp::app_signature_sha256().unwrap_or_default()) }
        #[cfg(not(target_os = "android"))]
        { Ok(String::new()) }
    }
}
