package com.qingtoolbox.android

import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.BatteryManager
import android.os.Build
import android.os.SystemClock
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow

internal object DeviceCommands {
    val marker = "QDC1".toByteArray(Charsets.US_ASCII)
    val prologue = "QingToolbox device commands v1".toByteArray(Charsets.UTF_8)
    private const val CAPABILITIES = "device.capabilities.get"
    private const val INFO = "device.info.get"
    private const val BATTERY = "device.battery.get"
    private const val APPS = "android.apps.list"
    private const val OPEN_APP = "android.app.open"
    const val ADB_SETUP = "android.adb.setup.request"
    private const val PAGE_SIZE = 4
    private val packagePattern = Regex("[a-zA-Z][a-zA-Z0-9_]*(\\.[a-zA-Z][a-zA-Z0-9_]*)*")

    class OpenRequest(val peerName: String, val packageName: String, val expiresAt: Long, val permitted: () -> Boolean) {
        val decision = CompletableFuture<String>()
    }

    private val pending = MutableStateFlow<OpenRequest?>(null)
    val openRequests = pending.asStateFlow()

    fun decideOpen(context: Context, request: OpenRequest, approve: Boolean) {
        if (pending.value !== request || request.decision.isDone) return
        if (!approve) { request.decision.complete("rejected"); return }
        if (!enabled(context) || !request.permitted() || SystemClock.elapsedRealtime() >= request.expiresAt) {
            request.decision.complete("permission_denied")
            return
        }
        val result = runCatching {
            val launch = context.packageManager.getLaunchIntentForPackage(request.packageName)
                ?: return@runCatching "app_unavailable"
            context.startActivity(launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            "opened"
        }.getOrDefault("app_unavailable")
        request.decision.complete(result)
    }

    fun enabled(context: Context): Boolean = preferences(context).getBoolean("enabled", false)

    fun setEnabled(context: Context, enabled: Boolean) {
        preferences(context).edit().putBoolean("enabled", enabled).apply()
        if (!enabled) {
            pending.value?.decision?.complete("permission_denied")
            DeviceAdbSetupRequest.cancelAll(context)
        }
    }

    private fun preferences(context: Context) = context.getSharedPreferences("qing_device_commands", Context.MODE_PRIVATE)

    fun error(code: String): String = MobileJsonObject().int("version", 1).string("error", code).build()

    fun isAdbSetup(payload: ByteArray): Boolean =
        runCatching { MobileJson.parse(payload.toString(Charsets.UTF_8)).stringField("method") == ADB_SETUP }
            .getOrDefault(false)

    fun respondAdbSetup(payload: ByteArray, request: () -> String): String {
        val json = runCatching { MobileJson.parse(payload.toString(Charsets.UTF_8)) }.getOrNull()
        if (json?.asObjectOrNull()?.keys != setOf("version", "method") || json.stringField("method") != ADB_SETUP)
            return error("invalid_request")
        if (json.intField("version") != 1) return error("unsupported_version")
        return request()
    }

    fun respond(context: Context, name: String, peerName: String, payload: ByteArray, permitted: () -> Boolean): String {
        val request = runCatching { MobileJson.parse(payload.toString(Charsets.UTF_8)) }.getOrNull()
        val fields = request?.asObjectOrNull() ?: return error("invalid_request")
        if (!fields.keys.all { it == "version" || it == "method" || it == "offset" || it == "packageName" }) return error("invalid_request")
        if (request.intField("version") != 1) return error("unsupported_version")
        val method = request.stringField("method") ?: return error("invalid_request")
        val offset = request.intField("offset") ?: 0
        if ("offset" in fields && (method != APPS || request.intField("offset") == null || offset !in 0..4096)) {
            return error("invalid_parameters")
        }
        if (method == OPEN_APP) {
            val nameToOpen = request.stringField("packageName")?.takeIf { it.length <= 255 && packagePattern.matches(it) }
                ?: return error("invalid_parameters")
            return openApp(context, peerName, nameToOpen, permitted)
        }
        if ("packageName" in fields) return error("invalid_parameters")

        val result = when (method) {
            CAPABILITIES -> MobileJsonObject().string("platform", "android")
                .strings("methods", listOf(CAPABILITIES, INFO, BATTERY, APPS, OPEN_APP, DeviceApkInstall.METHOD, ADB_SETUP) + RemoteDiagnostics.methods).build()
            INFO -> MobileJsonObject().string("platform", "android").string("name", name.take(64))
                .string("manufacturer", Build.MANUFACTURER.take(40)).string("model", Build.MODEL.take(64))
                .string("androidVersion", Build.VERSION.RELEASE.take(32)).int("sdk", Build.VERSION.SDK_INT)
                .string("toolboxVersion", BuildConfig.VERSION_NAME).build()
            BATTERY -> battery(context) ?: return error("unavailable")
            APPS -> runCatching { apps(context, offset) }.getOrElse { return error("unavailable") }
            else -> return error("unsupported_method")
        }
        return success(result)
    }

    fun success(result: String): String {
        val response = MobileJsonObject().int("version", 1).objectValue("result", result).build()
        return if (response.toByteArray(Charsets.UTF_8).size <= 1008) response else error("response_too_large")
    }

    private fun openApp(context: Context, peerName: String, packageName: String, permitted: () -> Boolean): String {
        if (context.packageManager.getLaunchIntentForPackage(packageName) == null) return error("app_unavailable")
        val request = OpenRequest(peerName, packageName, SystemClock.elapsedRealtime() + 30_000, permitted)
        if (!pending.compareAndSet(null, request)) return error("busy")
        try {
            DeviceAlerts.request(context, DeviceAlerts.OPEN_APP, "$peerName 请求打开应用",
                "$packageName · 点按确认", 30_000)
            while (SystemClock.elapsedRealtime() < request.expiresAt) {
                if (!permitted() || !enabled(context)) return error("permission_denied")
                val decision = try { request.decision.get(250, TimeUnit.MILLISECONDS) }
                    catch (_: java.util.concurrent.TimeoutException) { continue }
                return if (decision == "opened") success(MobileJsonObject().bool("opened", true)
                    .string("packageName", packageName).build()) else error(decision)
            }
            return error("confirmation_timeout")
        } finally {
            DeviceAlerts.cancel(context, DeviceAlerts.OPEN_APP)
            pending.compareAndSet(request, null)
        }
    }

    private fun battery(context: Context): String? {
        val sample = context.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED)) ?: return null
        val present = sample.getBooleanExtra(BatteryManager.EXTRA_PRESENT, true)
        val level = sample.getIntExtra(BatteryManager.EXTRA_LEVEL, -1)
        val scale = sample.getIntExtra(BatteryManager.EXTRA_SCALE, -1)
        val status = sample.getIntExtra(BatteryManager.EXTRA_STATUS, -1)
        val result = MobileJsonObject().bool("present", present)
            .bool("charging", present && status == BatteryManager.BATTERY_STATUS_CHARGING)
        if (present && level in 0..scale && scale > 0) result.int("percent", (level.toLong() * 100 / scale).toInt())
        return result.build()
    }

    private fun apps(context: Context, offset: Int): String {
        val launcher = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
        val packages = context.packageManager.queryIntentActivities(launcher, 0)
            .map { it.activityInfo.packageName }.distinct().sorted().take(4096)
        val page = mutableListOf<String>()
        for (item in packages.drop(offset).take(PAGE_SIZE)) {
            if (page.isNotEmpty() && page.sumOf { it.length } + item.length > 780) break
            page += item
        }
        val next = offset + page.size
        return MobileJsonObject().strings("packages", page).int("total", packages.size)
            .apply { if (next < packages.size) int("nextOffset", next) }.build()
    }
}
