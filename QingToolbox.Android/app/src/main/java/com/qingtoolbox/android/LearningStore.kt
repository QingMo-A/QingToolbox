package com.qingtoolbox.android

import android.database.sqlite.SQLiteDatabase
import android.util.AtomicFile
import androidx.core.database.sqlite.transaction
import java.io.File
import java.io.Reader
import java.io.Writer

internal object LearningFormat {
    const val HEADER = "QingInput-1\n"
    private val key = Regex("""(?:[\p{L}]{1,32}(?:>[\p{L}]{1,16})?|#[a-f0-9]{32}|@[a-z]{1,32}:[一-鿿]{2,8})""")
    fun group(k: String): String? = when {
        k.startsWith('@') -> k.substringBefore(':')
        '>' in k -> k.substringBefore('>') + ">"
        else -> null
    }

    // Bound individual rows, not file size. An invalid row aborts the caller's transaction.
    fun read(source: Reader, legacy: Boolean = false, accept: (String, Long) -> Unit) {
        val input = source.buffered()
        if (!legacy) HEADER.forEach { require(input.read() == it.code) }
        val line = StringBuilder()
        fun consume() {
            val row = line.toString().removeSuffix("\r")
            val k = row.substringBefore(' ')
            val number = row.substringAfter(' ', "")
            require(key.matches(k) && number.isNotEmpty() && number[0] in '1'..'9' && number.all { it in '0'..'9' })
            accept(k, number.toLong())
            line.clear()
        }
        while (true) {
            val c = input.read()
            if (c < 0) break
            if (c == 10) consume() else {
                require(line.length < 128)
                line.append(c.toChar())
            }
        }
        if (line.isNotEmpty()) consume()
    }

}

internal class LearningStore(directory: File) {
    private val db = SQLiteDatabase.openOrCreateDatabase(File(directory, "qing-learning.db"), null)
    private var initialsFor: ((String) -> String?)? = null

    init {
        try {
            db.enableWriteAheadLogging()
            if (db.version == 0) db.transaction {
                execSQL("CREATE TABLE memory (k TEXT PRIMARY KEY NOT NULL, bucket TEXT, hits INTEGER NOT NULL)")
                execSQL("CREATE INDEX by_bucket ON memory(bucket,hits DESC)")
                val old = AtomicFile(File(directory, "qing-word-counts"))
                val stream = try { old.openRead() } catch (e: java.io.FileNotFoundException) {
                    if (old.baseFile.exists()) throw e else null
                }
                stream?.reader()?.use { importRows(it, true) }
                version = 1
            }
            db.execSQL("CREATE TABLE IF NOT EXISTS phrase_index (k TEXT PRIMARY KEY, initials TEXT NOT NULL)")
            db.execSQL("CREATE INDEX IF NOT EXISTS by_initials ON phrase_index(initials)")
        } catch (e: Exception) {
            db.close()
            throw e
        }
    }

    // Derived entries are not usage counts and are never included in backups.
    // Backfill on the serial memory writer; leave the UI and candidate worker free.
    fun indexPhrases(decode: (String) -> String?) {
        if (initialsFor != null) return
        var last = "@"
        while (true) {
            val pending = mutableListOf<String>()
            db.rawQuery("SELECT k FROM memory WHERE k > ? AND k < 'A' AND NOT EXISTS " +
                "(SELECT 1 FROM phrase_index p WHERE p.k=memory.k) ORDER BY k LIMIT 512", arrayOf(last)).use { rows ->
                while (rows.moveToNext()) pending.add(rows.getString(0))
            }
            if (pending.isEmpty()) break
            db.transaction {
                compileStatement("INSERT OR IGNORE INTO phrase_index(k,initials) VALUES(?,?)").use { insert ->
                    for (key in pending) {
                        insert.bindString(1,key)
                        insert.bindString(2,decode(key).orEmpty())
                        insert.executeInsert()
                    }
                }
            }
            last = pending.last()
        }
        initialsFor = decode
    }

    // INSERT OR IGNORE followed by UPDATE also works on Android 8's SQLite.
    private fun update(merge: Boolean, rows: ((String,Long) -> Unit) -> Unit) {
        val value = if (merge) "max(hits,?)" else "CASE WHEN hits < 9223372036854775807 THEN hits+? ELSE hits END"
        db.compileStatement("INSERT OR IGNORE INTO memory(k,bucket,hits) VALUES(?,?,0)").use { insert ->
            db.compileStatement("UPDATE memory SET hits=$value WHERE k=?").use { increment ->
                rows { key, hits ->
                    insert.bindString(1,key)
                    val group = LearningFormat.group(key)
                    if (group == null) insert.bindNull(2) else insert.bindString(2,group)
                    val added = insert.executeInsert() != -1L
                    if (added && key.startsWith('@')) initialsFor?.let { decode ->
                        db.execSQL("INSERT OR IGNORE INTO phrase_index(k,initials) VALUES(?,?)",
                            arrayOf(key,decode(key).orEmpty()))
                    }
                    increment.bindLong(1,hits)
                    increment.bindString(2,key)
                    increment.executeUpdateDelete()
                }
            }
        }
    }

    fun record(keys: List<String>) = db.transaction {
        update(false) { add -> keys.forEach { add(it,1L) } }
    }
    private fun importRows(source: Reader, legacy: Boolean) = update(true) { add ->
        LearningFormat.read(source,legacy,add)
    }
    fun restore(source: Reader) = db.transaction { importRows(source,false) }
    fun export(out: Writer) {
        out.write(LearningFormat.HEADER)
        // Keyset pages avoid repeatedly refilling a CursorWindow from the start.
        // New inserts after the high water mark are saved by the next scheduled export.
        val last = db.compileStatement("SELECT coalesce(max(rowid),0) FROM memory").use { it.simpleQueryForLong() }
        var offset = 0L
        while (offset < last) {
            val start = offset
            db.rawQuery("SELECT rowid,k,hits FROM memory WHERE rowid>? AND rowid<=? ORDER BY rowid LIMIT 512",
                arrayOf(offset.toString(),last.toString())).use { cursor ->
                while (cursor.moveToNext()) {
                    if (offset != 0L) out.write("\n")
                    offset = cursor.getLong(0)
                    out.write(cursor.getString(1))
                    out.write(" ")
                    out.write(cursor.getLong(2).toString())
                }
            }
            check(offset > start)
        }
    }
    fun size() = db.compileStatement("SELECT count(*) FROM memory").use { it.simpleQueryForLong() }
    fun contains(key: String) = db.rawQuery("SELECT 1 FROM memory WHERE k=?",arrayOf(key)).use { it.moveToFirst() }

    fun lookup(): LearningLookup = Window(db)
    private class Window(
        val db: SQLiteDatabase,
        val valuesByKey: MutableMap<String,Int> = linkedMapOf()
    ) : LearningLookup, Map<String,Int> by valuesByKey {
        private fun query(where: String, args: Array<String>) {
            db.rawQuery("SELECT k,hits FROM memory WHERE $where", args).use { rows ->
                while (rows.moveToNext()) valuesByKey[rows.getString(0)] =
                    rows.getLong(1).coerceAtMost(Int.MAX_VALUE.toLong()).toInt()
            }
        }
        private fun select(column: String, keys: Collection<String>) {
            for (batch in keys.distinct().chunked(400)) {
                query("$column IN (" + batch.joinToString(",") { "?" } + ")", batch.toTypedArray())
            }
        }
        override fun fetch(keys: Collection<String>) = select("k",keys)
        override fun groups(groups: Collection<String>) = select("bucket",groups)
        override fun mixed(initials: Set<String>) {
            if (initials.isEmpty()) return
            val slots = initials.joinToString(",") { "?" }
            query("k IN (SELECT k FROM phrase_index WHERE initials IN ($slots))", initials.toTypedArray())
        }
        override fun prefix(code: String) {
            query("bucket >= ? AND bucket < ? ORDER BY hits DESC LIMIT 64", arrayOf("@$code", "@$code{"))
        }
    }
}
