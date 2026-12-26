package com.qingtoolbox.android

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.BroadcastReceiver
import android.net.ConnectivityManager
import android.net.Network
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.content.ContextCompat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.collect
import kotlinx.coroutines.launch
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.delay

/** Visible, user-stoppable LAN presence while trusted devices or revocations exist. */
class DeviceLinkService : Service() {
    private val callback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) {
            scope.launch {
                delay(1200)
                if (running) DeviceDiscoverySessionStore.get(this@DeviceLinkService).recheckNetwork()
            }
        }
    }
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        val channel = NotificationChannel(CHANNEL, getString(R.string.device_hub_service_channel),
            NotificationManager.IMPORTANCE_LOW)
        getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
        val stop = PendingIntent.getService(this, 1, Intent(this, DeviceLinkService::class.java).apply {
            action = ACTION_STOP
        }, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
        val notification = Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.mipmap.ic_launcher)
            .setContentTitle(getString(R.string.device_hub_service_title))
            .setContentText(getString(R.string.device_hub_service_text))
            .setContentIntent(open)
            .addAction(Notification.Action.Builder(null, getString(R.string.device_hub_service_stop), stop).build())
            .setOngoing(true)
            .build()
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
        } else {
            startForeground(NOTIFICATION_ID, notification)
        }
        val session = DeviceDiscoverySessionStore.get(this)
        session.acquire("service")
        running = true
        DeviceDiagnostics.record(DiagnosticEvent.LINK_STARTED)
        runCatching { getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(callback) }
        val transfer = QingTransferProcessSessionStore.get(this)
        transfer.discovery.acquire("device-link")
        scope.launch {
            transfer.connection.incomingOffer.collect { offer ->
                val updated = Notification.Builder(this@DeviceLinkService, CHANNEL)
                    .setSmallIcon(R.mipmap.ic_launcher)
                    .setContentTitle(getString(R.string.device_hub_service_title))
                    .setContentText(if (offer == null) getString(R.string.device_hub_service_text)
                        else getString(R.string.device_hub_incoming_file))
                    .setContentIntent(open)
                    .addAction(Notification.Action.Builder(null, getString(R.string.device_hub_service_stop), stop).build())
                    .setOngoing(true)
                    .build()
                getSystemService(NotificationManager::class.java).notify(NOTIFICATION_ID, updated)
            }
        }
        // Receive outcomes have their own dismissible notification. Do not turn the
        // permanent device-link notification into a misleading "received" message
        // when lastCompleted actually belongs to an outgoing send.
        scope.launch {
            session.pairing.snapshot.collect { state ->
                if (state.paired.isEmpty() && state.revocations.isEmpty()) stopSelf()
            }
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) setBackground(this, false)
        if (!enabled(this)) { stopSelf(); return START_NOT_STICKY }
        DeviceDiscoverySessionStore.get(this).acquire("service")
        return START_STICKY
    }

    override fun onDestroy() {
        running = false
        DeviceDiagnostics.record(DiagnosticEvent.LINK_STOPPED)
        runCatching { getSystemService(ConnectivityManager::class.java).unregisterNetworkCallback(callback) }
        scope.cancel()
        QingTransferProcessSessionStore.get(this).discovery.release("device-link")
        DeviceDiscoverySessionStore.get(this).release("service")
        super.onDestroy()
    }

    companion object {
        @Volatile var running = false
            private set
        private fun prefs(context: Context) = context.getSharedPreferences("device_listener", Context.MODE_PRIVATE)
        fun enabled(context: Context) = prefs(context).getBoolean("background", true)
        fun boot(context: Context) = prefs(context).getBoolean("boot", false)
        val changes = MutableStateFlow(0)
        fun setBackground(context: Context, value: Boolean) {
            prefs(context).edit().putBoolean("background", value).apply()
            changes.value++
        }
        fun setBoot(context: Context, value: Boolean) {
            prefs(context).edit().putBoolean("boot", value).apply()
            changes.value++
        }
        private const val CHANNEL = "qingtoolbox-devices"
        private const val ACTION_STOP = "com.qingtoolbox.android.STOP_DEVICE_LINK"
        private const val NOTIFICATION_ID = 2401

        fun update(context: Context, needed: Boolean) {
            val intent = Intent(context, DeviceLinkService::class.java)
            if (needed && enabled(context)) {
                runCatching { ContextCompat.startForegroundService(context, intent) }.onFailure {
                    DeviceDiagnostics.record(DiagnosticEvent.LINK_START_FAILED, level = DiagnosticLevel.WARNING)
                }
            }
            else context.stopService(intent)
        }
    }
}

class DeviceLinkBootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action !in setOf(Intent.ACTION_BOOT_COMPLETED, Intent.ACTION_MY_PACKAGE_REPLACED) ||
            !DeviceLinkService.enabled(context) || !DeviceLinkService.boot(context)) return
        val state = DeviceDiscoverySessionStore.get(context).pairing.snapshot.value
        if (state.paired.isNotEmpty() || state.revocations.isNotEmpty()) DeviceLinkService.update(context, true)
    }
}
