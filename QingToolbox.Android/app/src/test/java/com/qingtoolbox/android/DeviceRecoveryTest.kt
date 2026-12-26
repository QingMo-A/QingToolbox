package com.qingtoolbox.android

import java.io.IOException
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import kotlin.concurrent.thread
import org.junit.Assert.*
import org.junit.Test

class DeviceRecoveryTest {
    @Test fun failedConnectionPreemptsPassiveDiscoveryWaitOnlyOnce() {
        val recovery = DeviceDiscoveryRecovery()
        val peer = listOf(DeviceRecoveryPeer("pc", true, null))
        assertTrue(recovery.poll(0, peer, emptySet()).isEmpty())
        assertEquals(listOf("pc"), recovery.poll(1000, peer, setOf("pc")))
        assertTrue(recovery.poll(2000, peer, setOf("pc")).isEmpty())
    }
    @Test fun desktopIgnoresBarsAndNormalizesTheImage() {
        assertNull(desktopPoint(50f,10f,100,200,100,50))
        assertNull(desktopPoint(10f,50f,200,100,50,100))
        assertEquals("32767:32767",desktopPoint(50f,100f,100,200,100,50))
        assertEquals("0:0",desktopPoint(0f,75f,100,200,100,50))
    }
    @Test fun missingPeerUsesTheSameBackoffTimelineAsWindows() {
        val recovery = DeviceDiscoveryRecovery()
        val peer = DeviceRecoveryPeer("missing", true, null)
        val attempts = (0L..1_200L).filter { recovery.poll(it * 1_000, listOf(peer), emptySet()).isNotEmpty() }
        assertEquals(listOf(30L, 90L, 210L, 450L, 750L, 1050L), attempts)
    }
    @Test fun repeatedFailuresAreCoalescedAndDoNotDelayOtherPeers() {
        val recovery = DeviceDiscoveryRecovery()
        val health = listOf(DeviceRecoveryPeer("a", true, null), DeviceRecoveryPeer("b", false, 0))
        assertEquals(listOf("a"), recovery.poll(0, health, setOf("a")))
        (1L until 30L).forEach { assertTrue(recovery.poll(it * 1_000, health, setOf("a")).isEmpty()) }
        assertEquals(listOf("a"), recovery.poll(30_000, health, setOf("a")))
        assertEquals(listOf("b"), recovery.poll(31_000, health, setOf("b")))
        // A cached online flag must not reset b's backoff, but a NEW authenticated ACK does.
        assertTrue(recovery.poll(32_000, health, emptySet()).isEmpty())
        val recovered = listOf(health[0], DeviceRecoveryPeer("b", false, 33_000))
        recovery.poll(33_000, recovered, emptySet())
        assertEquals(listOf("b"), recovery.poll(34_000, recovered, setOf("b")))
        recovery.clear()
        assertTrue(recovery.poll(35_000, health, emptySet()).isEmpty())
    }
    @Test fun targetedRefreshHasPriorityAndIsNotLostWhileResolving() {
        val state = DeviceResolutionRetry()
        state.remember("unrelated", 0)
        state.remember("pc", 0)
        state.retryNow("pc", 1)
        val first = state.takeDue(1)!!
        assertEquals("pc", first.key)
        state.retryNow("pc", 2)
        state.finish(first, 3, true)
        val second = state.takeDue(3)!!
        assertEquals("pc", second.key)
        state.finish(second, 4, true)
        assertEquals("unrelated", state.takeDue(4)!!.key)
    }
    @Test fun confirmedEndpointIncludesPortAndIsSharedAcrossAliases() {
        val routes = DeviceEndpointRoutes()
        val old = InetSocketAddress("127.0.0.1", 4000)
        val current = InetSocketAddress("127.0.0.1", 5000)
        routes.confirm("pc", current, 0)
        assertEquals(listOf(current, old), routes.order("pc", listOf(old, current, old), 1))
        // A temporary stale DNS answer must not erase the identity-checked listening port.
        assertEquals(listOf(current, old), routes.order("pc", listOf(old), 2))
        assertEquals(listOf(old, current), routes.order("other", listOf(old, current), 2))
        routes.fail("pc", current, 3)
        assertEquals(listOf(old, current), routes.order("pc", listOf(old, current), 4))
        assertEquals(current, routes.order("pc", listOf(old, current), 5_003).first())
        assertEquals(old, routes.order("pc", listOf(old, current), 75_000).first())
        routes.confirm("pc", current, 80_000)
        routes.retain(emptySet())
        assertEquals(old, routes.order("pc", listOf(old, current), 80_001).first())
    }

    @Test fun stalePortFallsBackToLiveAliasInTheSameAttempt() {
        val host = InetAddress.getLoopbackAddress()
        val closedPort = ServerSocket(0).use { it.localPort }
        ServerSocket(0).use { listener ->
            val worker = thread { listener.accept().use { it.getOutputStream().write(42) } }
            val result = withDeviceRoutes(listOf(InetSocketAddress(host, closedPort),
                InetSocketAddress(host, listener.localPort))) { assertTrue(it.tcpNoDelay); it.getInputStream().read() }
            assertEquals(42, result)
            worker.join(2_000)
        }
    }
    @Test fun failedResolutionRetriesWithoutAnotherServiceFoundEvent() {
        val state = DeviceResolutionRetry()
        assertTrue(state.remember("pc", 0))
        val first = state.takeDue(0)!!
        assertNull(state.takeDue(0))
        assertTrue(state.finish(first, 10, false))
        assertNull(state.takeDue(2_009))
        val retry = state.takeDue(2_010)!!
        assertFalse(state.finish(first, 2_020, true))
        assertTrue(state.finish(retry, 2_020, true))
        assertNull(state.takeDue(32_019))
        assertNotNull(state.takeDue(32_020))
    }
    @Test fun timeoutsClearAndOldCallbacksCannotMutateTheNewSession() {
        val state = DeviceResolutionRetry()
        state.remember("pc", 0)
        val first = state.takeDue(0)!!
        assertEquals(first, state.expire(12_000))
        assertNotNull(state.takeDue(14_000))
        state.clear()
        state.remember("pc", 15_000)
        val next = state.takeDue(15_000)!!
        assertFalse(state.finish(first, 15_100, true))
        assertTrue(state.finish(next, 15_100, true))
        state.forget("pc")
        assertNull(state.takeDue(100_000))
    }
    @Test fun resolutionQueueIsBoundedAndSerial() {
        val state = DeviceResolutionRetry()
        repeat(64) { assertTrue(state.remember("peer-$it", 0)) }
        assertFalse(state.remember("overflow", 0))
        val first = state.takeDue(0)!!
        state.finish(first, 0, false)
        assertNotEquals(first.key, state.takeDue(0)!!.key)
    }
    @Test fun failedExchangeTriesAnotherEndpointButIdentityFailureDoesNot() {
        val addresses = listOf(InetAddress.getByName("127.0.0.1"), InetAddress.getByName("127.0.0.2"))
        ServerSocket(0).use { listener ->
            val worker = thread { repeat(2) { listener.accept().close() } }
            var attempts = 0
            val result = withDeviceEndpoints(addresses, listener.localPort) {
                attempts++
                if (attempts == 1) throw IOException("temporary transport failure")
                42
            }
            assertEquals(42, result)
            assertEquals(2, attempts)
            worker.join(2_000)
        }
        ServerSocket(0).use { listener ->
            val worker = thread { listener.accept().close() }
            var attempts = 0
            try {
                withDeviceEndpoints(addresses, listener.localPort) {
                    attempts++
                    throw SecurityException("identity mismatch")
                }
                fail("must reject identity mismatch")
            } catch (_: SecurityException) { assertEquals(1, attempts) }
            worker.join(2_000)
        }
    }
}
