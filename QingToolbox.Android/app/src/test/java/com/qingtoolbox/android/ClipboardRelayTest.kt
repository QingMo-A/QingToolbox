package com.qingtoolbox.android

import org.junit.Assert.*
import org.junit.Test

class ClipboardRelayTest {
    @Test fun onlyIntimateByDefault() {
        val peer = PairedDevice("id","discovery","Desktop","windows")
        assertFalse(ClipboardRelay.allowedPeer(null))
        assertFalse(ClipboardRelay.allowedPeer(peer))
        assertTrue(ClipboardRelay.allowedPeer(peer.copy(intimate = true)))
        assertFalse(ClipboardRelay.allowedPeer(peer.copy(intimate = true, clipboardRelay = false)))
    }
    @Test fun wireMatchesWindows() {
        val max = byteArrayOf(81,67,76,49,0,1,0,0)
        assertArrayEquals(max, ClipboardRelay.offer(65536))
        assertEquals(65536, ClipboardRelay.size(max))
        for (n in listOf(0, -1, 65537)) assertThrows(IllegalArgumentException::class.java) { ClipboardRelay.offer(n) }
        for (packet in listOf(max.copyOf(7),max.copyOf(9),ByteArray(8),max.clone().apply { this[7]=1 }))
            assertThrows(IllegalArgumentException::class.java) { ClipboardRelay.size(packet) }
    }
    @Test fun textOnly() {
        assertTrue(ClipboardRelay.usable("你好\nhttps://example.org/🌈"))
        assertTrue(ClipboardRelay.usable("a".repeat(65536)))
        for (text in listOf("","  ","123456","验证码：12345","file:///tmp/a","a\u0000b","语".repeat(22000)))
            assertFalse(ClipboardRelay.usable(text))
    }
}
