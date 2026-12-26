package com.qingtoolbox.android

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Pins how root access becomes an edition, and how an edition decides which modules run.
 *
 * Executing `su` cannot happen in a JVM test, so the part that reads its answer is tested on
 * its own: that is the part that must not mistake a refusal for a grant.
 */
class ToolboxEditionTest {
    @Test
    fun onlyAGrantedRootShellIsTheEnhancedEdition() {
        RootAccessState.entries.forEach { state ->
            val expected = if (state == RootAccessState.GRANTED) ToolboxEdition.ENHANCED else ToolboxEdition.STANDARD
            assertEquals("$state", expected, state.edition)
        }
    }

    @Test
    fun enhancedIsASupersetOfStandard() {
        assertTrue(ToolboxEdition.STANDARD.allows(ToolboxEdition.STANDARD))
        assertFalse(ToolboxEdition.STANDARD.allows(ToolboxEdition.ENHANCED))
        assertTrue(ToolboxEdition.ENHANCED.allows(ToolboxEdition.STANDARD))
        assertTrue(ToolboxEdition.ENHANCED.allows(ToolboxEdition.ENHANCED))
    }

    @Test
    fun recognisesARootShellFromItsIdOutput() {
        assertTrue(RootProbe.isRootShell(0, "uid=0(root) gid=0(root) groups=0(root) context=u:r:magisk:s0\n"))
        assertTrue(RootProbe.isRootShell(0, "uid=0 gid=0\n"))
    }

    @Test
    fun aRefusalIsNeverReadAsAGrant() {
        // Denied by the root manager.
        assertFalse(RootProbe.isRootShell(1, "Permission denied\n"))
        // A stub that exits cleanly but still runs as the app.
        assertFalse(RootProbe.isRootShell(0, "uid=10234(u0_a234) gid=10234(u0_a234)\n"))
        // uid 0 printed, but the shell failed: the exit code still has to agree.
        assertFalse(RootProbe.isRootShell(1, "uid=0(root)\n"))
        // A uid that merely starts with a zero digit is not root.
        assertFalse(RootProbe.isRootShell(0, "uid=0123(u0_a123)\n"))
        assertFalse(RootProbe.isRootShell(0, ""))
    }

    @Test
    fun theRootNamespaceIsMatchedByItsPrefixOnly() {
        assertTrue(MobileModuleCapabilities.requiresRoot("root.shell"))
        assertTrue(MobileModuleCapabilities.requiresRoot("root.hook.lsposed"))
        assertFalse(MobileModuleCapabilities.requiresRoot("device.info"))
        assertFalse(MobileModuleCapabilities.requiresRoot("rooted.check"))
        assertFalse(MobileModuleCapabilities.requiresRoot("root"))
    }

    @Test
    fun aModuleNeedsEnhancedAsSoonAsItDeclaresAnyRootCapability() {
        assertEquals(ToolboxEdition.STANDARD, module(emptyList()).requiredEdition)
        assertEquals(ToolboxEdition.STANDARD, module(listOf("device.info", "clipboard.write")).requiredEdition)
        assertEquals(ToolboxEdition.ENHANCED, module(listOf("clipboard.write", "root.shell")).requiredEdition)
    }

    @Test
    fun theHomeGridKeepsTwoColumnsOnAPhoneAndWidensOnLargerScreens() {
        assertEquals(2, moduleGridColumns(320))
        assertEquals(2, moduleGridColumns(411))
        assertEquals(3, moduleGridColumns(600))
        assertEquals(4, moduleGridColumns(840))
        assertEquals(4, moduleGridColumns(1280))
    }

    private fun module(capabilities: List<String>) = InstalledMobileModule(
        manifest = MobileModuleManifest(
            schemaVersion = MobileModuleManifest.SCHEMA_VERSION,
            id = "qing.sample",
            version = "0.1.0",
            apiVersion = MobileModuleManifest.API_VERSION,
            displayName = LocalizedModuleText.of("Sample"),
            description = LocalizedModuleText.EMPTY,
            runtimeType = MobileModuleManifest.RUNTIME_WEB,
            entry = "web/index.html",
            glyph = MobileModuleManifest.DEFAULT_GLYPH,
            accent = MobileModuleManifest.DEFAULT_ACCENT,
            capabilities = capabilities,
            payloadHash = "0".repeat(64),
        ),
        directory = File("C:/modules/qing.sample"),
        sizeBytes = 1024,
    )
}
