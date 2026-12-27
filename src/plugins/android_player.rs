//! Android Media3 薄层的 JNI 调用封装。所有策略留在 Rust，Java 仅执行 Media3 原语。
//! 通过 Activity 的 ClassLoader 解析 `PlayerBridge` 并缓存全局类引用，避免原生线程
//! 直接 `FindClass` 找不到应用类。

#[cfg(target_os = "android")]
mod imp {
    use std::sync::OnceLock;

    use jni::objects::{GlobalRef, JClass, JObject, JString, JValue};
    use jni::JavaVM;

    static VM: OnceLock<JavaVM> = OnceLock::new();
    static BRIDGE_CLASS: OnceLock<GlobalRef> = OnceLock::new();

    fn with_env<T>(f: impl FnOnce(&mut jni::JNIEnv) -> jni::errors::Result<T>) -> Option<T> {
        let vm = VM.get()?;
        let mut guard = vm.attach_current_thread().ok()?;
        match f(&mut guard) {
            Ok(value) => Some(value),
            Err(err) => {
                log::warn!("android_player JNI call failed: {err:?}");
                None
            }
        }
    }

    fn with_bridge<T>(f: impl FnOnce(&mut jni::JNIEnv, &JClass) -> jni::errors::Result<T>) -> Option<T> {
        let global = BRIDGE_CLASS.get()?;
        with_env(|env| {
            // 全局引用比局部引用活得久；仅借用其句柄构造不拥有所有权的 JClass。
            let class = unsafe { JClass::from_raw(global.as_obj().as_raw()) };
            f(env, &class)
        })
    }

    pub fn init_from_app(app: &slint::android::AndroidApp, cache_size_mb: i64) -> bool {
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
            let name = env.new_string("cn.toside.music.mobile.player.PlayerBridge")?;
            let class_obj = env
                .call_method(
                    &loader,
                    "loadClass",
                    "(Ljava/lang/String;)Ljava/lang/Class;",
                    &[JValue::Object(&name)],
                )?
                .l()?;
            let global = env.new_global_ref(&class_obj)?;
            let _ = BRIDGE_CLASS.set(global);
            let class = JClass::from(class_obj);
            env.call_static_method(
                &class,
                "init",
                "(Landroid/content/Context;J)V",
                &[JValue::Object(&context), JValue::Long(cache_size_mb)],
            )?;
            Ok(())
        })
        .is_some()
    }

    fn call_unit(method: &str, sig: &str, args: &[JValue]) -> bool {
        with_bridge(|env, class| {
            env.call_static_method(class, method, sig, args)?;
            Ok(())
        })
        .is_some()
    }

    pub fn set_queue(queue_json: &str, start_index: i32, position_ms: i64, play_when_ready: bool) -> bool {
        with_bridge(|env, class| {
            let text = env.new_string(queue_json)?;
            env.call_static_method(
                class,
                "setQueue",
                "(Ljava/lang/String;IJZ)V",
                &[
                    JValue::Object(&text),
                    JValue::Int(start_index),
                    JValue::Long(position_ms),
                    JValue::Bool(play_when_ready as u8),
                ],
            )?;
            Ok(())
        })
        .is_some()
    }

    pub fn add_tracks(queue_json: &str) -> bool {
        with_bridge(|env, class| {
            let text = env.new_string(queue_json)?;
            env.call_static_method(class, "addTracks", "(Ljava/lang/String;)V", &[JValue::Object(&text)])?;
            Ok(())
        })
        .is_some()
    }

    pub fn remove_tracks(start_index: i32, count: i32) -> bool {
        call_unit("removeTracks", "(II)V", &[JValue::Int(start_index), JValue::Int(count)])
    }

    pub fn get_queue_json() -> String {
        with_bridge(|env, class| {
            let value = env.call_static_method(class, "getQueue", "()Ljava/lang/String;", &[])?;
            let obj = value.l()?;
            let text: String = env.get_string(&JString::from(obj))?.into();
            Ok(text)
        })
        .unwrap_or_else(|| "[]".to_string())
    }

    pub fn is_cached(url: &str) -> bool {
        with_bridge(|env, class| {
            let text = env.new_string(url)?;
            let value = env.call_static_method(
                class,
                "isCached",
                "(Ljava/lang/String;)Z",
                &[JValue::Object(&text)],
            )?;
            Ok(value.z().unwrap_or(false))
        })
        .unwrap_or(false)
    }

    pub fn play() -> bool { call_unit("play", "()V", &[]) }
    pub fn pause() -> bool { call_unit("pause", "()V", &[]) }
    pub fn stop() -> bool { call_unit("stop", "()V", &[]) }
    pub fn release() -> bool { call_unit("release", "()V", &[]) }
    pub fn seek_to(position_ms: i64) -> bool { call_unit("seekTo", "(J)V", &[JValue::Long(position_ms)]) }
    pub fn skip_to_index(index: i32) -> bool { call_unit("skipToIndex", "(I)V", &[JValue::Int(index)]) }
    pub fn skip_to_next() -> bool { call_unit("skipToNext", "()V", &[]) }
    pub fn skip_to_previous() -> bool { call_unit("skipToPrevious", "()V", &[]) }
    pub fn set_repeat_mode(mode: i32) -> bool { call_unit("setRepeatMode", "(I)V", &[JValue::Int(mode)]) }
    pub fn set_shuffle(enabled: bool) -> bool { call_unit("setShuffleMode", "(Z)V", &[JValue::Bool(enabled as u8)]) }
    pub fn set_volume(volume: f32) -> bool { call_unit("setVolume", "(F)V", &[JValue::Float(volume)]) }
    pub fn set_playback_rate(rate: f32) -> bool { call_unit("setPlaybackRate", "(F)V", &[JValue::Float(rate)]) }
    pub fn set_pitch(pitch: f32) -> bool { call_unit("setPitch", "(F)V", &[JValue::Float(pitch)]) }
    pub fn set_equalizer_enabled(enabled: bool) -> bool { call_unit("setEqualizerEnabled", "(Z)V", &[JValue::Bool(enabled as u8)]) }
    pub fn set_equalizer_bands(levels_csv: &str) -> bool {
        with_bridge(|env, class| {
            let text = env.new_string(levels_csv)?;
            env.call_static_method(class, "setEqualizerBands", "(Ljava/lang/String;)V", &[JValue::Object(&text)])?;
            Ok(())
        })
        .is_some()
    }

    pub fn set_user_volume(volume: f32) -> bool {
        call_unit("setUserVolume", "(F)V", &[JValue::Float(volume)])
    }

    pub fn update_focus_options(handle: bool, auto_resume: bool, duck: bool) -> bool {
        call_unit(
            "updateFocusOptions",
            "(ZZZ)V",
            &[
                JValue::Bool(handle as u8),
                JValue::Bool(auto_resume as u8),
                JValue::Bool(duck as u8),
            ],
        )
    }

    pub fn set_audio_offload(enabled: bool) -> bool {
        call_unit("setAudioOffload", "(Z)V", &[JValue::Bool(enabled as u8)])
    }

    pub fn update_now_playing_titles(title: &str, artist: &str, album: &str) -> bool {
        with_bridge(|env, class| {
            let title = env.new_string(title)?;
            let artist = env.new_string(artist)?;
            let album = env.new_string(album)?;
            env.call_static_method(
                class,
                "updateNowPlayingTitles",
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
                &[
                    JValue::Object(&title),
                    JValue::Object(&artist),
                    JValue::Object(&album),
                ],
            )?;
            Ok(())
        })
        .is_some()
    }

    pub fn update_now_playing_lyric(lyric: &str) -> bool {
        with_bridge(|env, class| {
            let text = env.new_string(lyric)?;
            env.call_static_method(
                class,
                "updateNowPlayingLyric",
                "(Ljava/lang/String;)V",
                &[JValue::Object(&text)],
            )?;
            Ok(())
        })
        .is_some()
    }

    pub fn set_notification_repeat_mode(mode: i32) -> bool {
        call_unit("setNotificationRepeatMode", "(I)V", &[JValue::Int(mode)])
    }

    pub fn set_lyric_button_active(active: bool) -> bool {
        call_unit("setLyricButtonActive", "(Z)V", &[JValue::Bool(active as u8)])
    }

    pub fn consume_pending_actions() -> Vec<crate::core::player::notification_actions::NotificationAction> {
        let json = with_bridge(|env, class| {
            let value = env.call_static_method(class, "consumePendingActions", "()Ljava/lang/String;", &[])?;
            let obj = value.l()?;
            let text: String = env.get_string(&JString::from(obj))?.into();
            Ok(text)
        })
        .unwrap_or_default();
        crate::core::player::notification_actions::parse_pending_actions(&json)
    }

    pub fn is_connected() -> bool {
        with_bridge(|env, class| {
            let value = env.call_static_method(class, "isConnected", "()Z", &[])?;
            Ok(value.z().unwrap_or(false))
        })
        .unwrap_or(false)
    }

    pub fn get_state_json() -> String {
        with_bridge(|env, class| {
            let value = env.call_static_method(class, "getState", "()Ljava/lang/String;", &[])?;
            let obj = value.l()?;
            let text: String = env.get_string(&JString::from(obj))?.into();
            Ok(text)
        })
        .unwrap_or_else(|| "{\"connected\":false,\"isPlaying\":false,\"playWhenReady\":false,\"playbackState\":1,\"position\":0,\"duration\":0,\"bufferedPosition\":0,\"currentIndex\":0,\"mediaItemCount\":0,\"repeatMode\":0,\"shuffleModeEnabled\":false}".to_string())
    }
}

#[cfg(not(target_os = "android"))]
mod imp {
    pub fn set_queue(_: &str, _: i32, _: i64, _: bool) -> bool { false }
    pub fn add_tracks(_: &str) -> bool { false }
    pub fn remove_tracks(_: i32, _: i32) -> bool { false }
    pub fn get_queue_json() -> String { "[]".to_string() }
    pub fn is_cached(_: &str) -> bool { false }
    pub fn play() -> bool { false }
    pub fn pause() -> bool { false }
    pub fn stop() -> bool { false }
    pub fn release() -> bool { false }
    pub fn seek_to(_: i64) -> bool { false }
    pub fn skip_to_index(_: i32) -> bool { false }
    pub fn skip_to_next() -> bool { false }
    pub fn skip_to_previous() -> bool { false }
    pub fn set_repeat_mode(_: i32) -> bool { false }
    pub fn set_shuffle(_: bool) -> bool { false }
    pub fn set_volume(_: f32) -> bool { false }
    pub fn set_playback_rate(_: f32) -> bool { false }
    pub fn set_pitch(_: f32) -> bool { false }
    pub fn set_equalizer_enabled(_: bool) -> bool { false }
    pub fn set_equalizer_bands(_: &str) -> bool { false }
    pub fn set_user_volume(_: f32) -> bool { false }
    pub fn update_focus_options(_: bool, _: bool, _: bool) -> bool { false }
    pub fn set_audio_offload(_: bool) -> bool { false }
    pub fn update_now_playing_titles(_: &str, _: &str, _: &str) -> bool { false }
    pub fn update_now_playing_lyric(_: &str) -> bool { false }
    pub fn set_notification_repeat_mode(_: i32) -> bool { false }
    pub fn set_lyric_button_active(_: bool) -> bool { false }
    pub fn consume_pending_actions() -> Vec<crate::core::player::notification_actions::NotificationAction> { Vec::new() }
    pub fn is_connected() -> bool { false }
    pub fn get_state_json() -> String { "{\"connected\":false,\"isPlaying\":false,\"playWhenReady\":false,\"playbackState\":1,\"position\":0,\"duration\":0,\"bufferedPosition\":0,\"currentIndex\":0,\"mediaItemCount\":0,\"repeatMode\":0,\"shuffleModeEnabled\":false}".to_string() }
}

#[cfg(target_os = "android")]
pub use imp::init_from_app;
pub use imp::{
    add_tracks, get_queue_json, get_state_json, is_cached, is_connected, pause, play, release, remove_tracks, seek_to, set_audio_offload, set_equalizer_bands,
    set_equalizer_enabled, set_pitch, set_playback_rate, set_queue, set_repeat_mode, set_shuffle,
    set_user_volume, set_volume, skip_to_index, skip_to_next, skip_to_previous, stop,
    consume_pending_actions, set_lyric_button_active, set_notification_repeat_mode,
    update_focus_options, update_now_playing_lyric, update_now_playing_titles,
};
