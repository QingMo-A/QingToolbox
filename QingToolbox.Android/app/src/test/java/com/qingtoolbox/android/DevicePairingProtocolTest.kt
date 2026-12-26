package com.qingtoolbox.android

import com.southernstorm.noise.protocol.Noise
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.atomic.AtomicReference
import kotlin.concurrent.thread
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class DevicePairingProtocolTest {
    @Test fun clipboardWaitsForConsentAndReassemblesAcrossUnicodeBoundaries() {
        val prologue = "QingToolbox device commands v1".toByteArray()
        val first = DevicePairingProtocol.Hello("a".repeat(32), "Phone", "android")
        val second = DevicePairingProtocol.Hello("b".repeat(32), "Desktop", "windows")
        val bytes = ("x".repeat(1007) + "🌈你好\nhttps://example.org/".repeat(900)).toByteArray()
        for (enabled in listOf(true,false)) {
            ServerSocket(0, 1, InetAddress.getByName("127.0.0.1")).use { server ->
                val receiver = java.util.concurrent.FutureTask {
                    server.accept().use { socket ->
                        socket.soTimeout = 5000
                        DevicePairingProtocol.handshake(socket,key(),second,false,prologue).use { channel ->
                            val length = ClipboardRelay.size(channel.receiveMessage(socket))
                            assertEquals(bytes.size, length)
                            channel.sendMessage(socket, (if (enabled) "ready" else "disabled").toByteArray())
                            if (!enabled) {
                                assertEquals(-1,socket.getInputStream().read())
                            } else {
                                val body = java.io.ByteArrayOutputStream()
                                while (body.size() < length) body.write(channel.receiveMessage(socket))
                                assertTrue(bytes.contentEquals(body.toByteArray()))
                            }
                        }
                    }
                }
                thread { receiver.run() }
                Socket("127.0.0.1",server.localPort).use { socket ->
                    socket.soTimeout = 5000
                    DevicePairingProtocol.handshake(socket,key(),first,true,prologue).use { channel ->
                        ClipboardRelay.send(socket,channel,ClipboardRelay.Outgoing(bytes) { true }) { true }
                    }
                }
                receiver.get(6,java.util.concurrent.TimeUnit.SECONDS)
            }
        }
    }
    @Test fun desktopChunksDecodeDirectlyIntoReusableFrame() {
        fun cipher() = Noise.createCipher("ChaChaPoly").apply { initializeKey(ByteArray(32) { 42 }, 0) }
        val writer = cipher()
        val bytes = java.io.ByteArrayOutputStream()
        val expected = ByteArray(65543) { it.toByte() }
        java.io.DataOutputStream(bytes).use { out ->
            for (i in expected.indices step 32768) {
                val n = minOf(32768,expected.size-i)
                val encrypted = ByteArray(n+16)
                out.writeShort(writer.encryptWithAd(null, expected,i,encrypted,0,n))
                out.write(encrypted)
            }
        }
        val frame = ByteArray(expected.size)
        DevicePairingProtocol.Result(DevicePairingProtocol.Hello("a".repeat(32),"PC","windows"),
            ByteArray(32),"",com.southernstorm.noise.protocol.CipherStatePair(writer,cipher())).use {
            it.receiveScreenFrame(java.io.DataInputStream(bytes.toByteArray().inputStream()),ByteArray(32784),frame,expected.size)
        }
        assertTrue(expected.contentEquals(frame))
    }
    @Test fun noiseHandshakeAgreesOnCodeAndEncryptedDecisions() {
        val initiatorKey = key()
        val responderKey = key()
        val androidHello = DevicePairingProtocol.Hello("a".repeat(32), "Phone", "android")
        val windowsHello = DevicePairingProtocol.Hello("b".repeat(32), "Desktop", "windows")
        ServerSocket(0, 1, InetAddress.getByName("127.0.0.1")).use { server ->
            val responder = thread {
                server.accept().use { socket ->
                    socket.soTimeout = 5_000
                    DevicePairingProtocol.handshake(socket, responderKey, windowsHello, false).use { pair ->
                        assertEquals(androidHello, pair.remote)
                        assertEquals(8, pair.code.length)
                        assertTrue(pair.receive(socket))
                        pair.send(socket, false)
                    }
                }
            }
            Socket("127.0.0.1", server.localPort).use { socket ->
                socket.soTimeout = 5_000
                DevicePairingProtocol.handshake(socket, initiatorKey, androidHello, true).use { pair ->
                    assertEquals(windowsHello, pair.remote)
                    pair.send(socket, true)
                    assertFalse(pair.receive(socket))
                }
            }
            responder.join(5_000)
            assertFalse(responder.isAlive)
        }
    }

    @Test fun managementHandshakeCarriesEncryptedBatteryWithoutPairingPrompt() {
        val prologue = "QingToolbox device management v1".toByteArray(Charsets.UTF_8)
        val initiatorKey = key()
        val responderKey = key()
        val phone = DevicePairingProtocol.Hello("a".repeat(32), "Phone", "android")
        val desktop = DevicePairingProtocol.Hello("b".repeat(32), "Desktop", "windows")
        val receiverError = AtomicReference<Throwable?>(null)
        ServerSocket(0, 1, InetAddress.getByName("127.0.0.1")).use { server ->
            val responder = thread {
                try {
                    server.accept().use { socket ->
                        socket.soTimeout = 5_000
                        DevicePairingProtocol.handshake(socket, responderKey, desktop, false, prologue).use { channel ->
                            assertEquals(phone, channel.remote)
                            val message = MobileJson.parse(String(channel.receiveMessage(socket), Charsets.UTF_8))
                            assertEquals("battery", message.stringField("action"))
                            assertEquals(42, message.intField("percent"))
                            channel.sendMessage(socket, byteArrayOf('D'.code.toByte()))
                        }
                    }
                } catch (error: Throwable) { receiverError.set(error) }
            }
            Socket("127.0.0.1", server.localPort).use { socket ->
                socket.soTimeout = 5_000
                DevicePairingProtocol.handshake(socket, initiatorKey, phone, true, prologue).use { channel ->
                    assertEquals(desktop, channel.remote)
                    channel.sendMessage(socket, "{\"version\":1,\"action\":\"battery\",\"percent\":42,\"charging\":true}".toByteArray(Charsets.UTF_8))
                    assertTrue(channel.receiveMessage(socket).contentEquals(byteArrayOf('D'.code.toByte())))
                }
            }
            responder.join(5_000)
            assertFalse(responder.isAlive)
            assertNull(receiverError.get())
        }
    }

    @Test fun managementPingReturnsAnEncryptedAcknowledgement() {
        val prologue = "QingToolbox device management v1".toByteArray(Charsets.UTF_8)
        val first = DevicePairingProtocol.Hello("a".repeat(32), "First", "windows")
        val second = DevicePairingProtocol.Hello("b".repeat(32), "Second", "android")
        val firstKey = key()
        val secondKey = key()
        val receiverError = AtomicReference<Throwable?>(null)
        ServerSocket(0, 1, InetAddress.getByName("127.0.0.1")).use { server ->
            val responder = thread {
                try {
                    server.accept().use { socket ->
                        socket.soTimeout = 5_000
                        DevicePairingProtocol.handshake(socket, secondKey, second, false, prologue).use { channel ->
                            assertEquals(first, channel.remote)
                            val request = MobileJson.parse(String(channel.receiveMessage(socket), Charsets.UTF_8))
                            assertEquals("ping", request.stringField("action"))
                            channel.sendMessage(socket, byteArrayOf('D'.code.toByte()))
                        }
                    }
                } catch (error: Throwable) { receiverError.set(error) }
            }
            Socket("127.0.0.1", server.localPort).use { socket ->
                socket.soTimeout = 5_000
                DevicePairingProtocol.handshake(socket, firstKey, first, true, prologue).use { channel ->
                    assertTrue(socket.tcpNoDelay)
                    assertEquals(second, channel.remote)
                    channel.sendMessage(socket, "{\"version\":1,\"action\":\"ping\"}".toByteArray(Charsets.UTF_8))
                    assertTrue(channel.receiveMessage(socket).contentEquals(byteArrayOf('D'.code.toByte())))
                }
            }
            responder.join(5_000)
            assertFalse(responder.isAlive)
            assertNull(receiverError.get())
        }
    }

    private fun key(): ByteArray = Noise.createDH("25519").let { dh ->
        try {
            dh.generateKeyPair()
            ByteArray(32).also { dh.getPrivateKey(it, 0) }
        } finally {
            dh.destroy()
        }
    }
}
