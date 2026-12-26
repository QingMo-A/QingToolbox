package com.qingtoolbox.android

import android.app.KeyguardManager
import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.PersistableBundle
import android.os.SystemClock
import java.net.Socket
import java.nio.ByteBuffer
import java.util.UUID
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong

/** Never poll clipboard contents or replay a previous clip on reconnect. */
internal class ClipboardRelay(
    private val app: Context, private val pairing: DevicePairingSession,
    private val deliver: (PairedDevice, Outgoing) -> Unit
) {
    private val changes = AtomicLong()
    private val sender = ThreadPoolExecutor(1, 1, 30, TimeUnit.SECONDS, ArrayBlockingQueue(1),
        ThreadPoolExecutor.DiscardOldestPolicy()).apply { allowCoreThreadTimeOut(true) }
    @Volatile private var active = false
    private val listener = ClipboardManager.OnPrimaryClipChangedListener {
        val revision = changes.incrementAndGet()
        runCatching {
            if (!active || locked(app)) return@runCatching
            val state = pairing.snapshot.value
            val peers = state.paired.filter { allowedPeer(it) && it.id in state.online }
            if (peers.isEmpty() && incoming == null) return@runCatching
            val cm = app.getSystemService(ClipboardManager::class.java)
            val desc = cm.primaryClipDescription
            if (incoming != null && desc != null && desc.label != incoming?.label) {
                incoming = null
                changed?.invoke()
            }
            if (peers.isEmpty() || desc == null || !eligible(desc)) return@runCatching
            val clip = cm.primaryClip ?: return@runCatching
            if (clip.itemCount != 1 || !eligible(clip.description)) return@runCatching
            val item = clip.getItemAt(0)
            if (item.uri != null || item.intent != null) return@runCatching
            val value = item.text?.takeIf { it.length <= LIMIT }?.toString() ?: return@runCatching
            val start = SystemClock.elapsedRealtime()
            sender.execute {
                val bytes = value.toByteArray()
                if (!usable(value, bytes.size)) return@execute
                try {
                    val outgoing = Outgoing(bytes) {
                        active && changes.get() == revision && SystemClock.elapsedRealtime()-start < 6000 && !locked(app)
                    }
                    peers.forEach { peer ->
                        if (outgoing.valid()) runCatching { deliver(peer, outgoing) }
                    }
                } finally { bytes.fill(0) }
            }
        }
    }

    fun start() {
        active = true
        runCatching { app.getSystemService(ClipboardManager::class.java).addPrimaryClipChangedListener(listener) }
    }
    fun stop() {
        active = false
        changes.incrementAndGet()
        sender.queue.clear()
        runCatching { app.getSystemService(ClipboardManager::class.java).removePrimaryClipChangedListener(listener) }
    }

    class Outgoing(val bytes: ByteArray, val valid: () -> Boolean)
    private class Incoming(val label: String, val source: String, val expires: Long)

    companion object {
        private const val LIMIT = 65536
        private const val PART = 1008
        private const val MAGIC = 0x51434c31 // QCL1, followed by big-endian UTF-8 byte count
        private const val LABEL = "QingToolbox.ClipboardRelay.v1:"
        private val ready = "ready".toByteArray()
        private val main by lazy { Handler(Looper.getMainLooper()) }
        private var incoming: Incoming? = null // Main thread only; never cache the text.
        var changed: (() -> Unit)? = null
        fun allowedPeer(peer: PairedDevice?) = peer != null && peer.intimate && peer.clipboardRelay

        fun isOffer(bytes: ByteArray) = bytes.size == 8 && ByteBuffer.wrap(bytes).int == MAGIC
        fun offer(size: Int): ByteArray {
            require(size in 1..LIMIT)
            return ByteBuffer.allocate(8).putInt(MAGIC).putInt(size).array()
        }
        fun size(bytes: ByteArray): Int {
            require(isOffer(bytes))
            return ByteBuffer.wrap(bytes).getInt(4).also { require(it in 1..LIMIT) }
        }
        fun usable(value: String, length: Int = value.toByteArray().size): Boolean {
            val s = value.trim()
            if (length !in 1..LIMIT || s.isEmpty() || value.any { it.isISOControl() && it !in "\n\r\t" }) return false
            if (s.length in 4..8 && s.all { it in '0'..'9' }) return false
            val lower = s.lowercase()
            return listOf("验证码","校验码","动态密码","verification code","one-time password","-----begin private key","file://")
                .none { it in lower }
        }
        private fun locked(app: Context) = app.getSystemService(KeyguardManager::class.java).isDeviceLocked
        fun isImported(desc: ClipDescription) = desc.label?.startsWith(LABEL) == true
        private fun eligible(desc: ClipDescription) = !isImported(desc) &&
            desc.extras?.getBoolean("android.content.extra.IS_SENSITIVE") != true &&
            desc.hasMimeType(ClipDescription.MIMETYPE_TEXT_PLAIN) &&
            (0 until desc.mimeTypeCount).all { desc.getMimeType(it) in listOf("text/plain","text/html") }

        fun send(socket: Socket, channel: DevicePairingProtocol.Result, clip: Outgoing, allowed: () -> Boolean) {
            if (!allowed() || !clip.valid()) return
            channel.sendMessage(socket, offer(clip.bytes.size))
            if (!channel.receiveMessage(socket).contentEquals(ready)) return
            for (i in clip.bytes.indices step PART) {
                if (!allowed() || !clip.valid()) return
                channel.sendMessage(socket, clip.bytes.copyOfRange(i, minOf(i+PART, clip.bytes.size)))
            }
        }

        fun receive(app: Context, peer: PairedDevice, payload: ByteArray, socket: Socket,
                    channel: DevicePairingProtocol.Result, allowed: () -> Boolean) {
            val length = size(payload)
            if (!allowedPeer(peer) || !allowed() || locked(app)) return
            val cm = app.getSystemService(ClipboardManager::class.java)
            val previous = cm.primaryClipDescription?.timestamp
            val start = SystemClock.elapsedRealtime()
            fun valid() = SystemClock.elapsedRealtime()-start < 6000 && allowed() && !locked(app)
            channel.sendMessage(socket, ready)
            val bytes = ByteArray(length)
            for (i in bytes.indices step PART) {
                if (!valid()) return
                val block = channel.receiveMessage(socket)
                require(block.size == minOf(PART, length-i))
                block.copyInto(bytes, i)
            }
            val text = bytes.decodeToString(throwOnInvalidSequence = true)
            bytes.fill(0)
            if (!usable(text, length)) return
            main.post {
                runCatching {
                    if (!valid() || cm.primaryClipDescription?.timestamp != previous) return@runCatching
                    val entry = Incoming(LABEL + UUID.randomUUID(), peer.name.take(18), SystemClock.elapsedRealtime()+120000)
                    val clip = ClipData.newPlainText(entry.label, text)
                    clip.description.extras = PersistableBundle().apply { putBoolean("android.content.extra.IS_SENSITIVE",true) }
                    cm.setPrimaryClip(clip)
                    incoming = entry
                    main.postDelayed({
                        if (incoming === entry) {
                            incoming = null
                            runCatching {
                                if (cm.primaryClipDescription?.label == entry.label) {
                                    if (Build.VERSION.SDK_INT >= 28) cm.clearPrimaryClip()
                                    else cm.setPrimaryClip(ClipData.newPlainText(entry.label, ""))
                                }
                            }
                            changed?.invoke()
                        }
                    }, 120000)
                    changed?.invoke()
                }
            }
        }

        fun source(app: Context): String? = runCatching {
            val entry = incoming ?: return null
            if (locked(app) || SystemClock.elapsedRealtime() >= entry.expires) return null
            entry.source.takeIf { app.getSystemService(ClipboardManager::class.java).primaryClipDescription?.label == entry.label }
        }.getOrNull()

        fun paste(app: Context): CharSequence? = runCatching {
            if (source(app) == null) return null
            val clip = app.getSystemService(ClipboardManager::class.java).primaryClip ?: return null
            if (clip.description.label != incoming?.label) return null
            clip.getItemAt(0).text
        }.getOrNull()
    }
}
