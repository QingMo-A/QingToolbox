package com.qingtoolbox.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class DeviceAdbSetupRequestTest {
    @Test
    fun acceptsOnlyAParameterlessSetupRequest() {
        var posted = 0
        fun answer(json: String) = DeviceCommands.respondAdbSetup(json.toByteArray()) {
            posted++
            "posted"
        }
        val valid = """{"version":1,"method":"android.adb.setup.request"}"""
        assertTrue(DeviceCommands.isAdbSetup(valid.toByteArray()))
        assertFalse(DeviceCommands.isAdbSetup("""{"method":"android.app.open"}""".toByteArray()))
        assertEquals("posted", answer(valid))
        assertEquals("invalid_request", MobileJson.parse(answer(valid.dropLast(1) + ""","code":"012345"}""")).stringField("error"))
        assertEquals("unsupported_version", MobileJson.parse(answer(valid.replace("1", "2"))).stringField("error"))
        assertEquals(1, posted)
    }

    @Test
    fun deviceRelationshipDoesNotGrantAdbSetupByDefault() {
        assertFalse(PairedDevice("id", "discovery", "Windows", "windows", intimate = true).allowAdbSetupRequest)
    }
}
