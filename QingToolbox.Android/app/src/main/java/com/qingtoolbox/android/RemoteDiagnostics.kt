package com.qingtoolbox.android

internal object RemoteDiagnostics {
    const val TAIL = "device.logs.tail"
    const val EXPORT = "device.logs.export"
    const val HEALTH = "device.service.health"
    const val REFRESH = "device.discovery.refresh"
    val methods = setOf(TAIL, EXPORT, HEALTH, REFRESH)

    fun allowed(peer: PairedDevice?, method: String) =
        peer != null && peer.intimate && peer.platform == "windows" && method in methods &&
            (if (method == REFRESH) peer.refreshAllowed else peer.diagnostics)

    // Snapshot once so that recording the read itself cannot move the pagination boundary.
    fun frames(entries: List<DeviceDiagnosticEntry>, lines: Int): List<String> {
        require(lines in 1..256)
        val text = "QingToolbox Android · UTC\n" + entries.takeLast(lines).joinToString("\n") { it.line() }
        val chunks = text.chunked(420)
        return chunks.mapIndexed { i, chunk ->
            DeviceCommands.success(MobileJsonObject().string("chunk", chunk).bool("more", i < chunks.lastIndex).build())
        }
    }

    fun handle(payload: ByteArray, peer: () -> PairedDevice?, session: () -> DeviceDiscoverySession,
               key: String, send: (String) -> Unit): Boolean {
        val request = runCatching { MobileJson.parse(payload.toString(Charsets.UTF_8)) }.getOrNull() ?: return false
        val method = request.stringField("method") ?: return false
        if (method !in methods) return false
        fun fail(code: String): Boolean {
            send(DeviceCommands.error(code))
            return true
        }
        val fields = request.asObjectOrNull() ?: return fail("invalid_request")
        if (request.intField("version") != 1 || fields.keys.any {
                it != "version" && it != "method" && !(it == "offset" && method == TAIL)
            }) return fail("invalid_request")
        val lines = if ("offset" in fields) request.intField("offset")?.takeIf { it in 1..256 }
            ?: return fail("invalid_parameters") else if (method == EXPORT) 256 else 30
        if (!allowed(peer(), method)) {
            DeviceDiagnostics.record(DiagnosticEvent.DIAGNOSTIC_DENIED, peerId = key, throttle = true)
            return fail("permission_denied")
        }
        when (method) {
            HEALTH -> {
                val state = session().snapshot.value
                val links = session().pairing.snapshot.value
                DeviceDiagnostics.record(DiagnosticEvent.HEALTH_READ, peerId = key)
                send(DeviceCommands.success(MobileJsonObject()
                    .string("build", BuildConfig.DEVICE_DIAGNOSTICS_BUILD.toString())
                    .bool("foregroundService", DeviceLinkService.running)
                    .bool("advertising", state.available).bool("searching", state.searching)
                    .bool("inbound", key in links.inbound).bool("outbound", key in links.outbound)
                    .string("error", state.error?.name ?: "NONE").build()))
            }
            REFRESH -> {
                if (!session().recheckNetwork()) return fail("busy")
                DeviceDiagnostics.record(DiagnosticEvent.REMOTE_REFRESH, peerId = key)
                send(DeviceCommands.success(MobileJsonObject().bool("requested", true).build()))
            }
            else -> {
                val packets = frames(DeviceDiagnostics.entries.value, lines)
                DeviceDiagnostics.record(DiagnosticEvent.LOG_READ, peerId = key)
                for (packet in packets) {
                    if (!allowed(peer(), method)) return fail("permission_denied")
                    send(packet)
                }
            }
        }
        return true
    }
}
