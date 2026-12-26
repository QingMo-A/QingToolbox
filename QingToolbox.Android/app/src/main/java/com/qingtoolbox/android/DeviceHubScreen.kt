package com.qingtoolbox.android

import android.content.Intent
import android.os.Build
import android.provider.Settings
import androidx.core.app.NotificationManagerCompat
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.HorizontalDivider
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.DesktopWindows
import androidx.compose.material.icons.outlined.Devices
import androidx.compose.material.icons.outlined.ErrorOutline
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.Smartphone
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.material3.FilterChip
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.material.icons.outlined.NotificationsOff
import androidx.compose.material.icons.outlined.Sync
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DeviceHubScreen(openDesktop: (PairedDevice) -> Unit) {
    val context = LocalContext.current
    val transferSession = remember(context) { QingTransferProcessSessionStore.get(context) }
    var transferTarget by remember { mutableStateOf<PairedDevice?>(null) }
    var transferAddress by remember { mutableStateOf<String?>(null) }
    var incoming by remember { mutableStateOf(false) }
    var showReceiveSettings by remember { mutableStateOf(false) }
    val incomingOffer by transferSession.connection.incomingOffer.collectAsStateWithLifecycle()
    LaunchedEffect(incomingOffer, transferTarget) {
        if (incomingOffer == null || transferTarget != null) return@LaunchedEffect
        val connection = transferSession.connection
        val paired = DeviceDiscoverySessionStore.get(context).pairing.snapshot.value.paired
            .firstOrNull { it.discoveryId == connection.targetDeviceId } ?: return@LaunchedEffect
        transferAddress = connection.targetAddress
        incoming = true
        transferTarget = paired
    }
    NearbyDevicesScreen(openDesktop, onReceiveSettings = { showReceiveSettings = true }, onTransferOpen = { peer, address ->
        val connection = transferSession.connection
        if (connection.progress.value != null || connection.incomingOffer.value != null) return@NearbyDevicesScreen
        if (connection.targetDeviceId != peer.discoveryId) connection.disconnect()
        connection.clearCompletion()
        transferSession.discovery.hintTrustedAddress(peer.discoveryId, address)
        transferAddress = address
        incoming = false
        transferTarget = peer
    })
    transferTarget?.let { target ->
        androidx.compose.runtime.key(target.discoveryId, incoming) {
            QingTransferDevicesScreen(
                targetDeviceId = target.discoveryId,
                targetName = target.name,
                targetAddress = transferAddress,
                incoming = incoming,
                onClose = { transferTarget = null },
            )
        }
    }
    if (showReceiveSettings) QingTransferReceiveSettingsDialog(onDismiss = { showReceiveSettings = false })
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun NearbyDevicesScreen(
    openDesktop: (PairedDevice) -> Unit,
    onReceiveSettings: () -> Unit,
    onTransferOpen: (PairedDevice, String?) -> Unit,
) {
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    val session = remember(context) { DeviceDiscoverySessionStore.get(context) }
    val state by session.snapshot.collectAsStateWithLifecycle()
    val pairing by session.pairing.snapshot.collectAsStateWithLifecycle()
    val scope = rememberCoroutineScope()
    var commandConsent by remember { mutableStateOf(DeviceCommands.enabled(context)) }
    var autoInput by remember { mutableStateOf(QingInputService.automatic(context)) }
    var commandPeer by remember { mutableStateOf<PairedDevice?>(null) }
    var commandResult by remember { mutableStateOf<String?>(null) }
    var commandBusy by remember { mutableStateOf(false) }
    var adbPermissionPeerId by remember { mutableStateOf<String?>(null) }
    var remotePermissionId by remember { mutableStateOf<String?>(null) }
    fun queryCommand(peer: PairedDevice, method: String) {
        commandBusy = true
        commandResult = null
        scope.launch {
            try {
                commandResult = withContext(Dispatchers.IO) { session.queryCommand(peer, method) }
            } catch (error: kotlinx.coroutines.CancellationException) {
                throw error
            } catch (_: Exception) {
                commandResult = context.getString(R.string.device_command_failed)
            } finally { commandBusy = false }
        }
    }

    commandPeer?.let { peer ->
        AlertDialog(
            onDismissRequest = { commandPeer = null },
            title = { Text(stringResource(R.string.device_command_title, peer.name)) },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    TextButton(enabled = !commandBusy, onClick = { queryCommand(peer, "device.capabilities.get") }) { Text(stringResource(R.string.device_command_capabilities)) }
                    TextButton(enabled = !commandBusy, onClick = { queryCommand(peer, "device.info.get") }) { Text(stringResource(R.string.device_command_info)) }
                    TextButton(enabled = !commandBusy, onClick = { queryCommand(peer, "device.battery.get") }) { Text(stringResource(R.string.device_command_battery)) }
                    if (commandBusy) CircularProgressIndicator(modifier = Modifier.size(22.dp))
                    commandResult?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
                }
            },
            confirmButton = { TextButton(onClick = { commandPeer = null }) { Text(stringResource(R.string.qing_transfer_close)) } },
        )
    }
    pairing.paired.firstOrNull { it.id == remotePermissionId && it.intimate && it.platform == "windows" }?.let { peer ->
        AlertDialog(
            onDismissRequest = { remotePermissionId = null },
            title = { Text(if (peer.autoRemote) "撤销自动授权？" else "允许自动远控？") },
            text = { Text(if (peer.autoRemote) "将结束来自 ${peer.name} 的控制，后续请求需手动确认。"
                else "手机解锁、通知可用且无线调试已开启时，${peer.name} 可无需再次确认就查看屏幕并操作手机。连接不设时限，可从通知栏结束。仅对你信任的电脑开启。") },
            confirmButton = { TextButton(onClick = {
                remotePermissionId = null
                scope.launch(Dispatchers.IO) { session.pairing.setAdbSetupRequestAllowed(peer.id, !peer.autoRemote, remote = true) }
            }) { Text(if (peer.autoRemote) "撤销" else "允许此电脑") } },
            dismissButton = { TextButton(onClick = { remotePermissionId = null }) { Text(stringResource(R.string.cancel)) } },
        )
    }
    pairing.paired.firstOrNull { it.id == adbPermissionPeerId }?.let { peer ->
        AlertDialog(
            onDismissRequest = { adbPermissionPeerId = null },
            title = { Text(stringResource(R.string.device_adb_setup_title)) },
            text = {
                Text(stringResource(if (peer.allowAdbSetupRequest) R.string.device_adb_setup_revoke_body
                    else R.string.device_adb_setup_allow_body, peer.name))
            },
            confirmButton = {
                TextButton(onClick = {
                    adbPermissionPeerId = null
                    scope.launch(Dispatchers.IO) {
                        session.pairing.setAdbSetupRequestAllowed(peer.id, !peer.allowAdbSetupRequest)
                    }
                }) {
                    Text(stringResource(if (peer.allowAdbSetupRequest) R.string.device_adb_setup_revoke
                        else R.string.device_adb_setup_allow))
                }
            },
            dismissButton = { TextButton(onClick = { adbPermissionPeerId = null }) { Text(stringResource(R.string.cancel)) } },
        )
    }
    var notificationAccess by remember { mutableStateOf(
        context.packageName in NotificationManagerCompat.getEnabledListenerPackages(context)
    ) }
    val needsLinkService = pairing.paired.isNotEmpty() || pairing.revocations.isNotEmpty()
    val linkRevision by DeviceLinkService.changes.collectAsStateWithLifecycle()
    val background = remember(linkRevision) { DeviceLinkService.enabled(context) }
    val boot = remember(linkRevision) { DeviceLinkService.boot(context) }
    LaunchedEffect(needsLinkService, background) {
        if (lifecycleOwner.lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) {
            DeviceLinkService.update(context, needsLinkService)
        }
    }
    var revokeCandidate by remember { mutableStateOf<PairedDevice?>(null) }

    DisposableEffect(lifecycleOwner, session) {
        val observer = LifecycleEventObserver { _, event ->
            when (event) {
                Lifecycle.Event.ON_START -> session.acquire("screen")
                Lifecycle.Event.ON_RESUME -> notificationAccess =
                    context.packageName in NotificationManagerCompat.getEnabledListenerPackages(context)
                Lifecycle.Event.ON_STOP -> session.release("screen")
                else -> Unit
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        if (lifecycleOwner.lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) session.acquire("screen")
        onDispose {
            lifecycleOwner.lifecycle.removeObserver(observer)
            session.release("screen")
        }
    }

    pairing.pending.firstOrNull()?.let { request ->
        AlertDialog(
            onDismissRequest = { if (!request.localApproved) session.pairing.decide(request.sessionId, false) },
            title = { Text(stringResource(R.string.device_hub_pair_title, request.name)) },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(stringResource(R.string.device_hub_pair_compare))
                    Text(request.code, style = MaterialTheme.typography.headlineMedium,
                        fontWeight = FontWeight.Bold, color = MaterialTheme.colorScheme.primary)
                    if (request.localApproved) Text(stringResource(R.string.device_hub_pair_waiting))
                }
            },
            confirmButton = {
                if (!request.localApproved) TextButton(onClick = {
                    session.pairing.decide(request.sessionId, true)
                }) { Text(stringResource(R.string.device_hub_pair_accept)) }
            },
            dismissButton = {
                if (!request.localApproved) TextButton(onClick = {
                    session.pairing.decide(request.sessionId, false)
                }) { Text(stringResource(R.string.device_hub_pair_reject)) }
            },
        )
    }
    pairing.actions.firstOrNull()?.let { request ->
        AlertDialog(
            onDismissRequest = { if (!request.localApproved) session.pairing.decideAction(request.sessionId, false) },
            title = { Text(stringResource(if (request.action == DeviceAction.UPGRADE)
                R.string.device_hub_upgrade_request else if (request.action == DeviceAction.DISCONNECT)
                R.string.device_hub_disconnect_request else R.string.device_hub_demote_request, request.name)) },
            text = { Text(stringResource(R.string.device_hub_action_confirm)) },
            confirmButton = {
                if (!request.localApproved) TextButton(onClick = {
                    session.pairing.decideAction(request.sessionId, true)
                }) { Text(stringResource(R.string.device_hub_pair_accept)) }
            },
            dismissButton = {
                if (!request.localApproved) TextButton(onClick = {
                    session.pairing.decideAction(request.sessionId, false)
                }) { Text(stringResource(R.string.device_hub_pair_reject)) }
            },
        )
    }
    pairing.notices.firstOrNull()?.let { notice ->
        AlertDialog(
            onDismissRequest = { session.pairing.acknowledgeNotice(notice.id) },
            title = { Text(stringResource(R.string.device_hub_action_done)) },
            text = { Text(stringResource(when (notice.action) {
                DeviceAction.UPGRADE -> R.string.device_hub_upgrade_done
                DeviceAction.DISCONNECT -> R.string.device_hub_disconnect_done
                DeviceAction.DEMOTE -> R.string.device_hub_demote_done
                DeviceAction.DISCONNECT_NOTICE -> R.string.device_hub_disconnect_done
            }, notice.name)) },
            confirmButton = { TextButton(onClick = { session.pairing.acknowledgeNotice(notice.id) }) {
                Text(stringResource(R.string.ok))
            } },
        )
    }
    revokeCandidate?.let { peer ->
        AlertDialog(
            onDismissRequest = { revokeCandidate = null },
            title = { Text(stringResource(R.string.device_hub_remove_title)) },
            text = { Text(stringResource(R.string.device_hub_remove_body, peer.name)) },
            confirmButton = { TextButton(onClick = {
                session.beginAction(peer.id, DeviceAction.DISCONNECT)
                revokeCandidate = null
            }) { Text(stringResource(R.string.device_hub_remove)) } },
            dismissButton = { TextButton(onClick = { revokeCandidate = null }) {
                Text(stringResource(R.string.cancel))
            } },
        )
    }

    val pairedIds = pairing.paired.mapTo(HashSet()) { it.discoveryId }
    val strangers = state.nearby.filterNot { it.discoveryId in pairedIds }
    val intimate = pairing.paired.filter { it.intimate }.sortedByDescending { it.id in pairing.online }
    val connected = pairing.paired.filterNot { it.intimate }.sortedByDescending { it.id in pairing.online }
    // A battery report older than this is stale enough that showing it would mislead.
    val freshBattery = { peer: PairedDevice ->
        pairing.batteries.firstOrNull {
            it.peerId == peer.id && System.currentTimeMillis() - it.receivedAtMs < 130_000L
        }
    }
    val nearbyAddress = { peer: PairedDevice ->
        state.nearby.firstOrNull { it.discoveryId == peer.discoveryId }?.address
    }

    var settingsOpen by rememberSaveable { mutableStateOf(false) }
    if (settingsOpen) {
        ModalBottomSheet(
            onDismissRequest = { settingsOpen = false },
            sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        ) {
            var keyboard by rememberSaveable { mutableStateOf(false) }
            Row(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                FilterChip(!keyboard, { keyboard = false }, { Text("设备连接") })
                FilterChip(keyboard, { keyboard = true }, { Text("Qing Input") })
            }
            Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
                if (keyboard) {
                    Text("Qing Input · 手机键盘", modifier = Modifier.padding(16.dp), style = MaterialTheme.typography.titleMedium)
                    Text("启用后点「切换输入法」选择 Qing Input。支持离线拼音、英文和符号，点键盘「外观」调整主题、键高和字号。电脑投屏可勾选直接输入。",
                        modifier = Modifier.padding(horizontal = 16.dp), style = MaterialTheme.typography.bodySmall)
                    Row {
                        TextButton(onClick = { context.startActivity(Intent(Settings.ACTION_INPUT_METHOD_SETTINGS)) }) { Text("启用输入法") }
                        TextButton(onClick = { context.getSystemService(android.view.inputmethod.InputMethodManager::class.java).showInputMethodPicker() }) { Text("切换输入法") }
                    }
                    DeviceOption("远控时自动切换", "允许已授权的电脑通过无线调试切换，连接结束后尝试恢复原键盘。", autoInput) {
                        QingInputService.setAutomatic(context, it)
                        autoInput = it
                    }
                    KeyboardBackupOptions()
                } else {
                    DeviceOption(stringResource(R.string.lan_commands), stringResource(R.string.lan_commands_hint),
                        commandConsent) {
                        DeviceCommands.setEnabled(context, it)
                        commandConsent = DeviceCommands.enabled(context)
                    }
                    if (needsLinkService) {
                        DeviceOption("后台设备连接", "离开设备页后保持连接，通知栏可随时停止。", background) {
                            DeviceLinkService.setBackground(context, it)
                            DeviceLinkService.update(context, true)
                        }
                        if (background) DeviceOption("开机恢复连接", "手机重启解锁或工具箱升级后恢复后台服务。", boot) {
                            DeviceLinkService.setBoot(context, it)
                        }
                    }
                    DeviceAlertOptions()
                }
            }
        }
    }

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = QingScreenPadding,
        verticalArrangement = Arrangement.spacedBy(QingSectionGap),
    ) {
        item {
            ThisDeviceCard(
                name = state.ownName,
                discoverable = state.available,
                onRefresh = session::restart,
                onReceiveSettings = onReceiveSettings,
                onSettings = { settingsOpen = true },
            )
        }
        if (pairing.paired.any { it.intimate && it.platform == "windows" } && !notificationAccess) item {
            QingNoticeCard(
                icon = Icons.Outlined.NotificationsOff,
                body = stringResource(R.string.device_hub_notification_access_hint),
                actionLabel = stringResource(R.string.device_hub_notification_access_action),
                onAction = {
                    runCatching { context.startActivity(Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS)) }
                },
            )
        }
        // One explanation for "nothing paired" instead of an empty heading per relationship:
        // the two groups only mean something once there is a device to put in them.
        if (pairing.paired.isEmpty()) item {
            ModuleEmptyCard(
                icon = Icons.Outlined.Devices,
                title = stringResource(R.string.device_hub_no_paired_title),
                body = stringResource(R.string.device_hub_no_paired_body),
            )
        }
        if (intimate.isNotEmpty()) {
            item { DeviceSectionHeader(stringResource(R.string.device_hub_intimate), intimate.size) }
            items(intimate, key = { "intimate:${it.id}" }) { peer ->
                PairedDeviceCard(peer, peer.id in pairing.online, freshBattery(peer),
                    inbound = peer.id in pairing.inbound, outbound = peer.id in pairing.outbound, nearby = nearbyAddress(peer) != null,
                    onRelationship = { session.beginAction(peer.id, DeviceAction.DEMOTE) },
                    onRemotePermission = if (peer.platform == "windows") ({ remotePermissionId = peer.id }) else null,
                    onDiagnostic = { refresh, value -> session.pairing.setDiagnosticPermission(peer.id, refresh, value) },
                    commands = commandConsent,
                    onDesktop = if (peer.platform == "windows") ({ openDesktop(peer) }) else null,
                    onToggleForwarding = { session.pairing.setNotificationForwarding(peer.id, !peer.forwardNotifications) },
                    onTransfer = { onTransferOpen(peer, nearbyAddress(peer)) },
                    onCommand = { commandResult = null; commandPeer = peer },
                    onAdbPermission = if (peer.platform == "windows" && Build.VERSION.SDK_INT >= 30)
                        ({ adbPermissionPeerId = peer.id }) else null,
                    onRemove = { revokeCandidate = peer })
            }
        }
        if (connected.isNotEmpty()) {
            item { DeviceSectionHeader(stringResource(R.string.device_hub_connected), connected.size) }
            items(connected, key = { "connected:${it.id}" }) { peer ->
                PairedDeviceCard(peer, peer.id in pairing.online, freshBattery(peer),
                    inbound = peer.id in pairing.inbound, outbound = peer.id in pairing.outbound, nearby = nearbyAddress(peer) != null,
                    onRelationship = { session.beginAction(peer.id, DeviceAction.UPGRADE) },
                    onToggleForwarding = { },
                    onTransfer = { onTransferOpen(peer, nearbyAddress(peer)) },
                    onAdbPermission = if (peer.platform == "windows" && Build.VERSION.SDK_INT >= 30)
                        ({ adbPermissionPeerId = peer.id }) else null,
                    onRemove = { revokeCandidate = peer })
            }
        }
        if (pairing.revocations.isNotEmpty()) item {
            QingNoticeCard(
                icon = Icons.Outlined.Sync,
                body = stringResource(R.string.device_hub_pending_disconnect, pairing.revocations.size),
            )
        }
        item {
            QingSectionHeader(
                title = stringResource(R.string.device_hub_nearby),
                // The search runs continuously, so its indicator belongs to the heading of the
                // list it fills rather than taking a row of its own above that list.
                trailing = if (state.searching) {
                    { CircularProgressIndicator(modifier = Modifier.size(18.dp), strokeWidth = 2.dp) }
                } else {
                    null
                },
            )
        }
        state.error?.let { error ->
            item {
                QingNoticeCard(
                    icon = Icons.Outlined.ErrorOutline,
                    body = stringResource(when (error) {
                        DeviceDiscoveryError.UNSUPPORTED -> R.string.device_hub_error_unsupported
                        DeviceDiscoveryError.START_FAILED -> R.string.device_hub_error_start
                        DeviceDiscoveryError.ADVERTISE_FAILED -> R.string.device_hub_error_advertise
                        DeviceDiscoveryError.SEARCH_FAILED -> R.string.device_hub_error_search
                    }),
                    tone = QingNoticeTone.ERROR,
                )
            }
        }
        pairing.error?.let { error ->
            item {
                QingNoticeCard(
                    icon = Icons.Outlined.ErrorOutline,
                    body = stringResource(pairingErrorResource(error)),
                    tone = QingNoticeTone.ERROR,
                    actionLabel = stringResource(R.string.ok),
                    onAction = session.pairing::clearError,
                )
            }
        }
        if (strangers.isEmpty() && state.error == null) item {
            Text(
                text = stringResource(
                    if (state.searching) R.string.qing_transfer_searching else R.string.device_hub_none,
                ),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(start = 2.dp),
            )
        }
        items(strangers, key = { "nearby:${it.serviceName}" }) { peer ->
            QingCard(modifier = Modifier.fillMaxWidth()) {
                Row(
                    modifier = Modifier.fillMaxWidth().padding(16.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(14.dp),
                ) {
                    DevicePlatformSurface(peer.platform)
                    Column(modifier = Modifier.weight(1f)) {
                        Text(peer.name, style = MaterialTheme.typography.titleMedium,
                            fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(devicePlatformLabel(peer.platform),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    QingSecondaryButton(onClick = { session.beginPair(peer.discoveryId) }) {
                        Text(stringResource(R.string.device_hub_pair_action))
                    }
                }
            }
        }
    }
}

@Composable
private fun DeviceAlertOptions() {
    val context = LocalContext.current
    val manager = remember(context) { NotificationManagerCompat.from(context) }
    var mode by remember { mutableStateOf(DeviceAlerts.mode(context)) }
    var allowed by remember { mutableStateOf(manager.areNotificationsEnabled()) }
    androidx.lifecycle.compose.LifecycleEventEffect(Lifecycle.Event.ON_RESUME) {
        allowed = manager.areNotificationsEnabled()
    }
    val permission = androidx.activity.compose.rememberLauncherForActivityResult(
        androidx.activity.result.contract.ActivityResultContracts.RequestPermission()
    ) { allowed = it }
    HorizontalDivider(Modifier.padding(horizontal = 16.dp), color = MaterialTheme.colorScheme.outlineVariant)
    Column(Modifier.padding(horizontal = 16.dp, vertical = 12.dp)) {
        Text("设备消息提醒", style = MaterialTheme.typography.titleSmall)
        Text("安装包、文件接收、远控、打开应用和无线调试请求。静音仍显示通知，实际效果以系统通知设置为准。",
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        for (pair in DeviceAlertMode.entries.chunked(2)) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for (option in pair) {
                    FilterChip(selected = mode == option, onClick = {
                        DeviceAlerts.select(context, option)
                        mode = option
                    }, label = { Text(option.label) }, modifier = Modifier.weight(1f))
                }
            }
        }
        if (!allowed) Text("系统通知已关闭，后台可能收不到提醒。", color = MaterialTheme.colorScheme.error,
            style = MaterialTheme.typography.bodySmall)
        Row {
            TextButton(onClick = {
                if (!allowed && Build.VERSION.SDK_INT >= 33) {
                    permission.launch(android.Manifest.permission.POST_NOTIFICATIONS)
                } else {
                    DeviceAlerts.request(context, 2753, "设备消息提醒", "这是一条测试通知 · ${mode.label}", 8_000)
                }
            }, enabled = allowed || Build.VERSION.SDK_INT >= 33) { Text(if (allowed) "测试提醒" else "允许通知") }
            TextButton(onClick = {
                val settings = Intent(if (allowed) Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS
                    else Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                    .putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
                if (allowed) settings.putExtra(Settings.EXTRA_CHANNEL_ID, DeviceAlerts.channel(context))
                runCatching { context.startActivity(settings) }
            }) { Text("系统通知设置") }
        }
    }
}

@Composable
private fun KeyboardBackupOptions() {
    val app = LocalContext.current.applicationContext
    val scope = rememberCoroutineScope()
    var enabled by remember { mutableStateOf(KeyboardMemory.enabled(app)) }
    var message by remember { mutableStateOf(if (KeyboardMemory.failed(app)) "上次备份失败，请重新选择文件。" else "") }
    var busy by remember { mutableStateOf(false) }
    var total by remember { mutableStateOf<Long?>(null) }
    LaunchedEffect(busy) {
        if (!busy) total = runCatching { KeyboardMemory.size(app) }.getOrNull()
    }
    fun update(result: String, action: suspend () -> Unit) {
        busy = true
        scope.launch {
            message = runCatching { action() }.fold({ result }, { "操作失败，请检查文件格式和读写权限。" })
            enabled = KeyboardMemory.enabled(app)
            busy = false
        }
    }
    val create = androidx.activity.compose.rememberLauncherForActivityResult(
        androidx.activity.result.contract.ActivityResultContracts.CreateDocument("application/octet-stream")
    ) { uri -> if (uri != null) update("已备份，之后自动更新。") { KeyboardMemory.configure(app,uri) } }
    val restore = androidx.activity.compose.rememberLauncherForActivityResult(
        androidx.activity.result.contract.ActivityResultContracts.OpenDocument()
    ) { uri -> if (uri != null) update("已合并记忆。重装后请重新开启自动备份。") { KeyboardMemory.restore(app,uri) } }
    HorizontalDivider(Modifier.padding(horizontal=16.dp))
    Column(Modifier.padding(16.dp)) {
        Text(total?.let { "选词记忆 · $it 条记录" } ?: "选词记忆", style = MaterialTheme.typography.titleMedium)
        if (KeyboardMemory.storageFailed(app)) Text("上次保存失败，请检查手机可用空间。", color = MaterialTheme.colorScheme.error)
        Text("本机持续学习自造词、搭配、选词和纠错偏好，不按条数清理。一次选词可能产生多条记录。覆盖升级保留记忆，卸载前请备份。备份含明文自造词、拼音和搭配，请妥善保管。", style = MaterialTheme.typography.bodySmall)
        Row {
            TextButton(enabled = !busy, onClick = {
                if (enabled) update("已关闭，原备份文件保留。") { KeyboardMemory.configure(app,null) }
                else create.launch("QingInput.qim")
            }) { Text(if (enabled) "停止自动备份" else "开启自动备份") }
            TextButton(enabled = !busy, onClick = { restore.launch(arrayOf("*/*")) }) { Text("合并恢复") }
        }
        if (message.isNotEmpty()) Text(message,style=MaterialTheme.typography.bodySmall)
    }
}

@Composable
private fun ThisDeviceCard(
    onSettings: () -> Unit,
    name: String,
    discoverable: Boolean,
    onRefresh: () -> Unit,
    onReceiveSettings: () -> Unit,
) {
    QingCard(modifier = Modifier.fillMaxWidth()) {
        Row(
            modifier = Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp, top = 16.dp, bottom = 16.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            // This card describes the phone in the reader's hand, so it gets the phone glyph
            // rather than the generic device one, on the accent rather than a neutral tile.
            QingIconSurface(
                modifier = Modifier.size(48.dp),
                containerColor = MaterialTheme.colorScheme.primaryContainer,
            ) {
                Icon(Icons.Outlined.Smartphone, contentDescription = null,
                    tint = MaterialTheme.colorScheme.onPrimaryContainer)
            }
            Column(modifier = Modifier.weight(1f).padding(start = 6.dp)) {
                Text(name, style = MaterialTheme.typography.titleMedium,
                    fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    QingStatusDot(online = discoverable)
                    Text(
                        stringResource(if (discoverable) R.string.device_hub_discoverable else R.string.device_hub_offline),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            IconButton(onClick = onRefresh) {
                Icon(Icons.Outlined.Refresh, contentDescription = stringResource(R.string.qing_transfer_refresh))
            }
        }
        HorizontalDivider(Modifier.padding(horizontal = 16.dp), color = MaterialTheme.colorScheme.outlineVariant)
        Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), horizontalArrangement = Arrangement.SpaceBetween) {
            TextButton(onClick = onReceiveSettings) {
                Icon(Icons.Outlined.Folder, null, Modifier.size(18.dp))
                Text(stringResource(R.string.qing_transfer_receive_settings), Modifier.padding(start = 6.dp))
            }
            TextButton(onClick = onSettings) { Text("连接与键盘") }
        }
    }
}

@Composable
private fun DeviceOption(title:String, hint:String, checked:Boolean, change:(Boolean)->Unit) {
    HorizontalDivider(Modifier.padding(horizontal=16.dp), color=MaterialTheme.colorScheme.outlineVariant)
    Row(Modifier.fillMaxWidth().padding(horizontal=16.dp, vertical=10.dp),
        verticalAlignment=Alignment.CenterVertically, horizontalArrangement=Arrangement.spacedBy(12.dp)) {
        Column(Modifier.weight(1f),verticalArrangement=Arrangement.spacedBy(3.dp)) {
            Text(title,style=MaterialTheme.typography.titleSmall)
            Text(hint,style=MaterialTheme.typography.bodySmall,color=MaterialTheme.colorScheme.onSurfaceVariant)
        }
        QingSwitch(checked,change,Modifier.semantics { contentDescription = title })
    }
}

@Composable
private fun RemoteOption(peer:PairedDevice, commands:Boolean, change:()->Unit) {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    var gate by remember(peer.autoRemote,peer.id) { mutableStateOf(RemoteControl.gate(context,peer)) }
    DisposableEffect(owner,peer.id,peer.autoRemote) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) gate = RemoteControl.gate(context,peer)
        }
        owner.lifecycle.addObserver(observer)
        onDispose { owner.lifecycle.removeObserver(observer) }
    }
    val hint = when {
        !peer.autoRemote -> R.string.remote_manual
        !commands -> R.string.remote_commands_off
        gate == RemoteGate.WIFI -> R.string.remote_wifi
        gate == RemoteGate.NOTIFICATIONS -> R.string.remote_notice
        gate == RemoteGate.LOCKED -> R.string.remote_locked
        else -> R.string.remote_ready
    }
    DeviceOption(stringResource(R.string.remote_accept),stringResource(hint),peer.autoRemote) { change() }
}

@Composable
private fun DeviceSectionHeader(title: String, count: Int) {
    QingSectionHeader(
        title = title,
        trailing = {
            Text(
                text = count.toString(),
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        },
    )
}

@Composable
private fun DevicePlatformSurface(platform: String) {
    QingIconSurface(
        modifier = Modifier.size(44.dp),
        containerColor = MaterialTheme.colorScheme.secondaryContainer,
    ) {
        Icon(devicePlatformIcon(platform), contentDescription = null,
            tint = MaterialTheme.colorScheme.onSecondaryContainer)
    }
}

@Composable
private fun devicePlatformLabel(platform: String): String =
    stringResource(if (platform == "windows") R.string.qing_transfer_windows else R.string.qing_transfer_android)

@Composable
private fun PairedDeviceCard(
    peer: PairedDevice,
    online: Boolean,
    battery: DeviceBattery?,
    inbound: Boolean, outbound: Boolean, nearby: Boolean,
    onRelationship: () -> Unit,
    onToggleForwarding: () -> Unit,
    onTransfer: () -> Unit,
    onCommand: (() -> Unit)? = null,
    onAdbPermission: (() -> Unit)? = null,
    onRemotePermission: (() -> Unit)? = null,
    onDiagnostic: ((Boolean, Boolean) -> Unit)? = null,
    commands:Boolean = false,
    onDesktop: (() -> Unit)? = null,
    onRemove: () -> Unit,
) {
    var menuOpen by remember { mutableStateOf(false) }
    var permissions by rememberSaveable(peer.id) { mutableStateOf(false) }
    val platformLabel = devicePlatformLabel(peer.platform)
    val details = if (battery == null) platformLabel else platformLabel + " · " + stringResource(
        R.string.device_hub_battery,
        battery.percent,
        if (battery.charging) stringResource(R.string.device_hub_charging) else "",
    ).trim()
    QingCard(modifier = Modifier.fillMaxWidth()) {
        Column(modifier = Modifier.padding(start = 16.dp, end = 8.dp, top = 16.dp, bottom = 4.dp)) {
            Row(
                modifier = Modifier.padding(end = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                DevicePlatformSurface(peer.platform)
                Column(modifier = Modifier.weight(1f)) {
                    Text(peer.name, style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(details, style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                Column(
                    horizontalAlignment = Alignment.End,
                    verticalArrangement = Arrangement.spacedBy(2.dp),
                ) {
                    Row(verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        QingStatusDot(online)
                        Text(when {
                            !online && nearby -> "可发现 · 待验证"
                            !online -> stringResource(R.string.device_hub_peer_offline)
                            inbound && outbound -> "双向在线"
                            inbound -> "已验证入站"
                            outbound -> "已验证出站"
                            else -> stringResource(R.string.device_hub_peer_online)
                        },
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }
            // The everyday action is a labelled button; changing or ending the relationship
            // is rarer and harder to undo, so it waits behind the overflow menu.
            Row(Modifier.padding(vertical=8.dp),verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement=Arrangement.spacedBy(6.dp)) {
                QingSecondaryButton(onClick = onTransfer, enabled = online, modifier = Modifier.weight(1f)) {
                    Text(stringResource(R.string.qing_transfer_send_file))
                }
                if (onDesktop != null) QingPrimaryButton(onClick = onDesktop, enabled = online,
                    modifier=Modifier.weight(1f)) { Text(stringResource(R.string.control_pc)) }
                Box {
                    IconButton(onClick = { menuOpen = true }) {
                        Icon(Icons.Outlined.MoreVert, contentDescription = stringResource(R.string.device_hub_more_actions))
                    }
                    DropdownMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }) {
                        if (peer.intimate) DropdownMenuItem(
                            text = { Text(if (permissions) "收起设备权限" else "设备权限") },
                            onClick = { menuOpen = false; permissions = !permissions },
                        )
                        if (onCommand != null) DropdownMenuItem(
                            text = { Text(stringResource(R.string.device_command_action)) },
                            enabled = online,
                            onClick = { menuOpen = false; onCommand() },
                        )
                        if (onAdbPermission != null) DropdownMenuItem(
                            text = { Text(stringResource(if (peer.allowAdbSetupRequest)
                                R.string.device_adb_setup_revoke else R.string.device_adb_setup_allow)) },
                            onClick = { menuOpen = false; onAdbPermission() },
                        )
                        DropdownMenuItem(
                            text = {
                                Text(stringResource(if (peer.intimate) R.string.device_hub_make_connected
                                    else R.string.device_hub_make_intimate))
                            },
                            onClick = {
                                menuOpen = false
                                onRelationship()
                            },
                        )
                        DropdownMenuItem(
                            text = {
                                Text(stringResource(R.string.device_hub_remove),
                                    color = MaterialTheme.colorScheme.error)
                            },
                            onClick = {
                                menuOpen = false
                                onRemove()
                            },
                        )
                    }
                }
            }
        }
        if (permissions && peer.intimate) {
            Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp),
                horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                Text("设备权限", style = MaterialTheme.typography.titleSmall)
                TextButton(onClick = { permissions = false }) { Text("收起") }
            }
            val app = LocalContext.current
            DeviceOption("剪贴板互传", "互传新复制的文本和链接，替换系统剪贴板，保留两分钟。后台发送需将 Qing Input 设为默认输入法。", peer.clipboardRelay) {
                DeviceDiscoverySessionStore.get(app).pairing.setClipboardRelay(peer.id, it)
            }
        }
        if (permissions && peer.intimate && onRemotePermission != null) {
            DeviceOption("通知转发", "将手机通知同步到这台电脑。", peer.forwardNotifications) {
                onToggleForwarding()
            }
            RemoteOption(peer, commands, onRemotePermission)
            val app = LocalContext.current
            var autoApk by remember(peer.id) { mutableStateOf(DeviceApkInstall.autoReceive(app, peer)) }
            DeviceOption("自动接收安装包", (if (commands) "" else "局域网指令已关闭，设置暂不生效。") +
                "自动接收这台亲密电脑的安装请求，仍需在 Android 安装器确认。关闭后每次询问。", autoApk) {
                DeviceApkInstall.setAutoReceive(app, peer, it)
                autoApk = it
            }
            if (peer.allowAdbSetupRequest) {
                var sharing by remember(peer.id) { mutableStateOf(DeviceAdbSetupRequest.shares(app, peer.id)) }
                DeviceOption("共享无线调试连接地址", "仅向这台电脑返回本机已开启的无线调试地址，不开启调试、不替代系统配对。", sharing) {
                    DeviceAdbSetupRequest.share(app, peer.id, it)
                    sharing = it
                }
            }
            if (onDiagnostic != null) {
                val hint = if (commands) "" else "局域网指令已关闭，授权暂不生效。"
                DeviceOption("允许读取诊断", hint + "此电脑可读取服务状态和最近 256 条脱敏设备日志。", peer.diagnostics) {
                    onDiagnostic(false, it)
                }
                DeviceOption("允许刷新发现", hint + "此电脑可请求重新发现局域网设备。", peer.refreshAllowed) {
                    onDiagnostic(true, it)
                }
            }
        }
    }
}

/**
 * The glyph for a peer, picked from the platform that peer reported.
 *
 * `platform` is validated as `android` or `windows` as it crosses the wire, but it stays a
 * claim about software rather than a fact about the hardware, so it is only ever allowed to
 * choose a picture — no behaviour may branch on it. Unknown values fall through to the phone
 * glyph rather than to nothing, so a peer is never drawn iconless.
 */
internal fun devicePlatformIcon(platform: String): ImageVector =
    if (platform == "windows") Icons.Outlined.DesktopWindows else Icons.Outlined.Smartphone

private fun pairingErrorResource(error: DevicePairingError): Int = when (error) {
    DevicePairingError.UNAVAILABLE -> R.string.device_hub_pair_unavailable
    DevicePairingError.CONNECTION_FAILED -> R.string.device_hub_pair_connection_failed
    DevicePairingError.HANDSHAKE_FAILED, DevicePairingError.ID_MISMATCH -> R.string.device_hub_pair_handshake_failed
    DevicePairingError.ALREADY_PAIRED -> R.string.device_hub_pair_already
    DevicePairingError.KEY_CHANGED -> R.string.device_hub_pair_key_changed
    DevicePairingError.TIMED_OUT -> R.string.device_hub_pair_timeout
    DevicePairingError.REMOTE_REJECTED -> R.string.device_hub_pair_remote_rejected
    DevicePairingError.SAVE_FAILED -> R.string.device_hub_pair_save_failed
    DevicePairingError.TOO_MANY -> R.string.device_hub_pair_too_many
    DevicePairingError.LOCAL_REJECTED -> R.string.device_hub_pair_remote_rejected
}
