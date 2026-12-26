package com.qingtoolbox.android

/** Only the latest finger is still undecided. An older UP must not consume its tap. */
internal class PendingLetter<T : Any> {
    var owner: T? = null
        private set
    private var target: T? = null
    fun begin(key: T, selected: T) {
        owner = key
        target = selected
    }
    fun finish(key: T? = owner): T? {
        if (key == null || key !== owner) return null
        val result = target
        owner = null
        target = null
        return result
    }
}

// Bias only the outer 7% of a key, never the center or a non-letter key.
internal fun hotKeyOffset(fraction: Float, current: Char, left: Char?, right: Char?, likely: Set<Char>): Int =
    when {
        current in likely || fraction !in 0f..1f -> 0
        fraction < .07f && left != null && left in likely -> -1
        fraction > .93f && right != null && right in likely -> 1
        else -> 0
    }

/** A held letter selects once on release; space emits incremental cursor steps. */
internal class KeySlide(private val step: Int, private val letter: Char?) {
    private var anchor = 0f
    var active = false
        private set
    var value: String? = null
        private set

    fun begin(x: Float) {
        anchor = x
        active = false
        value = null
    }

    fun hold() { active = true }

    fun move(x: Float): Int {
        if (!active) return 0
        val delta = ((x - anchor) / step).toInt()
        if (letter != null) {
            if (delta != 0) value = if (delta < 0) letter.lowercase() else letter.uppercase()
            return 0
        }
        anchor += delta * step
        return delta
    }

    fun finish(cancelled: Boolean): String? {
        val result = if (active && !cancelled) value else null
        active = false
        value = null
        return result
    }
}
