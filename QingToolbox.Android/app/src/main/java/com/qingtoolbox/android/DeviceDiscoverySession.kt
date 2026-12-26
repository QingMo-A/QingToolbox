package com.qingtoolbox.android

import android.content.Context
import android.content.BroadcastReceiver
import android.content.Intent
import android.content.IntentFilter
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.os.BatteryManager
import android.util.AtomicFile
import androidx.core.content.ContextCompat
import java.io.File
import java.net.ServerSocket
import java.net.SocketTimeoutException
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

data class NearbyDevice(
    val serviceName: String,
    val discoveryId: String,
    val name: String,
    val platform: String,
    val address: String,
)

enum class DeviceDiscoveryError {
    UNSUPPORTED,
    START_FAILED,
    ADVERTISE_FAILED,
    SEARCH_FAILED,
}

data class DeviceDiscoverySnapshot(
    val ownName: String,
    val searching: Boolean = false,
    val available: Boolean = false,
    val error: DeviceDiscoveryError? = null,
    val nearby: List<NearbyDevice> = emptyList(),
)

/** Process-owned discovery; screen and foreground service share its lifetime. */
class DeviceDiscoverySession(context: Context) {
    private val appContext = context.applicationContext
    private val nsd = appContext.getSystemService(NsdManager::class.java)
    private val ownName = Build.MODEL.trim().filterNot { it.isISOControl() }.take(64).ifEmpty { "Android" }
    internal val ownId = loadOrCreateDiscoveryId(appContext)
    internal val pairing = DevicePairingSession(appContext, ownId, ownName)
    private val peers = LinkedHashMap<String, NearbyDevice>()
    private val candidates = ConcurrentHashMap<String, DeviceDiscoveryProtocol.Candidate>()
    private val relay = ClipboardRelay(appContext, pairing) { peer, clip ->
        candidateFor(peer.discoveryId)?.let { pairing.queryCommand(it, peer.id, "clipboard.relay.v1", clip = clip) }
    }
    private val resolvedAt = ConcurrentHashMap<String, Long>()
    private val discoveryRecovery = DeviceDiscoveryRecovery()
    private val pendingRecovery = ConcurrentHashMap.newKeySet<String>()
    private val found = ConcurrentHashMap.newKeySet<String>()
    private val services = ConcurrentHashMap<String, NsdServiceInfo>()
    private val resolution = DeviceResolutionRetry()
    private val retainedUntil = ConcurrentHashMap<String, Long>()
    @Volatile private var browseRefreshPending = false
    @Volatile private var refreshStarted = 0L
    @Volatile private var nextAdvertise = 0L
    private val probing = ConcurrentHashMap.newKeySet<String>()
    private val workers = Executors.newFixedThreadPool(3) { task ->
        Thread(task, "qingdevice-probe").apply { isDaemon = true }
    }
    private val mutableSnapshot = MutableStateFlow(DeviceDiscoverySnapshot(ownName))
    val snapshot: StateFlow<DeviceDiscoverySnapshot> = mutableSnapshot
    @Volatile private var discoveryListener: NsdManager.DiscoveryListener? = null
    @Volatile private var registrationListener: NsdManager.RegistrationListener? = null
    private var server: ServerSocket? = null
    private var acceptThread: Thread? = null
    private var recheckThread: Thread? = null
    private var multicastLock: WifiManager.MulticastLock? = null
    @Volatile private var active = false
    @Volatile private var generation = 0
    private val delivery = DeviceDeliveryState { message, reason ->
        DeviceDiagnostics.record(DiagnosticEvent.NOTIFICATION_DROPPED, reason, DiagnosticLevel.WARNING,
            peerId = message.peerId, requestId = message.id)
    }
    @Volatile private var batterySample: DeviceDeliveryState.Battery? = null
    private var batteryReceiver: BroadcastReceiver? = null
    private val owners = HashSet<String>()

    init {
        DeviceDiagnostics.initialize(appContext)
        pairing.onSharingRevoked = delivery::revoke
        pairing.managementEndpoints = { id ->
            candidates.values.filter { it.discoveryId == id }
                .sortedWith(compareByDescending<DeviceDiscoveryProtocol.Candidate> { it.serviceName.startsWith("reverse:") }
                    .thenByDescending { resolvedAt[it.serviceName] ?: 0 })
                .flatMap { value -> value.addresses.map { java.net.InetSocketAddress(it, value.port) } }
                .distinct()
        }
        pairing.onEndpointFailure = ::requestEndpointRefresh
        pairing.onReverseRoute = { peer, addr ->
            synchronized(this) {
                if (active) {
                    val key = "reverse:${peer.id}"
                    val route = DeviceDiscoveryProtocol.Candidate(key, peer.discoveryId, peer.name,
                        peer.platform, listOf(addr.address), addr.port)
                    val old = candidates.put(key, route)
                    val now = nowMs()
                    resolvedAt[key] = now
                    retainedUntil[key] = now + 120_000
                    if (old != route) {
                        DeviceDiagnostics.record(DiagnosticEvent.REVERSE_ROUTE_CHANGED, peerId = peer.id,
                            sourceId = "${addr.address.hostAddress}:${addr.port}")
                        delivery.recover(peer.id)
                        scheduleProbe(route, force = true)
                    }
                }
            }
        }
        pairing.onAuthenticated = { peerId, recovered ->
            val currentGeneration = generation
            workers.execute {
                synchronized(this) {
                    if (active && generation == currentGeneration) {
                        if (recovered) delivery.recover(peerId)
                        sendBatteryIfDue()
                        flushNotifications()
                    }
                }
            }
        }
    }

    private fun candidateFor(id: String) = candidates.values.filter { it.discoveryId == id }
        .maxByOrNull { resolvedAt[it.serviceName] ?: 0 }

    /** Refresh only this peer's advertisements; never tear down trust, listeners or transfers. */
    private fun requestEndpointRefresh(id: String) {
        if (!active) return
        val peer = pairing.snapshot.value.paired.firstOrNull { it.discoveryId == id } ?: return
        pendingRecovery.add(peer.id)
    }

    @Synchronized
    fun acquire(owner: String) {
        owners.add(owner)
        if (!active) start()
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
        pairing.start()
        DeviceDiagnostics.record(DiagnosticEvent.DISCOVERY_STARTED)
        mutableSnapshot.value = DeviceDiscoverySnapshot(ownName, searching = true)
        val manager = nsd ?: return reportError(DeviceDiscoveryError.UNSUPPORTED)
        try {
            val prefs = appContext.getSharedPreferences("device_listener", Context.MODE_PRIVATE)
            val previous = prefs.getInt("port", 0).takeIf { it in 1024..65535 } ?: 0
            val bound = try { ServerSocket(previous) } catch (_: java.io.IOException) { ServerSocket(0) }
            server = bound
            bound.soTimeout = 500
            if (previous != bound.localPort) prefs.edit().putInt("port", bound.localPort).apply()
            DeviceDiagnostics.record(if (previous == bound.localPort) DiagnosticEvent.LISTENER_REUSED
                else DiagnosticEvent.LISTENER_CHANGED, sourceId = bound.localPort.toString())
            pairing.listenPort = server!!.localPort
            startListener(server!!)
            startRecheck()
            acquireMulticastLock()
            retryAdvertise(manager)
            browse(manager)
            observeBattery()
            relay.start()
        } catch (_: Exception) {
            stop()
            reportError(DeviceDiscoveryError.START_FAILED)
        }
    }

    @Synchronized
    fun stop() {
        DeviceDiagnostics.record(DiagnosticEvent.DISCOVERY_STOPPED)
        active = false
        pairing.listenPort = 0
        nextAdvertise = 0
        generation++
        pairing.stop()
        relay.stop()
        batteryReceiver?.let { runCatching { appContext.unregisterReceiver(it) } }
        batteryReceiver = null
        batterySample = null
        delivery.clear()
        discoveryListener?.let { runCatching { nsd?.stopServiceDiscovery(it) } }
        registrationListener?.let { runCatching { nsd?.unregisterService(it) } }
        discoveryListener = null
        registrationListener = null
        runCatching { server?.close() }
        server = null
        acceptThread?.interrupt()
        acceptThread = null
        recheckThread?.interrupt()
        recheckThread = null
        multicastLock?.let { runCatching { if (it.isHeld) it.release() } }
        multicastLock = null
        found.clear()
        resolution.clear()
        services.clear()
        retainedUntil.clear()
        browseRefreshPending = false
        probing.clear()
        candidates.clear()
        resolvedAt.clear()
        pendingRecovery.clear()
        discoveryRecovery.clear()
        peers.clear()
        mutableSnapshot.value = DeviceDiscoverySnapshot(ownName)
    }

    private var nextRecheck = 0L
    @Synchronized internal fun recheckNetwork(): Boolean {
        val now = nowMs()
        if (!active || now < nextRecheck) return false
        nextRecheck = now + 5_000
        DeviceDiagnostics.record(DiagnosticEvent.NETWORK_RECHECK)
        refreshBrowse()
        services.keys.forEach { resolution.retryNow(it, now) }
        candidates.values.forEach { scheduleProbe(it, force = true) }
        return true
    }

    @Synchronized fun restart() {
        if (!active || snapshot.value.error != null) {
            stop()
            start()
        } else {
            // Refresh must not tear down the service-owned authenticated channel.
            refreshBrowse()
            services.keys.forEach { resolution.retryNow(it, nowMs()) }
            candidates.values.forEach { scheduleProbe(it, force = true) }
        }
    }

    fun beginPair(discoveryId: String) {
        val candidate = candidateFor(discoveryId) ?: return
        if (snapshot.value.nearby.none { it.discoveryId == discoveryId }) return
        pairing.begin(candidate)
    }

    fun beginAction(peerId: String, action: DeviceAction) {
        val record = pairing.snapshot.value.paired.firstOrNull { it.id == peerId } ?: return
        val candidate = candidateFor(record.discoveryId)
        if (candidate == null) {
            if (action == DeviceAction.DISCONNECT) pairing.revokeOffline(peerId)
            return
        }
        pairing.beginAction(candidate, peerId, action)
    }

    internal fun controlDesktop(peer: PairedDevice, viewer: DesktopViewer) {
        // A verified management route can outlive an mDNS record.
        val candidate = candidateFor(peer.discoveryId) ?: DeviceDiscoveryProtocol.Candidate(
            "", peer.discoveryId, peer.name, peer.platform, emptyList(), 0)
        pairing.queryCommand(candidate, peer.id, "remote.desktop.v3", viewer)
    }

    fun queryCommand(peer: PairedDevice, method: String): String {
        val candidate = candidateFor(peer.discoveryId) ?: error("device_unreachable")
        return pairing.queryCommand(candidate, peer.id, method)
    }

    private fun startListener(listener: ServerSocket) {
        val currentGeneration = generation
        acceptThread = Thread {
            val ownBytes = ByteArray(16) { index -> ownId.substring(index * 2, index * 2 + 2).toInt(16).toByte() }
            while (active && generation == currentGeneration && !listener.isClosed) {
                try {
                    val socket = listener.accept()
                    var transferred = false
                    try {
                        socket.soTimeout = 1_000
                        val input = java.io.DataInputStream(socket.getInputStream())
                        val marker = ByteArray(4)
                        input.readFully(marker)
                        if (marker.contentEquals("QDB1".toByteArray(Charsets.US_ASCII))) {
                            val nonce = ByteArray(16)
                            input.readFully(nonce)
                            socket.getOutputStream().write("QDA1".toByteArray(Charsets.US_ASCII) + nonce + ownBytes)
                        } else if (marker.contentEquals("QDP1".toByteArray(Charsets.US_ASCII))) {
                            pairing.accept(socket)
                            transferred = true
                        } else if (marker.contentEquals("QDM1".toByteArray(Charsets.US_ASCII))) {
                            pairing.acceptAction(socket)
                            transferred = true
                        } else if (marker.contentEquals(DeviceCommands.marker)) {
                            pairing.acceptCommand(socket)
                            transferred = true
                        }
                    } finally {
                        if (!transferred) socket.close()
                    }
                } catch (_: SocketTimeoutException) {
                    // Check active again.
                } catch (_: Exception) {
                    if (!active || generation != currentGeneration || listener.isClosed) break
                }
            }
        }.apply { name = "qingdevice-listener"; isDaemon = true; start() }
    }

    private fun startRecheck() {
        val currentGeneration = generation
        recheckThread = Thread {
            var tick = 0
            while (active && generation == currentGeneration) {
                try {
                    Thread.sleep(1_000)
                } catch (_: InterruptedException) {
                    break
                }
                if (!active || generation != currentGeneration) break
                val now = nowMs()
                resolution.expire(now)?.let {
                    DeviceDiagnostics.record(DiagnosticEvent.RESOLVE_TIMEOUT, DiagnosticReason.NETWORK,
                        DiagnosticLevel.WARNING, sourceId = it.key, throttle = true)
                }
                retainedUntil.entries.filter { it.value <= now }.forEach { (key, expiry) ->
                    synchronized(this) {
                    if (generation == currentGeneration && retainedUntil.remove(key, expiry)) {
                        candidates.remove(key)
                        resolvedAt.remove(key)
                        services.remove(key)
                        resolution.forget(key)
                        synchronized(peers) { if (peers.remove(key) != null) publishPeers() }
                    }
                    }
                }
                resolveNext()
                if (++tick % 4 == 0) candidates.values.forEach { scheduleProbe(it) }
                if (tick % 5 == 0 || pendingRecovery.isNotEmpty()) {
                    synchronized(this) {
                        if (active && generation == currentGeneration) {
                            if (registrationListener == null && now >= nextAdvertise) nsd?.let { retryAdvertise(it) }
                            if (browseRefreshPending && now - refreshStarted >= 12_000) {
                                browseRefreshPending = false
                                discoveryListener = null
                            }
                            if (discoveryListener == null) nsd?.let { browse(it) }
                        }
                    }
                    val state = pairing.snapshot.value
                    val authenticated = pairing.outboundTimesMs()
                    val failed = pendingRecovery.toSet()
                    failed.forEach { pendingRecovery.remove(it) }
                    val retry = discoveryRecovery.poll(now, state.paired.map { peer ->
                        DeviceRecoveryPeer(peer.id, peer.id !in state.outbound || candidates.values.none { it.discoveryId == peer.discoveryId }, authenticated[peer.id])
                    }, failed)
                    var browseNeeded = false
                    for (key in retry) {
                        val peer = state.paired.firstOrNull { it.id == key } ?: continue
                        DeviceDiagnostics.record(DiagnosticEvent.DISCOVERY_PEER_RETRY,
                            if (key in failed) DiagnosticReason.NETWORK else DiagnosticReason.NO_ENDPOINT, peerId = key)
                        val aliases = candidates.values.filter { it.discoveryId == peer.discoveryId && it.serviceName in services.keys }.map { it.serviceName }
                        browseNeeded = true
                        aliases.forEach { resolution.retryNow(it, now) }
                    }
                    if (browseNeeded) refreshBrowse()
                    if (retry.isNotEmpty()) resolveNext()
                }
                pairing.refreshPresence()
                val nearbyIds = snapshot.value.nearby.mapTo(HashSet()) { it.discoveryId }
                candidates.values.filter { it.discoveryId in nearbyIds }.forEach(pairing::retryTombstone)
                sendBatteryIfDue()
                flushNotifications()
            }
        }.apply { name = "qingdevice-recheck"; isDaemon = true; start() }
    }

    private fun observeBattery() {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context?, intent: Intent?) {
                if (!active || intent?.action != Intent.ACTION_BATTERY_CHANGED) return
                val level = intent.getIntExtra(BatteryManager.EXTRA_LEVEL, -1)
                val scale = intent.getIntExtra(BatteryManager.EXTRA_SCALE, -1)
                if (level < 0 || scale <= 0) return
                val state = intent.getIntExtra(BatteryManager.EXTRA_STATUS, -1)
                batterySample = DeviceDeliveryState.Battery((level * 100 / scale).coerceIn(0, 100),
                    state == BatteryManager.BATTERY_STATUS_CHARGING || state == BatteryManager.BATTERY_STATUS_FULL)
                workers.execute { sendBatteryIfDue() }
            }
        }
        batteryReceiver = receiver
        ContextCompat.registerReceiver(appContext, receiver, IntentFilter(Intent.ACTION_BATTERY_CHANGED),
            ContextCompat.RECEIVER_NOT_EXPORTED)
    }

    private fun nowMs() = System.nanoTime() / 1_000_000

    @Synchronized private fun sendBatteryIfDue() {
        if (!active) return
        val sample = batterySample ?: return
        val currentGeneration = generation
        val trusted = pairing.snapshot.value.paired.filter { it.intimate }
        delivery.retainBatteries(trusted.mapTo(HashSet()) { it.id })
        val targets = trusted.mapNotNull { peer ->
            candidateFor(peer.discoveryId)
                ?.let { peer to it }
        }
        targets.forEach { (peer, candidate) ->
            if (delivery.batteryDue(peer.id, sample, nowMs())) {
                val scheduled = pairing.sendBattery(candidate, peer.id, sample.percent, sample.charging) { success ->
                    synchronized(this) {
                        if (active && generation == currentGeneration) delivery.finishBattery(peer.id, sample, success, nowMs())
                    }
                }
                if (!scheduled) delivery.finishBattery(peer.id, sample, false, nowMs())
            }
        }
    }

    @Synchronized fun forwardNotification(appName: String, title: String, body: String, trace: String = DeviceDiscoveryProtocol.newId()) {
        if (!active) {
            DeviceDiagnostics.record(DiagnosticEvent.NOTIFICATION_SKIPPED, DiagnosticReason.SESSION_INACTIVE, DiagnosticLevel.WARNING, requestId = trace)
            return
        }
        val state = pairing.snapshot.value
        val eligible = state.paired.filter {
            it.intimate && it.platform == "windows" && it.forwardNotifications
        }
        if (eligible.isEmpty()) DeviceDiagnostics.record(DiagnosticEvent.NOTIFICATION_SKIPPED, DiagnosticReason.NO_ELIGIBLE_PEER, requestId = trace)
        eligible.filter { it.id !in state.online }.forEach {
            DeviceDiagnostics.record(DiagnosticEvent.NOTIFICATION_WAITING, DiagnosticReason.AUTH_NOT_FRESH,
                peerId = it.id, requestId = trace)
            candidateFor(it.discoveryId)?.let { value -> pairing.probeOnline(value, recovered = true) }
            requestEndpointRefresh(it.discoveryId)
        }
        eligible.forEach { peer ->
            delivery.enqueue(DeviceDeliveryState.Notification(trace, peer.id,
                appName, title, body, nowMs()))
            DeviceDiagnostics.record(DiagnosticEvent.NOTIFICATION_QUEUED, peerId = peer.id, requestId = trace)
        }
        workers.execute { flushNotifications() }
    }

    @Synchronized private fun flushNotifications() {
        if (!active) return
        val currentGeneration = generation
        val state = pairing.snapshot.value
        val trusted = state.paired.filter { it.intimate && it.platform == "windows" && it.forwardNotifications }
            .associateBy { it.id }
        delivery.notificationsDue(trusted.keys, nowMs(), state.online.toSet()).forEach { message ->
            val peer = trusted[message.peerId] ?: return@forEach
            val candidate = candidateFor(peer.discoveryId) ?: run {
                DeviceDiagnostics.record(DiagnosticEvent.NOTIFICATION_SEND_FAILED, DiagnosticReason.NO_ENDPOINT,
                    DiagnosticLevel.WARNING, peerId = peer.id, requestId = message.id, throttle = true)
                requestEndpointRefresh(peer.discoveryId)
                return@forEach
            }
            if (!delivery.beginNotification(peer.id, message.id)) return@forEach
            val scheduled = pairing.sendNotification(candidate, peer.id, message.app, message.title, message.body, message.id) { success ->
                synchronized(this) {
                    if (active && generation == currentGeneration) delivery.finishNotification(peer.id, message.id, success, true, nowMs())
                }
            }
            if (!scheduled) delivery.finishNotification(peer.id, message.id, false, false, nowMs())
        }
    }

    private fun scheduleProbe(candidate: DeviceDiscoveryProtocol.Candidate, force: Boolean = false) {
        val key = candidate.serviceName
        // Authentication need not wait for a QDB probe (which may be trying stale service aliases).
        pairing.probeOnline(candidate, force)
        if (!probing.add(key)) return
        val currentGeneration = generation
        workers.execute {
            try {
                val confirmed = DeviceDiscoveryProtocol.probe(candidate)
                if (!active || generation != currentGeneration ||
                    candidates[key] != candidate) return@execute
                val preferred = if (confirmed == null) candidate else candidate.copy(
                    addresses = (listOf(confirmed) + candidate.addresses).distinct())
                if (!candidates.replace(key, candidate, preferred)) return@execute
                val recovered = synchronized(peers) {
                    val missing = !peers.containsKey(key)
                    if (confirmed == null) peers.remove(key)
                    else if (peers.size < 64 || peers.containsKey(key)) {
                        peers[key] = NearbyDevice(key, candidate.discoveryId, candidate.name,
                            candidate.platform, confirmed.hostAddress ?: "")
                    }
                    publishPeers()
                    confirmed != null && missing
                }
                if (confirmed != null) {
                    pairing.probeOnline(preferred, recovered || force)
                    pairing.retryTombstone(preferred)
                    // Delivery recovery is driven by authenticated management, not an untrusted QDB reply.
                    sendBatteryIfDue()
                    flushNotifications()
                } else {
                    DeviceDiagnostics.record(DiagnosticEvent.PROBE_FAILED, DiagnosticReason.NETWORK,
                        DiagnosticLevel.WARNING, peerId = candidate.discoveryId, throttle = true)
                    // QDB liveness is not authentication; independently retry known peers.
                    pairing.probeOnline(candidate)
                }
            } finally {
                if (generation == currentGeneration) probing.remove(key)
            }
        }
    }

    private fun retryAdvertise(manager: NsdManager) {
        val port = server?.localPort ?: return
        nextAdvertise = nowMs() + 15_000
        runCatching { advertise(manager, port) }.onFailure {
            registrationListener = null
            DeviceDiagnostics.record(DiagnosticEvent.ADVERTISE_RETRY, DiagnosticReason.NSD_INTERNAL_ERROR, DiagnosticLevel.WARNING)
        }
    }

    private fun advertise(manager: NsdManager, port: Int) {
        val currentGeneration = generation
        val info = NsdServiceInfo().apply {
            serviceName = "QingToolbox-$ownId"
            serviceType = DeviceDiscoveryProtocol.serviceType
            this.port = port
            setAttribute("v", "1")
            setAttribute("id", ownId)
            setAttribute("name", ownName)
            setAttribute("pf", "android")
        }
        val listener = object : NsdManager.RegistrationListener {
            private fun current() = active && generation == currentGeneration && registrationListener === this
            override fun onServiceRegistered(serviceInfo: NsdServiceInfo) {
                if (current()) mutableSnapshot.value = mutableSnapshot.value.copy(available = true,
                    error = mutableSnapshot.value.error?.takeUnless { it == DeviceDiscoveryError.ADVERTISE_FAILED })
            }
            override fun onRegistrationFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {
                if (current()) {
                    registrationListener = null
                    DeviceDiagnostics.record(DiagnosticEvent.ADVERTISE_RETRY, nsdFailureReason(errorCode), DiagnosticLevel.WARNING)
                    reportError(DeviceDiscoveryError.ADVERTISE_FAILED)
                }
            }
            override fun onServiceUnregistered(serviceInfo: NsdServiceInfo) = Unit
            override fun onUnregistrationFailed(serviceInfo: NsdServiceInfo, errorCode: Int) = Unit
        }
        registrationListener = listener
        manager.registerService(info, NsdManager.PROTOCOL_DNS_SD, listener)
    }

    @Synchronized private fun refreshBrowse() {
        if (!active || browseRefreshPending) return
        val manager = nsd ?: return
        val listener = discoveryListener ?: return browse(manager)
        browseRefreshPending = true
        refreshStarted = nowMs()
        DeviceDiagnostics.record(DiagnosticEvent.DISCOVERY_REFRESH, throttle = true)
        runCatching { manager.stopServiceDiscovery(listener) }.onFailure {
            browseRefreshPending = false
            DeviceDiagnostics.record(DiagnosticEvent.DISCOVERY_REFRESH, DiagnosticReason.NSD_INTERNAL_ERROR,
                DiagnosticLevel.WARNING, throttle = true)
        }
    }

    private fun browse(manager: NsdManager) {
        val browseGeneration = generation
        val listener = object : NsdManager.DiscoveryListener {
            private fun current() = active && generation == browseGeneration && discoveryListener === this
            override fun onDiscoveryStarted(serviceType: String) {
                if (current()) mutableSnapshot.value = mutableSnapshot.value.copy(searching = false, error = null)
            }
            override fun onServiceFound(serviceInfo: NsdServiceInfo) {
                if (!current() || !serviceInfo.serviceType.contains("_qingdevice._tcp", ignoreCase = true)) return
                val key = serviceInfo.serviceName.lowercase()
                if (key.startsWith("reverse:")) return
                if (!resolution.remember(key, nowMs())) return
                found.add(key)
                resolution.retryNow(key, nowMs())
                services[key] = serviceInfo
                resolveNext()
            }
            override fun onServiceLost(serviceInfo: NsdServiceInfo) {
                if (!current()) return
                val key = serviceInfo.serviceName.lowercase()
                if (key.startsWith("reverse:")) return
                found.remove(key)
                val candidate = candidates[key]
                candidate?.let { DeviceDiagnostics.record(DiagnosticEvent.ENDPOINT_LOST, peerId = it.discoveryId) }
                val paired = candidate != null && pairing.snapshot.value.paired.any { it.discoveryId == candidate.discoveryId }
                if (paired) {
                    retainedUntil.putIfAbsent(key, nowMs() + 120_000)
                    resolution.retryNow(key, nowMs())
                } else {
                    candidates.remove(key)
                    resolvedAt.remove(key)
                    services.remove(key)
                    resolution.forget(key)
                }
                synchronized(peers) { peers.remove(key); publishPeers() }
            }
            override fun onDiscoveryStopped(serviceType: String) {
                if (!current()) return
                discoveryListener = null
                if (browseRefreshPending) {
                    browseRefreshPending = false
                    browse(manager)
                }
            }
            override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {
                if (current()) {
                    discoveryListener = null
                    browseRefreshPending = false
                    runCatching { manager.stopServiceDiscovery(this) }
                    DeviceDiagnostics.record(DiagnosticEvent.DISCOVERY_REFRESH, nsdFailureReason(errorCode),
                        DiagnosticLevel.WARNING, throttle = true)
                    reportError(DeviceDiscoveryError.SEARCH_FAILED)
                }
            }
            override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) {
                if (!current()) return
                browseRefreshPending = false
                DeviceDiagnostics.record(DiagnosticEvent.DISCOVERY_REFRESH, nsdFailureReason(errorCode),
                    DiagnosticLevel.WARNING, throttle = true)
            }
        }
        discoveryListener = listener
        try { manager.discoverServices(DeviceDiscoveryProtocol.serviceType, NsdManager.PROTOCOL_DNS_SD, listener) }
        catch (_: Exception) {
            if (active && generation == browseGeneration && discoveryListener === listener) {
                discoveryListener = null
                browseRefreshPending = false
                DeviceDiagnostics.record(DiagnosticEvent.DISCOVERY_REFRESH, DiagnosticReason.NSD_INTERNAL_ERROR,
                    DiagnosticLevel.WARNING, throttle = true)
                reportError(DeviceDiscoveryError.SEARCH_FAILED)
            }
        }
    }

    @Synchronized private fun resolveNext() {
        if (!active) return
        val manager = nsd ?: return
        val lease = resolution.takeDue(nowMs()) ?: return
        val info = services[lease.key] ?: run { resolution.forget(lease.key); return }
        val currentGeneration = generation
        DeviceDiagnostics.record(DiagnosticEvent.RESOLVE_STARTED, sourceId = lease.key, throttle = true)
        val listener = object : NsdManager.ResolveListener {
            override fun onServiceResolved(resolved: NsdServiceInfo) {
                if (!active || generation != currentGeneration || !resolution.finish(lease, nowMs(), true)) return
                val attributes = resolved.attributes.mapValues { it.value.toString(Charsets.UTF_8) }
                val addresses = buildList {
                    if (Build.VERSION.SDK_INT >= 34) addAll(resolved.hostAddresses)
                    resolved.host?.let(::add)
                }.distinct()
                val parsed = DeviceDiscoveryProtocol.parse(lease.key, attributes, addresses, resolved.port, ownId)
                if (parsed == null) {
                    if (attributes["id"] != ownId) DeviceDiagnostics.record(DiagnosticEvent.RESOLVE_FAILED,
                        DiagnosticReason.INVALID_ADVERTISEMENT, DiagnosticLevel.WARNING, sourceId = lease.key, throttle = true)
                    services.remove(lease.key)
                    resolution.forget(lease.key)
                    return
                }
                if (!active || generation != currentGeneration) return
                val old = candidates[lease.key]
                val previous = old?.addresses?.firstOrNull()
                val candidate = if (previous != null && previous in parsed.addresses && old.port == parsed.port) parsed.copy(
                    addresses = (listOf(previous) + parsed.addresses).distinct()) else parsed
                if (lease.key in found) retainedUntil.remove(lease.key)
                candidates[lease.key] = candidate
                resolvedAt[lease.key] = nowMs()
                DeviceDiagnostics.record(DiagnosticEvent.ENDPOINT_RESOLVED, peerId = candidate.discoveryId, throttle = true)
                scheduleProbe(candidate, force = old == null || old.port != candidate.port || old.addresses != candidate.addresses)
            }
            override fun onResolveFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {
                if (!active || generation != currentGeneration || !resolution.finish(lease, nowMs(), false)) return
                DeviceDiagnostics.record(DiagnosticEvent.RESOLVE_FAILED, nsdFailureReason(errorCode),
                    DiagnosticLevel.WARNING, sourceId = lease.key, throttle = true)
            }
        }
        try {
            @Suppress("DEPRECATION")
            manager.resolveService(info, listener)
        } catch (_: Exception) {
            resolution.finish(lease, nowMs(), false)
            DeviceDiagnostics.record(DiagnosticEvent.RESOLVE_FAILED, DiagnosticReason.NSD_INTERNAL_ERROR,
                DiagnosticLevel.WARNING, sourceId = lease.key, throttle = true)
        }
    }

    private fun nsdFailureReason(code: Int) = when (code) {
        NsdManager.FAILURE_ALREADY_ACTIVE -> DiagnosticReason.NSD_BUSY
        NsdManager.FAILURE_OPERATION_NOT_RUNNING -> DiagnosticReason.NSD_INTERNAL_ERROR
        else -> DiagnosticReason.NSD_INTERNAL_ERROR
    }

    private fun publishPeers() {
        mutableSnapshot.value = mutableSnapshot.value.copy(nearby = peers.values.sortedBy { it.name.lowercase() })
    }

    private fun reportError(error: DeviceDiscoveryError) {
        mutableSnapshot.value = mutableSnapshot.value.copy(searching = false, error = error)
    }

    private fun acquireMulticastLock() {
        val wifi = appContext.getSystemService(WifiManager::class.java) ?: return
        multicastLock = wifi.createMulticastLock("qingdevice-discovery").apply {
            setReferenceCounted(false)
            acquire()
        }
    }

    companion object {
        private fun loadOrCreateDiscoveryId(context: Context): String {
            val idFile = AtomicFile(File(context.noBackupFilesDir, "device-discovery-id-v1"))
            val pattern = Regex("[0-9a-f]{32}")
            val saved = runCatching { idFile.openRead().bufferedReader(Charsets.US_ASCII).use { it.readText().trim() } }
                .getOrNull()
            if (saved != null && pattern.matches(saved)) return saved
            val legacy = context.getSharedPreferences("device-discovery-v1", Context.MODE_PRIVATE)
            val id = legacy.getString("id", null)?.takeIf(pattern::matches)
                ?: DeviceDiscoveryProtocol.newId()
            val output = idFile.startWrite()
            try {
                output.write(id.toByteArray(Charsets.US_ASCII))
                idFile.finishWrite(output)
            } catch (error: Exception) {
                idFile.failWrite(output)
                throw error
            }
            legacy.edit().remove("id").apply()
            return id
        }
    }
}

internal object DeviceDiscoverySessionStore {
    @Volatile private var instance: DeviceDiscoverySession? = null

    fun get(context: Context): DeviceDiscoverySession = instance ?: synchronized(this) {
        instance ?: DeviceDiscoverySession(context.applicationContext).also { instance = it }
    }
}
