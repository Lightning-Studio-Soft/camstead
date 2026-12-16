package com.mycamstead.app.hub

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.util.Base64
import android.util.Log
import com.mycamstead.app.MainActivity
import com.mycamstead.app.R
import org.json.JSONObject
import kotlin.concurrent.thread

/**
 * "Make this the hub" (ADR 0018): an old phone kept at home is the hub. This
 * foreground service keeps the app's process, and the hub inside it, running
 * with the app closed, and starts it again after a reboot ([HubBootReceiver]).
 * It holds Wi-Fi, multicast (camera discovery) and CPU locks while it runs.
 *
 * The app gives it the hub's config ([start]); it's kept for reboots until
 * [stop]. Stopping the service leaves the hub to the app, which restarts it
 * as this phone's only. The kept config never holds the phone hub's key
 * (ADR 0044): the service reads it from the Keystore ([HubKey]) as it starts.
 */
class HubService : Service() {
    companion object {
        private const val TAG = "camstead-hub"
        private const val CHANNEL = "camstead_hub"
        private const val NOTIFICATION = 4743
        private const val PREFS = "camstead_hub"
        private const val CONFIG = "config"

        /** The service is up and holds the hub. */
        @Volatile
        var running = false
            private set

        /** Starts the service; with a [config], remembers it first. */
        fun start(context: Context, config: String?) {
            if (config != null) {
                prefs(context).edit().putString(CONFIG, config).apply()
            }
            context.startForegroundService(Intent(context, HubService::class.java))
        }

        fun stop(context: Context) {
            prefs(context).edit().remove(CONFIG).apply()
            context.stopService(Intent(context, HubService::class.java))
        }

        /** This phone is the hub of the home (the app said so). */
        fun configured(context: Context) = prefs(context).contains(CONFIG)

        private fun prefs(context: Context) =
            context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
    }

    private var wifi: WifiManager.WifiLock? = null
    private var multicast: WifiManager.MulticastLock? = null
    private var cpu: PowerManager.WakeLock? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val config = prefs(this).getString(CONFIG, null)
        // Android wants the notification within seconds of the start, even
        // when there's nothing to run.
        startForeground()
        if (config == null) {
            stopSelf()
            return START_NOT_STICKY
        }
        running = true
        hold()
        // The hub opens its database and binds its ports: not on the main
        // thread. Only at boot or in a restarted process: when the app has
        // run the hub already, the library leaves it to the app.
        thread(name = "camstead-hub-start") {
            val answer = runCatching { JSONObject(HubNative.start(withKey(config))) }
            val ok = answer.getOrNull()?.optBoolean("ok") == true
            val error = answer.getOrNull()?.optString("error")?.takeIf { !ok }
                ?: answer.exceptionOrNull()?.message
            when {
                error != null -> Log.w(TAG, "hub didn't start: $error")
                answer.getOrNull()?.has("value") == true -> Log.i(TAG, "hub running")
                else -> Log.i(TAG, "the app runs the hub")
            }
        }
        return START_STICKY
    }

    /**
     * The saved config with the phone hub's key (ADR 0044), read from the
     * Keystore here: the saved config never holds it. Without one (the app
     * hasn't made it yet) the hub starts as before; a database already
     * sealed then refuses to open, and the app starts it with its key.
     */
    private fun withKey(config: String): String {
        val key = runCatching { HubKey.read(applicationContext) }
            .onFailure { Log.w(TAG, "the phone hub's key is out of reach: ${it.javaClass.simpleName}") }
            .getOrNull() ?: return config
        val encoded = Base64.encodeToString(key, Base64.URL_SAFE or Base64.NO_PADDING or Base64.NO_WRAP)
        key.fill(0)
        return JSONObject(config).put("secretKey", encoded).toString()
    }

    override fun onDestroy() {
        running = false
        release()
        super.onDestroy()
    }

    private fun startForeground() {
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL, getString(R.string.hub_channel), NotificationManager.IMPORTANCE_LOW)
        )
        val open = PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val notification = Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_stat_camstead)
            .setContentTitle(getString(R.string.hub_running))
            .setContentText(getString(R.string.hub_running_text))
            .setContentIntent(open)
            .setOngoing(true)
            .setCategory(Notification.CATEGORY_SERVICE)
            .apply {
                if (Build.VERSION.SDK_INT >= 31) {
                    setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE)
                }
            }
            .build()
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(NOTIFICATION, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
        } else {
            startForeground(NOTIFICATION, notification)
        }
    }

    /** The radio and CPU stay up for cameras, phones and recordings. */
    @Suppress("DEPRECATION")
    private fun hold() {
        val wm = applicationContext.getSystemService(WifiManager::class.java)
        if (wifi == null) {
            wifi = wm.createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, TAG).apply {
                setReferenceCounted(false)
                acquire()
            }
        }
        if (multicast == null) {
            multicast = wm.createMulticastLock(TAG).apply {
                setReferenceCounted(false)
                acquire()
            }
        }
        if (cpu == null) {
            cpu = getSystemService(PowerManager::class.java)
                .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "camstead:hub").apply {
                    setReferenceCounted(false)
                    acquire()
                }
        }
    }

    private fun release() {
        wifi?.release()
        multicast?.release()
        cpu?.release()
        wifi = null
        multicast = null
        cpu = null
    }
}
