package com.qingtoolbox.android

import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.database.sqlite.SQLiteDatabase
import java.io.File
import java.util.concurrent.Executors

/** No listener: only a deliberate paste can add an entry. Never included in word backups. */
internal class KeyboardClipboard(context: Context) {
    private val app = context.applicationContext
    private val prefs = app.getSharedPreferences("daily_keyboard", Context.MODE_PRIVATE)
    private val file = File(app.noBackupFilesDir, "qing-pasted-text.db")
    val enabled get() = prefs.getBoolean("clipboardHistory",false)

    fun enable(value: Boolean) {
        prefs.edit().putBoolean("clipboardHistory",value).apply()
        if (!value) clear()
    }
    private fun edit(action: (SQLiteDatabase) -> Unit) {
        worker.execute {
            runCatching {
                SQLiteDatabase.openOrCreateDatabase(file,null).use { db ->
                    db.rawQuery("PRAGMA secure_delete=ON",null).use { it.moveToFirst() }
                    db.execSQL("CREATE TABLE IF NOT EXISTS clips(id INTEGER PRIMARY KEY AUTOINCREMENT, body TEXT NOT NULL UNIQUE)")
                    action(db)
                }
            }.onFailure {
                android.os.Handler(app.mainLooper).post {
                    android.widget.Toast.makeText(app,"剪贴板历史读写失败",android.widget.Toast.LENGTH_SHORT).show()
                }
            }
        }
    }
    fun clear() = edit { it.delete("clips",null,null) }
    fun remove(id: Long) = edit { it.delete("clips","id=?",arrayOf(id.toString())) }
    data class Entry(val id: Long, val text: String)
    fun list(page: Int, callback: (List<Entry>) -> Unit) = edit { db ->
        if (!enabled) return@edit
        db.rawQuery("SELECT id,body FROM clips ORDER BY id DESC LIMIT 13 OFFSET ?",arrayOf((page*12).toString())).use {
            val result = mutableListOf<Entry>()
            while (it.moveToNext()) result.add(Entry(it.getLong(0),it.getString(1)))
            callback(result)
        }
    }
    fun capture(): String? = runCatching {
        if (!enabled) return null
        val clip = app.getSystemService(ClipboardManager::class.java).primaryClip ?: return null
        if (ClipboardRelay.isImported(clip.description)) return null
        if (clip.itemCount != 1 || clip.description.extras?.getBoolean(ClipDescription.EXTRA_IS_SENSITIVE) == true) return null
        clip.getItemAt(0).text?.toString()?.takeIf(::allowed)
    }.getOrNull()

    fun remember(text: String) {
        if (!allowed(text)) return
        edit { db ->
            if (enabled) db.execSQL("INSERT OR REPLACE INTO clips(body) VALUES(?)",arrayOf(text))
        }
    }
    companion object {
        private val worker = Executors.newSingleThreadExecutor()
        fun allowed(text: String) = text.length in 1..4096 && text.isNotBlank() &&
            !text.trim().matches(Regex("[0-9]{4,8}")) &&
            !text.contains(Regex("验证码|校验码|动态密码|verification code|one.time password",RegexOption.IGNORE_CASE))
    }
}
