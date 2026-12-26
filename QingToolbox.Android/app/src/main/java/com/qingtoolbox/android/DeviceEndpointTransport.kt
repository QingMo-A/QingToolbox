package com.qingtoolbox.android

import java.io.IOException
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Socket

internal enum class DeviceEndpointStage { CONNECT_STARTED, CONNECTED, CONNECT_FAILED, EXCHANGE_FAILED, SUCCEEDED }

/** Retry only transport failures of idempotent management messages, never identity failures. */
internal fun <T> withDeviceEndpoints(
    addresses: List<InetAddress>, port: Int,
    retryExchange: Boolean = true,
    connectTimeout: Int = 1_500,
    report: (InetAddress, DeviceEndpointStage, Exception?) -> Unit = { _, _, _ -> },
    exchange: (Socket) -> T,
): T {
    return withDeviceRoutes(addresses.map { InetSocketAddress(it, port) }, retryExchange, connectTimeout,
        { endpoint, stage, error -> report(endpoint.address, stage, error) }, exchange)
}

/** Service aliases may advertise different ports; preserve the complete endpoint for every attempt. */
internal fun <T> withDeviceRoutes(
    endpoints: List<InetSocketAddress>,
    retryExchange: Boolean = true,
    connectTimeout: Int = 1_000,
    report: (InetSocketAddress, DeviceEndpointStage, Exception?) -> Unit = { _, _, _ -> },
    exchange: (Socket) -> T,
): T {
    var last: IOException? = null
    for (endpoint in endpoints.distinct().take(16)) {
        Socket().use { socket ->
            report(endpoint, DeviceEndpointStage.CONNECT_STARTED, null)
            try { socket.connect(endpoint, connectTimeout) }
            catch (error: IOException) {
                report(endpoint, DeviceEndpointStage.CONNECT_FAILED, error)
                last = error
                return@use
            }
            try {
                socket.tcpNoDelay = true
                report(endpoint, DeviceEndpointStage.CONNECTED, null)
                val result = exchange(socket)
                report(endpoint, DeviceEndpointStage.SUCCEEDED, null)
                return result
            } catch (error: Exception) {
                report(endpoint, DeviceEndpointStage.EXCHANGE_FAILED, error)
                if (!retryExchange || error !is IOException) throw error
                last = error
            }
        }
    }
    throw last ?: IOException("No device endpoint")
}
