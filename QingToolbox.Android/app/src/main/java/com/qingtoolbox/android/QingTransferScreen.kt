package com.qingtoolbox.android

import android.app.Activity
import android.content.ClipDescription
import android.content.ContentResolver
import android.content.Context
import android.content.ContextWrapper
import android.net.Uri
import android.provider.DocumentsContract
import android.view.DragAndDropPermissions
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.draganddrop.dragAndDropTarget
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draganddrop.DragAndDropEvent
import androidx.compose.ui.draganddrop.DragAndDropTarget
import androidx.compose.ui.draganddrop.toAndroidDragEvent
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import android.provider.OpenableColumns
import android.content.res.AssetFileDescriptor
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
internal fun shouldKeepTransferSession(state: QingTransferConnectionState): Boolean =
    state == QingTransferConnectionState.CONNECTED

internal fun shouldShowIncomingDialog(
    state: QingTransferConnectionState,
    peer: QingTransferPeer?,
): Boolean = state == QingTransferConnectionState.WAITING_APPROVAL && peer != null

private const val MaxPendingFiles = 100
private enum class SendStatus { Queued, Sending, Sent, Failed }
private data class QueuedFile(
    val id: Long,
    val uri: Uri,
    val name: String,
    val size: Long,
    val status: SendStatus = SendStatus.Queued,
    val error: QingTransferErrorCode? = null,
)

@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun QingTransferDevicesScreen(
    targetDeviceId: String,
    targetName: String,
    targetAddress: String?,
    incoming: Boolean,
    onClose: () -> Unit,
) {
    val context = LocalContext.current
    val activity = remember(context) { context.findTransferActivity() }
    val session = remember(context) { QingTransferProcessSessionStore.get(context) }
    val discovery = session.discovery
    val connection = session.connection
    val peers by session.peers.collectAsStateWithLifecycle()
    val connectionState by connection.state.collectAsStateWithLifecycle()
    val incomingPeer by connection.incomingPeer.collectAsStateWithLifecycle()
    val incomingOffer by connection.incomingOffer.collectAsStateWithLifecycle()
    val transferProgress by connection.progress.collectAsStateWithLifecycle()
    val lastCompleted by connection.lastCompleted.collectAsStateWithLifecycle()
    val connectionError by connection.error.collectAsStateWithLifecycle()
    val scope = rememberCoroutineScope()
    val files = remember { mutableStateListOf<QueuedFile>() }
    val addLock = remember { Mutex() }
    val permissions = remember { mutableListOf<DragAndDropPermissions>() }
    var sequence by remember { mutableLongStateOf(0) }
    var adding by remember { mutableIntStateOf(0) }
    var fileIssue by remember { mutableIntStateOf(0) }
    var dragOver by remember { mutableStateOf(false) }
    var saveOffer by remember { mutableStateOf<QingTransferFileOffer?>(null) }
    val ownsConnection = connection.targetDeviceId == targetDeviceId
    val waiting = files.any { it.status == SendStatus.Queued || it.status == SendStatus.Sending }

    fun setResult(id: Long, error: QingTransferErrorCode?) {
        val index = files.indexOfFirst { it.id == id }
        if (index >= 0) files[index] = files[index].copy(
            status = if (error == null) SendStatus.Sent else SendStatus.Failed,
            error = error,
        )
    }

    fun addFiles(uris: List<Uri>) {
        if (uris.isEmpty()) return
        if (adding == 0 && files.none { it.status == SendStatus.Queued || it.status == SendStatus.Sending }) files.clear()
        adding++
        scope.launch {
            try {
                addLock.withLock {
                    val selected = withContext(Dispatchers.IO) {
                        uris.distinct().take(MaxPendingFiles).map { uri ->
                            val details = runCatching {
                                if (uri.scheme == ContentResolver.SCHEME_CONTENT &&
                                    context.contentResolver.getType(uri) != DocumentsContract.Document.MIME_TYPE_DIR) {
                                    queryTransferFile(context, uri)
                                } else null
                            }.getOrNull()
                            Triple(uri, details?.first ?: uri.lastPathSegment.orEmpty(), details?.second ?: -1L)
                        }
                    }
                    val activeUris = files.filter { it.status == SendStatus.Queued || it.status == SendStatus.Sending }
                        .mapTo(mutableSetOf()) { it.uri }
                    val additions = selected.filter { it.first !in activeUris }
                    val slots = MaxPendingFiles - activeUris.size
                    fileIssue = if (uris.size > MaxPendingFiles || additions.size > slots) R.string.qing_transfer_queue_limit else 0
                    additions.take(slots).forEach { (uri, name, size) ->
                        val valid = size in 0..QingTransferProtocol.MAX_FILE_BYTES
                        files += QueuedFile(++sequence, uri, name, size,
                            if (valid) SendStatus.Queued else SendStatus.Failed,
                            if (valid) null else QingTransferErrorCode.TRANSFER_FAILED)
                    }
                    while (files.size > 2 * MaxPendingFiles) {
                        val index = files.indexOfFirst { it.status == SendStatus.Sent || it.status == SendStatus.Failed }
                        if (index < 0) break
                        files.removeAt(index)
                    }
                }
            } finally {
                adding--
            }
        }
    }

    val addDroppedFiles by rememberUpdatedState<(List<Uri>) -> Unit>({ addFiles(it) })
    val dropTarget = remember(activity) {
        object : DragAndDropTarget {
            override fun onEntered(event: DragAndDropEvent) { dragOver = true }
            override fun onExited(event: DragAndDropEvent) { dragOver = false }
            override fun onEnded(event: DragAndDropEvent) { dragOver = false }
            override fun onDrop(event: DragAndDropEvent): Boolean {
                dragOver = false
                val nativeEvent = event.toAndroidDragEvent()
                val clip = nativeEvent.clipData ?: return false
                val uris = (0 until minOf(clip.itemCount, MaxPendingFiles + 1)).mapNotNull {
                    clip.getItemAt(it).uri?.takeIf { uri -> uri.scheme == ContentResolver.SCHEME_CONTENT }
                }
                if (uris.isEmpty()) return false
                // Keep the temporary URI grants alive for items waiting their turn.
                runCatching { activity?.requestDragAndDropPermissions(nativeEvent) }.getOrNull()?.let(permissions::add)
                addDroppedFiles(uris)
                return true
            }
        }
    }
    val sendLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments(), ::addFiles)
    val saveLauncher = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { uri ->
        val offer = saveOffer
        saveOffer = null
        if (offer != null && offer === connection.incomingOffer.value) {
            if (uri != null) connection.acceptIncoming(uri) else connection.rejectIncomingFile()
        }
    }

    DisposableEffect(discovery, connection) {
        discovery.acquire("transfer-screen")
        onDispose {
            discovery.release("transfer-screen")
            if (!incoming && connection.targetDeviceId == targetDeviceId &&
                files.any { it.status == SendStatus.Sending || it.status == SendStatus.Queued }) connection.cancelTransfer()
            permissions.forEach { it.release() }
            permissions.clear()
        }
    }

    LaunchedEffect(waiting, adding) {
        if (!waiting && adding == 0) {
            permissions.forEach { it.release() }
            permissions.clear()
        }
    }

    // A single worker owns this dialog's queue. Appending to the list does not restart it.
    LaunchedEffect(waiting, targetDeviceId) {
        if (!waiting || incoming) return@LaunchedEffect
        while (true) {
            val file = files.firstOrNull { it.status == SendStatus.Queued } ?: break
            if (connection.state.value == QingTransferConnectionState.IDLE) {
                val peer = withTimeoutOrNull(15_000) {
                    session.peers.first { list -> list.any { QingTransferTarget.matches(it, targetDeviceId, targetAddress) } }
                        .first { QingTransferTarget.matches(it, targetDeviceId, targetAddress) }
                }
                if (peer == null) {
                    files.filter { it.status == SendStatus.Queued }.forEach { setResult(it.id, QingTransferErrorCode.UNABLE_TO_CONNECT) }
                    break
                }
                // An incoming offer may have arrived while resolving addresses.
                if (connection.state.value == QingTransferConnectionState.IDLE) {
                    connection.targetDeviceId = targetDeviceId
                    connection.targetAddress = targetAddress
                    connection.connect(peer)
                }
            }
            val connected = withTimeoutOrNull(15_000) {
                connection.state.first { it == QingTransferConnectionState.CONNECTED || it == QingTransferConnectionState.IDLE }
            } == QingTransferConnectionState.CONNECTED
            if (!connected || connection.targetDeviceId != targetDeviceId) {
                val error = connection.error.value ?: QingTransferErrorCode.UNABLE_TO_CONNECT
                files.filter { it.status == SendStatus.Queued }.forEach { setResult(it.id, error) }
                break
            }
            if (connection.incomingOffer.value != null || connection.progress.value?.receiving == true) {
                combine(connection.incomingOffer, connection.progress, connection.state) { offer, progress, state ->
                    (offer == null && progress == null) || state == QingTransferConnectionState.IDLE
                }.first { it }
                continue
            }
            val index = files.indexOfFirst { it.id == file.id && it.status == SendStatus.Queued }
            if (index < 0) continue
            files[index] = file.copy(status = SendStatus.Sending)
            val result = try {
                connection.sendFile(file.uri, file.name, file.size).await()
            } catch (error: CancellationException) {
                if (!currentCoroutineContext().isActive) throw error
                QingTransferErrorCode.DISCONNECTED
            }
            setResult(file.id, result)
        }
    }

    if (ownsConnection && shouldShowIncomingDialog(connectionState, incomingPeer)) incomingPeer?.let { peer ->
        AlertDialog(
            onDismissRequest = { connection.rejectIncoming() },
            title = { Text(stringResource(R.string.qing_transfer_incoming_title)) },
            text = { Text(stringResource(R.string.qing_transfer_incoming_body, peer.displayName)) },
            confirmButton = { TextButton(onClick = { connection.acceptIncoming() }) { Text(stringResource(R.string.qing_transfer_accept)) } },
            dismissButton = { TextButton(onClick = { connection.rejectIncoming() }) { Text(stringResource(R.string.qing_transfer_reject)) } },
        )
    }

    fun close() {
        if (waiting || adding > 0 || ownsConnection && (incomingOffer != null || transferProgress != null)) return
        if (connection.targetDeviceId == targetDeviceId && !incoming) connection.disconnect()
        onClose()
    }

    Dialog(onDismissRequest = ::close, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        val dropModifier = if (incoming) Modifier else Modifier.dragAndDropTarget(
            shouldStartDragAndDrop = { event ->
                val types = event.toAndroidDragEvent().clipDescription
                types != null && (types.hasMimeType("*/*") || types.hasMimeType(ClipDescription.MIMETYPE_TEXT_URILIST))
            },
            target = dropTarget,
        )
        Box(Modifier.fillMaxSize().then(dropModifier).padding(20.dp), contentAlignment = Alignment.Center) {
            Surface(
                modifier = Modifier.widthIn(max = 480.dp).fillMaxWidth(),
                shape = MaterialTheme.shapes.extraLarge,
                color = MaterialTheme.colorScheme.surface,
                tonalElevation = 4.dp,
                border = if (dragOver) BorderStroke(2.dp, MaterialTheme.colorScheme.primary) else null,
            ) {
                Column(Modifier.verticalScroll(rememberScrollState()).padding(20.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text(stringResource(R.string.qing_transfer_device_title, targetName), style = MaterialTheme.typography.titleLarge)
                    if (!incoming) {
                        QingPrimaryButton(
                            onClick = { runCatching { sendLauncher.launch(arrayOf("*/*")) }.onFailure { fileIssue = R.string.qing_transfer_connection_failed } },
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            Icon(Icons.Outlined.Folder, contentDescription = null, modifier = Modifier.size(18.dp))
                            Spacer(Modifier.width(8.dp))
                            Text(stringResource(if (dragOver) R.string.qing_transfer_drop_release else R.string.qing_transfer_choose_files))
                        }
                        Text(stringResource(R.string.qing_transfer_drop_hint), style = MaterialTheme.typography.bodySmall)
                        if (fileIssue != 0) Text(stringResource(fileIssue), color = MaterialTheme.colorScheme.error)
                        if (adding > 0) LinearProgressIndicator(Modifier.fillMaxWidth())
                    }
                    val offer = incomingOffer.takeIf { ownsConnection }
                    if (offer != null) {
                        Text(stringResource(R.string.qing_transfer_incoming_file_body, incomingPeer?.displayName ?: targetName, offer.name, formatTransferFileSize(offer.size)))
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            QingPrimaryButton(onClick = {
                                if (!connection.acceptIncomingToDefault()) {
                                    saveOffer = offer
                                    runCatching { saveLauncher.launch(offer.name) }.onFailure {
                                        saveOffer = null
                                        connection.rejectIncomingFile()
                                    }
                                }
                            }) { Text(stringResource(R.string.qing_transfer_accept)) }
                            QingSecondaryButton(onClick = { connection.rejectIncomingFile() }) { Text(stringResource(R.string.qing_transfer_reject)) }
                        }
                    }
                    val progress = transferProgress.takeIf { ownsConnection }
                    if (progress != null && !progress.receiving) {
                        Text(stringResource(R.string.qing_transfer_transfer_progress, progress.name,
                            formatTransferFileSize(progress.completed), formatTransferFileSize(progress.total)))
                        LinearProgressIndicator(progress = { transferProgressFraction(progress.completed, progress.total) }, modifier = Modifier.fillMaxWidth())
                    } else if (files.any { it.status == SendStatus.Sending }) {
                        Text(stringResource(R.string.qing_transfer_waiting_file), style = MaterialTheme.typography.bodySmall)
                    }
                    if (incoming && offer == null && progress == null) {
                        if (lastCompleted != null) Text(stringResource(R.string.qing_transfer_success), color = MaterialTheme.colorScheme.primary)
                        connectionError?.let { Text(stringResource(it.messageRes()), color = MaterialTheme.colorScheme.error) }
                    }
                    if (files.isNotEmpty()) {
                        LazyColumn(Modifier.heightIn(max = 208.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            items(files, key = { it.id }) { file ->
                                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                    Column(Modifier.weight(1f)) {
                                        Text(file.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                        val label = file.error?.messageRes() ?: when (file.status) {
                                            SendStatus.Queued -> R.string.qing_transfer_queued
                                            SendStatus.Sending -> R.string.qing_transfer_sending
                                            SendStatus.Sent -> R.string.qing_transfer_success
                                            SendStatus.Failed -> R.string.qing_transfer_error
                                        }
                                        Text(stringResource(label), style = MaterialTheme.typography.bodySmall,
                                            color = if (file.status == SendStatus.Failed) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant)
                                    }
                                    if (file.status == SendStatus.Queued) TextButton(onClick = { files.remove(file) }) {
                                        Text(stringResource(R.string.qing_transfer_remove_queued))
                                    }
                                }
                            }
                        }
                    }
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                        if (waiting) TextButton(onClick = {
                            files.filter { it.status == SendStatus.Queued || it.status == SendStatus.Sending }
                                .forEach { setResult(it.id, QingTransferErrorCode.CANCELED) }
                            if (connection.targetDeviceId == targetDeviceId && connection.incomingOffer.value == null &&
                                connection.progress.value?.receiving != true) connection.cancelTransfer()
                        }) { Text(stringResource(R.string.qing_transfer_cancel_transfer)) }
                        TextButton(onClick = ::close, enabled = !waiting && adding == 0 && offer == null && progress == null) {
                            Text(stringResource(R.string.qing_transfer_close))
                        }
                    }
                }
            }
        }
    }
}

private fun Context.findTransferActivity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.findTransferActivity()
    else -> null
}

@Composable
internal fun QingTransferProgressDialog(progress: QingTransferProgress, onCancel: () -> Unit) {
    AlertDialog(
        onDismissRequest = {},
        title = { Text(stringResource(if (progress.receiving) R.string.qing_transfer_receiving else R.string.qing_transfer_sending)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
                Text(progress.name, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                Text("${formatTransferFileSize(progress.completed)} / ${formatTransferFileSize(progress.total)}",
                    style = MaterialTheme.typography.bodyMedium)
                LinearProgressIndicator(progress = { transferProgressFraction(progress.completed, progress.total) },
                    modifier = Modifier.fillMaxWidth())
                Text("${(transferProgressFraction(progress.completed, progress.total) * 100).toInt()}%",
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        },
        confirmButton = { TextButton(onClick = onCancel) { Text(stringResource(R.string.qing_transfer_cancel_transfer)) } },
    )
}

@Composable
internal fun QingTransferReceiveSettingsDialog(onDismiss: () -> Unit) {
    val context = LocalContext.current
    val connection = remember(context) { QingTransferProcessSessionStore.get(context).connection }
    var receivePreferences by remember { mutableStateOf(connection.receivePreferences()) }
    var notificationsAllowed by remember { mutableStateOf(androidx.core.app.NotificationManagerCompat.from(context).areNotificationsEnabled()) }
    val notificationOwner = androidx.lifecycle.compose.LocalLifecycleOwner.current
    DisposableEffect(notificationOwner) {
        val listener = androidx.lifecycle.LifecycleEventObserver { _, event ->
            if (event == androidx.lifecycle.Lifecycle.Event.ON_RESUME)
                notificationsAllowed = androidx.core.app.NotificationManagerCompat.from(context).areNotificationsEnabled()
        }
        notificationOwner.lifecycle.addObserver(listener)
        onDispose { notificationOwner.lifecycle.removeObserver(listener) }
    }
    val notificationPermission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        notificationsAllowed = androidx.core.app.NotificationManagerCompat.from(context).areNotificationsEnabled()
    }
    val treeLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        if (uri != null) {
            runCatching { context.contentResolver.takePersistableUriPermission(uri, android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION or android.content.Intent.FLAG_GRANT_WRITE_URI_PERMISSION) }
            receivePreferences = receivePreferences.copy(defaultTreeUri = uri.toString())
            connection.updateReceivePreferences(receivePreferences)
        }
    }
        AlertDialog(
            onDismissRequest = onDismiss,
            title = { Text(stringResource(R.string.qing_transfer_receive_settings)) },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    QingSecondaryButton(onClick = { treeLauncher.launch(null) }, modifier = Modifier.fillMaxWidth()) {
                        Icon(Icons.Outlined.Folder, contentDescription = null)
                        Spacer(Modifier.size(8.dp))
                        Text(stringResource(R.string.qing_transfer_choose_directory))
                    }
                    Text(
                        if (receivePreferences.defaultTreeUri.isNullOrBlank()) stringResource(R.string.qing_transfer_no_default_directory)
                        else stringResource(R.string.qing_transfer_default_directory_configured),
                        style = MaterialTheme.typography.bodySmall,
                    )
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        QingSwitch(
                            checked = receivePreferences.useDefaultDirectory,
                            onCheckedChange = { checked ->
                                receivePreferences = receivePreferences.copy(useDefaultDirectory = checked)
                                connection.updateReceivePreferences(receivePreferences)
                            },
                        )
                        Text(stringResource(R.string.qing_transfer_use_default_directory))
                    }
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        QingSwitch(
                            checked = receivePreferences.autoAccept,
                            onCheckedChange = { checked ->
                                receivePreferences = receivePreferences.copy(autoAccept = checked)
                                connection.updateReceivePreferences(receivePreferences)
                                if (checked && android.os.Build.VERSION.SDK_INT >= 33 &&
                                    androidx.core.content.ContextCompat.checkSelfPermission(context, android.Manifest.permission.POST_NOTIFICATIONS) !=
                                        android.content.pm.PackageManager.PERMISSION_GRANTED) {
                                    runCatching { notificationPermission.launch(android.Manifest.permission.POST_NOTIFICATIONS) }
                                }
                            },
                        )
                        Text(stringResource(R.string.qing_transfer_auto_accept))
                    }
                    Text(stringResource(R.string.qing_transfer_auto_accept_hint), style = MaterialTheme.typography.bodySmall)
                    TextButton(onClick = {
                        context.startActivity(android.content.Intent(android.provider.Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                            .putExtra(android.provider.Settings.EXTRA_APP_PACKAGE,context.packageName))
                    }) { Text("文件请求与接收通知设置") }
                    if (!notificationsAllowed) {
                        Text(stringResource(R.string.qing_transfer_receive_notification_permission),
                            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                    }
                }
            },
            confirmButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.ok)) } },
        )
}

internal fun queryTransferFile(context: android.content.Context, uri: android.net.Uri): Pair<String, Long>? {
    val values = context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { cursor ->
        if (cursor.moveToFirst()) {
            val name = cursor.getString(0)?.takeIf { it.isNotBlank() } ?: return@use null
            val size = if (cursor.isNull(1)) -1L else cursor.getLong(1)
            name to size
        } else null
    } ?: return null
    if (values.second >= 0L) return values
    val descriptorLength = runCatching {
        context.contentResolver.openAssetFileDescriptor(uri, "r")?.use(AssetFileDescriptor::getLength) ?: -1L
    }.getOrDefault(-1L)
    return values.first to descriptorLength
}
