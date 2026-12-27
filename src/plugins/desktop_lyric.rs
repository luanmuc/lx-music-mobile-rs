//! 桌面歌词 Android 悬浮窗薄层（WindowManager TextView）。
//! Rust 歌词控制层负责当前行/显示隐藏策略，Java 仅负责原生悬浮窗原语；
//! 样式方法按原版 `utils/nativeModules/lyricDesktop.ts` 的换算规则调用：
//! opacity / 100、fontSize / 10、textPosition 小写值、颜色字符串。

#[cfg(target_os = "android")]
mod imp {
    use std::sync::OnceLock;

    use jni::objects::{GlobalRef, JClass, JObject, JValue};
    use jni::JavaVM;

    static VM: OnceLock<JavaVM> = OnceLock::new();
    static CLASS: OnceLock<GlobalRef> = OnceLock::new();

    fn with_env<T>(f: impl FnOnce(&mut jni::JNIEnv) -> jni::errors::Result<T>) -> Option<T> {
        let vm = VM.get()?;
        let mut guard = vm.attach_current_thread().ok()?;
        match f(&mut guard) {
            Ok(value) => Some(value),
            Err(err) => {
                log::warn!("desktop_lyric JNI call failed: {err:?}");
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

    fn call_text(field: &str, text: &str) -> bool {
        with_class(|env, class| {
            let text = env.new_string(text)?;
            env.call_static_method(
                class,
                field,
                "(Ljava/lang/String;)V",
                &[JValue::Object(&text)],
            )?;
            Ok(())
        })
        .is_some()
    }

    pub fn init_from_app(app: &slint::android::AndroidApp) -> bool {
        let Ok(vm) = (unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) }) else {
            return false;
        };
        let _ = VM.set(vm);
        let activity_raw = app.activity_as_ptr() as jni::sys::jobject;
        with_env(|env| {
            let activity = unsafe { JObject::from_raw(activity_raw) };
            let context = env
                .call_method(&activity, "getApplicationContext", "()Landroid/content/Context;", &[])?
                .l()?;
            let activity_class = env
                .call_method(&activity, "getClass", "()Ljava/lang/Class;", &[])?
                .l()?;
            let loader = env
                .call_method(&activity_class, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?
                .l()?;
            let name = env.new_string("cn.toside.music.mobile.player.DesktopLyricBridge")?;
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
                "(Landroid/content/Context;)V",
                &[JValue::Object(&context)],
            )?;
            Ok(())
        })
        .is_some()
    }

    pub fn show() -> bool {
        with_class(|env, class| {
            env.call_static_method(class, "show", "()V", &[])?;
            Ok(())
        })
        .is_some()
    }

    pub fn hide() -> bool {
        with_class(|env, class| {
            env.call_static_method(class, "hide", "()V", &[])?;
            Ok(())
        })
        .is_some()
    }

    pub fn update(text: &str) -> bool {
        call_text("update", text)
    }

    pub fn request_permission() -> bool {
        with_class(|env, class| {
            env.call_static_method(class, "requestOverlayPermission", "()V", &[])?;
            Ok(())
        })
        .is_some()
    }

    /// 对应原版 `setTextSize(getTextSize(num))`，`num / 10`。
    pub fn set_text_size(size: f64) -> bool {
        with_class(|env, class| {
            env.call_static_method(class, "setTextSize", "(F)V", &[JValue::Float((size / 10.0) as f32)])?;
            Ok(())
        })
        .is_some()
    }

    /// 对应原版 `setAlpha(getAlpha(num))`，`num / 100`。
    pub fn set_alpha(alpha: f64) -> bool {
        with_class(|env, class| {
            env.call_static_method(class, "setAlpha", "(F)V", &[JValue::Float((alpha / 100.0) as f32)])?;
            Ok(())
        })
        .is_some()
    }

    pub fn set_width(width: i32) -> bool {
        with_class(|env, class| {
            env.call_static_method(class, "setWidth", "(I)V", &[JValue::Int(width)])?;
            Ok(())
        })
        .is_some()
    }

    pub fn set_max_line_num(count: i32) -> bool {
        with_class(|env, class| {
            env.call_static_method(class, "setMaxLineNum", "(I)V", &[JValue::Int(count)])?;
            Ok(())
        })
        .is_some()
    }

    pub fn set_text_position(x: &str, y: &str) -> bool {
        with_class(|env, class| {
            let x = env.new_string(x)?;
            let y = env.new_string(y)?;
            env.call_static_method(
                class,
                "setTextPosition",
                "(Ljava/lang/String;Ljava/lang/String;)V",
                &[JValue::Object(&x), JValue::Object(&y)],
            )?;
            Ok(())
        })
        .is_some()
    }

    pub fn set_color(unplay: &str, played: &str, shadow: &str) -> bool {
        with_class(|env, class| {
            let unplay = env.new_string(unplay)?;
            let played = env.new_string(played)?;
            let shadow = env.new_string(shadow)?;
            env.call_static_method(
                class,
                "setColor",
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
                &[JValue::Object(&unplay), JValue::Object(&played), JValue::Object(&shadow)],
            )?;
            Ok(())
        })
        .is_some()
    }

    pub fn set_lock(lock: bool) -> bool {
        with_class(|env, class| {
            env.call_static_method(class, "setLock", "(Z)V", &[JValue::Bool(lock as u8)])?;
            Ok(())
        })
        .is_some()
    }

    pub fn set_single_line(single: bool) -> bool {
        with_class(|env, class| {
            env.call_static_method(class, "setSingleLine", "(Z)V", &[JValue::Bool(single as u8)])?;
            Ok(())
        })
        .is_some()
    }

    pub fn set_show_toggle_anima(show: bool) -> bool {
        with_class(|env, class| {
            env.call_static_method(class, "setShowToggleAnima", "(Z)V", &[JValue::Bool(show as u8)])?;
            Ok(())
        })
        .is_some()
    }
}

#[cfg(not(target_os = "android"))]
mod imp {
    pub fn show() -> bool { false }
    pub fn hide() -> bool { false }
    pub fn update(_: &str) -> bool { false }
    pub fn request_permission() -> bool { false }
    pub fn set_text_size(_: f64) -> bool { false }
    pub fn set_alpha(_: f64) -> bool { false }
    pub fn set_width(_: i32) -> bool { false }
    pub fn set_max_line_num(_: i32) -> bool { false }
    pub fn set_text_position(_: &str, _: &str) -> bool { false }
    pub fn set_color(_: &str, _: &str, _: &str) -> bool { false }
    pub fn set_lock(_: bool) -> bool { false }
    pub fn set_single_line(_: bool) -> bool { false }
    pub fn set_show_toggle_anima(_: bool) -> bool { false }
}

#[cfg(target_os = "android")]
pub use imp::init_from_app;
pub use imp::{
    hide, request_permission, set_alpha, set_color, set_lock, set_max_line_num,
    set_show_toggle_anima, set_single_line, set_text_position, set_text_size, set_width, show,
    update,
};
