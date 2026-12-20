package com.mycamstead.app

import android.content.Intent
import android.media.MediaPlayer
import android.media.Ringtone
import android.media.RingtoneManager
import android.os.Bundle
import android.os.PowerManager
import android.provider.Settings
import android.view.WindowManager
import com.mycamstead.app.hub.HubKey
import com.mycamstead.app.hub.HubService
import com.mycamstead.app.ring.RingSound
import com.mycamstead.app.ring.UnsupportedSound
import io.flutter.embedding.android.FlutterFragmentActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel
import java.io.File
import kotlin.concurrent.thread

// A FragmentActivity: local_auth shows the OS biometric prompt (app lock).
class MainActivity : FlutterFragmentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        // Made again after Android closed it: its first intent comes back (a
        // pairing link, an alert), and was taken when it first came. The plugins
        // read it once attached, so it goes before that. What starts the app now
        // (an alert, a link) comes after, in onNewIntent.
        if (savedInstanceState != null) {
            intent = Intent(Intent.ACTION_MAIN).setClass(this, javaClass)
        }
        super.onCreate(savedInstanceState)
    }

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        // App lock → "Hide in app switcher": FLAG_SECURE blanks the recents
        // preview (and refuses screenshots) while it's on.
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "camstead/screen_privacy")
            .setMethodCallHandler { call, result ->
                when (call.method) {
                    "setSecure" -> {
                        if (call.arguments == true) {
                            window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
                        } else {
                            window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
                        }
                        result.success(null)
                    }
                    else -> result.notImplemented()
                }
            }
        // The phone hub's key, behind the Keystore (ADR 0044;
        // lib/core/hub/phone_hub_key.dart). Off the main thread: the
        // Keystore can take a moment.
        ringSound(flutterEngine)
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "camstead/hub_key")
            .setMethodCallHandler { call, result ->
                val reply = { block: () -> ByteArray? ->
                    thread(name = "camstead-hub-key") {
                        val answer = runCatching(block)
                        runOnUiThread {
                            answer.fold(
                                { result.success(it) },
                                { result.error("hub_key", it.javaClass.simpleName, null) },
                            )
                        }
                    }
                }
                when (call.method) {
                    "read" -> reply { HubKey.read(applicationContext) }
                    "keep" -> {
                        val key = call.arguments as? ByteArray
                        if (key == null) {
                            result.error("hub_key", "no key", null)
                        } else {
                            reply { HubKey.keep(applicationContext, key) }
                        }
                    }
                    else -> result.notImplemented()
                }
            }
        // "Make this the hub": the service that keeps the hub running
        // (lib/core/hub/hub_keep_alive.dart).
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "camstead/hub_keep_alive")
            .setMethodCallHandler { call, result ->
                when (call.method) {
                    "start" -> {
                        HubService.start(this, call.arguments as String)
                        result.success(null)
                    }
                    "stop" -> {
                        HubService.stop(this)
                        result.success(null)
                    }
                    "status" -> result.success(
                        mapOf(
                            "running" to HubService.running,
                            "batteryUnrestricted" to getSystemService(PowerManager::class.java)
                                .isIgnoringBatteryOptimizations(packageName),
                        )
                    )
                    "openBatterySettings" -> {
                        startActivity(Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS))
                        result.success(null)
                    }
                    else -> result.notImplemented()
                }
            }
    }

    private var preview: MediaPlayer? = null
    private var ringtone: Ringtone? = null

    /** `camstead/ring_sound` (lib/core/push/ring_sound.dart, ADR 0119). */
    private fun ringSound(flutterEngine: FlutterEngine) {
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "camstead/ring_sound")
            .setMethodCallHandler { call, result ->
                when (call.method) {
                    "prepare" -> {
                        val source = call.argument<String>("source")
                        thread(name = "camstead-ring-sound") {
                            val answer = runCatching {
                                RingSound.prepare(applicationContext, File(source!!))
                            }
                            runOnUiThread {
                                answer.fold(
                                    {
                                        result.success(
                                            mapOf(
                                                "path" to it.file.path,
                                                "file" to it.file.name,
                                                "uri" to it.uri.toString(),
                                                "id" to it.id,
                                                "seconds" to it.seconds,
                                                "trimmed" to it.trimmed,
                                            ),
                                        )
                                    },
                                    {
                                        val code = if (it is UnsupportedSound || it is NullPointerException) "unsupported" else "failed"
                                        result.error(code, null, null)
                                    },
                                )
                            }
                        }
                    }
                    "play" -> {
                        stopPreview()
                        val path = call.argument<String>("path")
                        if (path == null) {
                            // Default: the phone's ringtone, as the Doorbell channel.
                            ringtone = RingtoneManager.getRingtone(
                                applicationContext, Settings.System.DEFAULT_RINGTONE_URI,
                            )?.also { it.play() }
                        } else {
                            preview = runCatching {
                                MediaPlayer().apply {
                                    setDataSource(path)
                                    setOnCompletionListener { stopPreview() }
                                    prepare()
                                    start()
                                }
                            }.getOrNull()
                        }
                        result.success(null)
                    }
                    "stop" -> {
                        stopPreview()
                        result.success(null)
                    }
                    else -> result.notImplemented()
                }
            }
    }

    private fun stopPreview() {
        preview?.let { runCatching { it.stop() }; it.release() }
        preview = null
        ringtone?.stop()
        ringtone = null
    }
}
