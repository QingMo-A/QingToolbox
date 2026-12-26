package com.qingtoolbox.android

internal data class DeviceRecoveryPeer(val key: String, val missing: Boolean, val authenticatedAtMs: Long?)

/** Same policy as Windows: retry a missing peer at 30/60/120/240/300s;
 * coalesce repeated failures, and reset only on a NEW authenticated success. */
internal class DeviceDiscoveryRecovery {
    private data class Retry(val authenticatedAtMs: Long?, var due: Long, var delay: Long, var targeted: Boolean)
    private val peers = HashMap<String, Retry>()
    @Synchronized fun poll(now: Long, health: List<DeviceRecoveryPeer>, failed: Set<String>): List<String> {
        peers.keys.retainAll(health.map { it.key }.toSet())
        val due = ArrayList<String>()
        for (peer in health) {
            val requested = peer.key in failed
            val previous = peers[peer.key]
            if (previous != null && !peer.missing && !requested && peer.authenticatedAtMs != null &&
                (previous.authenticatedAtMs == null || peer.authenticatedAtMs > previous.authenticatedAtMs)) peers.remove(peer.key)
            if (peer.key !in peers && !peer.missing && !requested) continue
            val retry = peers.getOrPut(peer.key) { Retry(peer.authenticatedAtMs,
                if (requested) now else now + 30_000, if (requested) 30_000 else 60_000, requested) }
            // An actual failed connection takes priority over a passive missing-peer timer.
            if (requested && !retry.targeted) {
                retry.targeted = true
                retry.due = now
                retry.delay = 30_000
            }
            if (now >= retry.due) {
                due += peer.key
                retry.due = now + retry.delay
                retry.delay = (retry.delay * 2).coerceAtMost(300_000)
            }
        }
        return due
    }
    @Synchronized fun clear() { peers.clear() }
}
