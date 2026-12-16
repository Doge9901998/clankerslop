//! Background playback support.
//!
//! Android: acquire a PARTIAL_WAKE_LOCK while playing so audio keeps rendering
//! after the screen turns off (native-activity has no automatic media session).

#![allow(dead_code)]

#[cfg(target_os = "android")]
mod android {
    use std::sync::Mutex;

    struct Held {
        lock: jni::objects::GlobalRef,
    }

    static HELD: Mutex<Option<Held>> = Mutex::new(None);

    pub fn set_playing(playing: bool) {
        if playing {
            let mut g = HELD.lock().unwrap_or_else(|e| e.into_inner());
            if g.is_some() {
                return;
            }
            match acquire_lock() {
                Ok(h) => {
                    *g = Some(h);
                    log::info!("tp7 bg: PARTIAL_WAKE_LOCK acquired");
                }
                Err(e) => log::warn!("tp7 bg: wake lock acquire failed: {e}"),
            }
        } else {
            let mut g = HELD.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(h) = g.take() {
                if let Err(e) = release_lock(&h.lock) {
                    log::warn!("tp7 bg: wake lock release failed: {e}");
                } else {
                    log::info!("tp7 bg: wake lock released");
                }
            }
        }
    }

    fn attach() -> Result<(jni::JavaVM, jni::AttachGuard<'static>), String> {
        let ctx = ndk_context::android_context();
        let vm =
            unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| format!("JavaVM: {e}"))?;
        // Leak a no-op to extend lifetime — attach_current_thread returns guard tied to vm borrow.
        // Use attach_current_thread_as_daemon instead.
        let env = vm
            .attach_current_thread_as_daemon()
            .map_err(|e| format!("attach: {e}"))?;
        // Re-construct: attach_current_thread_as_daemon returns JNIEnv on some versions
        let _ = env;
        let guard = vm
            .attach_current_thread()
            .map_err(|e| format!("attach2: {e}"))?;
        Ok((vm, guard))
    }

    fn acquire_lock() -> Result<Held, String> {
        let ctx = ndk_context::android_context();
        let vm =
            unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| format!("JavaVM: {e}"))?;
        let mut env = vm
            .attach_current_thread()
            .map_err(|e| format!("attach: {e}"))?;
        let context = unsafe { jni::objects::JObject::from_raw(ctx.context() as _) };
        let power_str = env
            .new_string("power")
            .map_err(|e| format!("string: {e}"))?;
        let power_mgr = env
            .call_method(
                &context,
                "getSystemService",
                "(Ljava/lang/String;)Ljava/lang/Object;",
                &[(&power_str).into()],
            )
            .map_err(|e| format!("getSystemService: {e}"))?
            .l()
            .map_err(|e| format!("obj: {e}"))?;
        let tag = env
            .new_string("tp7:playback")
            .map_err(|e| format!("tag: {e}"))?;
        let wake = env
            .call_method(
                &power_mgr,
                "newWakeLock",
                "(ILjava/lang/String;)Landroid/os/PowerManager$WakeLock;",
                &[1i32.into(), (&tag).into()],
            )
            .map_err(|e| format!("newWakeLock: {e}"))?
            .l()
            .map_err(|e| format!("wake: {e}"))?;
        env.call_method(&wake, "acquire", "(J)V", &[(4 * 60 * 60 * 1000i64).into()])
            .map_err(|e| format!("acquire: {e}"))?;
        let lock = env
            .new_global_ref(&wake)
            .map_err(|e| format!("global: {e}"))?;
        let _ = vm;
        Ok(Held { lock })
    }

    fn release_lock(lock: &jni::objects::GlobalRef) -> Result<(), String> {
        let ctx = ndk_context::android_context();
        let vm =
            unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| format!("JavaVM: {e}"))?;
        let mut env = vm
            .attach_current_thread()
            .map_err(|e| format!("attach: {e}"))?;
        env.call_method(lock, "release", "()V", &[])
            .map_err(|e| format!("release: {e}"))?;
        Ok(())
    }
}

#[cfg(target_os = "android")]
pub use android::set_playing;

#[cfg(not(target_os = "android"))]
pub fn set_playing(_playing: bool) {}
