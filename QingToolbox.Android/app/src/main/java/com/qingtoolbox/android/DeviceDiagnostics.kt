package com.qingtoolbox.android

import android.content.Context
import java.io.File
import java.security.MessageDigest
import java.time.Instant
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow

internal enum class DiagnosticLevel { INFO, WARNING, ERROR }
internal enum class DiagnosticEvent {
    DESKTOP_CONNECT, DESKTOP_REQUEST, DESKTOP_APPROVED, DESKTOP_FIRST_FRAME, DESKTOP_FAILED,
    DESKTOP_UDP_READY, DESKTOP_UDP_UNAVAILABLE, DESKTOP_UDP_RETRY, DESKTOP_JPEG,
    DISCOVERY_STARTED, DISCOVERY_STOPPED, ENDPOINT_RESOLVED, ENDPOINT_LOST, PROBE_FAILED,
    REVERSE_ROUTE_CHANGED, ADVERTISE_RETRY,
    LISTENER_REUSED, LISTENER_CHANGED, OUTBOUND_LOST, OUTBOUND_RECOVERED,
    LOG_READ, HEALTH_READ, REMOTE_REFRESH, DIAGNOSTIC_DENIED, LINK_STARTED, LINK_STOPPED, LINK_START_FAILED, NETWORK_RECHECK,
    DISCOVERY_REFRESH, DISCOVERY_PEER_RETRY, RESOLVE_STARTED, RESOLVE_FAILED, RESOLVE_TIMEOUT,
    ENDPOINT_CONNECT_STARTED, ENDPOINT_CONNECT_SUCCEEDED, ENDPOINT_CONNECT_FAILED, HANDSHAKE_TRANSPORT_FAILED,
    IDENTITY_LOADED, SECURE_HANDSHAKE_SUCCEEDED, MANAGEMENT_ACK_RECEIVED,
    ENDPOINT_AUTHENTICATED, ENDPOINT_REFRESH_REQUESTED,
    MANAGEMENT_ACK_FAILED, INCOMING_MANAGEMENT_FAILED,
    HANDSHAKE_STARTED, HANDSHAKE_SUCCEEDED, HANDSHAKE_FAILED, HEARTBEAT_SKIPPED,
    PEER_ONLINE, PEER_OFFLINE, NOTICE_CONSUMED,
    LISTENER_CONNECTED, LISTENER_DISCONNECTED, DEBUG_NOTIFICATION_POSTED,
    NOTIFICATION_OBSERVED, NOTIFICATION_SKIPPED, NOTIFICATION_QUEUED, NOTIFICATION_SEND_STARTED,
    NOTIFICATION_ACKNOWLEDGED, NOTIFICATION_SEND_FAILED, NOTIFICATION_DROPPED,
    NOTIFICATION_WAITING,
    BATTERY_ACKNOWLEDGED, BATTERY_SEND_FAILED,
    TRANSFER_CONNECT, TRANSFER_CONNECTED, TRANSFER_OFFER_SENT, TRANSFER_OFFER_RECEIVED,
    TRANSFER_ACCEPTED, TRANSFER_REJECTED, TRANSFER_COMPLETED, TRANSFER_FAILED,
    RECEIVE_RESULT_NOTIFICATION_BLOCKED, LOG_ENTRIES_DROPPED,
}
internal enum class DiagnosticReason {
    NONE, SELF_NOTIFICATION, GROUP_SUMMARY, ONGOING, EMPTY_CONTENT, DUPLICATE,
    SESSION_INACTIVE, NO_ELIGIBLE_PEER, AUTH_NOT_FRESH, CHANNEL_BUSY, ALREADY_IN_FLIGHT,
    THROTTLED, NO_ENDPOINT, NETWORK, IDENTITY_MISMATCH, PROTOCOL, PERMISSION_REVOKED,
    EXPIRED, RETRIES_EXHAUSTED, UNEXPECTED, SYSTEM_BLOCKED,
    NSD_BUSY, NSD_INTERNAL_ERROR, NSD_UNSUPPORTED, INVALID_ADVERTISEMENT,
    CONNECT_TIMEOUT, CONNECTION_REFUSED, NETWORK_UNREACHABLE, CONNECTION_RESET,
}

internal data class DeviceDiagnosticEntry(val at: String, val level: DiagnosticLevel,
    val event: DiagnosticEvent, val reason: DiagnosticReason,
    val peer: String = "-", val request: String = "-", val source: String = "-", val durationMs: Long? = null) {
    fun line() = "$at\t${level.name}\tevent=${event.name}\treason=${reason.name}\tpeer=$peer\trequest=$request\tsource=$source" +
        (durationMs?.let { "\tdurationMs=$it" } ?: "")
    companion object {
        fun parse(line: String): DeviceDiagnosticEntry? = runCatching {
            val parts = line.split('\t')
            require(parts.size in 7..8)
            Instant.parse(parts[0])
            require(parts[2].startsWith("event=") && parts[3].startsWith("reason="))
            fun token(index: Int, prefix: String): String {
                require(parts[index].startsWith(prefix))
                return parts[index].removePrefix(prefix).also { require(it == "-" || it.matches(Regex("[0-9a-f]{12}"))) }
            }
            DeviceDiagnosticEntry(parts[0], DiagnosticLevel.valueOf(parts[1]),
                DiagnosticEvent.valueOf(parts[2].removePrefix("event=")),
                DiagnosticReason.valueOf(parts[3].removePrefix("reason=")),
                token(4, "peer="), token(5, "request="), token(6, "source="),
                if (parts.size == 8) {
                    require(parts[7].startsWith("durationMs="))
                    parts[7].removePrefix("durationMs=").toLong().also { require(it in 0..86_400_000L) }
                } else null)
        }.getOrNull()
    }
}

/** Only schema-approved metadata is persisted. Raw exceptions/content/paths are never accepted. */
internal class DeviceDiagnosticJournal(private val file: File, private val maxBytes: Long = 512 * 1024) {
    private val previous = File(file.parentFile, "${file.name}.1")
    fun read(): List<DeviceDiagnosticEntry> = listOf(previous, file).flatMap { source ->
        if (!source.isFile || source.length() > maxBytes + 1024) emptyList()
        else source.bufferedReader().useLines { lines -> lines.mapNotNull(DeviceDiagnosticEntry::parse).toList() }
    }.takeLast(256)
    fun append(entry: DeviceDiagnosticEntry) {
        check(DeviceDiagnosticEntry.parse(entry.line()) == entry)
        file.parentFile?.mkdirs()
        if (file.exists() && file.length() + entry.line().length > maxBytes) {
            check(!previous.exists() || previous.delete())
            check(file.renameTo(previous))
        }
        file.appendText(entry.line() + "\n", Charsets.UTF_8)
    }
    fun clear() { check(!file.exists() || file.delete()); check(!previous.exists() || previous.delete()) }
}

internal object DeviceDiagnostics {
    private val writer = ThreadPoolExecutor(1, 1, 0, TimeUnit.MILLISECONDS, ArrayBlockingQueue<Runnable>(512),
        { task -> Thread(task, "qing-device-log").apply { isDaemon = true } }, ThreadPoolExecutor.AbortPolicy())
    private val droppedEntries = AtomicInteger()
    private val mutableEntries = MutableStateFlow<List<DeviceDiagnosticEntry>>(emptyList())
    val entries = mutableEntries.asStateFlow()
    private val mutableStorageError = MutableStateFlow(false)
    val storageError = mutableStorageError.asStateFlow()
    @Volatile private var journal: DeviceDiagnosticJournal? = null
    private val repeated = LinkedHashMap<String, Long>()
    @Synchronized fun initialize(context: Context) {
        if (journal != null) return
        val store = DeviceDiagnosticJournal(File(context.applicationContext.filesDir, "logs/devices.log"))
        journal = store
        submit { runCatching { mutableEntries.value = store.read() }.onFailure { mutableStorageError.value = true } }
    }
    fun token(value: String?): String = value?.let {
        MessageDigest.getInstance("SHA-256").digest(it.toByteArray(Charsets.UTF_8))
            .take(6).joinToString("") { byte -> "%02x".format(byte.toInt() and 255) }
    } ?: "-"
    fun record(event: DiagnosticEvent, reason: DiagnosticReason = DiagnosticReason.NONE,
               level: DiagnosticLevel = DiagnosticLevel.INFO, peerId: String? = null,
               requestId: String? = null, sourceId: String? = null, throttle: Boolean = false,
               durationMs: Long? = null) {
        val entry = DeviceDiagnosticEntry(Instant.now().toString(), level, event, reason,
            token(peerId), token(requestId), token(sourceId), durationMs?.coerceIn(0, 86_400_000))
        if (throttle) synchronized(repeated) {
            val key = "${entry.event}:${entry.reason}:${entry.peer}:${entry.source}"
            val now = System.nanoTime()
            if (repeated[key]?.let { now - it < 30_000_000_000L } == true) return
            repeated[key] = now
            while (repeated.size > 256) repeated.remove(repeated.keys.first())
        }
        submit {
            if (droppedEntries.getAndSet(0) > 0) {
                val warning = DeviceDiagnosticEntry(Instant.now().toString(), DiagnosticLevel.WARNING,
                    DiagnosticEvent.LOG_ENTRIES_DROPPED, DiagnosticReason.CHANNEL_BUSY)
                mutableEntries.value = (mutableEntries.value + warning).takeLast(256)
                runCatching { journal?.append(warning) }.onFailure { mutableStorageError.value = true }
            }
            mutableEntries.value = (mutableEntries.value + entry).takeLast(256)
            runCatching { journal?.append(entry) }.onFailure { mutableStorageError.value = true }
        }
    }
    private fun submit(task: () -> Unit) {
        try { writer.execute(task) } catch (_: RejectedExecutionException) { droppedEntries.incrementAndGet() }
    }
    fun clear() {
        try { writer.execute {
            runCatching { journal?.clear() }.onSuccess {
                mutableEntries.value = emptyList(); mutableStorageError.value = false
                synchronized(repeated) { repeated.clear() }
            }.onFailure { mutableStorageError.value = true }
        } } catch (_: RejectedExecutionException) { mutableStorageError.value = true }
    }
    fun exportText() = "QingToolbox Android ${BuildConfig.VERSION_NAME} · build ${BuildConfig.DEVICE_DIAGNOSTICS_BUILD} · device diagnostics · UTC\n" +
        entries.value.joinToString("\n") { it.line() } + "\n"
    fun failureReason(error: Throwable): DiagnosticReason = when (error) {
        is java.net.SocketTimeoutException -> DiagnosticReason.CONNECT_TIMEOUT
        is java.net.NoRouteToHostException -> DiagnosticReason.NETWORK_UNREACHABLE
        is java.net.ConnectException -> when {
            error.message.orEmpty().contains("refused", ignoreCase = true) -> DiagnosticReason.CONNECTION_REFUSED
            error.message.orEmpty().contains("unreachable", ignoreCase = true) -> DiagnosticReason.NETWORK_UNREACHABLE
            error.message.orEmpty().contains("timed out", ignoreCase = true) -> DiagnosticReason.CONNECT_TIMEOUT
            else -> DiagnosticReason.NETWORK
        }
        is java.net.SocketException -> if (error.message.orEmpty().contains("reset", ignoreCase = true))
            DiagnosticReason.CONNECTION_RESET else DiagnosticReason.NETWORK
        is java.io.IOException -> DiagnosticReason.NETWORK
        else -> DiagnosticReason.UNEXPECTED
    }
}
