package com.qingtoolbox.android

import android.content.Context
import android.text.InputType
import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView

// The IME owns pre-edit text. Only confirmed text leaves the phone.
internal class RemoteComposition(private val submit: (String) -> Boolean) {
    private var pending = ""
    fun compose(text: String): Boolean { pending = text; return true }
    fun commit(text: String): Boolean {
        pending = ""
        return text.isEmpty() || submit(text)
    }
    fun finish() = commit(pending)
    fun delete(count: Int, sendKey: () -> Boolean): Boolean {
        if (count !in 0..128) return false
        if (pending.isNotEmpty()) {
            pending = pending.dropLast(count.coerceAtMost(pending.length))
            return true
        }
        return (0 until count).all { sendKey() }
    }
}

private class DesktopEditor(context: Context, val send: (List<String>) -> Boolean) : View(context) {
    init { isFocusableInTouchMode = true }
    override fun onCheckIsTextEditor() = true
    override fun onCreateInputConnection(out: EditorInfo): InputConnection {
        out.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE
        out.imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI or EditorInfo.IME_FLAG_NO_FULLSCREEN or
            EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING or EditorInfo.IME_ACTION_NONE
        out.initialSelStart = 0
        out.initialSelEnd = 0
        return object : BaseInputConnection(this,true) {
            private val input = RemoteComposition { send(desktopText(it).orEmpty()) }
            private fun key(code: Int) = send(listOf("key:0:$code"))
            override fun setComposingText(text: CharSequence?, pos: Int) =
                input.compose(text?.toString().orEmpty())
            override fun finishComposingText() = input.finish()
            override fun commitText(text: CharSequence?, pos: Int) = input.commit(text?.toString().orEmpty())
            override fun deleteSurroundingText(before: Int, after: Int) =
                before in 0..128 && after in 0..128 && input.delete(before) { key(8) } &&
                    (0 until after).all { key(46) }
            override fun deleteSurroundingTextInCodePoints(before: Int, after: Int) =
                deleteSurroundingText(before,after)
            override fun performEditorAction(action: Int) = input.finish() && key(13)
            override fun sendKeyEvent(event: KeyEvent): Boolean {
                if (event.action != KeyEvent.ACTION_DOWN) return true
                return when(event.keyCode) {
                    KeyEvent.KEYCODE_DEL -> input.delete(1) { key(8) }
                    KeyEvent.KEYCODE_ENTER -> performEditorAction(0)
                    KeyEvent.KEYCODE_SPACE -> input.finish() && key(32)
                    else -> event.unicodeChar > 0 && input.commit(String(Character.toChars(event.unicodeChar)))
                }
            }
            override fun closeConnection() {
                input.compose("")
                super.closeConnection()
            }
        }
    }
}

@Composable
internal fun DesktopIme(send: (List<String>) -> Boolean) {
    val context = LocalContext.current
    val current by rememberUpdatedState(send)
    val editor = remember(context) { DesktopEditor(context) { current(it) } }
    AndroidView(factory={ editor },modifier=Modifier.size(1.dp))
    DisposableEffect(editor) {
        val manager = context.getSystemService(InputMethodManager::class.java)
        val show = Runnable {
            editor.requestFocus()
            manager.showSoftInput(editor,InputMethodManager.SHOW_IMPLICIT)
        }
        editor.post(show)
        onDispose {
            editor.removeCallbacks(show)
            manager.hideSoftInputFromWindow(editor.windowToken,0)
            editor.clearFocus()
        }
    }
}
