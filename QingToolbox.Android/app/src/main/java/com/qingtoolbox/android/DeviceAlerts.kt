package com.qingtoolbox.android

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat

internal enum class DeviceAlertMode(val label: String, val sound: Boolean, val vibrate: Boolean) {
    VIBRATE("振动", false, true),
    SOUND("响铃", true, false),
    BOTH("响铃和振动", true, true),
    SILENT("静音", false, false);

    // Android fixes sound and vibration when a channel is first created.
    val channelId get() = "qing-device-requests-" + name.lowercase()
}

internal object DeviceAlerts {
    const val APK = 2751
    const val OPEN_APP = 2752
    private fun prefs(context: Context) = context.getSharedPreferences("qing_device_alerts", Context.MODE_PRIVATE)
    fun mode(context: Context): DeviceAlertMode {
        val selected = prefs(context).getString("mode", null)
        return DeviceAlertMode.entries.firstOrNull { it.name == selected } ?: DeviceAlertMode.VIBRATE
    }

    fun select(context: Context, mode: DeviceAlertMode) {
        prefs(context).edit().putString("mode", mode.name).apply()
    }

    fun channel(context: Context, previous: String? = null): String {
        val manager = NotificationManagerCompat.from(context)
        // Keep honoring channels the user explicitly blocked before the upgrade.
        if (previous != null && manager.getNotificationChannel(previous)?.importance == NotificationManager.IMPORTANCE_NONE)
            return previous
        val mode = mode(context)
        val id = mode.channelId
        if (manager.getNotificationChannel(id) == null) {
            val importance = if (mode == DeviceAlertMode.SILENT) NotificationManager.IMPORTANCE_LOW
                else NotificationManager.IMPORTANCE_HIGH
            manager.createNotificationChannel(NotificationChannel(id, "设备请求 · ${mode.label}", importance).apply {
                if (!mode.sound) setSound(null, null)
                enableVibration(mode.vibrate)
                if (mode.vibrate) vibrationPattern = longArrayOf(0, 160, 95, 140)
            })
        }
        return id
    }

    fun request(context: Context, id: Int, title: String, body: String, timeoutMs: Long) {
        runCatching {
            val manager = NotificationManagerCompat.from(context)
            if (!manager.areNotificationsEnabled()) return
            val open = PendingIntent.getActivity(context, id,
                Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
            manager.notify(id, NotificationCompat.Builder(context, channel(context))
                .setSmallIcon(R.drawable.ic_launcher_monochrome)
                .setContentTitle(title).setContentText(body)
                .setStyle(NotificationCompat.BigTextStyle().bigText(body))
                .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
                .setContentIntent(open).setAutoCancel(true).setTimeoutAfter(timeoutMs).build())
        }
    }

    fun cancel(context: Context, id: Int) {
        runCatching { NotificationManagerCompat.from(context).cancel(id) }
    }
}
