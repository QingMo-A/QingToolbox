package com.qingtoolbox.android

import android.graphics.BitmapFactory
import androidx.compose.ui.geometry.Offset
import kotlin.math.roundToInt
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.net.Socket
import java.nio.ByteBuffer
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference
import androidx.compose.ui.unit.IntSize

// Full JPEGs have no inter-frame dependencies. Only the not-yet-decoded slot may be replaced.
internal class DesktopFrames {
    class Slot(var bytes: ByteArray = ByteArray(0), var size: Int = 0)
    private val free = ArrayBlockingQueue<Slot>(3).apply { repeat(3) { add(Slot()) } }
    private val waiting = ArrayBlockingQueue<Slot>(1)
    fun acquire(size: Int): Slot = free.remove().apply {
        if (bytes.size < size) bytes = ByteArray(size.coerceAtLeast(256 * 1024))
        this.size = size
    }
    fun publish(slot: Slot) {
        waiting.poll()?.let(::release)
        waiting.add(slot)
    }
    fun take(): Slot = waiting.take()
    fun release(slot: Slot) { free.add(slot) }
}

internal fun desktopPoint(x: Float, y: Float, width: Int, height: Int, imageW: Int, imageH: Int): String? {
    if (minOf(width,height,imageW,imageH) <= 0) return null
    val scale = minOf(width.toFloat()/imageW, height.toFloat()/imageH)
    val u = (x - (width-imageW*scale)/2) / (imageW*scale)
    val v = (y - (height-imageH*scale)/2) / (imageH*scale)
    if (u !in 0f..1f || v !in 0f..1f) return null
    return "${(65535*u).toInt()}:${(65535*v).toInt()}"
}

internal data class DesktopQuality(val width: Int = 1920, val fps: Int = 60) {
    init { require(width in listOf(1280,1920,2560) && fps in listOf(30,60,90,120)) }
    fun command() = "quality:$width:$fps"
    companion object {
        fun restore(value: String?): DesktopQuality {
            val parts = value?.split(':') ?: return DesktopQuality()
            if (parts.size != 2) return DesktopQuality()
            return runCatching { DesktopQuality(parts[0].toInt(),parts[1].toInt()) }
                .getOrDefault(DesktopQuality())
        }
    }
}

internal class VideoBudget {
    private var clean=0
    fun sample(current:Int, ceiling:Int, received:Int, missed:Int):Int {
        if(missed>0) {
            clean=0
            if(missed*100L >= (received.toLong()+missed)*2) return (current*3/4).coerceAtLeast(10)
        } else if(received>=5 && ++clean>=5) {
            clean=0
            return minOf(current+2,ceiling)
        }
        return current
    }
}

internal class DesktopViewer(internal val peerId: String, private val startJpeg:Boolean=false,
                             initial: DesktopQuality = DesktopQuality(),
                             private val save: (DesktopQuality)->Unit = {}) {
    var manualRate by mutableIntStateOf(0)
    var appliedRate by mutableIntStateOf(0)
    var lossPercent by mutableIntStateOf(0)
    var controlMs by mutableIntStateOf(-1)
    var hudCorner by mutableIntStateOf(0)
    var compactHud by mutableStateOf(false)
    var recovery by mutableIntStateOf(0)
    @Volatile var wantJpeg=startJpeg
    var offerJpeg by mutableStateOf(false)
    private var autoRate=0
    private var stable=false
    private fun ceiling()=when(quality.width){2560->28;1920->16;else->10} * (if(quality.fps>60) 3 else 2)/2
    var adjustable by mutableStateOf(false)
        private set
    var quality by mutableStateOf(initial)
        private set
    var senderFps by mutableIntStateOf(0)
        private set
    var actualFps by mutableIntStateOf(0)
        private set
    var receivedFps by mutableIntStateOf(0)
        private set
    var decodedFps by mutableIntStateOf(0)
        private set
    var dimensions by mutableStateOf(IntSize.Zero)
        private set
    var avc by mutableStateOf<DesktopAvc?>(null)
        private set
    var mbps by mutableIntStateOf(0)
        private set
    fun videoSize(size:IntSize) { dimensions=size }
    private fun videoLoop(video:DesktopAvc, offer:ByteBuffer, connection:Socket, channel:DevicePairingProtocol.Result,
                          allowed:()->Boolean, mode:String):Boolean {
        fun size(b:ByteBuffer):IntSize {
            val s=IntSize(b.short.toInt(),b.short.toInt())
            require(s.width in 128..2560 && s.height in 128..2560)
            return s
        }
        prepareVideo()
        var lastFrameId = 0
        senderFps = 0
        avc=video
        video.reset(size(offer),0)
        video.start()
        var since=System.nanoTime()
        var announced=false
        var keyAt=0L
        var rateAt=0L
        var latency=0L
        var samples=0
        controlMs=-1
        val budget=VideoBudget()
        var target=quality
        appliedRate=16
        stable=false
        var firstRendered=0L
        try {
            while(!closed && allowed()) {
                val now=System.nanoTime()
                if(target!=quality){
                    target=quality
                    autoRate=ceiling()
                }
                val desired=manualRate.takeIf { it in 10..100 } ?: autoRate
                val command=when {
                    wantJpeg -> "jpeg"
                    video.failed -> "restart"
                    video.requestKey && now-keyAt>200_000_000L -> { keyAt=now; "idr" }
                    desired!=appliedRate && now-rateAt>400_000_000L -> { rateAt=now; "rate:$desired" }
                    else -> nextCommand()
                }
                channel.sendMessage(connection,command.toByteArray())
                val ack=channel.receiveMessage(connection)
                if(command=="frame") {
                    latency+=System.nanoTime()-now
                    samples++
                }
                if(ack.contentEquals("JPEG".toByteArray())) return true
                if(ack.contentEquals("RETRY".toByteArray())) return false
                require(ack.size==14)
                val b=ByteBuffer.wrap(ack)
                val reset=b.get().toInt()!=0
                syncPointer(Offset((b.short.toInt() and 65535)/65535f,(b.short.toInt() and 65535)/65535f))
                val wh=size(b)
                val frameId = b.int
                if(reset) video.reset(wh,frameId)
                appliedRate=ack.last().toInt() and 255
                if(!announced && video.hasVideo){
                    firstRendered=now
                    announced=true
                    control=mode=="control"
                    phase(DiagnosticEvent.DESKTOP_FIRST_FRAME,if(control) "远程控制" else "仅观看")
                }
                if(now-since>=1_000_000_000L){
                    if(announced && video.hasVideo && now-firstRendered>10_000_000_000L) {
                        stable=true
                        recovery=0
                    }
                    val rate=1e9/(now-since)
                    senderFps = ((frameId-lastFrameId).coerceAtLeast(0)*rate).roundToInt()
                    lastFrameId = frameId
                    if(samples>0) controlMs=(latency/1e6/samples).roundToInt()
                    samples=0
                    latency=0L
                    val received=video.received.getAndSet(0)
                    val missed=video.missed.getAndSet(0)
                    lossPercent=(100.0*missed/maxOf(1L,received.toLong()+missed)).roundToInt()
                    if(manualRate==0) autoRate=budget.sample(autoRate,ceiling(),received,missed)
                    receivedFps=(received*rate).roundToInt()
                    decodedFps=(video.decoded.getAndSet(0)*rate).roundToInt()
                    actualFps=(video.rendered.getAndSet(0)*rate).roundToInt()
                    mbps=(video.bytes.getAndSet(0)*rate*8/1e6).roundToInt()
                    since=now
                }
                if(command=="frame") Thread.sleep(7)
            }
            return false
        } finally {
            video.stop()
            avc=null
            dimensions=IntSize.Zero
            control=false
            synchronized(this) {
                val release = dragging || queue.any { it.startsWith("dragEnd:") }
                queue.clear()
                pendingMove = null
                dragging = false
                if (release && !closed) queue.add(mouse("dragEnd",pointer))
            }
        }
    }
    private val decoded = AtomicInteger()
    private val drawn = AtomicInteger()
    private var lastDrawn: androidx.compose.ui.graphics.ImageBitmap? = null
    fun markDrawn(bitmap: androidx.compose.ui.graphics.ImageBitmap) {
        if (lastDrawn !== bitmap) {
            lastDrawn = bitmap
            drawn.incrementAndGet()
        }
    }
    private var pendingQuality: DesktopQuality? = null
    @Synchronized internal fun prepareVideo() {
        adjustable = true
        if (autoRate == 0) autoRate = ceiling()
        // Every QAV2 connection starts at 1080p60, including recovery.
        pendingQuality = quality.takeUnless { it == DesktopQuality() }
    }
    @Synchronized fun changeQuality(value: DesktopQuality) {
        if (!adjustable || closed) return
        if (value != quality) save(value)
        quality = value
        pendingQuality = value
    }
    @Synchronized internal fun negotiate(header: ByteArray) {
        require(header.size == 8 || (header.size == 12 && header.copyOfRange(8,12).decodeToString() == "QF01"))
        adjustable = header.size == 12
    }
    var status by mutableStateOf("正在连接电脑…")
    var ended by mutableStateOf(false)
    private fun phase(event: DiagnosticEvent, message: String) {
        status = message
        DeviceDiagnostics.record(event, peerId = peerId)
    }
    fun fail(message: String, reason: DiagnosticReason) {
        if (closed) return
        status = message
        DeviceDiagnostics.record(DiagnosticEvent.DESKTOP_FAILED, reason, DiagnosticLevel.WARNING, peerId)
    }
    var image by mutableStateOf<androidx.compose.ui.graphics.ImageBitmap?>(null)
    var control by mutableStateOf(false)
    private val queue = ArrayBlockingQueue<String>(128)
    var pointer by mutableStateOf(Offset(.5f,.5f))
        private set
    private var pendingMove: Offset? = null
    private fun mouse(action: String, p: Offset) =
        "$action:${(p.x*65535).roundToInt()}:${(p.y*65535).roundToInt()}"

    @Synchronized fun move(delta: Offset) {
        if (!control || closed) return
        val target = pointer + delta
        pointer = Offset(target.x.coerceIn(0f,1f),target.y.coerceIn(0f,1f))
        pendingMove = pointer
    }
    var dragging by mutableStateOf(false)
        private set
    @Synchronized fun beginDrag(): Boolean {
        // Reserve a release slot even if the keyboard fills the queue mid-gesture.
        if (!control || closed || dragging || queue.remainingCapacity() < 2) return false
        queue.add(mouse("dragStart",pointer))
        pendingMove = null
        dragging = true
        return true
    }
    @Synchronized fun endDrag() {
        if (!dragging) return
        dragging = false
        pendingMove = null
        if (!closed) queue.add(mouse("dragEnd",pointer))
    }
    @Synchronized fun click(action: String) {
        if (dragging) return
        if (send(mouse(action,pointer))) pendingMove = null
    }
    @Synchronized internal fun nextCommand(): String {
        pendingQuality?.let { pendingQuality = null; return it.command() }
        val first = queue.poll()
        if (first != null) {
            if (!first.startsWith("text:")) return first
            val text = StringBuilder(first)
            var bytes = first.toByteArray().size
            while (true) {
                val next = queue.peek()?.takeIf { it.startsWith("text:") } ?: break
                val count = next.toByteArray().size - 5
                if (bytes + count > 773) break
                bytes += count
                text.append(queue.remove().substring(5))
            }
            return text.toString()
        }
        val move = pendingMove ?: return "frame"
        pendingMove = null
        return mouse("move",move)
    }
    @Synchronized private fun syncPointer(remote: Offset) {
        if (pendingMove == null && queue.isEmpty()) pointer = remote
    }
    @Volatile private var socket: Socket? = null
    @Volatile private var closed = false
    fun stop() { closed = true; runCatching { socket?.close() } }
    fun send(action: String) = sendAll(listOf(action))
    @Synchronized fun sendAll(actions: List<String>): Boolean {
        if (!control || closed || actions.size > queue.remainingCapacity() - (if (dragging) 1 else 0)) return false
        queue.addAll(actions)
        return true
    }
    fun stream(connection: Socket, channel: DevicePairingProtocol.Result, allowed: () -> Boolean) {
        socket = connection
        if (closed || !allowed()) return fail("设备关系已变化，请检查亲密设备", DiagnosticReason.PERMISSION_REVOKED)
        phase(DiagnosticEvent.DESKTOP_REQUEST,"等待电脑确认…")
        connection.tcpNoDelay = true
        connection.soTimeout = 35000
        channel.sendMessage(connection, "remote.desktop.v3".toByteArray())
        val mode = channel.receiveMessage(connection).decodeToString()
        when (mode) {
            "control", "view" -> phase(DiagnosticEvent.DESKTOP_APPROVED,"已授权，正在获取主屏…")
            "busy" -> return fail("电脑已有共享会话，请先结束原会话",DiagnosticReason.CHANNEL_BUSY)
            "reject" -> return fail("电脑拒绝、锁屏或确认超时",DiagnosticReason.SYSTEM_BLOCKED)
            else -> return fail(when {
                mode.contains("commands_disabled") -> "请在电脑端开启「允许亲密设备发起局域网查询」"
                mode.contains("permission_denied") -> "请检查电脑端的亲密设备关系"
                else -> "电脑不支持新版远控，请更新电脑端"
            }, DiagnosticReason.PROTOCOL)
        }
        connection.soTimeout = 6000
        val firstHeader:ByteArray?=null
        var retriedSetup = false
        while(!wantJpeg && allowed() && !closed) {
            val socketVideo=runCatching { java.net.DatagramSocket(0,connection.localAddress) }.getOrNull()
            if(socketVideo==null){
                offerJpeg=true
                return fail("手机无法打开 UDP 视频通道",DiagnosticReason.NETWORK)
            }
            socketVideo.use { udp ->
                runCatching { udp.receiveBufferSize=4*1024*1024 }
                channel.sendMessage(connection,ByteBuffer.allocate(6).put("QAV2".toByteArray()).putShort(udp.localPort.toShort()).array())
                val reply=channel.receiveMessage(connection)
                if(reply.size!=42 || reply.copyOfRange(0,4).decodeToString()!="QAV2"){
                    offerJpeg=true
                    if (reply.contentEquals("NOHW".toByteArray())) {
                        DeviceDiagnostics.record(DiagnosticEvent.DESKTOP_UDP_UNAVAILABLE,
                            DiagnosticReason.NETWORK, DiagnosticLevel.WARNING, peerId)
                        if (!retriedSetup && recovery == 0) {
                            retriedSetup = true
                            stable = false
                            return@use
                        }
                    }
                    return fail(if(reply.contentEquals("NOHW".toByteArray())) "电脑暂时无法开启硬件编码或 UDP 通道" else "请更新电脑端，或选择 JPEG 兼容模式",DiagnosticReason.PROTOCOL)
                }
                val offer=ByteBuffer.wrap(reply,4,38)
                val key=ByteArray(32)
                offer.get(key)
                val port=offer.short.toInt() and 65535
                val video=DesktopAvc(udp,key,this)
                try {
                    udp.connect(connection.inetAddress,port)
                    retriedSetup = false
                    offerJpeg = false
                    DeviceDiagnostics.record(DiagnosticEvent.DESKTOP_UDP_READY, peerId = peerId)
                } catch (_:Exception) { video.failed=true }
                if(videoLoop(video,offer,connection,channel,allowed,mode)) wantJpeg=true
            }
            if(closed || !allowed()) return
            if(!wantJpeg) {
                DeviceDiagnostics.record(DiagnosticEvent.DESKTOP_UDP_RETRY, peerId = peerId)
                if(stable) recovery=0
                if(++recovery>2) {
                    offerJpeg=true
                    return fail("硬件视频通道重建两次仍未恢复。可重试或改用兼容模式。",DiagnosticReason.NETWORK)
                }
                if(manualRate==0) autoRate=maxOf(10,autoRate*3/4)
                status=if (retriedSetup) "正在重试电脑硬件编码和 UDP 通道…" else "正在恢复 H.264 视频 · $recovery/2"
                Thread.sleep(250L*recovery)
            }
        }
        if(closed || !allowed()) return
        phase(DiagnosticEvent.DESKTOP_JPEG, "正在启动 JPEG 兼容模式…")
        mbps=0
        controlMs=-1
        actualFps=0
        if(adjustable) changeQuality(quality)
        channel.sendMessage(connection, "frame:profiles".toByteArray())
        val input = java.io.DataInputStream(connection.getInputStream())
        val scratch = ByteArray(32784)
        val frames = DesktopFrames()
        val failure = AtomicReference<Exception?>()
        val decoder = kotlin.concurrent.thread(name="DesktopJPEG") {
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            try {
                while (!closed && !Thread.currentThread().isInterrupted) {
                    val slot = frames.take()
                    try {
                        BitmapFactory.decodeByteArray(slot.bytes,0,slot.size,bounds)
                        require(bounds.outWidth in 1..2560 && bounds.outHeight in 1..2560 && bounds.outMimeType == "image/jpeg")
                        val bitmap = requireNotNull(BitmapFactory.decodeByteArray(slot.bytes,0,slot.size))
                        if (closed || Thread.currentThread().isInterrupted) break
                        val first = image == null
                        image = bitmap.asImageBitmap()
                        dimensions = IntSize(bitmap.width, bitmap.height)
                        decoded.incrementAndGet()
                        if (first) {
                            control = mode == "control"
                            phase(DiagnosticEvent.DESKTOP_FIRST_FRAME, if (control) "滑动移动 · 轻点左键 · 连点双击" else "仅观看")
                        }
                    } finally { frames.release(slot) }
                }
            } catch (_: InterruptedException) {
                // Session ended.
            } catch (e: Exception) {
                failure.set(e)
                runCatching { connection.close() }
            }
        }
        try {
            receiveFrames(connection,channel,allowed,input,scratch,frames,firstHeader)
        } catch (e: Exception) {
            throw failure.get() ?: e
        } finally {
            decoder.interrupt()
            decoder.join()
        }
        if (!closed) fail("远控授权已失效", DiagnosticReason.PERMISSION_REVOKED)
    }

    private fun receiveFrames(connection: Socket, channel: DevicePairingProtocol.Result, allowed: () -> Boolean,
                              input: java.io.DataInputStream, scratch: ByteArray, frames: DesktopFrames, firstHeader:ByteArray?) {
        var initial = true
        var count = 0
        var payloadBytes=0L
        var since = System.nanoTime()
        while (!closed && allowed()) {
            val header = if(initial && firstHeader!=null) firstHeader else channel.receiveMessage(connection)
            if (initial) negotiate(header) else require(header.size == 8)
            val data = ByteBuffer.wrap(header)
            val size = data.int
            syncPointer(Offset((data.short.toInt() and 65535)/65535f,(data.short.toInt() and 65535)/65535f))
            require(size in 0..8_000_000 && (size != 0 || !initial))
            initial = false
            val now = System.nanoTime()
            if (now - since >= 1_000_000_000L) {
                val rate = 1e9 / (now - since)
                receivedFps = (count * rate).roundToInt()
                mbps=(payloadBytes*rate*8/1e6).roundToInt()
                payloadBytes=0
                decodedFps = (decoded.getAndSet(0) * rate).roundToInt()
                actualFps = (drawn.getAndSet(0) * rate).roundToInt()
                count = 0
                since = now
            }
            // One request ahead: upstream input travels while the payload is arriving.
            if (closed || !allowed()) break
            channel.sendMessage(connection, nextCommand().toByteArray())
            if (size == 0) continue
            val slot = frames.acquire(size)
            channel.receiveScreenFrame(input, scratch, slot.bytes, size)
            payloadBytes+=size
            frames.publish(slot)
            count++
        }
    }
}

@Composable
internal fun DesktopPanel(peer: PairedDevice, session: DeviceDiscoverySession, close: () -> Unit) {
    var attempt by remember { mutableIntStateOf(0) }
    var jpeg by remember(peer.id) { mutableStateOf(false) }
    val context = androidx.compose.ui.platform.LocalContext.current
    val viewer = remember(peer.id,attempt) {
        val prefs = context.getSharedPreferences("desktop_quality",android.content.Context.MODE_PRIVATE)
        DesktopViewer(peer.id,jpeg,DesktopQuality.restore(prefs.getString(peer.id,null))) {
            prefs.edit().putString(peer.id,"${it.width}:${it.fps}").apply()
        }
    }
    val owner = LocalLifecycleOwner.current
    DisposableEffect(viewer, owner) {
        val observer = LifecycleEventObserver { _, event -> if (event == Lifecycle.Event.ON_STOP) { viewer.stop(); close() } }
        owner.lifecycle.addObserver(observer)
        onDispose { owner.lifecycle.removeObserver(observer); viewer.stop() }
    }
    LaunchedEffect(viewer) {
        DeviceDiagnostics.record(DiagnosticEvent.DESKTOP_CONNECT, peerId=peer.id)
        try { withContext(Dispatchers.IO) { session.controlDesktop(peer,viewer) } }
        catch (e: kotlinx.coroutines.CancellationException) { throw e }
        catch (e: Exception) {
            viewer.fail(when (e.message) {
                "device_unreachable" -> "未找到电脑地址，正在刷新，请重试"
                "command_channel_unavailable" -> "设备通道繁忙，请稍后重试"
                "peer_identity_mismatch" -> "电脑身份不匹配，已停止连接"
                else -> if (viewer.image != null) "桌面共享已结束" else viewer.status.removeSuffix("…") + "失败"
            }, DeviceDiagnostics.failureReason(e))
        }
        finally { viewer.control = false; viewer.image = null; viewer.stop(); viewer.ended = true }
    }
    DesktopControls(peer.name, viewer, close) { compatibility -> jpeg=compatibility; attempt++ }
}
