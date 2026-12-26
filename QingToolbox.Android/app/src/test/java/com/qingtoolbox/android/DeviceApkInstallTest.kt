package com.qingtoolbox.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class DeviceApkInstallTest {
    @Test fun onlyIntimateComputersDefaultToAutomaticReceipt() {
        val peer = PairedDevice("pc", "discovery", "Laptop", "windows", intimate = true)
        assertEquals(true, DeviceApkInstall.shouldAutoReceive(peer))
        assertEquals(false, DeviceApkInstall.shouldAutoReceive(peer, false))
        assertEquals(false, DeviceApkInstall.shouldAutoReceive(peer.copy(intimate = false), true))
        assertEquals(false, DeviceApkInstall.shouldAutoReceive(peer.copy(platform = "android"), true))
    }

    @Test fun alertModesHaveIndependentChannelsForEverySoundAndVibrationCombination() {
        assertEquals(4, DeviceAlertMode.entries.map { it.channelId }.distinct().size)
        assertEquals(4, DeviceAlertMode.entries.map { it.sound to it.vibrate }.distinct().size)
        assertEquals(false, DeviceAlertMode.SILENT.sound || DeviceAlertMode.SILENT.vibrate)
    }

    private fun request(name: String, size: Int, extra: String = "") = (
        """{"version":1,"method":"android.apk.install","apkName":${MobileJson.quote(name)},"apkSize":$size$extra}"""
    ).toByteArray()

    @Test
    fun acceptsAnApkBaseNameAndLimitsEachRequest() {
        assertEquals(DeviceApkInstall.Metadata("工具箱.APK", 10), DeviceApkInstall.metadata(request("工具箱.APK", 10)))
        for (name in listOf("../a.apk", "C:\\a.apk", "a.zip", "untrusted\u202e.apk", "a".repeat(240) + ".apk")) {
            assertNull(DeviceApkInstall.metadata(request(name, 1)))
        }
        assertNull(DeviceApkInstall.metadata(request("a.apk", 0)))
        assertNull(DeviceApkInstall.metadata(request("a.apk", 268_435_457)))
        assertNull(DeviceApkInstall.metadata(request("a.apk", 1, ""","url":"https://example.com/a.apk"""")))
    }
}
