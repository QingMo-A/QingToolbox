package com.qingtoolbox.android

import org.junit.Assert.*
import org.junit.Test

class DeviceDeliveryStateTest {
    private fun notification(id: String = "id", peer: String = "pc") =
        DeviceDeliveryState.Notification(id, peer, "Messages", "Title", "Body", 0)

    @Test fun busyChannelRetriesWithoutUsingAttemptBudget() {
        val state = DeviceDeliveryState()
        state.enqueue(notification())
        repeat(8) { index ->
            assertTrue(state.beginNotification("pc", "id"))
            state.finishNotification("pc", "id", false, false, index * 1_000L)
        }
        assertEquals(1, state.notificationsDue(setOf("pc"), 8_000).size)
        state.beginNotification("pc", "id")
        state.finishNotification("pc", "id", true, true, 8_000)
        assertTrue(state.notificationsDue(setOf("pc"), 8_000).isEmpty())
    }

    @Test fun failedDeliveryBacksOffAndWaitsForAddressRepairButNeverExtendsExpiry() {
        val state = DeviceDeliveryState()
        state.enqueue(notification())
        repeat(3) { state.beginNotification("pc", "id"); state.finishNotification("pc", "id", false, true, it * 6_000L) }
        assertEquals(1, state.notificationsDue(setOf("pc"), 20_000).size)
        state.recover("pc")
        assertEquals(1, state.notificationsDue(setOf("pc"), 20_001).size)
        assertTrue(state.notificationsDue(setOf("pc"), 60_000).isEmpty())
        state.enqueue(notification("offline"))
        assertTrue(state.notificationsDue(setOf("pc"), 60_000).isEmpty())
    }

    @Test fun revokedPermissionClearsQueuedContentAndQueueIsBounded() {
        val state = DeviceDeliveryState()
        repeat(40) { state.enqueue(notification("id-$it")) }
        assertEquals(32, state.notificationsDue(setOf("pc"), 0).size)
        assertTrue(state.notificationsDue(emptySet(), 1).isEmpty())
        assertTrue(state.notificationsDue(setOf("pc"), 2).isEmpty())
    }

    @Test fun revocationCannotReplayEvenIfSharingIsImmediatelyEnabledAgain() {
        val state = DeviceDeliveryState()
        state.enqueue(notification())
        state.beginNotification("pc", "id")
        state.revoke("pc")
        state.finishNotification("pc", "id", false, true, 1)
        assertTrue(state.notificationsDue(setOf("pc"), 2).isEmpty())
    }

    @Test fun chargeChangeIsImmediateAndFailureDoesNotConsumeMinuteInterval() {
        val state = DeviceDeliveryState()
        val sample = DeviceDeliveryState.Battery(95, false)
        assertTrue(state.batteryDue("pc", sample, 0))
        state.finishBattery("pc", sample, true, 0)
        assertFalse(state.batteryDue("pc", sample, 1_000))
        val charging = sample.copy(charging = true)
        assertTrue(state.batteryDue("pc", charging, 1_000))
        state.finishBattery("pc", charging, false, 1_000)
        assertTrue(state.batteryDue("pc", charging, 4_000))
        state.finishBattery("pc", charging, true, 4_000)
        assertTrue(state.batteryDue("pc", charging, 64_000))
    }

    @Test fun oneNotificationCanFanOutWithoutOnePeerOverwritingAnother() {
        val state = DeviceDeliveryState()
        state.enqueue(notification(peer = "pc1"))
        state.enqueue(notification(peer = "pc2"))
        assertEquals(2, state.notificationsDue(setOf("pc1", "pc2"), 0).size)
        assertTrue(state.beginNotification("pc1", "id"))
        state.finishNotification("pc1", "id", true, true, 1)
        assertEquals("pc2", state.notificationsDue(setOf("pc1", "pc2"), 1).single().peerId)
    }

    @Test fun droppedEntriesExposeOnlyTypedReasonAndCorrelation() {
        val reasons = mutableListOf<DiagnosticReason>()
        val state = DeviceDeliveryState { _, reason -> reasons += reason }
        state.enqueue(notification())
        state.notificationsDue(setOf("pc"), 60_000)
        state.enqueue(notification())
        state.revoke("pc")
        state.enqueue(notification())
        state.notificationsDue(setOf("pc"), 1, emptySet())
        assertEquals(listOf(DiagnosticReason.EXPIRED, DiagnosticReason.PERMISSION_REVOKED), reasons)
        assertEquals(1, state.notificationsDue(setOf("pc"), 2, setOf("pc")).size)
    }

    @Test fun temporaryOfflinePausesDeliveryWithoutLosingTheMessageOrBypassingAuthentication() {
        val state = DeviceDeliveryState()
        state.enqueue(notification())
        assertTrue(state.notificationsDue(setOf("pc"), 1, emptySet()).isEmpty())
        assertTrue(state.notificationsDue(setOf("pc"), 30_000, emptySet()).isEmpty())
        state.recover("pc")
        assertEquals(1, state.notificationsDue(setOf("pc"), 30_001, setOf("pc")).size)
        assertTrue(state.notificationsDue(setOf("pc"), 60_000, setOf("pc")).isEmpty())
    }

    @Test fun consentRevokedWhileOfflineDropsContentImmediatelyAndCannotReplayIt() {
        val state = DeviceDeliveryState()
        state.enqueue(notification())
        state.notificationsDue(setOf("pc"), 1, emptySet())
        state.revoke("pc")
        assertTrue(state.notificationsDue(setOf("pc"), 2, setOf("pc")).isEmpty())
    }

    @Test fun recoveryRefreshesBatteryAndLatestSampleIsNotLostWhileSending() {
        val state = DeviceDeliveryState()
        val old = DeviceDeliveryState.Battery(50, false)
        assertTrue(state.batteryDue("pc", old, 0))
        assertFalse(state.batteryDue("pc", old.copy(charging = true), 1))
        state.finishBattery("pc", old, true, 2)
        assertTrue(state.batteryDue("pc", old.copy(charging = true), 3))
        state.finishBattery("pc", old.copy(charging = true), true, 4)
        state.recover("pc")
        assertTrue(state.batteryDue("pc", old.copy(charging = true), 5))
        state.clear()
        assertTrue(state.notificationsDue(setOf("pc"), 6).isEmpty())
    }
}
