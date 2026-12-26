package com.qingtoolbox.android

import org.junit.Assert.*
import org.junit.Test

class InputPacketsTest {
    @Test fun splitUtf8AndMultipleCommits() {
        val packets = InputPackets()
        val text = "中文🌙\r\n".repeat(500)
        val data = text.toByteArray()
        for (i in data.indices step 1007) {
            val end = minOf(i + 1007, data.size)
            val result = packets.append(byteArrayOf(if (end == data.size) 5 else 4) + data.copyOfRange(i, end))
            if (end == data.size) assertEquals(text.replace("\r\n", "\n"), result) else assertNull(result)
        }
        assertEquals("abc", packets.append(byteArrayOf(5) + "abc".toByteArray()))
    }
    @Test fun invalidFramesAreNotCommitted() {
        for (packet in listOf(byteArrayOf(5), byteArrayOf(5, -1), byteArrayOf(1, 1), ByteArray(1009))) {
            assertTrue(runCatching { InputPackets().append(packet) }.isFailure)
        }
        val packets = InputPackets()
        assertTrue(runCatching { repeat(66) { packets.append(byteArrayOf(4) + ByteArray(1007)) } }.isFailure)
    }
}
