package com.qingtoolbox.android

import android.app.KeyguardManager
import android.content.ComponentName
import android.content.Context
import android.inputmethodservice.InputMethodService
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.view.Gravity
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.LinearLayout
import android.widget.TextView
import java.io.ByteArrayOutputStream
import java.util.concurrent.FutureTask
import java.util.concurrent.TimeUnit

internal class InputPackets {
    private val data = ByteArrayOutputStream()
    fun append(packet: ByteArray): String? {
        require(packet.size in 2..1008 && packet[0].toInt() in 4..5)
        require(data.size() + packet.size - 1 <= 65536)
        data.write(packet, 1, packet.size - 1)
        if (packet[0].toInt() == 4) return null
        val text = data.toByteArray().decodeToString(throwOnInvalidSequence = true)
        data.reset()
        return text.replace("\r\n", "\n").replace('\r', '\n')
    }
}

class QingInputService : InputMethodService() {
    private var keyboard: DailyKeyboard? = null
    override fun onStartInputView(info: EditorInfo?, restarting: Boolean) {
        super.onStartInputView(info, restarting)
        keyboard?.start(info)
    }
    override fun onEvaluateFullscreenMode() = false
    override fun onEvaluateInputViewShown() = true
    override fun onStartInput(attribute: EditorInfo?, restarting: Boolean) {
        super.onStartInput(attribute, restarting)
        keyboard?.reset()
        editor = this
        generation++
    }
    override fun onFinishInput() {
        keyboard?.reset()
        if (editor === this) { editor = null; generation++ }
        super.onFinishInput()
    }
    override fun onDestroy() {
        if (editor === this) { editor = null; generation++ }
        super.onDestroy()
    }
    override fun onCreateInputView(): android.view.View =
        DailyKeyboard(this).also { keyboard = it; it.start(currentInputEditorInfo) }

    internal fun remoteBar() = LinearLayout(this).apply {
        setBackgroundColor(0xff142339.toInt())
        gravity = Gravity.CENTER_VERTICAL
        fun item(label: String, color: Int, action: () -> Unit) {
            val button = TextView(context).apply {
                text = label
                textSize = 14f
                setTextColor(color)
                gravity = Gravity.CENTER
                setOnClickListener { action() }
            }
            addView(button, LinearLayout.LayoutParams(0, (52 * resources.displayMetrics.density).toInt(), 1f))
        }
        item("Qing Input  ⌄", 0xff91e0ce.toInt()) { requestHideSelf(0) }
        item("切换键盘", 0xffffffff.toInt()) { getSystemService(InputMethodManager::class.java).showInputMethodPicker() }
        item("结束远控", 0xffffb3b3.toInt()) { RemoteControl.session.value?.stop() }
    }

    companion object {
        @Volatile private var editor: QingInputService? = null
        internal fun remoteChanged() {
            Handler(Looper.getMainLooper()).post { editor?.keyboard?.remoteChanged() }
        }
        @Volatile internal var generation = 0L
            private set
        fun selected(context: Context) = ComponentName.unflattenFromString(
            Settings.Secure.getString(context.contentResolver, Settings.Secure.DEFAULT_INPUT_METHOD) ?: ""
        ) == ComponentName(context, QingInputService::class.java)
        fun enabled(context: Context) = context.getSystemService(InputMethodManager::class.java)
            .enabledInputMethodList.any { it.component == ComponentName(context, QingInputService::class.java) }
        fun automatic(context: Context) = context.getSharedPreferences("qing_input", Context.MODE_PRIVATE)
            .getBoolean("automatic", false)
        fun setAutomatic(context: Context, value: Boolean) = context.getSharedPreferences("qing_input", Context.MODE_PRIVATE)
            .edit().putBoolean("automatic", value).apply()

        internal fun commit(session: RemoteControl.Session, epoch: Long, text: String, allowed: () -> Boolean): Boolean {
            val task = FutureTask {
                val ime = editor ?: return@FutureTask false
                if (epoch != generation || session.stopped || RemoteControl.session.value !== session ||
                    !session.controlling.value || !allowed() || !selected(ime) ||
                    ime.getSystemService(KeyguardManager::class.java).isKeyguardLocked) return@FutureTask false
                ime.keyboard?.finishComposition()
                ime.currentInputConnection?.commitText(text, 1) == true
            }
            Handler(Looper.getMainLooper()).post(task)
            return try { task.get(1200, TimeUnit.MILLISECONDS) }
            catch (_: Exception) { task.cancel(false); false }
        }

        fun restoreIfNeeded() {
            Handler(Looper.getMainLooper()).post {
                val ime = editor ?: return@post
                if (RemoteControl.session.value != null || !selected(ime)) return@post
                runCatching {
                    if (android.os.Build.VERSION.SDK_INT >= 28) ime.switchToPreviousInputMethod()
                    else @Suppress("DEPRECATION") ime.getSystemService(InputMethodManager::class.java)
                        .switchToLastInputMethod(ime.window.window?.attributes?.token)
                }
            }
        }
    }
}
