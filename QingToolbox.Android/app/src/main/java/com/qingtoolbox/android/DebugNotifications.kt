package com.qingtoolbox.android

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat

/**
 * Notifications the shell posts about itself, rather than on behalf of a paired device.
 *
 * This exists so the debug section can exercise the whole path — permission, channel, post —
 * in one tap, which is the only way to see the shell's own notification surface without a
 * second device in the room.
 */
object DebugNotifications {
    /** Its own channel, so a test notification can be silenced without touching device links. */
    private const val CHANNEL = "qingtoolbox-debug"
    internal const val TRACE_EXTRA = "com.qingtoolbox.android.debug.notification.trace"

    internal fun forwardingTrace(notification: android.app.Notification): String? =
        debugNotificationTrace(notification.channelId, notification.extras?.getString(TRACE_EXTRA))

    /**
     * A fixed id: repeat taps replace the previous test instead of stacking identical copies,
     * so a double tap during a slow redraw does not leave two notifications behind.
     */
    private const val NOTIFICATION_ID = 2603

    /**
     * Posts one notification and reports whether the platform accepted it.
     *
     * Returns false when nothing can be shown — on API 33+ that means `POST_NOTIFICATIONS` was
     * not granted, and on any version it means the user switched QingToolbox notifications off.
     * The caller says so rather than letting the tap look like it worked.
     */
    fun post(context: Context, title: String, body: String): Boolean {
        DeviceDiagnostics.initialize(context)
        val manager = NotificationManagerCompat.from(context)
        if (!manager.areNotificationsEnabled()) {
            DeviceDiagnostics.record(DiagnosticEvent.DEBUG_NOTIFICATION_POSTED, DiagnosticReason.SYSTEM_BLOCKED, DiagnosticLevel.WARNING)
            return false
        }
        // minSdk is 26, so every device this runs on requires the channel to exist beforehand.
        manager.createNotificationChannel(
            NotificationChannel(
                CHANNEL,
                context.getString(R.string.debug_notification_channel),
                NotificationManager.IMPORTANCE_DEFAULT,
            ),
        )
        if (manager.getNotificationChannel(CHANNEL)?.importance == NotificationManager.IMPORTANCE_NONE) {
            DeviceDiagnostics.record(DiagnosticEvent.DEBUG_NOTIFICATION_POSTED, DiagnosticReason.SYSTEM_BLOCKED, DiagnosticLevel.WARNING)
            return false
        }
        val open = PendingIntent.getActivity(
            context,
            0,
            Intent(context, MainActivity::class.java),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val trace = DeviceDiscoveryProtocol.newId()
        val notification = NotificationCompat.Builder(context, CHANNEL)
            // The monochrome mark, not the launcher icon: a small icon is read as an alpha
            // mask and tinted by the status bar, so the full-colour adaptive icon would
            // arrive as a solid block.
            .setSmallIcon(R.drawable.ic_launcher_monochrome)
            .setContentTitle(title)
            .setContentText(body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(body))
            .setContentIntent(open)
            .setAutoCancel(true)
            .addExtras(android.os.Bundle().apply { putString(TRACE_EXTRA, trace) })
            .build()
        try { manager.notify(NOTIFICATION_ID, notification) } catch (_: SecurityException) {
            DeviceDiagnostics.record(DiagnosticEvent.DEBUG_NOTIFICATION_POSTED, DiagnosticReason.SYSTEM_BLOCKED,
                DiagnosticLevel.WARNING, requestId = trace)
            return false
        }
        DeviceDiagnostics.record(DiagnosticEvent.DEBUG_NOTIFICATION_POSTED, requestId = trace)
        return true
    }
}

internal fun debugNotificationTrace(channel: String?, trace: String?): String? =
    if (channel == "qingtoolbox-debug") trace?.takeIf { it.matches(Regex("[0-9a-f]{32}")) } else null
