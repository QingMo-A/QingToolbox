package com.qingtoolbox.android

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.os.Build
import android.os.SystemClock
import java.net.Socket
import java.util.UUID
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit
import java.util.concurrent.TimeoutException
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow

/** Only the transfer can be pre-approved. Android always owns the installation decision. */
internal object DeviceApkInstall {
    const val METHOD = "android.apk.install"
    const val CHUNK_BYTES = 32 * 1024
    private const val MAX_BYTES = 256 * 1024 * 1024
    private const val RECEIPT_MS = 60_000L
    private const val TRANSFER_MS = 120_000L
    private const val INSTALL_MS = 175_000L

    data class Metadata(val name: String, val size: Int)
    data class Outcome(val response: String, val installed: Boolean = false)

    private fun preferences(context: Context) =
        context.getSharedPreferences("qing_apk_receipts", Context.MODE_PRIVATE)

    fun autoReceive(context: Context, peer: PairedDevice) =
        shouldAutoReceive(peer, preferences(context).getBoolean(peer.id, true))

    private fun eligible(peer: PairedDevice) = peer.intimate && peer.platform == "windows"

    fun shouldAutoReceive(peer: PairedDevice, enabled: Boolean = true) = eligible(peer) && enabled

    fun setAutoReceive(context: Context, peer: PairedDevice, enabled: Boolean) {
        if (eligible(peer))
            preferences(context).edit().putBoolean(peer.id, enabled).apply()
    }

    class Request(val device: PairedDevice, val apk: Metadata, val automatic: Boolean, val permitted: () -> Boolean) {
        val peer get() = device.name
        val receipt = CompletableFuture<Boolean>()
        val result = CompletableFuture<Outcome>()
        val callback = "com.qingtoolbox.android.APK_STATUS.${UUID.randomUUID()}"
        @Volatile var sessionId = -1
    }

    sealed interface Prompt {
        val request: Request
        data class Receive(override val request: Request) : Prompt
        data class Confirm(override val request: Request, val intent: Intent) : Prompt
    }

    private val current = AtomicReference<Request?>(null)
    private val promptLock = Any()
    private val prompt = MutableStateFlow<Prompt?>(null)
    val prompts = prompt.asStateFlow()

    private fun parse(payload: ByteArray) =
        runCatching { MobileJson.parse(payload.toString(Charsets.UTF_8)) }.getOrNull()

    fun isInstall(payload: ByteArray) = parse(payload).stringField("method") == METHOD

    fun metadata(payload: ByteArray): Metadata? {
        val json = parse(payload)
        if (json?.asObjectOrNull()?.keys != setOf("version", "method", "apkName", "apkSize") ||
            json.intField("version") != 1 || json.stringField("method") != METHOD
        ) return null
        val name = json.stringField("apkName") ?: return null
        val size = json.intField("apkSize") ?: return null
        if (size !in 1..MAX_BYTES || name.toByteArray(Charsets.UTF_8).size > 240 ||
            !name.endsWith(".apk", ignoreCase = true) || name.any {
                it.isISOControl() || it == '/' || it == '\\' || it.code in 0x202a..0x202e ||
                    it.code in 0x2066..0x2069 || it.code in setOf(0x061c, 0x200e, 0x200f)
            }
        ) return null
        return Metadata(name, size)
    }

    private fun authorized(context: Context, request: Request) =
        DeviceCommands.enabled(context) && request.permitted() &&
            (!request.automatic || autoReceive(context, request.device))

    fun decideReceipt(context: Context, value: Prompt.Receive, approved: Boolean) {
        if (current.get() !== value.request || !prompt.compareAndSet(value, null)) return
        DeviceAlerts.cancel(context, DeviceAlerts.APK)
        value.request.receipt.complete(approved && authorized(context, value.request))
    }

    fun confirm(context: Context, value: Prompt.Confirm, approved: Boolean) {
        val request = value.request
        if (current.get() !== request || !prompt.compareAndSet(value, null) || request.result.isDone) return
        DeviceAlerts.cancel(context, DeviceAlerts.APK)
        if (!approved) {
            fail(request, "rejected")
            return
        }
        if (!authorized(context, request)) {
            fail(request, "permission_denied")
            return
        }
        runCatching { context.startActivity(value.intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
            .onFailure { fail(request, "confirmation_unavailable") }
    }

    fun receive(
        context: Context,
        peer: PairedDevice,
        payload: ByteArray,
        socket: Socket,
        channel: DevicePairingProtocol.Result,
        permitted: () -> Boolean,
    ): String {
        if (parse(payload).intField("version") != 1) return DeviceCommands.error("unsupported_version")
        val apk = metadata(payload) ?: return DeviceCommands.error("invalid_parameters")
        if (!eligible(peer) || !permitted() || !DeviceCommands.enabled(context))
            return DeviceCommands.error("permission_denied")
        val automatic = autoReceive(context, peer) && context.packageManager.canRequestPackageInstalls()
        val request = Request(peer, apk, automatic, permitted)
        if (!current.compareAndSet(null, request)) return DeviceCommands.error("busy")
        val installer = context.packageManager.packageInstaller
        var installed = false
        var callback: PendingIntent? = null
        try {
            if (!automatic) {
                DeviceAlerts.request(context, DeviceAlerts.APK, "${peer.name} 请求发送安装包",
                    "${apk.name} · 点按确认接收", RECEIPT_MS)
                prompt.value = Prompt.Receive(request)
                val approved = waitFor(request.receipt, RECEIPT_MS) { authorized(context, request) }
                if (!authorized(context, request)) return DeviceCommands.error("permission_denied")
                if (approved == null) return DeviceCommands.error("confirmation_timeout")
                if (!approved) return DeviceCommands.error("rejected")
            }
            if (!authorized(context, request)) return DeviceCommands.error("permission_denied")
            if (!context.packageManager.canRequestPackageInstalls()) return DeviceCommands.error("install_permission_required")
            val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
            params.setSize(apk.size.toLong())
            if (Build.VERSION.SDK_INT >= 31) params.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_REQUIRED)
            val sessionId = installer.createSession(params)
            request.sessionId = sessionId
            installer.openSession(sessionId).use { session ->
                session.openWrite("base.apk", 0, apk.size.toLong()).use { output ->
                    val ready = DeviceCommands.success(MobileJsonObject().bool("ready", true).build())
                    channel.sendMessage(socket, ready.toByteArray(Charsets.UTF_8))
                    val deadline = SystemClock.elapsedRealtime() + TRANSFER_MS
                    var remaining = apk.size
                    while (remaining > 0) {
                        if (!authorized(context, request)) return DeviceCommands.error("permission_denied")
                        val timeLeft = deadline - SystemClock.elapsedRealtime()
                        if (timeLeft <= 0) return DeviceCommands.error("transfer_timed_out")
                        socket.soTimeout = minOf(10_000L, timeLeft).toInt()
                        val bytes = try { channel.receiveApkChunk(socket, minOf(CHUNK_BYTES, remaining)) }
                            catch (_: Exception) { return DeviceCommands.error("transfer_failed") }
                        output.write(bytes)
                        remaining -= bytes.size
                    }
                    session.fsync(output)
                }
                if (!authorized(context, request)) return DeviceCommands.error("permission_denied")
                val intent = Intent(context, DeviceApkStatusReceiver::class.java).setAction(request.callback)
                val flags = if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
                val status = PendingIntent.getBroadcast(context, sessionId, intent, flags)
                callback = status
                session.commit(status.intentSender)
                // Once the system has accepted a commit, do not infer success from the upload.
                val response = waitFor(request.result, INSTALL_MS) { authorized(context, request) }
                    ?: return DeviceCommands.error(if (authorized(context, request)) "install_result_unknown" else "permission_denied")
                installed = response.installed
                return response.response
            }
        } catch (_: Exception) {
            return DeviceCommands.error("install_failed")
        } finally {
            synchronized(promptLock) {
                if (prompt.value?.request === request) prompt.value = null
                DeviceAlerts.cancel(context, DeviceAlerts.APK)
                current.compareAndSet(request, null)
            }
            if (!installed && request.sessionId >= 0) runCatching { installer.abandonSession(request.sessionId) }
            callback?.cancel()
        }
    }

    private fun <T> waitFor(future: CompletableFuture<T>, durationMs: Long, permitted: () -> Boolean): T? {
        val deadline = SystemClock.elapsedRealtime() + durationMs
        while (permitted()) {
            val left = deadline - SystemClock.elapsedRealtime()
            if (left <= 0) break
            try { return future.get(minOf(250L, left), TimeUnit.MILLISECONDS) }
            catch (_: TimeoutException) { /* Recheck expiry and authorization. */ }
        }
        return null
    }

    private fun fail(request: Request, code: String) {
        request.result.complete(Outcome(DeviceCommands.error(code)))
    }

    fun onStatus(context: Context, intent: Intent) {
        val request = current.get() ?: return
        if (intent.action != request.callback || request.sessionId < 0 ||
            intent.getIntExtra(PackageInstaller.EXTRA_SESSION_ID, -1) != request.sessionId ||
            request.result.isDone
        ) return
        when (intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                if (!authorized(context, request)) {
                    fail(request, "permission_denied")
                    return
                }
                @Suppress("DEPRECATION")
                val confirmation = intent.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)
                if (confirmation == null) fail(request, "confirmation_unavailable")
                else synchronized(promptLock) {
                    if (current.get() === request && !request.result.isDone) {
                        DeviceAlerts.request(context, DeviceAlerts.APK, "已收到 ${request.peer} 的安装包",
                            "${request.apk.name} · 点按前往 Android 确认安装", INSTALL_MS)
                        prompt.value = Prompt.Confirm(request, confirmation)
                    }
                }
            }
            PackageInstaller.STATUS_SUCCESS -> {
                val result = MobileJsonObject().bool("installed", true)
                intent.getStringExtra(PackageInstaller.EXTRA_PACKAGE_NAME)?.take(255)?.let { result.string("packageName", it) }
                request.result.complete(Outcome(DeviceCommands.success(result.build()), installed = true))
            }
            PackageInstaller.STATUS_FAILURE_ABORTED -> fail(request, "install_aborted")
            PackageInstaller.STATUS_FAILURE_BLOCKED -> fail(request, "install_blocked")
            PackageInstaller.STATUS_FAILURE_CONFLICT -> fail(request, "install_conflict")
            PackageInstaller.STATUS_FAILURE_INCOMPATIBLE -> fail(request, "apk_incompatible")
            PackageInstaller.STATUS_FAILURE_INVALID -> fail(request, "invalid_apk")
            PackageInstaller.STATUS_FAILURE_STORAGE -> fail(request, "insufficient_storage")
            else -> fail(request, "install_failed")
        }
    }
}

class DeviceApkStatusReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) = DeviceApkInstall.onStatus(context, intent)
}
