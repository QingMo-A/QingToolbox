package com.qingtoolbox.android

/** Bounded, memory-only delivery state. Time is monotonic; no notification is stored on disk. */
internal class DeviceDeliveryState(private val dropped: (Notification, DiagnosticReason) -> Unit = { _, _ -> }) {
    data class Notification(val id: String, val peerId: String, val app: String, val title: String,
                            val body: String, val createdAt: Long,
                            var dueAt: Long = createdAt, var attempts: Int = 0, var inFlight: Boolean = false)
    data class Battery(val percent: Int, val charging: Boolean)
    private data class BatteryDelivery(var sent: Battery? = null, var sentAt: Long? = null,
                                       var dueAt: Long = 0, var inFlight: Boolean = false)
    private val notifications = LinkedHashMap<Pair<String, String>, Notification>()
    private val batteries = HashMap<String, BatteryDelivery>()

    @Synchronized fun enqueue(message: Notification) {
        if (notifications.size >= 32) {
            // Do not evict an in-flight item (its completion must still be matched).
            val oldest = notifications.values.firstOrNull { !it.inFlight } ?: run {
                dropped(message, DiagnosticReason.CHANNEL_BUSY); return
            }
            notifications.remove(oldest.peerId to oldest.id)
            dropped(oldest, DiagnosticReason.CHANNEL_BUSY)
        }
        notifications[message.peerId to message.id] = message
    }

    @Synchronized fun notificationsDue(allowed: Set<String>, now: Long, online: Set<String> = allowed): List<Notification> {
        notifications.values.removeAll {
            val reason = when {
                it.peerId !in allowed -> DiagnosticReason.PERMISSION_REVOKED
                now - it.createdAt >= 60_000 -> DiagnosticReason.EXPIRED
                else -> null
            }
            if (reason != null) dropped(it, reason)
            reason != null
        }
        // Brief loss of authenticated presence pauses delivery; it is not revocation of consent.
        return notifications.values.filter { it.peerId in online && !it.inFlight && it.dueAt <= now }.map { it.copy() }
    }

    @Synchronized fun beginNotification(peerId: String, id: String): Boolean {
        val message = notifications[peerId to id] ?: return false
        if (message.inFlight) return false
        message.inFlight = true
        return true
    }

    @Synchronized fun finishNotification(peerId: String, id: String, success: Boolean, scheduled: Boolean, now: Long) {
        val key = peerId to id
        val message = notifications[key] ?: return
        if (success) { notifications.remove(key); return }
        message.inFlight = false
        if (scheduled) message.attempts = (message.attempts + 1).coerceAtMost(4)
        // DNS repair can take longer than three quick failed attempts. Keep the original
        // expiry, and back off instead of losing content before a refreshed route arrives.
        message.dueAt = now + if (scheduled) (1_000L shl message.attempts).coerceAtMost(10_000) else 1_000L
    }

    @Synchronized fun batteryDue(peerId: String, sample: Battery, now: Long): Boolean {
        val delivery = batteries.getOrPut(peerId) { BatteryDelivery() }
        if (delivery.inFlight || now < delivery.dueAt) return false
        if (delivery.sent == sample && delivery.sentAt?.let { now - it < 60_000 } == true) return false
        delivery.inFlight = true
        return true
    }

    @Synchronized fun finishBattery(peerId: String, sample: Battery, success: Boolean, now: Long) {
        val delivery = batteries[peerId] ?: return
        delivery.inFlight = false
        if (success) { delivery.sent = sample; delivery.sentAt = now; delivery.dueAt = now }
        else delivery.dueAt = now + 3_000
    }

    @Synchronized fun recover(peerId: String) {
        batteries[peerId]?.let { it.sentAt = null; it.dueAt = 0 }
        notifications.values.filter { it.peerId == peerId }.forEach { it.dueAt = 0; it.attempts = 0 }
    }

    @Synchronized fun retainBatteries(allowed: Set<String>) { batteries.keys.retainAll(allowed) }
    @Synchronized fun revoke(peerId: String) {
        notifications.values.removeAll {
            if (it.peerId == peerId) dropped(it, DiagnosticReason.PERMISSION_REVOKED)
            it.peerId == peerId
        }
        batteries.remove(peerId)
    }
    @Synchronized fun clear() { notifications.clear(); batteries.clear() }
}
