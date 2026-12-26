package com.qingtoolbox.android

import androidx.compose.ui.geometry.Offset
import org.junit.Assert.*
import org.junit.Test

class DesktopToolsTest {
    @Test fun dragTracksPointerAndReservesRelease() {
        val viewer = DesktopViewer("test")
        assertFalse(viewer.beginDrag())
        viewer.control = true
        assertTrue(viewer.beginDrag())
        assertFalse(viewer.beginDrag())
        assertEquals("dragStart:32768:32768",viewer.nextCommand())
        viewer.move(Offset(.5f,0f))
        assertEquals("move:65535:32768",viewer.nextCommand())
        viewer.move(Offset(0f,-.5f))
        viewer.click("tap")
        assertTrue(viewer.sendAll(List(127) { "key:0:13" }))
        assertFalse(viewer.send("key:0:13"))
        viewer.endDrag()
        viewer.endDrag()
        repeat(127) { assertEquals("key:0:13",viewer.nextCommand()) }
        assertEquals("dragEnd:65535:0",viewer.nextCommand())
        assertEquals("frame",viewer.nextCommand())
    }
    @Test fun qualityPersistsEachChangeAndReappliesAfterRecovery() {
        val stored = mutableListOf<DesktopQuality>()
        val viewer = DesktopViewer("pc",initial=DesktopQuality.restore("1920:120")) { stored.add(it) }
        viewer.prepareVideo()
        assertEquals("quality:1920:120",viewer.nextCommand())
        viewer.changeQuality(DesktopQuality(2560,120))
        viewer.changeQuality(DesktopQuality(2560,90))
        assertEquals(listOf(DesktopQuality(2560,120),DesktopQuality(2560,90)),stored)
        assertEquals("quality:2560:90",viewer.nextCommand())
        viewer.prepareVideo()
        assertEquals("quality:2560:90",viewer.nextCommand())
        assertEquals(2,stored.size)
        for (bad in listOf(null,"","1920:404","2560:abc","0:60"))
            assertEquals(DesktopQuality(),DesktopQuality.restore(bad))
    }
    @Test fun automaticControlRequiresAllPrerequisites() {
        for (mask in 0..31) {
            fun bit(n:Int) = mask and (1 shl n) != 0
            val gate = remoteGate(bit(0), bit(1), !bit(2), bit(3), bit(4))
            assertEquals(mask == 31, gate == RemoteGate.READY)
            if (!bit(0) || !bit(1)) assertEquals(RemoteGate.MANUAL, gate)
        }
    }
    @Test fun fullScreenPreservesAspectAndAllowsPanningToBothEdges() {
        val view = androidx.compose.ui.unit.IntSize(2400,1080)
        val fit = desktopFit(view,1920,1080,false).bounds(view,1920,1080)
        assertEquals(240,fit.left)
        val fill = desktopFit(view,1920,1080,true)
        val rect = fill.bounds(view,1920,1080)
        assertEquals(0,rect.left)
        assertEquals(2400,rect.width)
        assertEquals(1350,rect.height)
        fun pan(y:Float) = fill.transform(Offset.Zero,Offset(0f,y),1f,
            Offset(2400f,1080f),Offset(1920f,1080f)).bounds(view,1920,1080)
        assertEquals(0,pan(500f).top)
        assertEquals(1080,pan(-500f).bottom)
    }
    @Test fun videoRateRespondsToGapsThenRecoversGradually() {
        val budget=VideoBudget()
        assertEquals(18,budget.sample(24,24,96,4))
        repeat(4) { assertEquals(18,budget.sample(18,24,120,0)) }
        assertEquals(20,budget.sample(18,24,120,0))
        assertEquals(10,budget.sample(10,24,1,4))
        repeat(6) { assertEquals(10,budget.sample(10,24,0,0)) }
    }
    @Test fun windowsVideoPacketAuthenticatesAndRejectsReplay() {
        val packet="00000001000000010000000591fcdc778a65a59aa26e226bee42865152b437ce3d".chunked(2).map { it.toInt(16).toByte() }.toByteArray()
        val receiver=AvcPackets(ByteArray(32){7})
        val damaged=packet.clone()
        damaged[12]=1
        receiver.accept(damaged,damaged.size) { _,_->fail() }
        var count=0
        repeat(2) {
            receiver.accept(packet,packet.size) { data,n ->
                assertArrayEquals(byteArrayOf(0,0,0,1,103),data.copyOf(n))
                count++
            }
        }
        assertEquals(1,count)
    }
    @Test fun latestFrameReplacesWaitingButNeverOverwritesDecoder() {
        val frames = DesktopFrames()
        frames.publish(frames.acquire(50))
        val decoding = frames.take()
        decoding.bytes[0] = 42
        repeat(1000) { i ->
            val slot = frames.acquire(i+1)
            slot.bytes[0] = 0
            frames.publish(slot)
        }
        assertEquals(42,decoding.bytes[0].toInt())
        assertEquals(1000,frames.take().size)
        frames.release(decoding)
    }
    @Test fun qualityNegotiationDoesNotBreakOldPcsOrConsumeInput() {
        val viewer = DesktopViewer("test")
        viewer.negotiate(ByteArray(8))
        viewer.changeQuality(DesktopQuality(2560,120))
        assertEquals("frame", viewer.nextCommand())
        viewer.negotiate(ByteArray(8) + "QF01".toByteArray())
        viewer.changeQuality(DesktopQuality(1280,90))
        viewer.changeQuality(DesktopQuality(2560,120))
        assertEquals("quality:2560:120",viewer.nextCommand())
        assertEquals("frame",viewer.nextCommand())
        assertFalse(viewer.control)
        assertTrue(runCatching { viewer.negotiate(ByteArray(12)) }.isFailure)
        assertTrue(runCatching { DesktopQuality(3840,0) }.isFailure)
    }
    @Test fun composingDoesNotLeakOrDuplicate() {
        val sent = mutableListOf<String>()
        val ime = RemoteComposition { sent.add(it) }
        ime.compose("ni")
        ime.delete(1) { sent.add("del") }
        assertTrue(sent.isEmpty())
        ime.commit("你")
        ime.finish()
        ime.compose("好")
        ime.finish()
        ime.delete(1) { sent.add("del") }
        assertEquals(listOf("你","好","del"),sent)
    }
    @Test fun textCoalescesButNeverCrossesKeys() {
        val viewer = DesktopViewer("test")
        viewer.control = true
        viewer.sendAll(listOf("text:你","text:好","key:0:13","text:🌙"))
        assertEquals("text:你好",viewer.nextCommand())
        assertEquals("key:0:13",viewer.nextCommand())
        assertEquals("text:🌙",viewer.nextCommand())
        viewer.click("tap")
        viewer.click("tap")
        repeat(2) { assertEquals("tap:32768:32768",viewer.nextCommand()) }
    }
    @Test fun trackpadClampsAndViewOnlyCannotMove() {
        val viewer = DesktopViewer("test")
        viewer.move(Offset(2f,-2f))
        assertEquals(Offset(.5f,.5f),viewer.pointer)
        viewer.control = true
        viewer.move(Offset(2f,-2f))
        assertEquals(Offset(1f,0f),viewer.pointer)
        viewer.stop()
        viewer.move(Offset(-1f,1f))
        assertEquals(Offset(1f,0f),viewer.pointer)
    }
    @Test fun rotatedViewportUsesFreshBounds() {
        val zoom = DesktopZoom()
        for ((w,h) in listOf(1080 to 2100, 2100 to 1080, 1080 to 2100)) {
            val rect = zoom.bounds(androidx.compose.ui.unit.IntSize(w,h),1024,576)
            assertTrue(kotlin.math.abs(rect.left+rect.right-w)<=1)
            assertTrue(kotlin.math.abs(rect.top+rect.bottom-h)<=1)
            assertEquals("32767:32767",desktopPoint(rect.width/2f,rect.height/2f,rect.width,rect.height,rect.width,rect.height))
        }
    }
    @Test fun splitClipboardWithoutBreakingUnicode() {
        val value = "字".repeat(255) + "🌙\r\nabc"
        val parts = desktopText(value)!!
        assertTrue(parts.all { it.removePrefix("text:").toByteArray().size <= 768 })
        assertEquals(value.replace("\r\n","\n"), parts.joinToString("") { it.removePrefix("text:").toByteArray().decodeToString() })
        assertNull(desktopText("a".repeat(4097)))
        assertNull(desktopText("a\u0000b"))
    }
    @Test fun zoomAndWheel() {
        val view = Offset(800f,600f)
        val image = Offset(800f,400f)
        val zoom = DesktopZoom().transform(Offset(100f,0f),Offset.Zero,2f,view,image)
        assertEquals(-100f, zoom.pan.x, 0.01f)
        assertEquals(DesktopZoom(), zoom.transform(Offset.Zero,Offset.Zero,0.4f,view,image))
        assertTrue(wheelGesture(Offset.Zero,Offset(2f,45f),10f))
        assertFalse(wheelGesture(Offset(0f,30f),Offset(0f,45f),10f))
        assertNull(desktopPoint(50f,50f,800,600,800,400))
    }
}
