package com.qingtoolbox.android

import java.util.Locale
import kotlin.math.round

/** Same 1024-byte units and boundary rounding as the Windows shell. */
internal fun formatTransferFileSize(bytes: Long): String {
    val units = arrayOf("B", "KB", "MB", "GB", "TB", "PB", "EB")
    var size = bytes.coerceAtLeast(0).toDouble()
    var unit = 0
    while (size >= 1024 && unit < units.lastIndex) { size /= 1024; unit++ }
    size = round(size * 100) / 100
    if (size >= 1024 && unit < units.lastIndex) { size /= 1024; unit++ }
    val number = String.format(Locale.ROOT, "%.2f", size).trimEnd('0').trimEnd('.')
    return "$number ${units[unit]}"
}

internal fun transferProgressFraction(completed: Long, total: Long): Float =
    if (total <= 0) 1f else (completed.coerceAtLeast(0).toDouble() / total).coerceIn(0.0, 1.0).toFloat()

internal const val TRANSFER_RECEIVE_NOTIFICATION_CHANNEL = "qingtoolbox-file-receive"
