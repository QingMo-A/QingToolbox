package com.qingtoolbox.android

import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import java.util.concurrent.atomic.AtomicInteger

/** Local receive results only. No debug-forwarding marker, so the listener filters them out. */
internal object TransferReceiveNotifications {
    private val sequence = AtomicInteger()
    private const val REQUEST_ID = 2750
    private const val REQUEST_CHANNEL = "qing-transfer-offers"
    const val OPEN_REQUEST = "com.qingtoolbox.android.OPEN_TRANSFER_REQUEST"

    fun request(context: Context, peer: String, file: String, size: Long) {
        val shown = runCatching {
            val manager = NotificationManagerCompat.from(context)
            if (!manager.areNotificationsEnabled()) return@runCatching false
            val channel = DeviceAlerts.channel(context, REQUEST_CHANNEL)
            if (manager.getNotificationChannel(channel)?.importance == NotificationManager.IMPORTANCE_NONE)
                return@runCatching false
            val open = PendingIntent.getActivity(context, REQUEST_ID,
                Intent(context,MainActivity::class.java).setAction(OPEN_REQUEST)
                    .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
            val notification = NotificationCompat.Builder(context,channel)
                .setSmallIcon(R.drawable.ic_launcher_monochrome)
                .setContentTitle("$peer 请求发送文件")
                .setContentText("$file · ${formatTransferFileSize(size)} · 点按查看")
                .setContentIntent(open).setAutoCancel(true).setTimeoutAfter(120_000)
                .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
                .setPriority(NotificationCompat.PRIORITY_HIGH).build()
            manager.notify(REQUEST_ID,notification)
            true
        }.getOrDefault(false)
        if (!shown) DeviceDiagnostics.record(DiagnosticEvent.RECEIVE_RESULT_NOTIFICATION_BLOCKED,
            DiagnosticReason.SYSTEM_BLOCKED, DiagnosticLevel.WARNING)
    }

    fun cancelRequest(context: Context) {
        runCatching { NotificationManagerCompat.from(context).cancel(REQUEST_ID) }
    }

    fun post(context: Context, peer: String, file: String, size: Long, succeeded: Boolean) {
        val shown = runCatching {
            val manager = NotificationManagerCompat.from(context)
            if (!manager.areNotificationsEnabled()) return@runCatching false
            val channel = DeviceAlerts.channel(context, TRANSFER_RECEIVE_NOTIFICATION_CHANNEL)
            if (manager.getNotificationChannel(channel)?.importance == NotificationManager.IMPORTANCE_NONE)
                return@runCatching false
            val title = context.getString(if (succeeded) R.string.qing_transfer_auto_receive_success else R.string.qing_transfer_auto_receive_failed)
            val body = context.getString(R.string.qing_transfer_receive_result_body, peer, file, formatTransferFileSize(size)) +
                if (succeeded) "" else "\n" + context.getString(R.string.qing_transfer_receive_failure_hint)
            val open = PendingIntent.getActivity(context, 0, Intent(context, MainActivity::class.java),
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
            val notification = NotificationCompat.Builder(context, channel)
                .setSmallIcon(R.drawable.ic_launcher_monochrome)
                .setContentTitle(title).setContentText(body)
                .setStyle(NotificationCompat.BigTextStyle().bigText(body))
                .setContentIntent(open).setAutoCancel(true).setOnlyAlertOnce(true)
                .setPriority(NotificationCompat.PRIORITY_HIGH).build()
            // Bound the retained results separately from the foreground-service/debug ids.
            manager.notify(2700 + Math.floorMod(sequence.getAndIncrement(), 32), notification)
            true
        }.getOrDefault(false)
        if (!shown) DeviceDiagnostics.record(DiagnosticEvent.RECEIVE_RESULT_NOTIFICATION_BLOCKED, DiagnosticReason.SYSTEM_BLOCKED,
            DiagnosticLevel.WARNING)
    }
}
