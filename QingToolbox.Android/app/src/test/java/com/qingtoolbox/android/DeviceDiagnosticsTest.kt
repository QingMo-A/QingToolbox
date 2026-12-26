package com.qingtoolbox.android

import java.io.File
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class DeviceDiagnosticsTest {
    @Test fun timedMetadataKeepsOldLogsReadableAndRejectsInvalidDurations() {
        val old = entry()
        assertEquals(old, DeviceDiagnosticEntry.parse(old.line()))
        val timed = old.copy(event = DiagnosticEvent.SECURE_HANDSHAKE_SUCCEEDED, durationMs = 4321)
        assertEquals(timed, DeviceDiagnosticEntry.parse(timed.line()))
        assertNull(DeviceDiagnosticEntry.parse(timed.line().replace("durationMs=4321", "durationMs=-1")))
        assertNull(DeviceDiagnosticEntry.parse(timed.line().replace("durationMs=4321", "durationMs=86400001")))
        assertNull(DeviceDiagnosticEntry.parse(timed.line() + "\tbody=secret"))
    }
    @Test fun transportFailuresHaveTypedReasonsWithoutPersistingExceptionText() {
        assertEquals(DiagnosticReason.CONNECT_TIMEOUT, DeviceDiagnostics.failureReason(java.net.SocketTimeoutException("private endpoint")))
        assertEquals(DiagnosticReason.CONNECTION_REFUSED, DeviceDiagnostics.failureReason(java.net.ConnectException("Connection refused")))
        assertEquals(DiagnosticReason.NETWORK_UNREACHABLE, DeviceDiagnostics.failureReason(java.net.NoRouteToHostException()))
        assertEquals(DiagnosticReason.CONNECTION_RESET, DeviceDiagnostics.failureReason(java.net.SocketException("Connection reset")))
        val value = entry().copy(event = DiagnosticEvent.ENDPOINT_AUTHENTICATED, reason = DiagnosticReason.CONNECT_TIMEOUT)
        assertEquals(value, DeviceDiagnosticEntry.parse(value.line()))
    }
    @get:Rule val temporary = TemporaryFolder()
    private fun entry() = DeviceDiagnosticEntry("2026-10-03T12:00:00Z", DiagnosticLevel.INFO,
        DiagnosticEvent.NOTIFICATION_QUEUED, DiagnosticReason.NONE,
        DeviceDiagnostics.token("peer-secret"), DeviceDiagnostics.token("request"), DeviceDiagnostics.token("com.example"))

    @Test fun approvedMetadataRoundTripsWithoutRawIdentifiers() {
        val line = entry().line()
        assertEquals(entry(), DeviceDiagnosticEntry.parse(line))
        assertFalse(line.contains("peer-secret"))
        assertFalse(line.contains("com.example"))
        assertEquals("1f58b9145b24", DeviceDiagnostics.token("request"))
        assertNull(DeviceDiagnosticEntry.parse(line.replace("peer=${entry().peer}", "peer=private body")))
        assertNull(DeviceDiagnosticEntry.parse(line.replace("event=", "invalid=")))
        assertNull(DeviceDiagnosticEntry.parse(line + "\tbody=message"))
    }

    @Test fun journalRotatesReloadsAndClearsBothFiles() {
        val file = File(temporary.root, "devices.log")
        val journal = DeviceDiagnosticJournal(file, 700)
        repeat(30) { journal.append(entry()) }
        assertTrue(file.length() <= 700)
        assertTrue(File(temporary.root, "devices.log.1").length() <= 700)
        assertTrue(journal.read().isNotEmpty())
        assertTrue(journal.read().size < 30)
        journal.clear()
        assertTrue(journal.read().isEmpty())
    }

    @Test fun recoveryDiagnosticsRoundTripWithOnlyEndpointFingerprints() {
        listOf(DiagnosticEvent.RESOLVE_STARTED, DiagnosticEvent.RESOLVE_FAILED,
            DiagnosticEvent.RESOLVE_TIMEOUT, DiagnosticEvent.DISCOVERY_REFRESH,
            DiagnosticEvent.ENDPOINT_CONNECT_FAILED, DiagnosticEvent.HANDSHAKE_TRANSPORT_FAILED,
            DiagnosticEvent.MANAGEMENT_ACK_FAILED, DiagnosticEvent.INCOMING_MANAGEMENT_FAILED).forEach { event ->
            val value = entry().copy(event = event, reason = DiagnosticReason.NSD_BUSY,
                source = DeviceDiagnostics.token("192.168.1.3:42577"))
            assertEquals(value, DeviceDiagnosticEntry.parse(value.line()))
            assertFalse(value.line().contains("192.168.1.3"))
        }
    }

    @Test fun selfFilterAllowsOnlyMarkedDebugAndStillRejectsOngoingAndSummary() {
        assertEquals(DiagnosticReason.SELF_NOTIFICATION, notificationSkipReason(true, false, false, false))
        assertNull(notificationSkipReason(true, true, false, false))
        assertNull(notificationSkipReason(false, false, false, false))
        assertEquals(DiagnosticReason.ONGOING, notificationSkipReason(true, true, false, true))
        assertEquals(DiagnosticReason.GROUP_SUMMARY, notificationSkipReason(true, true, true, false))
        val trace = "a".repeat(32)
        assertEquals(trace, debugNotificationTrace("qingtoolbox-debug", trace))
        assertNull(debugNotificationTrace("device-link", trace))
        assertNull(debugNotificationTrace("qingtoolbox-debug", "invalid"))
        assertNotEquals(DeviceDiscoveryProtocol.newId(), DeviceDiscoveryProtocol.newId())
    }
}
