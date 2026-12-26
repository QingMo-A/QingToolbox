package com.qingtoolbox.android

import android.app.*
import android.content.*
import android.os.PowerManager
import java.time.*

internal const val BOX = "com.max.xiaoheihe"
internal fun Context.boxPrefs() = getSharedPreferences("heybox_daily", Context.MODE_PRIVATE)
internal fun Context.unlocked() = getSystemService(PowerManager::class.java).isInteractive &&
    !getSystemService(KeyguardManager::class.java).isDeviceLocked &&
    !getSystemService(KeyguardManager::class.java).isKeyguardLocked

internal fun Context.recordBox(message: String, notify: Boolean = false) {
    val stamp = LocalDateTime.now().withNano(0).toString().replace('T', ' ')
    val prefs = boxPrefs()
    val lines = listOf("$stamp  $message") + prefs.getString("history", "").orEmpty().lines()
    prefs.edit().putString("history", lines.take(8).joinToString("\n")).apply()
    if (!notify || checkSelfPermission(android.Manifest.permission.POST_NOTIFICATIONS) != 0 &&
        android.os.Build.VERSION.SDK_INT >= 33) return
    val manager = getSystemService(NotificationManager::class.java)
    manager.createNotificationChannel(NotificationChannel("heybox", "小黑盒签到", NotificationManager.IMPORTANCE_DEFAULT))
    manager.notify(7312, Notification.Builder(this, "heybox")
        .setSmallIcon(android.R.drawable.ic_dialog_info).setContentTitle("小黑盒 · 每日签到")
        .setContentText(message).setAutoCancel(true).build())
}

internal fun nextBoxTime(now: ZonedDateTime, minute: Int, handled: Boolean): ZonedDateTime {
    val today = now.toLocalDate().atTime(minute / 60, minute % 60).atZone(now.zone)
    return if (handled) today.plusDays(1) else if (today.isAfter(now)) today else now.plusSeconds(10)
}

internal fun Context.scheduleBox() {
    val alarm = getSystemService(AlarmManager::class.java)
    val intent = PendingIntent.getBroadcast(this, 7312, Intent(this, HeyboxAlarm::class.java),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    val prefs = boxPrefs()
    if (!prefs.getBoolean("auto", false)) return alarm.cancel(intent)
    val now = ZonedDateTime.now()
    val at = nextBoxTime(now, prefs.getInt("minute", 540), prefs.getString("attempt", "") == now.toLocalDate().toString())
    alarm.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at.toInstant().toEpochMilli(), intent)
}

class HeyboxAlarm : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != null) return context.scheduleBox()
        context.runDueBox()
    }
}

internal fun Context.runDueBox() {
    val prefs = boxPrefs()
    if (!prefs.getBoolean("auto", false)) return
    val now = LocalDateTime.now()
    val day = now.toLocalDate().toString()
    if (prefs.getString("attempt", "") == day || now.toLocalTime().toSecondOfDay() / 60 < prefs.getInt("minute", 540))
        return scheduleBox()
    val service = HeyboxCheckIn.active
    if (service != null && !unlocked()) {
        if (prefs.getString("waiting", "") != day) {
            prefs.edit().putString("waiting", day).apply()
            recordBox("等待解锁后签到")
        }
        return
    }
    prefs.edit().putString("attempt", day).remove("waiting").apply()
    scheduleBox()
    if (service == null) recordBox("签到服务未连接，请开启无障碍后手动重试", true)
    else service.startCheck(true)
}
