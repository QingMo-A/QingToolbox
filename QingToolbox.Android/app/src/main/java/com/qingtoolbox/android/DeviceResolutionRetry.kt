package com.qingtoolbox.android

/** One bounded NSD resolution at a time; a failed callback must not strand a service. */
internal class DeviceResolutionRetry {
    data class Lease(val key: String, val ticket: Long, val startedAt: Long)
    private data class Entry(var due: Long, var failures: Int = 0)
    private val entries = LinkedHashMap<String, Entry>()
    private val priority = LinkedHashSet<String>()
    private var current: Lease? = null
    private var ticket = 0L

    @Synchronized fun remember(key: String, now: Long): Boolean {
        if (key !in entries && entries.size >= 64) return false
        entries.getOrPut(key) { Entry(now) }
        return true
    }
    @Synchronized fun retryNow(key: String, now: Long) {
        entries[key]?.let { it.due = now; priority.add(key) }
    }
    @Synchronized fun takeDue(now: Long): Lease? {
        if (current != null) return null
        val key = priority.firstOrNull { entries[it]?.due?.let { due -> due <= now } == true }
            ?: entries.entries.firstOrNull { it.value.due <= now }?.key ?: return null
        priority.remove(key)
        return Lease(key, ++ticket, now).also { current = it }
    }
    @Synchronized fun finish(lease: Lease, now: Long, success: Boolean): Boolean {
        if (current != lease) return false
        current = null
        entries[lease.key]?.let {
            it.failures = if (success) 0 else (it.failures + 1).coerceAtMost(5)
            it.due = if (lease.key in priority) now
                else now + if (success) 30_000 else (1_000L shl it.failures).coerceAtMost(30_000)
        }
        return true
    }
    @Synchronized fun expire(now: Long): Lease? = current?.takeIf { now - it.startedAt >= 12_000 }
        ?.also { finish(it, now, false) }
    @Synchronized fun forget(key: String) {
        entries.remove(key)
        priority.remove(key)
        if (current?.key == key) current = null
    }
    @Synchronized fun clear() { entries.clear(); priority.clear(); current = null; ticket++ }
}
