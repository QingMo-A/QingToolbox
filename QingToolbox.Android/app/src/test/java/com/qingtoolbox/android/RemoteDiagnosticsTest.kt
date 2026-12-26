package com.qingtoolbox.android

import org.junit.Assert.*
import org.junit.Test

class RemoteDiagnosticsTest {
    private val pc = PairedDevice("pc", "id", "desktop", "windows", intimate = true)
    @Test fun explicitIndependentGrants() {
        val read = pc.copy(diagnostics = true)
        for (method in RemoteDiagnostics.methods) {
            assertFalse(RemoteDiagnostics.allowed(pc, method))
            assertFalse(RemoteDiagnostics.allowed(read.copy(intimate = false), method))
            assertFalse(RemoteDiagnostics.allowed(read.copy(platform = "android"), method))
            assertEquals(method != RemoteDiagnostics.REFRESH, RemoteDiagnostics.allowed(read, method))
            assertEquals(method == RemoteDiagnostics.REFRESH, RemoteDiagnostics.allowed(pc.copy(refreshAllowed = true), method))
        }
    }
    @Test fun boundedFramesPreserveSnapshot() {
        val entries = List(256) { DeviceDiagnosticEntry("2026-01-01T00:00:00Z", DiagnosticLevel.INFO,
            DiagnosticEvent.LOG_READ, DiagnosticReason.NONE, durationMs = it.toLong()) }
        val chunks = RemoteDiagnostics.frames(entries, 256)
        assertTrue(chunks.size in 2..256)
        val text = chunks.mapIndexed { index, frame ->
            assertTrue(frame.toByteArray().size <= 1008)
            val result = MobileJson.parse(frame).field("result")
            assertEquals(index < chunks.lastIndex, result.field("more")?.asBoolOrNull())
            result.stringField("chunk")!!
        }.joinToString("")
        assertEquals(entries.map { it.line() }, text.lines().drop(1))
        assertTrue(RemoteDiagnostics.frames(entries, 1).single().contains("durationMs=255"))
    }
}
