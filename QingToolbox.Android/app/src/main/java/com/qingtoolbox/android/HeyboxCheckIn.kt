package com.qingtoolbox.android

import android.accessibilityservice.AccessibilityService
import android.content.*
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo
import androidx.core.content.ContextCompat
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import kotlinx.coroutines.*
import java.time.LocalDate
import java.util.concurrent.TimeUnit

internal enum class SignAction { CLICK, DONE, WAIT }
internal fun signAction(title: String, state: String, clicked: Boolean,
    streak: String = "", days: String = ""): SignAction {
    if (title != "签到" && !title.startsWith("签到 (连续") && !title.startsWith("签到（连续")) return SignAction.WAIT
    if (streak.isNotEmpty() || days.isNotEmpty()) {
        return if (state.isEmpty() && streak == "已连续签到" && days.matches(Regex("[1-9][0-9]*\\s*天")))
            SignAction.DONE else SignAction.WAIT
    }
    return when (state) {
        "已签到", "今日已签到", "签到成功" -> SignAction.DONE
        "点击签到" -> if (clicked) SignAction.WAIT else SignAction.CLICK
        else -> SignAction.WAIT
    }
}

internal enum class BoxStep { BACK, PROFILE, TASKS, CHECK, SCROLL_UP, SCROLL_DOWN, WAIT }

internal fun boxStep(fresh: Boolean, clicked: Boolean, onTasks: Boolean, daily: Boolean,
    hasRow: Boolean, mine: Boolean, entry: Boolean, selected: Boolean, back: Boolean,
    hasHeader: Boolean): BoxStep = when {
    onTasks && fresh && hasRow && daily -> BoxStep.CHECK
    clicked -> BoxStep.WAIT
    onTasks && !fresh -> if (back) BoxStep.BACK else BoxStep.WAIT
    onTasks && !hasRow -> if (hasHeader || daily) BoxStep.SCROLL_DOWN else BoxStep.SCROLL_UP
    onTasks -> BoxStep.WAIT
    mine && entry -> BoxStep.TASKS
    mine && selected -> BoxStep.SCROLL_UP
    mine -> BoxStep.PROFILE
    back -> BoxStep.BACK
    else -> BoxStep.WAIT
}

class HeyboxCheckIn : AccessibilityService() {
    companion object {
        internal var active by androidx.compose.runtime.mutableStateOf<HeyboxCheckIn?>(null)
            private set
    }
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    private var task: Job? = null
    private var registered = false
    private val unlock = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) { runDueBox() }
    }

    override fun onServiceConnected() {
        active = this
        if (!registered) {
            ContextCompat.registerReceiver(this, unlock, IntentFilter(Intent.ACTION_USER_PRESENT), ContextCompat.RECEIVER_NOT_EXPORTED)
            registered = true
        }
        scheduleBox()
    }
    override fun onAccessibilityEvent(event: AccessibilityEvent?) = Unit
    override fun onInterrupt() { task?.cancel() }
    override fun onUnbind(intent: Intent?): Boolean {
        if (active === this) active = null
        task?.cancel()
        return super.onUnbind(intent)
    }
    override fun onDestroy() {
        if (active === this) active = null
        if (registered) unregisterReceiver(unlock)
        scope.cancel()
        super.onDestroy()
    }

    internal fun startCheck(auto: Boolean) {
        if (task?.isActive == true) return
        task = scope.launch {
            val day = LocalDate.now().toString()
            if (boxPrefs().getString("done", "") == day) return@launch recordBox("今天已签到")
            recordBox("正在打开小黑盒")
            val result = try {
                checkIn(auto, day)
            } catch (e: CancellationException) { throw e }
            catch (_: Exception) { "无法启动或读取小黑盒，请检查权限" }
            recordBox(result, true)
        }
    }

    private suspend fun checkIn(auto: Boolean, day: String): String {
        if (!unlocked()) return "屏幕已锁定"
        val launcher = packageManager.getLaunchIntentForPackage(BOX) ?: return "未安装小黑盒"
        if (auto) {
            val ok = withContext(Dispatchers.IO) {
                val process = ProcessBuilder("su", "-c", "am start -a android.intent.action.MAIN -c android.intent.category.LAUNCHER -p com.max.xiaoheihe").start()
                try { process.waitFor(6, TimeUnit.SECONDS) && process.exitValue() == 0 }
                finally { process.destroy() }
            }
            if (!ok) return "Root 启动失败，请检查授权"
        } else startActivity(launcher.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))

        var seen = false
        var fresh = false
        var clicked = false
        var backs = 0
        var scrolls = 0
        var profiles = 0
        var opens = 0
        var previous = BoxStep.WAIT
        var confirmed = false
        var checked = false
        repeat(60) {
            delay(500)
            if (!unlocked() || day != LocalDate.now().toString() || auto && !boxPrefs().getBoolean("auto", false))
                return "任务已停止，请核对签到状态"
            val root = rootInActiveWindow ?: run { confirmed = false; return@repeat }
            if (root.packageName?.toString() != BOX) {
                if (seen) return "已离开小黑盒，停止签到"
                return@repeat
            }
            seen = true
            if (listOf("请先登录", "安全验证", "验证码", "滑动验证").any { root.findAccessibilityNodeInfosByText(it).any { n -> n.isVisibleToUser } })
                return "需要手动登录或验证"
            val tabs = root.nodes("tv_tab_title").map { it.label() }
            val onTasks = "任务" in tabs && "成就" in tabs
            val mine = root.nodes("rb_5").singleOrNull { it.label() == "我" }
            val entry = root.nodes("tv_name").singleOrNull { it.label() == "我的任务" }
            val back = root.nodes("iv_appbar_nav_button").singleOrNull { it.isClickable && it.isEnabled }
            val daily = onTasks && root.nodes("tv_title").any { it.label() == "每日任务" }
            val row = if (onTasks) root.nodes("ll_root").singleOrNull { item ->
                item.nodes("tv_title").singleOrNull()?.label()?.startsWith("签到") == true
            } else null
            val step = boxStep(fresh, clicked, onTasks, daily, row != null, mine != null, entry != null,
                mine?.isChecked == true || mine?.isSelected == true, back != null, root.nodes("vg_hcoin").isNotEmpty())
            // Wait out transient layouts. Never issue a global Back or navigate after a click.
            if (previous != step) {
                previous = step
                confirmed = false
                return@repeat
            }
            when (step) {
                BoxStep.CHECK -> {
                    checked = true
                    val item = row ?: return@repeat
                    val states = item.nodes("tv_state")
                    val button = states.singleOrNull()
                    val action = signAction(item.nodes("tv_title").singleOrNull()?.label().orEmpty(),
                        if (states.isEmpty()) "" else button?.label()?.ifEmpty { "?" } ?: "?", clicked,
                        item.nodes("tv_sign_desc").singleOrNull()?.label().orEmpty(),
                        item.nodes("tv_days").singleOrNull()?.label().orEmpty())
                    if (action == SignAction.DONE && confirmed) {
                        boxPrefs().edit().putString("done", day).apply()
                        return if (clicked) "签到成功，已核对任务状态" else "今天已签到"
                    }
                    confirmed = action == SignAction.DONE
                    if (action == SignAction.CLICK && button != null) {
                        if (!button.isEnabled || !button.isClickable || !button.performAction(AccessibilityNodeInfo.ACTION_CLICK))
                            return "签到按钮不可用"
                        clicked = true
                    }
                    return@repeat
                }
                BoxStep.BACK -> {
                    if (++backs > 4 || root.hasEditor()) return "请先退出编辑或详情页，再重试"
                    if (back?.performAction(AccessibilityNodeInfo.ACTION_CLICK) != true) return "无法返回小黑盒首页"
                    fresh = false
                }
                BoxStep.PROFILE -> {
                    if (++profiles > 2 || mine?.clickParent() != true) return "无法进入「我」页"
                }
                BoxStep.TASKS -> {
                    if (++opens > 2 || entry?.clickParent() != true) return "无法打开「我的任务」"
                    fresh = true
                }
                BoxStep.SCROLL_UP, BoxStep.SCROLL_DOWN -> {
                    val list = root.nodes("rv").singleOrNull { it.isScrollable } ?: return@repeat
                    if (++scrolls > 5) return "未定位到签到行，请手动检查"
                    list.performAction(if (step == BoxStep.SCROLL_UP) AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD
                        else AccessibilityNodeInfo.ACTION_SCROLL_FORWARD)
                }
                BoxStep.WAIT -> return@repeat
            }
            previous = BoxStep.WAIT
            delay(500)
        }
        return when {
            clicked -> "已点击，未确认结果，请手动核对"
            checked -> "签到行状态未知，请手动核对"
            fresh -> "未找到每日签到，请检查登录或页面版本"
            else -> "无法安全返回首页，请打开小黑盒「我」页再试"
        }
    }
}

private fun AccessibilityNodeInfo.hasEditor(depth: Int = 0): Boolean =
    isEditable || depth >= 40 || (0 until childCount).any { getChild(it)?.hasEditor(depth + 1) == true }

private fun AccessibilityNodeInfo.nodes(id: String) =
    findAccessibilityNodeInfosByViewId("$BOX:id/$id").filter { it.isVisibleToUser && it.packageName?.toString() == BOX }
private fun AccessibilityNodeInfo.label() = text?.toString().orEmpty().trim().replace(Regex("\\s+"), " ")
private fun AccessibilityNodeInfo.clickParent(): Boolean {
    var node = this
    repeat(5) {
        if (node.packageName?.toString() != BOX) return false
        if (node.isClickable && node.isEnabled) return node.performAction(AccessibilityNodeInfo.ACTION_CLICK)
        node = node.parent ?: return false
    }
    return false
}
