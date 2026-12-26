package com.qingtoolbox.android

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.os.ext.SdkExtensions
import android.util.Log
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.delay
import java.net.ServerSocket
import java.net.Socket
import java.net.InetAddress
import java.util.concurrent.ConcurrentHashMap

data class QingTransferPeer(
    val serviceName: String,
    val displayName: String,
    val platform: String,
    val protocolVersion: String,
    val capabilities: List<String>,
    val addresses: List<String>,
    val port: Int,
    val deviceId: String? = null,
    val online: Boolean = true,
    val lastSeen: Long? = null,
)

internal class QingTransferPeerTable {
    private val peers = LinkedHashMap<String, QingTransferPeer>()

    @Synchronized
    fun upsert(peer: QingTransferPeer): Boolean {
        val key = normalize(peer.serviceName)
        if (peers[key] == peer) return false
        peers[key] = peer
        return true
    }

    @Synchronized
    fun remove(serviceName: String): Boolean = peers.remove(normalize(serviceName)) != null

    @Synchronized
    fun snapshot(): List<QingTransferPeer> = peers.values.sortedBy { it.displayName.lowercase() }

    @Synchronized
    fun clear() = peers.clear()

    private fun normalize(serviceName: String): String = serviceName.trim().trimEnd('.').lowercase()
}

enum class QingTransferDiscoveryState {
    IDLE,
    SEARCHING,
    READY,
    ERROR,
}

/** Event-driven Android DNS-SD session. It owns only a temporary advertisement socket. */
class QingTransferDiscovery(
    context: Context,
    private val onPeersChanged: (List<QingTransferPeer>) -> Unit,
    private val onStateChanged: (QingTransferDiscoveryState) -> Unit,
) {
    @Volatile
    var onIncomingSocket: ((Socket) -> Unit)? = null
    private val appContext = context.applicationContext
    private val nsd = appContext.getSystemService(NsdManager::class.java)
    private val peers = QingTransferPeerTable()
    private val resolving = ConcurrentHashMap.newKeySet<String>()
    private val knownServices = ConcurrentHashMap<String, NsdServiceInfo>()
    private val resolutionRetry = DeviceResolutionRetry()
    private val retainedUntil = ConcurrentHashMap<String, Long>()
    private var recoveryJob: Job? = null
    @Volatile private var generation = 0
    @Volatile private var discoveryRefreshPending = false
    private val resolveListeners = ConcurrentHashMap<String, NsdManager.ResolveListener>()
    private val probeScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val probeJobs = ConcurrentHashMap<String, Job>()
    private val probeLastAttempt = ConcurrentHashMap<String, Long>()
    private val trustedAddressHints = ConcurrentHashMap<String, String>()
    private val resolvedPeers = ConcurrentHashMap<String, QingTransferPeer>()
    private val probeGate = Any()
    private var registrationListener: NsdManager.RegistrationListener? = null
    private var discoveryListener: NsdManager.DiscoveryListener? = null
    private var actualServiceName: String? = null
    private var expectedServiceName: String? = null
    private var serverSocket: ServerSocket? = null
    private var acceptThread: Thread? = null
    private var multicastLock: WifiManager.MulticastLock? = null
    @Volatile private var active = false
    private val owners = HashSet<String>()
    private var localPort = 0
    @Volatile
    private var connectedPeerServiceName: String? = null

    @Synchronized
    fun acquire(owner: String) {
        if (owners.add(owner) && owners.size == 1) start()
    }

    @Synchronized
    fun release(owner: String) {
        if (owners.remove(owner) && owners.isEmpty()) stop()
    }

    @Synchronized
    fun start() {
        if (active) return
        active = true
        generation++
        onStateChanged(QingTransferDiscoveryState.SEARCHING)
        openEphemeralListener()
        acquireLegacyMulticastLock()
        startDiscovery()
        startAdvertisement()
        startRecovery()
    }

    @Synchronized
    fun stop() {
        if (!active) {
            peers.clear()
            resolvedPeers.clear()
            onPeersChanged(emptyList())
            onStateChanged(QingTransferDiscoveryState.IDLE)
            return
        }
        active = false
        generation++
        recoveryJob?.cancel()
        recoveryJob = null
        resolutionRetry.clear()
        knownServices.clear()
        retainedUntil.clear()
        discoveryRefreshPending = false
        registrationListener?.let { runCatching { nsd?.unregisterService(it) } }
        discoveryListener?.let { runCatching { nsd?.stopServiceDiscovery(it) } }
        stopOutstandingResolutions()
        probeJobs.values.forEach { it.cancel() }
        probeJobs.clear()
        probeLastAttempt.clear()
        registrationListener = null
        discoveryListener = null
        actualServiceName = null
        expectedServiceName = null
        resolving.clear()
        resolveListeners.clear()
        runCatching { serverSocket?.close() }
        serverSocket = null
        acceptThread?.interrupt()
        acceptThread = null
        multicastLock?.let { lock -> runCatching { if (lock.isHeld) lock.release() } }
        multicastLock = null
        peers.clear()
        resolvedPeers.clear()
        onPeersChanged(emptyList())
        onStateChanged(QingTransferDiscoveryState.IDLE)
    }

    @Synchronized
    fun restart() {
        stop()
        start()
    }

    fun snapshot(): List<QingTransferPeer> = peers.snapshot()

    /** Remove one failed/stale endpoint without probing or retrying it. */
    fun forgetPeer(serviceName: String) = removePeer(serviceName)

    fun setConnectedPeer(serviceName: String?) {
        connectedPeerServiceName = serviceName?.let(QingTransferMetadata::canonicalServiceName)
    }

    /**
     * Reuse the address already authenticated by the device-link handshake.
     * Android NSD can occasionally resolve the companion transfer service with
     * only an unusable IPv6 address even though the same peer is online over IPv4.
     */
    fun hintTrustedAddress(deviceId: String, address: String?) {
        val normalizedId = deviceId.trim().lowercase()
        val normalizedAddress = address?.trim()?.substringBefore('%')?.takeIf { candidate ->
            candidate.isNotEmpty() && runCatching { InetAddress.getByName(candidate) }.isSuccess
        }
        if (normalizedAddress == null) trustedAddressHints.remove(normalizedId)
        else {
            trustedAddressHints[normalizedId] = normalizedAddress
            resolvedPeers.values
                .filter { it.deviceId?.lowercase() == normalizedId }
                .forEach { peer ->
                    val updated = peer.copy(addresses = (listOf(normalizedAddress) + peer.addresses).distinct())
                    if (resolvedPeers.replace(peer.serviceName, peer, updated)) upsertPeer(updated)
                }
        }
    }

    private fun openEphemeralListener() {
        runCatching {
            serverSocket = ServerSocket(0)
            localPort = serverSocket?.localPort ?: 0
            val socket = serverSocket ?: return
            acceptThread = Thread {
                while (active && !Thread.currentThread().isInterrupted) {
                    try {
                        val client = socket.accept()
                        val handler = onIncomingSocket
                        if (!active || handler == null) client.close() else handler(client)
                    } catch (_: Exception) {
                        if (active) continue
                        break
                    }
                }
            }.apply {
                name = "qingtransfer-listener"
                isDaemon = true
                start()
            }
        }.onFailure { onStateChanged(QingTransferDiscoveryState.ERROR) }
    }

    private fun acquireLegacyMulticastLock() {
        val wifi = appContext.getSystemService(WifiManager::class.java) ?: return
        runCatching {
            multicastLock = wifi.createMulticastLock("qingtransfer-discovery").apply {
                setReferenceCounted(false)
                acquire()
            }
        }
    }

    private fun startAdvertisement() {
        val manager = nsd ?: return
        val currentGeneration = generation
        if (localPort !in 1..65535) return
        val friendlyName = QingTransferMetadata.sanitizeName(Build.MODEL)
        val info = NsdServiceInfo().apply {
            serviceName = friendlyName
            serviceType = QingTransferMetadata.androidServiceType
            port = localPort
            setAttribute("v", "1")
            setAttribute("pf", "android")
            setAttribute("name", friendlyName)
            setAttribute("cap", "file")
            setAttribute("id", DeviceDiscoverySessionStore.get(appContext).ownId)
        }
        expectedServiceName = QingTransferMetadata.fullServiceName(friendlyName)
        val listener = object : NsdManager.RegistrationListener {
            private fun current() = active && generation == currentGeneration && registrationListener === this
            override fun onServiceRegistered(serviceInfo: NsdServiceInfo) {
                if (!current()) return
                actualServiceName = QingTransferMetadata.fullServiceName(serviceInfo.serviceName)
                expectedServiceName = null
                removePeer(actualServiceName!!)
            }
            override fun onRegistrationFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {
                if (!current()) return
                expectedServiceName = null
                onStateChanged(QingTransferDiscoveryState.ERROR)
            }
            override fun onServiceUnregistered(serviceInfo: NsdServiceInfo) = Unit
            override fun onUnregistrationFailed(serviceInfo: NsdServiceInfo, errorCode: Int) = Unit
        }
        registrationListener = listener
        runCatching {
            if (supportsExecutorNsdApi()) {
                manager.registerService(info, NsdManager.PROTOCOL_DNS_SD, appContext.mainExecutor, listener)
            } else {
                manager.registerService(info, NsdManager.PROTOCOL_DNS_SD, listener)
            }
        }
            .onFailure {
                if (active && generation == currentGeneration && registrationListener === listener)
                    onStateChanged(QingTransferDiscoveryState.ERROR)
            }
    }

    private fun startDiscovery() {
        val manager = nsd ?: return
        val currentGeneration = generation
        val listener = object : NsdManager.DiscoveryListener {
            private fun current() = active && generation == currentGeneration && discoveryListener === this
            override fun onDiscoveryStarted(serviceType: String) = Unit
            override fun onServiceFound(serviceInfo: NsdServiceInfo) {
                if (!current() || !serviceInfo.serviceType.contains(QingTransferMetadata.serviceType, ignoreCase = true)) return
                val name = QingTransferMetadata.fullServiceName(serviceInfo.serviceName)
                if (isSelf(name) || !resolutionRetry.remember(name, monotonicMs())) return
                knownServices[name] = serviceInfo
                resolveNext()
            }
            override fun onServiceLost(serviceInfo: NsdServiceInfo) {
                if (!current()) return
                val serviceName = QingTransferMetadata.fullServiceName(serviceInfo.serviceName)
                val canonical = QingTransferMetadata.canonicalServiceName(serviceName)
                val peer = resolvedPeers[canonical]
                val paired = peer?.deviceId?.let { id -> DeviceDiscoverySessionStore.get(appContext).pairing.snapshot.value.paired.any { it.discoveryId == id } } == true
                if (paired) {
                    retainedUntil.putIfAbsent(serviceName, monotonicMs() + 120_000)
                    resolutionRetry.retryNow(serviceName, monotonicMs())
                } else {
                    resolvedPeers.remove(canonical)
                    knownServices.remove(serviceName)
                    resolutionRetry.forget(serviceName)
                }
                removePeer(serviceName)
            }
            override fun onDiscoveryStopped(serviceType: String) {
                if (current() && discoveryRefreshPending) {
                    discoveryRefreshPending = false
                    discoveryListener = null
                    startDiscovery()
                }
            }
            override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {
                runCatching { manager.stopServiceDiscovery(this) }
                if (current()) {
                    discoveryListener = null
                    discoveryRefreshPending = false
                    DeviceDiagnostics.record(DiagnosticEvent.DISCOVERY_REFRESH, DiagnosticReason.NSD_INTERNAL_ERROR,
                        DiagnosticLevel.WARNING, sourceId = "transfer", throttle = true)
                    onStateChanged(QingTransferDiscoveryState.ERROR)
                }
            }
            override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) {
                if (current()) discoveryRefreshPending = false
            }
        }
        discoveryListener = listener
        runCatching {
            if (supportsExecutorNsdApi()) {
                manager.discoverServices(
                    QingTransferMetadata.androidServiceType,
                    NsdManager.PROTOCOL_DNS_SD,
                    null,
                    appContext.mainExecutor,
                    listener,
                )
            } else {
                manager.discoverServices(QingTransferMetadata.androidServiceType, NsdManager.PROTOCOL_DNS_SD, listener)
            }
        }
            .onFailure {
                if (active && generation == currentGeneration && discoveryListener === listener) {
                    discoveryListener = null
                    discoveryRefreshPending = false
                    DeviceDiagnostics.record(DiagnosticEvent.DISCOVERY_REFRESH, DiagnosticReason.NSD_INTERNAL_ERROR,
                        DiagnosticLevel.WARNING, sourceId = "transfer", throttle = true)
                    onStateChanged(QingTransferDiscoveryState.ERROR)
                }
            }
    }

    @Suppress("DEPRECATION")
    private fun resolve(manager: NsdManager, found: NsdServiceInfo, serviceName: String, lease: DeviceResolutionRetry.Lease) {
        val currentGeneration = generation
        val listener = object : NsdManager.ResolveListener {
                override fun onServiceResolved(serviceInfo: NsdServiceInfo) {
                    if (!active || generation != currentGeneration || !resolutionRetry.finish(lease, monotonicMs(), true)) return
                    resolving.remove(serviceName)
                    resolveListeners.remove(serviceName)
                    if (!active || isSelf(serviceName)) return
                    val attributes = serviceInfo.attributes.mapValues { (_, value) -> value.toString(Charsets.UTF_8) }
                    val resolvedName = QingTransferMetadata.fullServiceName(serviceInfo.serviceName)
                    val peer = QingTransferMetadata.parse(
                        serviceName = resolvedName,
                        fields = attributes,
                        addresses = resolvedAddresses(serviceInfo),
                        port = serviceInfo.port,
                        lastSeen = System.currentTimeMillis(),
                    )
                    if (peer is QingTransferMetadata.ParseResult.Valid) {
                        retainedUntil.remove(serviceName)
                        val hint = peer.peer.deviceId?.lowercase()?.let(trustedAddressHints::get)
                        val resolvedPeer = if (hint == null) peer.peer else peer.peer.copy(
                            addresses = (listOf(hint) + peer.peer.addresses).distinct(),
                        )
                        resolvedPeers[QingTransferMetadata.canonicalServiceName(resolvedPeer.serviceName)] = resolvedPeer
                        DeviceDiagnostics.record(DiagnosticEvent.ENDPOINT_RESOLVED, peerId = resolvedPeer.deviceId,
                            sourceId = serviceName, throttle = true)
                        Log.d("QingTransferDiscovery", "resolved ${resolvedPeer.serviceName} ${resolvedPeer.addresses}:${resolvedPeer.port}")
                        upsertPeer(resolvedPeer)
                    } else {
                        DeviceDiagnostics.record(DiagnosticEvent.RESOLVE_FAILED, DiagnosticReason.INVALID_ADVERTISEMENT,
                            DiagnosticLevel.WARNING, sourceId = serviceName, throttle = true)
                        Log.d("QingTransferDiscovery", "invalid service $resolvedName")
                        resolvedPeers.remove(QingTransferMetadata.canonicalServiceName(resolvedName))
                        removePeer(serviceName)
                    }
                }
                override fun onResolveFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {
                    if (!active || generation != currentGeneration || !resolutionRetry.finish(lease, monotonicMs(), false)) return
                    Log.d("QingTransferDiscovery", "resolve failed ${serviceInfo.serviceName}:$errorCode")
                    DeviceDiagnostics.record(DiagnosticEvent.RESOLVE_FAILED,
                        if (errorCode == NsdManager.FAILURE_ALREADY_ACTIVE) DiagnosticReason.NSD_BUSY else DiagnosticReason.NSD_INTERNAL_ERROR,
                        DiagnosticLevel.WARNING, sourceId = serviceName, throttle = true)
                    resolving.remove(serviceName)
                    resolveListeners.remove(serviceName)
                    // An NSD failure is not proof that the last verified transfer endpoint died.
                    // The bounded endpoint probe, not this callback, removes unreachable peers.
                }
            }
        resolveListeners[serviceName] = listener
        runCatching {
            if (supportsExecutorNsdApi()) {
                manager.resolveService(found, appContext.mainExecutor, listener)
            } else {
                @Suppress("DEPRECATION")
                manager.resolveService(found, listener)
            }
        }.onFailure {
            resolutionRetry.finish(lease, monotonicMs(), false)
            DeviceDiagnostics.record(DiagnosticEvent.RESOLVE_FAILED, DiagnosticReason.NSD_INTERNAL_ERROR,
                DiagnosticLevel.WARNING, sourceId = serviceName, throttle = true)
            resolving.remove(serviceName)
            resolveListeners.remove(serviceName)
        }
    }

    private fun upsertPeer(peer: QingTransferPeer) {
        val currentGeneration = generation
        val canonical = QingTransferMetadata.canonicalServiceName(peer.serviceName)
        if (isSelf(canonical)) return
        val normalized = peer.copy(serviceName = canonical)
        if (connectedPeerServiceName == canonical) return
        val endpointKey = QingTransferEndpointProbe.endpointKey(normalized)
        val now = System.currentTimeMillis()
        synchronized(probeGate) {
            val last = probeLastAttempt[endpointKey]
            if (last != null && now - last < PROBE_INTERVAL_MILLIS) return
            if (probeJobs.containsKey(endpointKey)) return
            probeLastAttempt[endpointKey] = now
            val job = probeScope.launch {
                try {
                    val reachable = QingTransferEndpointProbe.confirm(normalized)
                    Log.d("QingTransferDiscovery", "probe ${normalized.serviceName} reachable=$reachable")
                    if (!active || generation != currentGeneration || isSelf(canonical) || connectedPeerServiceName == canonical) return@launch
                    if (reachable && isCurrentEndpoint(normalized)) {
                        peers.upsert(normalized)
                        onPeersChanged(snapshot())
                        onStateChanged(QingTransferDiscoveryState.READY)
                    } else if (!reachable) {
                        DeviceDiagnostics.record(DiagnosticEvent.PROBE_FAILED, DiagnosticReason.NETWORK,
                            DiagnosticLevel.WARNING, peerId = normalized.deviceId, sourceId = canonical, throttle = true)
                        removePeerIfCurrent(normalized)
                    }
                } finally {
                    if (generation == currentGeneration) probeJobs.remove(endpointKey)
                }
            }
            probeJobs[endpointKey] = job
        }
    }

    private fun monotonicMs() = System.nanoTime() / 1_000_000

    @Synchronized private fun resolveNext() {
        if (!active) return
        val manager = nsd ?: return
        val lease = resolutionRetry.takeDue(monotonicMs()) ?: return
        val info = knownServices[lease.key] ?: run { resolutionRetry.forget(lease.key); return }
        resolving.add(lease.key)
        DeviceDiagnostics.record(DiagnosticEvent.RESOLVE_STARTED, sourceId = lease.key, throttle = true)
        resolve(manager, info, lease.key, lease)
    }

    private fun startRecovery() {
        val currentGeneration = generation
        recoveryJob = probeScope.launch {
            var tick = 0
            while (active && generation == currentGeneration) {
                delay(1_000)
                if (!active || generation != currentGeneration) break
                val now = monotonicMs()
                resolutionRetry.expire(now)?.let {
                    DeviceDiagnostics.record(DiagnosticEvent.RESOLVE_TIMEOUT, DiagnosticReason.NETWORK,
                        DiagnosticLevel.WARNING, sourceId = it.key, throttle = true)
                }
                retainedUntil.entries.filter { it.value <= now }.forEach { (key, expiry) ->
                    if (retainedUntil.remove(key, expiry)) {
                        knownServices.remove(key)
                        resolutionRetry.forget(key)
                        resolvedPeers.remove(QingTransferMetadata.canonicalServiceName(key))
                        removePeer(key)
                    }
                }
                resolveNext()
                if (++tick % 10 == 0) resolvedPeers.values.forEach(::upsertPeer)
                if (tick % 30 == 0 && !discoveryRefreshPending) {
                    val devices = DeviceDiscoverySessionStore.get(appContext).pairing.snapshot.value
                    val reachable = snapshot()
                    if (devices.paired.any { peer -> reachable.none { it.deviceId == peer.discoveryId } }) {
                        val listener = discoveryListener
                        if (listener == null) startDiscovery()
                        else {
                            discoveryRefreshPending = true
                            DeviceDiagnostics.record(DiagnosticEvent.DISCOVERY_REFRESH, DiagnosticReason.NO_ENDPOINT, throttle = true)
                            runCatching { nsd?.stopServiceDiscovery(listener) }.onFailure { discoveryRefreshPending = false }
                        }
                    }
                }
            }
        }
    }

    private fun removePeer(serviceName: String) {
        peers.remove(QingTransferMetadata.canonicalServiceName(serviceName))
        onPeersChanged(snapshot())
    }

    private fun isCurrentEndpoint(peer: QingTransferPeer): Boolean {
        val existing = resolvedPeers[QingTransferMetadata.canonicalServiceName(peer.serviceName)] ?: return false
        return QingTransferEndpointProbe.endpointKey(existing) == QingTransferEndpointProbe.endpointKey(peer)
    }

    private fun removePeerIfCurrent(peer: QingTransferPeer) {
        val existing = peers.snapshot().firstOrNull {
            QingTransferMetadata.canonicalServiceName(it.serviceName) == QingTransferMetadata.canonicalServiceName(peer.serviceName)
        } ?: return
        if (QingTransferEndpointProbe.endpointKey(existing) != QingTransferEndpointProbe.endpointKey(peer)) return
        if (peers.remove(QingTransferMetadata.canonicalServiceName(peer.serviceName))) onPeersChanged(snapshot())
    }

    private fun isSelf(serviceName: String): Boolean =
        actualServiceName?.let { QingTransferMetadata.canonicalServiceName(it) == QingTransferMetadata.canonicalServiceName(serviceName) } == true ||
            expectedServiceName?.let { QingTransferMetadata.canonicalServiceName(it) == QingTransferMetadata.canonicalServiceName(serviceName) } == true

    @Suppress("DEPRECATION", "NewApi")
    private fun resolvedAddresses(serviceInfo: NsdServiceInfo): List<String> =
        buildList {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                addAll(serviceInfo.hostAddresses)
            }
            // Some Android 14 vendor NSD implementations still expose the only
            // usable IPv4 endpoint through the legacy property.
            runCatching { serviceInfo.host }.getOrNull()?.let(::add)
        }.mapNotNull { it.hostAddress }.distinct()

    companion object {
        private const val PROBE_INTERVAL_MILLIS = 10_000L
    }

    @Suppress("NewApi")
    private fun stopOutstandingResolutions() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE ||
            (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R &&
                SdkExtensions.getExtensionVersion(Build.VERSION_CODES.TIRAMISU) >= 7)
        ) {
            resolveListeners.values.forEach { listener -> runCatching { nsd?.stopServiceResolution(listener) } }
        }
    }

    /** T extension 3 exposes the executor NSD overloads on supported pre-33 devices. */
    @Suppress("NewApi")
    private fun supportsExecutorNsdApi(): Boolean =
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU ||
            (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R &&
                SdkExtensions.getExtensionVersion(Build.VERSION_CODES.TIRAMISU) >= 3)

}
