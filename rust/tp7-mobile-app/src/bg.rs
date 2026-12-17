//! Background playback support.
//!
//! Android: best-effort PARTIAL_WAKE_LOCK while playing so audio can continue
//! after the screen turns off. Failures are logged and ignored.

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
            let mut g = match HELD.lock() {
                Ok(g) => g,
                Err(e) => e.into_inner(),
            };
            if g.is_some() {
                return;
            }
            match acquire() {
                Ok(h) => {
                    *g = Some(h);
                    log::info!("tp7 bg: PARTIAL_WAKE_LOCK acquired");
                }
                Err(e) => log::warn!("tp7 bg: wake lock acquire failed: {e}"),
            }
        } else {
            let mut g = match HELD.lock() {
                Ok(g) => g,
                Err(e) => e.into_inner(),
            };
            if let Some(h) = g.take() {
                if let Err(e) = release(&h.lock) {
                    log::warn!("tp7 bg: wake lock release failed: {e}");
                } else {
                    log::info!("tp7 bg: wake lock released");
                }
            }
        }
    }

    fn acquire() -> Result<Held, String> {
        let ctx = ndk_context::android_context();
        let vm =
            unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| format!("JavaVM: {e}"))?;
        let mut env = vm
            .attach_current_thread()
            .map_err(|e| format!("attach: {e}"))?;
        let context = unsafe { jni::objects::JObject::from_raw(ctx.context() as jni::sys::jobject) };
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
        Ok(Held { lock })
    }

    fn release(lock: &jni::objects::GlobalRef) -> Result<(), String> {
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
