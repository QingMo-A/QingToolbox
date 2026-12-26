package com.qingtoolbox.android

import android.app.TimePickerDialog
import android.content.Intent
import android.content.SharedPreferences
import android.provider.Settings
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp

@Composable
internal fun HeyboxCard(enhanced: Boolean) {
    val context = LocalContext.current
    val prefs = remember(context) { context.boxPrefs() }
    val service = HeyboxCheckIn.active
    var expanded by rememberSaveable { mutableStateOf(false) }
    var history by remember { mutableStateOf(prefs.getString("history", "").orEmpty()) }
    var auto by remember { mutableStateOf(prefs.getBoolean("auto", false)) }
    var minute by remember { mutableIntStateOf(prefs.getInt("minute", 540)) }
    DisposableEffect(prefs) {
        val listener = SharedPreferences.OnSharedPreferenceChangeListener { _, key ->
            if (key == "history") history = prefs.getString(key, "").orEmpty()
        }
        prefs.registerOnSharedPreferenceChangeListener(listener)
        onDispose { prefs.unregisterOnSharedPreferenceChangeListener(listener) }
    }
    QingCard(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("小黑盒 · 每日签到", style = MaterialTheme.typography.titleMedium)
                    Text(if (auto) "H 币 · 每日 %02d:%02d 后执行".format(minute / 60, minute % 60) else "H 币 · 未开启自动签到",
                        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.primary)
                }
                TextButton(onClick = { expanded = !expanded }) { Text(if (expanded) "收起" else "设置") }
            }
            if (expanded) {
                HorizontalDivider()
                Text("使用当前登录的账号。无障碍服务仅在执行时识别小黑盒的每日签到，不补签、不做其他任务。",
                    style = MaterialTheme.typography.bodySmall)
                if (service == null) {
                    OutlinedButton(onClick = { context.startActivity(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS)) }) {
                        Text("开启「小黑盒 · 每日签到」无障碍服务")
                    }
                }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("Root 自动签到", Modifier.weight(1f))
                    Switch(checked = auto, enabled = auto || enhanced && service != null, onCheckedChange = {
                        auto = it
                        prefs.edit().putBoolean("auto", it).apply()
                        context.scheduleBox()
                    })
                }
                Text(if (!enhanced) "自动签到需要工具箱获得 Root 授权。" else
                    "到点会切到小黑盒，锁屏时等解锁。系统省电可能延后执行。若已过设定时间，开启后将尽快执行。",
                    style = MaterialTheme.typography.bodySmall)
                Row(verticalAlignment = Alignment.CenterVertically) {
                    TextButton(onClick = {
                        TimePickerDialog(context, { _, h, m ->
                            minute = h * 60 + m
                            prefs.edit().putInt("minute", minute).apply()
                            context.scheduleBox()
                        }, minute / 60, minute % 60, true).show()
                    }) { Text("每日 %02d:%02d".format(minute / 60, minute % 60)) }
                    Spacer(Modifier.weight(1f))
                    Button(enabled = service != null, onClick = { service?.startCheck(false) }) { Text("立即签到") }
                }
                if (history.isNotBlank()) {
                    HorizontalDivider()
                    Text("最近记录", style = MaterialTheme.typography.labelLarge)
                    Text(history.trim(), style = MaterialTheme.typography.bodySmall)
                }
            }
        }
    }
}
