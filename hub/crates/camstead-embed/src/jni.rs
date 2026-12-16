//! Android: the hub's foreground service (`HubService.kt`) starts the hub
//! without Dart, at boot or when Android starts the app's process for the
//! service alone. Kotlin declares them in `com.mycamstead.app.hub.HubNative`.

use std::ffi::{CStr, c_char};

use anyhow::anyhow;
use jni_sys::{JNIEnv, jclass, jstring};

/// `HubNative.start(config: String): String`: the same JSON [`crate::Config`]
/// in, the same `{ok, value | error}` answer out as `camstead_hub_start`,
/// with a null value when the app already runs the hub in this process
/// ([`crate::start_for_service`]).
///
/// # Safety
/// Called by the JVM with a valid `env` and a `config` string (or null).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_mycamstead_app_hub_HubNative_start(env: *mut JNIEnv, _class: jclass, config: jstring) -> jstring {
    // SAFETY: the JVM passes a valid env and string.
    let raw = unsafe { read(env, config) };
    let answer = crate::answer(std::panic::catch_unwind(|| {
        let raw = raw.ok_or_else(|| anyhow!("no config"))?;
        crate::start_for_service(serde_json::from_str(&raw)?)
    }));
    // SAFETY: as above; `answer` came from this library.
    unsafe { give(env, answer) }
}

/// `HubNative.stop()`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_mycamstead_app_hub_HubNative_stop(_env: *mut JNIEnv, _class: jclass) {
    let _ = std::panic::catch_unwind(crate::stop);
}

unsafe fn read(env: *mut JNIEnv, s: jstring) -> Option<String> {
    if env.is_null() || s.is_null() {
        return None;
    }
    // SAFETY: a valid env points at the JVM's function table (JNI 1.1+).
    let f = unsafe { &(**env).v1_1 };
    let chars = unsafe { (f.GetStringUTFChars)(env, s, std::ptr::null_mut()) };
    if chars.is_null() {
        return None;
    }
    // SAFETY: GetStringUTFChars gives a NUL-terminated string until released.
    let out = unsafe { CStr::from_ptr(chars) }.to_string_lossy().into_owned();
    unsafe { (f.ReleaseStringUTFChars)(env, s, chars) };
    Some(out)
}

/// A Java string with the answer, which is then freed. JNI wants "modified
/// UTF-8", so anything outside ASCII is escaped (`\uXXXX`, still JSON).
unsafe fn give(env: *mut JNIEnv, answer: *mut c_char) -> jstring {
    if answer.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: made by this library's CString::into_raw, freed once below.
    let json = unsafe { CStr::from_ptr(answer) }.to_string_lossy().into_owned();
    unsafe { crate::camstead_hub_free(answer) };
    let Ok(ascii) = std::ffi::CString::new(crate::ascii_json(&json)) else {
        return std::ptr::null_mut();
    };
    // SAFETY: a valid env (see `read`).
    unsafe { ((**env).v1_1.NewStringUTF)(env, ascii.as_ptr()) }
}
