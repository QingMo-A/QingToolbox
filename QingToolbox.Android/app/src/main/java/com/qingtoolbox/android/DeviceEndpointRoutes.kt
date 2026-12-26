package com.qingtoolbox.android

import java.net.InetSocketAddress

/** Process-only routing hints. Only an identity-checked management ACK can confirm a route. */
internal class DeviceEndpointRoutes {
    private data class Confirmed(val address: InetSocketAddress, val at: Long)
    private val confirmed = HashMap<String, Confirmed>()
    private val failed = HashMap<Pair<String, InetSocketAddress>, Long>()

    @Synchronized fun order(peer: String, advertised: List<InetSocketAddress>, now: Long): List<InetSocketAddress> {
        confirmed.entries.removeAll { now - it.value.at >= 75_000 }
        failed.entries.removeAll { it.value <= now }
        val preferred = confirmed[peer]?.address
        // An authenticated route is stronger evidence than an mDNS cache entry. Retain it
        // briefly when DNS regresses, but every exchange still verifies the paired static key.
        return (listOfNotNull(preferred) + advertised).distinct().sortedWith(compareBy<InetSocketAddress>(
            { (peer to it) in failed }, { it != preferred })).take(16)
    }

    @Synchronized fun confirm(peer: String, address: InetSocketAddress, now: Long) {
        confirmed[peer] = Confirmed(address, now)
        failed.remove(peer to address)
    }

    @Synchronized fun fail(peer: String, address: InetSocketAddress, now: Long) {
        // Keep failed routes as a fallback, but do not let an old alias monopolize the next attempt.
        failed[peer to address] = now + 5_000
        while (failed.size > 256) failed.remove(failed.minBy { it.value }.key)
    }

    @Synchronized fun retain(peers: Set<String>) {
        confirmed.keys.retainAll(peers)
        failed.keys.removeAll { it.first !in peers }
    }

    @Synchronized fun clear() { confirmed.clear(); failed.clear() }
}
