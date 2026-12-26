package com.qingtoolbox.android

import android.os.Bundle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.appcompat.app.AppCompatActivity

class MainActivity : AppCompatActivity() {
    private val offerTap = androidx.compose.runtime.mutableIntStateOf(0)

    override fun onNewIntent(intent: android.content.Intent) {
        super.onNewIntent(intent)
        if (intent.action == TransferReceiveNotifications.OPEN_REQUEST) offerTap.intValue++
    }
    private val viewModel: QingToolboxViewModel by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            QingToolboxApp(viewModel = viewModel, offerTap = offerTap.intValue)
        }
    }

    override fun onStart() {
        super.onStart()
        // Root can be granted or revoked while the shell is in the background, so the edition
        // is re-derived every time the user comes back rather than only at cold start.
        viewModel.refreshRootAccess()
        val pairing = DeviceDiscoverySessionStore.get(this).pairing.snapshot.value
        if (pairing.paired.isNotEmpty() || pairing.revocations.isNotEmpty()) {
            DeviceLinkService.update(this, true)
        }
    }
}
