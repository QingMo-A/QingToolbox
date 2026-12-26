package com.qingtoolbox.android

import android.content.Context
import android.os.SystemClock
import java.io.File
import java.net.Socket
import java.util.UUID
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow

class RemoteStopReceiver : android.content.BroadcastReceiver() {
    override fun onReceive(context: Context, intent: android.content.Intent) {
        RemoteControl.session.value?.takeIf { it.id == intent.action }?.stop()
    }
}

internal enum class RemoteGate {
    MANUAL, LOCKED, WIFI, NOTIFICATIONS, READY
}

internal fun remoteGate(trustedWindows: Boolean, enabled: Boolean, locked: Boolean,
                        wifi: Boolean, notifications: Boolean): RemoteGate = when {
    !trustedWindows || !enabled -> RemoteGate.MANUAL
    locked -> RemoteGate.LOCKED
    !wifi -> RemoteGate.WIFI
    !notifications -> RemoteGate.NOTIFICATIONS
    else -> RemoteGate.READY
}

internal object RemoteControl {
    const val REQUEST = "remote.adb.control.v1"
    class Session(val peerId: String, val name: String, val socket: Socket, val mayRequestWifi: Boolean) {
        val id = UUID.randomUUID().toString()
        val approved = MutableStateFlow(false)
        val manual = MutableStateFlow<RemoteGate?>(null)
        val controlling = MutableStateFlow(false)
        @Volatile var temporaryWifi = false
        val decision = CompletableFuture<Boolean>()
        val deadline = SystemClock.elapsedRealtime() + 30_000
        @Volatile var stopped = false
        fun stop() {
            stopped = true
            if (!decision.complete(false)) runCatching { socket.close() }
        }
    }
    private val current = MutableStateFlow<Session?>(null)
    val session = current.asStateFlow()
    private const val NOTICE = 2437
    private fun notifyRequest(context: Context, name: String) {
        val manager = context.getSystemService(android.app.NotificationManager::class.java)
        val id = DeviceAlerts.channel(context, "qing-remote-control")
        val open = android.app.PendingIntent.getActivity(context, NOTICE,
            android.content.Intent(context, MainActivity::class.java).addFlags(android.content.Intent.FLAG_ACTIVITY_SINGLE_TOP or android.content.Intent.FLAG_ACTIVITY_CLEAR_TOP),
            android.app.PendingIntent.FLAG_IMMUTABLE or android.app.PendingIntent.FLAG_UPDATE_CURRENT)
        manager.notify(NOTICE, android.app.Notification.Builder(context,id)
            .setSmallIcon(R.drawable.ic_launcher_monochrome).setContentTitle("远程控制请求")
            .setContentText("$name 请求查看并操作屏幕，点此核对。")
            .setVisibility(android.app.Notification.VISIBILITY_PRIVATE)
            .setTimeoutAfter(30000).setAutoCancel(true).setContentIntent(open).build())
    }

    private const val STATUS_CHANNEL = "qing-control-status"

    fun gate(context: Context, peer: PairedDevice): RemoteGate {
        val manager = context.getSystemService(android.app.NotificationManager::class.java)
        return remoteGate(peer.intimate && peer.platform == "windows", peer.autoRemote,
            context.getSystemService(android.app.KeyguardManager::class.java).isKeyguardLocked,
            runCatching { android.provider.Settings.Global.getInt(context.contentResolver, "adb_wifi_enabled", -1) == 1 }.getOrDefault(false),
            manager.areNotificationsEnabled() && manager.getNotificationChannel(STATUS_CHANNEL)?.importance != 0)
    }

    private fun showStatus(context: Context, item: Session, connected: Boolean): Boolean {
        val manager = context.getSystemService(android.app.NotificationManager::class.java)
        val id = STATUS_CHANNEL
        manager.createNotificationChannel(android.app.NotificationChannel(id, "远控状态", android.app.NotificationManager.IMPORTANCE_DEFAULT))
        if (!manager.areNotificationsEnabled() || manager.getNotificationChannel(id)?.importance == 0) return false
        val flags = android.app.PendingIntent.FLAG_IMMUTABLE or android.app.PendingIntent.FLAG_UPDATE_CURRENT
        val stop = android.app.PendingIntent.getBroadcast(context, NOTICE,
            android.content.Intent(context, RemoteStopReceiver::class.java).setAction(item.id), flags)
        val open = android.app.PendingIntent.getActivity(context, NOTICE,
            android.content.Intent(context, MainActivity::class.java).addFlags(android.content.Intent.FLAG_ACTIVITY_SINGLE_TOP or android.content.Intent.FLAG_ACTIVITY_CLEAR_TOP), flags)
        manager.notify(NOTICE, android.app.Notification.Builder(context,id)
            .setSmallIcon(R.drawable.ic_launcher_monochrome)
            .setContentTitle(if (connected) "${item.name} 正在远程控制" else "正在连接 · ${item.name}")
            .setContentText(if (connected) "对方可查看并操作屏幕" else "等待无线调试连接")
            .setOngoing(true).setOnlyAlertOnce(true).setContentIntent(open)
            .setVisibility(android.app.Notification.VISIBILITY_PRIVATE)
            .addAction(android.app.Notification.Action.Builder(null, "结束控制", stop).build()).build())
        return true
    }

    fun run(context: Context, peer: PairedDevice, socket: Socket, channel: DevicePairingProtocol.Result, allowed: () -> Boolean) {
        fun reply(text: String) = channel.sendMessage(socket, text.toByteArray())
        val item = Session(peer.id, peer.name, socket, peer.allowAdbSetupRequest)
        if (!current.compareAndSet(null, item)) return reply("busy")
        var proof: File? = null
        var restoreWifi = false
        var restoreInput = false
        try {
            if (!allowed()) return reply("rejected")
            val reason = gate(context, peer)
            val auto = reason == RemoteGate.READY && runCatching { showStatus(context, item, false) }.getOrDefault(false)
            if (auto) item.decision.complete(true) else {
                item.manual.value = if (reason == RemoteGate.READY) RemoteGate.NOTIFICATIONS else reason
                runCatching { notifyRequest(context, peer.name) }
            }
            while (!item.decision.isDone && SystemClock.elapsedRealtime() < item.deadline && allowed()) {
                try { item.decision.get(200, TimeUnit.MILLISECONDS) } catch (_: java.util.concurrent.TimeoutException) {}
            }
            if (!item.decision.getNow(false) || SystemClock.elapsedRealtime() >= item.deadline || !allowed() || item.stopped)
                return reply("rejected")
            item.approved.value = true
            if (!auto) runCatching {
                context.getSystemService(android.app.NotificationManager::class.java).cancel(NOTICE)
                showStatus(context, item, false)
            }
            if (item.temporaryWifi && wifiOff(context) && allowed() && !item.stopped) {
                restoreWifi = true
                setWifi(true)
            }
            val token = UUID.randomUUID().toString()
            val dir = context.getExternalFilesDir(null) ?: return reply("storage")
            proof = File(dir, "remote-session.txt")
            proof.writeText(token)
            reply(token)
            socket.soTimeout = 8000
            val setupEnd = SystemClock.elapsedRealtime() + 135_000
            var verified = false
            val packets = InputPackets()
            var negotiated = false
            var epoch: Long? = null
            while (!item.stopped && allowed()) {
                val packet = channel.receiveMessage(socket)
                val action = packet.firstOrNull()?.toInt() ?: break
                if (!allowed() || item.stopped) break
                if (verified && action == 3 && packet.size == 1 && !negotiated) {
                    val mode = when {
                        QingInputService.selected(context) -> "selected"
                        QingInputService.automatic(context) && QingInputService.enabled(context) -> "auto"
                        else -> "disabled"
                    }
                    negotiated = mode != "disabled"
                    restoreInput = mode == "auto"
                    reply(mode)
                    continue
                }
                if (verified && negotiated && action in 4..5) {
                    val target = epoch ?: QingInputService.generation
                    val text = packets.append(packet)
                    epoch = if (text == null) target else null
                    reply(if (text == null || QingInputService.commit(item, target, text, allowed)) "ok" else "no_editor")
                    continue
                }
                if (packet.size != 1) break
                if (action == 1) {
                    if (!verified) {
                        val visible = runCatching { showStatus(context, item, true) }.getOrDefault(false)
                        if (auto && !visible) break
                        item.controlling.value = true
                        QingInputService.remoteChanged()
                    }
                    verified = true
                    proof.delete()
                } else if (action != 2 || verified || SystemClock.elapsedRealtime() >= setupEnd) break
                reply("ok")
            }
        } finally {
            runCatching { context.getSystemService(android.app.NotificationManager::class.java).cancel(NOTICE) }
            runCatching { proof?.delete() }
            if (restoreWifi) setWifi(false)
            current.compareAndSet(item, null)
            if (item.controlling.value) QingInputService.remoteChanged()
            if (restoreInput) QingInputService.restoreIfNeeded()
        }
    }

    fun wifiOff(context: Context) = android.os.Build.VERSION.SDK_INT >= 30 &&
        android.provider.Settings.Global.getInt(context.contentResolver, "adb_wifi_enabled", -1) == 0

    private fun setWifi(enable: Boolean) = runCatching {
        val command = if (enable) "settings put global adb_wifi_enabled 1" else "settings put global adb_wifi_enabled 0"
        val task = ProcessBuilder("su", "-c", command).start()
        if (!task.waitFor(3, TimeUnit.SECONDS)) task.destroyForcibly()
    }
}
