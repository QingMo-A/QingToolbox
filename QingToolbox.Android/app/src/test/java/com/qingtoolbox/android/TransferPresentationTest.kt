package com.qingtoolbox.android

import org.junit.Assert.*
import org.junit.Test
import java.util.Locale

class TransferPresentationTest {
    @Test fun byteUnitsMatchTheWindowsShellIncludingRoundedBoundaries() {
        val cases = listOf(0L to "0 B", 1L to "1 B", 1023L to "1023 B", 1024L to "1 KB",
            1536L to "1.5 KB", 1048576L to "1 MB", 1234567L to "1.18 MB", 1048575L to "1 MB",
            1073741824L to "1 GB", 8589934592L to "8 GB", 1099511627776L to "1 TB", -1L to "0 B")
        cases.forEach { (bytes, expected) -> assertEquals(expected, formatTransferFileSize(bytes)) }
    }
    @Test fun formattingDoesNotDependOnThePhoneDecimalLocale() {
        val old = Locale.getDefault()
        try {
            Locale.setDefault(Locale.GERMANY)
            assertEquals("1.5 KB", formatTransferFileSize(1536))
        } finally { Locale.setDefault(old) }
    }
    @Test fun progressIsClampedAndEmptyFilesAreNotDividedByZero() {
        assertEquals(0f, transferProgressFraction(0, 1024), 0f)
        assertEquals(0.5f, transferProgressFraction(512, 1024), 0f)
        assertEquals(1f, transferProgressFraction(1024, 1024), 0f)
        assertEquals(1f, transferProgressFraction(0, 0), 0f)
        assertEquals(1f, transferProgressFraction(Long.MAX_VALUE, 1024), 0f)
        assertEquals(0f, transferProgressFraction(-1, 1024), 0f)
    }
    @Test fun receiveResultNotificationsNeverUseTheDebugForwardingExemption() {
        val trace = "a".repeat(32)
        assertNull(debugNotificationTrace(TRANSFER_RECEIVE_NOTIFICATION_CHANNEL, trace))
        assertEquals(DiagnosticReason.SELF_NOTIFICATION, notificationSkipReason(true, false, false, false))
    }
}
