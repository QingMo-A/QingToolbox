package com.qingtoolbox.android

import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.SystemClock
import android.provider.Settings
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat

/** Never enables debugging or pairs a host. Endpoint sharing requires separate consent. */
internal object DeviceAdbSetupRequest {
    private fun sharing(context: Context) = context.getSharedPreferences("adb_endpoint_opt_in", Context.MODE_PRIVATE)
    fun shares(context: Context, id: String) = sharing(context).getBoolean(id, false)
    fun share(context: Context, id: String, value: Boolean) {
        sharing(context).edit().putBoolean(id, value).apply()
    }

    @Suppress("DEPRECATION")
    fun endpoint(context: Context, local: java.net.InetAddress): Int? {
        if (Build.VERSION.SDK_INT < 30 || local !is java.net.Inet4Address || local.isLoopbackAddress ||
            RemoteControl.wifiOff(context)) return null
        val manager = context.getSystemService(android.net.nsd.NsdManager::class.java) ?: return null
        val result = java.util.concurrent.CompletableFuture<Int>()
        val listener = object : android.net.nsd.NsdManager.DiscoveryListener {
            override fun onDiscoveryStarted(type: String) {}
            override fun onDiscoveryStopped(type: String) {}
            override fun onStartDiscoveryFailed(type: String, code: Int) { result.complete(0) }
            override fun onStopDiscoveryFailed(type: String, code: Int) {}
            override fun onServiceLost(info: android.net.nsd.NsdServiceInfo) {}
            override fun onServiceFound(info: android.net.nsd.NsdServiceInfo) {
                if (result.isDone) return
                runCatching {
                    manager.resolveService(info, object : android.net.nsd.NsdManager.ResolveListener {
                        override fun onResolveFailed(service: android.net.nsd.NsdServiceInfo, code: Int) {}
                        override fun onServiceResolved(service: android.net.nsd.NsdServiceInfo) {
                            if (service.host == local && service.port in 1024..65535) result.complete(service.port)
                        }
                    })
                }
            }
        }
        return try {
            manager.discoverServices("_adb-tls-connect._tcp.", android.net.nsd.NsdManager.PROTOCOL_DNS_SD, listener)
            result.get(1800, java.util.concurrent.TimeUnit.MILLISECONDS).takeIf { it > 0 }
        } catch (_: Exception) {
            null
        } finally {
            result.cancel(false)
            runCatching { manager.stopServiceDiscovery(listener) }
        }
    }
    private const val CHANNEL = "qingtoolbox-adb-setup"
    private const val TAG = "adb-setup:"
    private const val NOTIFICATION_ID = 2421
    private const val TTL_MS = 120_000L
    private const val MIN_INTERVAL_MS = 30_000L
    private var lastPosted: Long? = null

    @Synchronized
    fun post(context: Context, peer: PairedDevice): String {
        if (Build.VERSION.SDK_INT < 30) return DeviceCommands.error("unsupported_android")
        if (!DeviceCommands.enabled(context)) return DeviceCommands.error("commands_disabled")
        val now = SystemClock.elapsedRealtime()
        if (lastPosted?.let { now - it < MIN_INTERVAL_MS } == true) return DeviceCommands.error("rate_limited")
        val manager = NotificationManagerCompat.from(context)
        if (!manager.areNotificationsEnabled()) return DeviceCommands.error("notifications_disabled")
        val settings = Intent(Settings.ACTION_APPLICATION_DEVELOPMENT_SETTINGS)
        val open = PendingIntent.getActivity(context, 0, settings, PendingIntent.FLAG_IMMUTABLE)
            ?: return DeviceCommands.error("unavailable")
        val shown = runCatching {
            val channel = DeviceAlerts.channel(context, CHANNEL)
            if (manager.getNotificationChannel(channel)?.importance == NotificationManager.IMPORTANCE_NONE) {
                return DeviceCommands.error("notifications_disabled")
            }
            val body = context.getString(R.string.device_adb_setup_notice, peer.name)
            val notice = NotificationCompat.Builder(context, channel)
                .setSmallIcon(R.drawable.ic_launcher_monochrome)
                .setContentTitle(context.getString(R.string.device_adb_setup_title))
                .setContentText(body)
                .setStyle(NotificationCompat.BigTextStyle().bigText(body))
                .setContentIntent(open)
                .setAutoCancel(true)
                .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
                .setTimeoutAfter(TTL_MS)
                .build()
            manager.notify(TAG + peer.id, NOTIFICATION_ID, notice)
            true
        }.getOrDefault(false)
        if (!shown) return DeviceCommands.error("notification_failed")
        lastPosted = now
        return DeviceCommands.success(MobileJsonObject().bool("promptPosted", true).build())
    }

    @Synchronized
    fun cancel(context: Context, peerId: String) {
        share(context, peerId, false)
        runCatching { NotificationManagerCompat.from(context).cancel(TAG + peerId, NOTIFICATION_ID) }
    }

    @Synchronized
    fun cancelAll(context: Context) {
        runCatching {
            val manager = context.getSystemService(NotificationManager::class.java)
            manager.activeNotifications
                .filter { it.id == NOTIFICATION_ID && it.tag?.startsWith(TAG) == true }
                .forEach { manager.cancel(it.tag, NOTIFICATION_ID) }
        }
    }
}
