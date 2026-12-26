package com.qingtoolbox.android

import android.content.Context
import android.content.Intent
import android.net.Uri
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.withContext

internal object KeyboardMemory {
    private val executor = Executors.newSingleThreadScheduledExecutor()
    // Full exports can be slow on document providers. Never queue normal typing behind them.
    private val backups = Executors.newSingleThreadScheduledExecutor()
    private val dispatcher = backups.asCoroutineDispatcher()
    private var queued = false
    @Volatile private var history: LearningStore? = null
    private fun prefs(app: Context) = app.getSharedPreferences("qing_input_backup", Context.MODE_PRIVATE)
    @Synchronized private fun load(app: Context) = history ?: LearningStore(app.noBackupFilesDir).also { history = it }
    fun warm(app: Context) {
        lastWrite = executor.submit {
            runCatching { load(app) }.onFailure { prefs(app).edit().putBoolean("storageFailed",true).apply() }
        }
    }
    fun enabled(app: Context) = prefs(app).contains("uri")
    fun indexPhrases(app: Context, dictionary: QingPinyin) {
        lastWrite = executor.submit {
            runCatching { load(app).indexPhrases(dictionary::phraseInitials) }
                .onFailure { prefs(app).edit().putBoolean("storageFailed",true).apply() }
        }
    }
    fun failed(app: Context) = prefs(app).getBoolean("failed",false)
    suspend fun size(app: Context) = withContext(dispatcher) { load(app).size() }

    // A read scheduled after a selection sees that selection. Queries run only
    // on the candidate worker and never wait for a full backup on the UI thread.
    @Volatile private var lastWrite: java.util.concurrent.Future<*>? = null
    fun lookup(): Map<String,Int> = runCatching {
        lastWrite?.get(100,TimeUnit.MILLISECONDS)
        history?.lookup().orEmpty()
    }.getOrElse { history?.lookup().orEmpty() }

    private fun write(app: Context, uri: Uri) {
        val store = load(app)
        requireNotNull(app.contentResolver.openOutputStream(uri,"wt")).bufferedWriter().use(store::export)
    }

    fun record(app: Context, keys: List<String>, suffix: SelectionChain.SuffixCandidate? = null) {
        lastWrite = executor.submit {
            runCatching {
                val store = load(app)
                val extra = suffix?.takeIf { it.pair in keys && store.contains(it.pair) }
                if (keys.isNotEmpty()) store.record((if (extra != null) keys + extra.key else keys).distinct())
            }.onFailure {
                prefs(app).edit().putBoolean("storageFailed",true).apply()
                return@submit
            }
            if (prefs(app).getBoolean("storageFailed",false)) prefs(app).edit().remove("storageFailed").apply()
            if (enabled(app)) backups.execute { queueBackup(app) }
        }
    }

    private fun queueBackup(app: Context) {
        if (queued) return
        queued = true
        backups.schedule({
            queued = false
            val dest = prefs(app).getString("uri",null) ?: return@schedule
            val failed = runCatching { write(app,Uri.parse(dest)) }.isFailure
            prefs(app).edit().putBoolean("failed",failed).apply()
        }, 3, TimeUnit.SECONDS)
    }

    fun storageFailed(app: Context) = prefs(app).getBoolean("storageFailed",false)

    suspend fun configure(app: Context, uri: Uri?) = withContext(dispatcher) {
        val old = prefs(app).getString("uri",null)
        val grant = Intent.FLAG_GRANT_WRITE_URI_PERMISSION
        if (uri != null) {
            app.contentResolver.takePersistableUriPermission(uri,grant)
            try { write(app,uri) } catch (e: Exception) {
                if (old != uri.toString()) runCatching { app.contentResolver.releasePersistableUriPermission(uri,grant) }
                throw e
            }
        }
        prefs(app).edit().putString("uri",uri?.toString()).remove("failed").apply()
        if (old != null && old != uri?.toString()) runCatching {
            app.contentResolver.releasePersistableUriPermission(Uri.parse(old),grant)
        }
        Unit
    }

    suspend fun restore(app: Context, uri: Uri) = withContext(dispatcher) {
        val store = load(app)
        requireNotNull(app.contentResolver.openInputStream(uri)).reader().use(store::restore)
        if (enabled(app)) queueBackup(app)
    }
}
