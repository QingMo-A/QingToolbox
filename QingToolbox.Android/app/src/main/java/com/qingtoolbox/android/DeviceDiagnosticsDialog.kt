package com.qingtoolbox.android

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
internal fun DeviceDiagnosticsDialog(onDismiss: () -> Unit) {
    val context = LocalContext.current
    val entries by DeviceDiagnostics.entries.collectAsStateWithLifecycle()
    val storageError by DeviceDiagnostics.storageError.collectAsStateWithLifecycle()
    val scope = rememberCoroutineScope()
    var errorsOnly by remember { mutableStateOf(false) }
    var exportFailed by remember { mutableStateOf(false) }
    var exportedText by remember { mutableStateOf("") }
    val export = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("text/plain")) { uri ->
        if (uri != null) scope.launch {
            exportFailed = !withContext(Dispatchers.IO) {
                runCatching { context.contentResolver.openOutputStream(uri)?.bufferedWriter(Charsets.UTF_8)?.use {
                    it.write(exportedText)
                } ?: error("unavailable") }.isSuccess
            }
            exportedText = ""
        } else exportedText = ""
    }
    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        QingCard(Modifier.fillMaxWidth(.95f).fillMaxHeight(.87f)) {
            Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(stringResource(R.string.device_logs_title), style = MaterialTheme.typography.titleLarge)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    FilterChip(selected = !errorsOnly, onClick = { errorsOnly = false }, label = { Text(stringResource(R.string.device_logs_all)) })
                    FilterChip(selected = errorsOnly, onClick = { errorsOnly = true }, label = { Text(stringResource(R.string.device_logs_errors)) })
                }
                if (exportFailed) Text(stringResource(R.string.device_logs_export_failed), color = MaterialTheme.colorScheme.error)
                if (storageError) Text(stringResource(R.string.device_logs_storage_failed), color = MaterialTheme.colorScheme.error)
                val visible = entries.filter { !errorsOnly || it.level != DiagnosticLevel.INFO }.asReversed()
                LazyColumn(Modifier.weight(1f).fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (visible.isEmpty()) item { Text(stringResource(R.string.device_logs_empty)) }
                    items(visible) { entry ->
                        QingCard(Modifier.fillMaxWidth()) {
                            Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                Text("${entry.at} · ${entry.level}", style = MaterialTheme.typography.labelSmall)
                                Text(entry.event.name, style = MaterialTheme.typography.titleSmall,
                                    color = if (entry.level == DiagnosticLevel.INFO) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.error)
                                Text("${entry.reason} · peer=${entry.peer} · request=${entry.request}", style = MaterialTheme.typography.bodySmall)
                                if (entry.source != "-") Text("source=${entry.source}", style = MaterialTheme.typography.labelSmall)
                                entry.durationMs?.let { Text("${it} ms", style = MaterialTheme.typography.labelSmall) }
                            }
                        }
                    }
                }
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    QingSecondaryButton(onClick = DeviceDiagnostics::clear, modifier = Modifier.weight(1f)) { Text(stringResource(R.string.device_logs_clear)) }
                    QingSecondaryButton(onClick = {
                        exportedText = DeviceDiagnostics.exportText()
                        export.launch("QingToolbox-device-diagnostics.log")
                    }, modifier = Modifier.weight(1f)) { Text(stringResource(R.string.device_logs_export)) }
                    QingPrimaryButton(onClick = onDismiss, modifier = Modifier.weight(1f)) { Text(stringResource(R.string.device_logs_close)) }
                }
            }
        }
    }
}
