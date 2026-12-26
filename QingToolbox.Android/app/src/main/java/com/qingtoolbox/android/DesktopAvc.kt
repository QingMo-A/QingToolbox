package com.qingtoolbox.android

import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.media.MediaFormat
import android.view.Surface
import android.os.Build
import androidx.compose.ui.unit.IntSize
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.SocketTimeoutException
import java.nio.ByteBuffer
import javax.crypto.Cipher
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec
import java.util.concurrent.atomic.AtomicInteger

internal class AvcPackets(secret: ByteArray, private val minId: Int = 0) {
    private val key = SecretKeySpec(secret,"AES")
    private val cipher = Cipher.getInstance("AES/GCM/NoPadding")
    private val seen = BooleanArray(1725)
    private var current = minId
    private var total = 0
    private var fragments = 0
    private var bytes = ByteArray(0)
    var lost = true
    var gaps = 0
    var completed = minId
        private set

    fun accept(packet: ByteArray, length: Int, consume: (ByteArray,Int)->Unit) {
        if (length !in 29..1188 || length>packet.size) return
        val head = ByteBuffer.wrap(packet)
        val id = head.int
        val index = head.short.toInt() and 65535
        val count = head.short.toInt() and 65535
        val size = head.int
        if (id <= completed || id < current || size !in 1..2_000_000 || count != (size+1159)/1160 ||
            index >= count || length != 28+minOf(1160,size-index*1160)) return
        if (current==id && (seen[index] || size!=total)) return
        cipher.init(Cipher.DECRYPT_MODE,key,GCMParameterSpec(128,packet,0,12))
        val payload = try { cipher.doFinal(packet,12,length-12) } catch (_: javax.crypto.BadPaddingException) { return }
        if (id!=current) {
            if (id!=completed+1) lost=true
            current=id
            fragments=0
            total=size
            seen.fill(false)
            if (bytes.size<size) bytes=ByteArray(maxOf(size,256*1024))
        }
        payload.copyInto(bytes,index*1160)
        seen[index]=true
        if (++fragments==count) {
            gaps=id-completed-1
            completed=id
            consume(bytes,size)
        }
    }
}

internal class DesktopAvc(val udp: DatagramSocket, val secret: ByteArray, val viewer: DesktopViewer) {
    @Volatile var surface: Surface? = null
    @Volatile var failed=false
    @Volatile var requestKey=true
    @Volatile private var running=true
    @Volatile private var config=Config(IntSize.Zero,0)
    val received=AtomicInteger()
    val missed=AtomicInteger()
    val decoded=AtomicInteger()
    val rendered=AtomicInteger()
    val bytes=AtomicInteger()
    @Volatile var hasVideo=false
    private var worker: Thread?=null
    private class Config(val size:IntSize,val minId:Int)
    fun reset(size:IntSize,minId:Int){
        config=Config(size,minId)
        requestKey=true
        hasVideo=false
        viewer.videoSize(size)
    }
    fun start(){
        worker=kotlin.concurrent.thread(name="DesktopAVC") {
            try {
                udp.soTimeout=5
                val buffer=ByteArray(1200)
                val packet=DatagramPacket(buffer,buffer.size)
                var waiting=System.nanoTime()
                while (running) {
                    val target=surface
                    if(target==null || !target.isValid) {
                        if(System.nanoTime()-waiting>2_500_000_000L) error("surface unavailable")
                        Thread.sleep(10)
                        continue
                    }
                    decode(target,config,packet)
                    waiting=System.nanoTime()
                }
            } catch (_:Exception) { if(running) failed=true }
        }
    }
    fun stop(){
        running=false
        udp.close()
        worker?.join(800)
    }
    private fun decode(target:Surface,c:Config,packet:DatagramPacket) {
        val format=MediaFormat.createVideoFormat("video/avc",c.size.width,c.size.height)
        val name=MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.firstOrNull {
            !it.isEncoder && it.supportedTypes.any { it.equals("video/avc",true) } &&
                (if(Build.VERSION.SDK_INT>=29) it.isHardwareAccelerated else !it.name.startsWith("OMX.google.")) &&
                it.getCapabilitiesForType("video/avc").videoCapabilities.isSizeSupported(c.size.width,c.size.height)
        }?.name ?: error("no AVC decoder")
        val codec=MediaCodec.createByCodecName(name)
        try {
            if(Build.VERSION.SDK_INT>=30 && codec.codecInfo.getCapabilitiesForType("video/avc")
                    .isFeatureSupported(MediaCodecInfo.CodecCapabilities.FEATURE_LowLatency)) format.setInteger(MediaFormat.KEY_LOW_LATENCY,1)
            codec.configure(format,target,null,0)
            codec.setOnFrameRenderedListener({ _,_,_ -> rendered.incrementAndGet(); hasVideo=true }, android.os.Handler(android.os.Looper.getMainLooper()))
            codec.start()
            val info=MediaCodec.BufferInfo()
            val packets=AvcPackets(secret,c.minId)
            requestKey=true
            var last=System.nanoTime()
            while(running && surface===target && target.isValid && config===c) {
                packet.length=packet.data.size
                val got=try { udp.receive(packet); true } catch (_:SocketTimeoutException) { false }
                if(got) {
                    bytes.addAndGet(packet.length)
                    packets.accept(packet.data,packet.length) { data,n ->
                        received.incrementAndGet()
                        missed.addAndGet(packets.gaps)
                        // NVENC repeats SPS/PPS on every IDR; never feed a broken prediction chain.
                        if(packets.lost && (n<5 || data[4].toInt() and 31 != 7)) {
                            requestKey=true
                            return@accept
                        }
                        val i=codec.dequeueInputBuffer(1000)
                        if(i<0) {
                            packets.lost=true
                            requestKey=true
                            return@accept
                        }
                        requireNotNull(codec.getInputBuffer(i)).apply { clear(); put(data,0,n) }
                        codec.queueInputBuffer(i,0,n,System.nanoTime()/1000,0)
                        packets.lost=false
                        requestKey=false
                    }
                }
                if(got && packets.completed!=0 && packets.lost) requestKey=true
                while(true){
                    val index=codec.dequeueOutputBuffer(info,0)
                    if(index==MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) continue
                    if(index<0) break
                    decoded.incrementAndGet()
                    codec.releaseOutputBuffer(index,true)
                    last=System.nanoTime()
                }
                if(System.nanoTime()-last>1_500_000_000L) requestKey=true
                if(System.nanoTime()-last>4_000_000_000L) error("video timeout")
            }
        } finally { codec.release() }
    }
}
