package com.mycamstead.app.hub

/**
 * The hub library's Android entry points (`hub/crates/camstead-embed/src/jni.rs`),
 * for [HubService]. It's the same library, and the same running hub, that
 * the app reaches through dart:ffi.
 */
object HubNative {
    init {
        System.loadLibrary("camstead_embed")
    }

    /** Starts the hub from the app's JSON config; answers `{ok, value | error}`. */
    external fun start(config: String): String

    external fun stop()
}
