package com.qingtoolbox.android

internal data class HanChoice(val text: String, val used: Int, val corrected: String? = null)

private val keyboardRows = listOf("qwertyuiop", "asdfghjkl", "zxcvbnm")
private fun nearbyLetter(a: Char, b: Char): Boolean {
    val first = keyboardRows.indexOfFirst { a in it }
    val second = keyboardRows.indexOfFirst { b in it }
    if (first < 0 || second < 0 || kotlin.math.abs(first-second) > 1) return false
    val dx = keyboardRows[first].indexOf(a) - keyboardRows[second].indexOf(b) + (first-second)*0.5f
    return kotlin.math.abs(dx) <= 1f
}

// A personal entry is a short, explicitly selected Han phrase, not a text buffer.
internal class SelectionChain {
    private var spelling = ""
    private var phrase = ""
    // The unconsumed spelling at the last explicit selection, not every keystroke.
    private var pendingTail = ""
    private var previous = ""
    private var previousCode = ""
    private val singles = ArrayDeque<Pair<String, String>>()

    fun reset() {
        suffixCandidate = null
        spelling = ""; phrase = ""; previous = ""
        pendingTail = ""
        previousCode = ""
        singles.clear()
    }

    fun accept(input: String, text: String, finished: Boolean, remaining: String = "",
               confirmedSyllable: Boolean = false): List<String> {
        suffixCandidate = null
        if (text.length !in 1..8 || !text.all { it in '一'..'鿿' } ||
            phrase.length + text.length > 8 || spelling.length + input.length > 32) {
            reset()
            return emptyList()
        }
        val head = phrase
        val shortCode = if (finished && confirmedSyllable && head.isNotEmpty() && text.length == 1 &&
            pendingTail.isNotEmpty() && pendingTail.length < input.length && input.startsWith(pendingTail))
            spelling + pendingTail else null
        pendingTail = if (!finished && remaining.length in 1..5) remaining else ""
        spelling += input
        phrase += text
        if (!finished) return emptyList()
        val keys = mutableListOf<String>()
        if (phrase.length >= 2 && spelling.isNotEmpty()) keys.add("@$spelling:$phrase")
        if (shortCode != null) keys.add("@$shortCode:$phrase")
        if (head.isNotEmpty()) keys.add("$head>$text")
        if (previous.isNotEmpty()) keys.add("$previous>$phrase")
        // Two separate commits, e.g. 电脑 then 端. Do not join arbitrary sentences:
        // require a repeated pair before treating a word + suffix as a new phrase.
        if (previous.length in 2..7 && previousCode.isNotEmpty() && phrase.length == 1 &&
            spelling.isNotEmpty() && previousCode.length + spelling.length <= 32) {
            suffixCandidate = SuffixCandidate("$previous>$phrase","@$previousCode$spelling:$previous$phrase")
        }
        for (n in 2..singles.size) {
            keys.add(singles.takeLast(n).joinToString("") { it.second } + ">$phrase")
        }
        // Also learn short names typed as separate single-character compositions.
        if (phrase.length == 1 && spelling.isNotEmpty()) {
            if (singles.size == 4) singles.removeFirst()
            singles.addLast(spelling to phrase)
            for (length in 2..singles.size) {
                val tail = singles.takeLast(length)
                val code = tail.joinToString("") { it.first }
                if (code.length <= 32) keys.add("@$code:" + tail.joinToString("") { it.second })
            }
        } else {
            singles.clear()
        }
        previous = phrase
        previousCode = spelling
        phrase = ""; spelling = ""
        return keys
    }

    class SuffixCandidate(val pair: String, val key: String)
    var suffixCandidate: SuffixCandidate? = null
        private set
}

// The Android implementation fills a small working set from indexed queries.
// Plain maps (including empty/private sessions) require no database access.
internal interface LearningLookup : Map<String, Int> {
    fun fetch(keys: Collection<String>)
    fun groups(groups: Collection<String>)
    fun prefix(code: String)
    fun mixed(initials: Set<String>)
}

// Counts keep growing in storage. Compress their influence so an old habit
// can be overtaken through sustained use, without erasing its history.
internal fun evidence(hits: Int): Int = if (hits <= 0) 0 else
    (6.0 * kotlin.math.ln(1.0 + hits)).toInt() + if (hits >= 3) 5 else 0

internal class QingPinyin(rows: Sequence<String>, priors: ByteArray? = null) {
    private val words = rows.associate { it.substringBefore(' ') to it.substringAfter(' ') }
    private val keys = words.keys.sorted()
    private val frequency = if (priors == null) emptyMap() else run {
        val tokens = words.values.flatMap { it.split(' ') }
        val digest = java.security.MessageDigest.getInstance("SHA-256")
            .digest(tokens.joinToString(" ").toByteArray())
        if (priors.size != tokens.size + digest.size || !digest.indices.all { priors[it] == digest[it] }) emptyMap()
        else tokens.withIndex().associate { it.value to priors[it.index + digest.size].toInt() }
    }
    private val phrases = words.values.asSequence().flatMap { it.splitToSequence(' ') }
        .filter { it.length > 1 }.distinct().sorted().toList()

    private val continuations = mapOf(
        "真的" to "呀 吗 耶 啊 要 有 是 很 好 不错 可以",
        "真的很" to "好 开心 有意思",
        "好像" to "是 有 没有 可以",
        "感觉" to "很 不错 有 可以 还",
        "应该" to "是 有 可以 要 不会",
        "这个" to "是 有 可以 东西 问题",
        "需要" to "吗 你 我 一个 什么",
        "行" to "啊 吗 吧 呀",
        "一起" to "去 看 玩 吃",
        "去" to "哪 哪里 吗 看 看看",
        "我想" to "要 去 看 吃 问 一下",
        "什么" to "东西 时候 事情 意思 问题 情况 地方 玩意 玩意儿",
        "上" to "大学 班 课 学 网",
        "下" to "大雪 雨 班 课 车",
        "发" to "信息 消息 邮件 给",
        "认真" to "学习 工作 思考",
        "买" to "东西 衣服 票",
        "天气" to "很好 不错 预报",
        "没有" to "了 啊 吗 呢 吧 什么 关系 问题 时间 办法",
        "有没有" to "时间 什么 问题 人 办法 想过",
        "没" to "有 事 关系 问题 办法 想到",
        "有" to "点 没有 什么 时间 可能 时候",
        "我" to "也 想 是 觉得 不 在 们 的 看看 想想 试试 去 知道 喜欢",
        "你" to "好 的 是 在 们 觉得 要 看看 想想 试试 知道 喜欢",
        "他" to "们 的 是 说 也 在",
        "我们" to "一起 可以 现在 还是 的",
        "你好" to "啊 呀 吗 请问",
        "好" to "的 了 啊 吗 吧 像 呀 耶",
        "可以" to "了 吗 啊 的 用 试试 呀",
        "谢谢" to "你 啦 大家 您",
        "今天" to "晚上 下午 早上 的 天气",
        "明天" to "见 早上 下午 再说",
        "现在" to "是 可以 还 在 的",
        "怎么" to "了 办 样 说 做",
        "想" to "要 去 看 问 一下",
        "觉得" to "很 可以 还是 不错",
        "没用" to "了 啊 吗 的",
        "知道" to "了 吗 啊 的",
        "问题" to "了 吗 是 的",
        "没问题" to "了 啊 吧 的",
        "是" to "的 不是 啊 吗 什么",
        "不" to "是 要 知道 用 会 能",
    ).mapValues { it.value.split(' ') }

    fun nextWords(context: String, counts: Map<String, Int> = emptyMap()): List<String> {
        if (context.isEmpty()) return emptyList()
        if (counts is LearningLookup) counts.groups((1..minOf(8,context.length)).map { context.takeLast(it) + ">" })
        val result = linkedSetOf<String>()
        val learned = counts.keys.asSequence().filter { '>' in it && context.endsWith(it.substringBefore('>')) }
            .sortedWith(compareByDescending<String> { it.indexOf('>') }.thenByDescending { counts[it] })
            .map { it.substringAfter('>') }.distinct().take(6).toList()
        result.addAll(learned)
        for (n in minOf(context.length, 4) downTo 1) {
            val prefix = context.takeLast(n)
            continuations[prefix]?.let {
                result.addAll(it.sortedByDescending { word -> counts["$prefix>$word"] ?: 0 })
            }
            val start = phrases.binarySearch(prefix).let { if (it < 0) -it - 1 else it + 1 }
            for (i in start until phrases.size) {
                val phrase = phrases[i]
                if (!phrase.startsWith(prefix) || result.size >= 10) break
                result.add(phrase.drop(n))
            }
            if (result.size > learned.size) break
        }
        return result.toList()
    }

    fun predictionKey(context: String, word: String): String? {
        for (n in minOf(context.length, 4) downTo 1) {
            val prefix = context.takeLast(n)
            if (word in continuations[prefix].orEmpty()) return "$prefix>$word"
        }
        return null
    }
    private val singleKeys = keys.filter { words.getValue(it).substringBefore(' ').length == 1 }
    private val readings = singleKeys.toHashSet()
    private val characterReadings =
        buildMap<Char, MutableList<String>> {
            for (code in singleKeys) words.getValue(code).splitToSequence(' ').forEach { word ->
                if (word.length == 1) getOrPut(word[0]) { mutableListOf() }.add(code)
            }
        }
    fun isSyllable(code: String, text: String) =
        text.length == 1 && code in characterReadings[text[0]].orEmpty()

    // Retrieve the previous character and learned continuations even if they fell
    // outside the per-syllable frequency cutoff. Never insert a mismatched sound.
    private fun contextualLetters(raw: String, before: String, counts: Map<String, Int>): List<String> {
        if (before.isEmpty() || raw.length > 6) return emptyList()
        val options = linkedSetOf(before.takeLast(1))
        for (key in counts.keys) {
            if (key.length >= 3 && key[key.lastIndex-1] == '>' && before.endsWith(key.dropLast(2)))
                options.add(key.takeLast(1))
        }
        return options.filter { word -> characterReadings[word[0]].orEmpty().any { it.startsWith(raw) } }
    }
    private val shorthand = buildMap<String, MutableList<List<String>>> {
        fun split(key: String, start: Int, remaining: Int): List<String>? {
            if (remaining == 1) return key.substring(start).takeIf { it in readings }?.let { listOf(it) }
            for (end in minOf(start + 6, key.length - remaining + 1) downTo start + 1) {
                val part = key.substring(start, end)
                if (part !in readings) continue
                val tail = split(key, end, remaining - 1) ?: continue
                return listOf(part) + tail
            }
            return null
        }
        for ((key, group) in words) {
            val length = group.substringBefore(' ').length
            if (length !in 2..6) continue
            val syllables = split(key, 0, length) ?: continue
            val initials = syllables.joinToString("") { it.take(1) }
            getOrPut(initials) { mutableListOf() }.add(syllables)
        }
    }

    // Each edge consumes either an initial or a complete syllable. Keep the
    // spelling boundaries so e.g. "kan" cannot match the start of "kang".
    private data class Path(val initials: String, val parts: List<String>)
    private fun affinity(before: String, word: String, counts: Map<String, Int>): Int {
        if (before.isEmpty()) return 0
        for (n in minOf(8,before.length) downTo 1) {
            val left = before.takeLast(n)
            counts["$left>$word"]?.let { return 34 + evidence(it) }
            val rank = continuations[left]?.indexOf(word) ?: -1
            if (rank >= 0) return 32 - rank * 2
            if (n == before.length && phrases.binarySearch(left + word) >= 0) return 12
        }
        return 0
    }

    private fun paths(raw: String): List<Path> {
        if (raw.length !in 2..32) return emptyList()
        val states = Array(raw.length + 1) { mutableListOf<Path>() }
        states[0].add(Path("", emptyList()))
        for (pos in raw.indices) {
            if (states[pos].isEmpty()) continue
            for (end in minOf(pos + 6, raw.length) downTo pos + 1) {
                val part = raw.substring(pos, end)
                if (part.length > 1 && part !in readings) continue
                for (path in states[pos]) {
                    if (states[end].size >= 48) break
                    if (path.parts.size < 8) states[end].add(Path(path.initials + part[0], path.parts + part))
                }
            }
        }
        return states.last().sortedBy { it.parts.size }
    }

    // Align each character against the reading that was actually typed, including
    // polyphonic characters. Don't turn arbitrary strings into shortcut spellings.
    private fun readingsFor(key: String): List<String>? {
        val code = key.substringAfter('@').substringBefore(':')
        val text = key.substringAfter(':')
        if (text.length !in 2..8 || code.length !in text.length..32) return null
        fun split(index: Int, start: Int): List<String>? {
            if (index == text.length) return if (start == code.length) emptyList() else null
            val options = characterReadings[text[index]] ?: return null
            for (n in minOf(6, code.length-start-(text.length-index-1)) downTo 1) {
                val part = code.substring(start, start+n)
                if (part !in options && !(n == 1 && options.any { it.startsWith(part) })) continue
                val rest = split(index+1, start+n) ?: continue
                return listOf(part) + rest
            }
            return null
        }
        return split(0,0)
    }

    fun phraseInitials(key: String) = readingsFor(key)?.joinToString("") { it.take(1) }

    private fun mixedHistory(paths: List<Path>, counts: Map<String, Int>): Map<String,Int> {
        val patterns = paths.filter { it.parts.size >= 2 && it.parts.any { s -> s.length == 1 } }
            .groupBy { it.initials }
        if (patterns.isEmpty()) return emptyMap()
        if (counts is LearningLookup) counts.mixed(patterns.keys)
        val hits = mutableMapOf<String,Int>()
        for ((key,count) in counts) {
            if (!key.startsWith('@')) continue
            val parts = readingsFor(key) ?: continue
            val matches = patterns[parts.joinToString("") { it.take(1) }] ?: continue
            if (matches.none { path -> parts.indices.all { i ->
                    path.parts[i].length == 1 || path.parts[i] == parts[i]
                } }) continue
            val word = key.substringAfter(':')
            hits[word] = maxOf(hits[word] ?: 0,count)
        }
        return hits
    }

    private fun abbreviated(raw: String, singleEntry: Boolean = false, counts: Map<String, Int> = emptyMap(),
                            before: String = "", splits: List<Path> = paths(raw)): List<String> {
        val result = linkedSetOf<String>()
        val joined = linkedMapOf<String, Int>()
        for ((initials, parts) in splits.take(12)) {
            if (parts.size < 2 || parts.none { it.length == 1 }) continue
            // Score complete word boundaries, including abbreviated words before
            // another word. Never persist these synthesized sentences as entries.
            if (!singleEntry && parts.size >= 2) {
                val beams = Array(parts.size + 1) { linkedMapOf<String,Int>() }
                beams[0][""] = 0
                for (i in parts.indices) {
                    val prefixes = beams[i].entries.sortedBy { it.value }.take(4)
                    if (prefixes.isEmpty()) continue
                    for (end in i + 1..parts.size) {
                        if (i == 0 && end == parts.size) continue
                        val short = (i until end).count { parts[it].length == 1 }
                        val bucket = beams[end]
                        fun add(word: String, rank: Int) {
                            val base = 60 + short * 10 - (frequency[word] ?: 0) / 3 +
                                rank.coerceAtMost(4) - (counts[word] ?: 0).coerceAtMost(8)
                            for ((prefix, cost) in prefixes) {
                                val link = affinity(before + prefix, word, counts)
                                // Do not promote an arbitrary concatenation of two valid
                                // entries to a sentence. Offer the prefix separately.
                                val repeated = prefix == word && word.length >= 2 &&
                                    (word in common || word in continuations || (counts[word] ?: 0) >= 2) &&
                                    parts.size == i * 2 &&
                                    end == parts.size && (0 until i).all { parts[it] == parts[i + it] }
                                if (prefix.isNotEmpty() && link == 0 && !repeated && prefix + word !in common) continue
                                val score = cost + base - link - if (repeated) 36 else 0
                                if (bucket.size >= 12 && score >= bucket.values.max()) continue
                                val text = prefix + word
                                if (score < (bucket[text] ?: Int.MAX_VALUE)) bucket[text] = score
                                if (bucket.size > 12) bucket.remove(bucket.maxBy { it.value }.key)
                            }
                        }
                        fun group(key: String) {
                            words[key]?.splitToSequence(' ')?.take(8)?.forEachIndexed { rank, word ->
                                add(word,rank)
                                if (end == parts.size && word.length > 1 && word + "儿" in words[key+"er"].orEmpty().split(' ')) {
                                    add(word + "儿",rank+4)
                                }
                            }
                        }
                        if (short == 0) {
                            group(parts.subList(i,end).joinToString(""))
                        } else if (end == i + 1) {
                            initialWords[parts[i]].orEmpty().forEach { add(it,0) }
                        } else {
                            for (entry in shorthand[initials.substring(i,end)].orEmpty()) {
                                if (entry.indices.any { parts[i+it].length > 1 && parts[i+it] != entry[it] }) continue
                                group(entry.joinToString(""))
                            }
                        }
                    }
                }
                for ((text,score) in beams.last()) joined[text] = minOf(joined[text] ?: Int.MAX_VALUE,score)
            }
            for (entry in shorthand[initials].orEmpty()) {
                if (entry.indices.any { i -> parts[i].length > 1 && parts[i] != entry[i] }) continue
                words.getValue(entry.joinToString("")).splitToSequence(' ').take(8).forEach(result::add)
            }
        }
        val bonuses = result.associateWith { affinity(before,it,counts) }
        val ranked = result.sortedWith(compareByDescending<String> { bonuses.getValue(it) }
            .thenBy { common[it] ?: Int.MAX_VALUE }.thenByDescending { frequency[it] ?: 0 })
        val combinations = joined.keys.sortedBy { joined[it] }
        return (ranked.filter { it in common || bonuses.getValue(it) > 0 } +
            combinations.take(6) + ranked + combinations).distinct()
    }

    private val initialWords by lazy {
        val conversational = continuations.values.flatten().filter { it.length == 1 }.toSet()
        ('a'..'z').associate { letter ->
            val all = completions(letter.toString())
            val particles = singleKeys.filter { it.startsWith(letter) }.flatMap { words.getValue(it).split(' ') }
                .filter { it in conversational }
            letter.toString() to (all.take(4) + particles +
                all.sortedByDescending { frequency[it] ?: 0 }.take(6)).distinct()
        }
    }
    private val common = ("的 一 是 不 了 在 我 有 和 就 你 他 这 要 也 都 说 上 去 到 会 着 没 看 好 自 " +
        "能 还 那 里 来 想 对 吗 很 人 们 可 大 天 时 出 个 下 给 把 为 什么 可以 你好 没有 没用 美元 每月 " +
        "怎么 今天 我们 现在 知道 这个 不是 一个 谢谢 明天 需要 还有 已经 看看 为什么 我看看 你看看 他看看 想想 试试 等等 输入法 " +
        "东西 时候 时间 情况 问题 事情 地方 意思 关系 怎么样 好的 明白 再见 没问题 不对").split(' ').distinct().withIndex()
        .associate { it.value to it.index }

    // Only complete the final syllable. A matching prefix alone could also
    // be the beginning of a much longer, unrelated dictionary entry.
    private fun completions(raw: String): List<String> {
        val indexKeys = if (raw.length == 1) singleKeys else keys
        val start = indexKeys.binarySearch(raw).let { if (it < 0) -it - 1 else it + 1 }
        val matches = linkedSetOf<String>()
        for (index in start until indexKeys.size) {
            val key = indexKeys[index]
            if (!key.startsWith(raw)) break
            if (key.length - raw.length > 5) continue
            val group = words.getValue(key)
            if (raw.length > 1 && (maxOf(1, key.length - 6) until raw.length).none { cut ->
                    words.containsKey(key.take(cut)) &&
                        words[key.substring(cut)]?.substringBefore(' ')?.length == 1
                }) continue
            group.splitToSequence(' ').filter { (it.length == 1) == (raw.length == 1) }
                .take(12).forEach(matches::add)
        }
        return matches.sortedWith(compareBy<String> { common[it] ?: Int.MAX_VALUE }
            .thenByDescending { frequency[it] ?: 0 })
    }

    internal fun normalize(input: String): String {
        if ('v' !in input) return input
        return buildString {
            input.forEachIndexed { index, c ->
                append(if (c == 'v' && index > 0 && input[index-1] in "jqxy") 'u' else c)
            }
        }
    }

    // Store an opaque lookup key rather than typed spelling or sentence text.
    private fun preference(raw: String, text: String,
                           digest: java.security.MessageDigest = java.security.MessageDigest.getInstance("SHA-256")): String {
        val bytes = digest.digest((raw + ":" + text).toByteArray())
        val digits = "0123456789abcdef"
        return buildString {
            append('#')
            for (i in 0 until 16) {
                append(digits[(bytes[i].toInt() and 255) ushr 4])
                append(digits[bytes[i].toInt() and 15])
            }
        }
    }
    fun selectionKey(input: String, text: String) = preference(normalize(input), text)
    fun correctionKey(input: String, corrected: String, text: String) =
        preference("fix/" + normalize(input) + "/" + normalize(corrected), text)
    fun contextKey(before: String, input: String, text: String) =
        preference(before.takeLast(4) + "/" + normalize(input), text)

    fun isWord(input: String, text: String): Boolean {
        val raw = normalize(input)
        return words[raw]?.split(' ')?.contains(text) == true || text in completions(raw) || text in abbreviated(raw, true)
    }

    fun likelyLetters(input: String, counts: Map<String, Int>): Set<Char> {
        if (input.isEmpty()) return emptySet()
        val raw = normalize(input)
        (counts as? LearningLookup)?.prefix(raw)
        val weights = mutableMapOf<Char, Int>()
        for ((key, hits) in counts) {
            if (!key.startsWith('@') || !key.startsWith(raw, 1)) continue
            val c = key.getOrNull(raw.length+1) ?: continue
            if (c in 'a'..'z') weights[c] = (weights[c] ?: 0) + 12 + evidence(hits)
        }
        for (n in minOf(raw.length, 5) downTo 1) {
            val part = raw.takeLast(n)
            val start = singleKeys.binarySearch(part).let { if (it < 0) -it - 1 else it + 1 }
            for (i in start until singleKeys.size) {
                val code = singleKeys[i]
                if (!code.startsWith(part)) break
                val c = code[n]
                weights[c] = (weights[c] ?: 0) + 1
            }
            if (weights.isNotEmpty()) break
        }
        return weights.keys.sortedByDescending { weights[it] }.take(2).toSet()
    }

    private fun corrections(raw: String, counts: Map<String, Int>, before: String): List<HanChoice> {
        if (raw.length !in 3..24) return emptyList()
        val matches = mutableMapOf<String, Int>()
        fun offer(code: String, penalty: Int) {
            if (code == raw) return
            if (penalty < (matches[code] ?: Int.MAX_VALUE)) matches[code] = penalty
        }
        for (i in raw.indices) {
            val left = raw.take(i)
            val right = raw.substring(i + 1)
            offer(left + right, if (right.startsWith(raw[i]) || raw[i] == 'h' && i > 0 && raw[i-1] in "zcs" ||
                raw[i] == 'g' && left.endsWith('n')) 0 else 5)
            if (right.isNotEmpty()) offer(left + right[0] + raw[i] + right.drop(1), 0)
            for (c in 'a'..'z') {
                if (c != raw[i]) offer(left + c + right, when {
                    c in "nl" && raw[i] in "nl" || c in "fh" && raw[i] in "fh" -> 1
                    nearbyLetter(raw[i], c) -> 2
                    else -> 12
                })
                val fuzzy = c == 'h' && i > 0 && raw[i-1] in "zcs" || c == 'g' && left.endsWith('n')
                offer(left + c + raw[i] + right, if (fuzzy) 0 else 6)
            }
        }
        for (c in 'a'..'z') offer(raw + c, 6)
        if (counts is LearningLookup) counts.groups(matches.keys.map { "@$it" })
        val personal = counts.keys.asSequence().filter { it.startsWith('@') }
            .groupBy { it.substringAfter('@').substringBefore(':') }
        val candidates = matches.keys.filter { it in words || it in personal }.associateWith { code ->
            (personal[code].orEmpty().map { it.substringAfter(':') } +
                words[code]?.splitToSequence(' ')?.take(8)?.toList().orEmpty()).distinct()
        }
        val ranked = mutableListOf<Pair<HanChoice, Int>>()
        val digest = java.security.MessageDigest.getInstance("SHA-256")
        if (counts is LearningLookup) counts.fetch(buildList {
            for ((code,group) in candidates) for (word in group) {
                add(word)
                add(preference(code,word,digest))
                add(preference("fix/$raw/$code",word,digest))
            }
        })
        for ((code, group) in candidates) {
            val penalty = matches.getValue(code)
            for ((index, word) in group.withIndex()) {
                val custom = counts["@$code:$word"] ?: 0
                val learned = maxOf(custom, counts[word] ?: 0,
                    if (counts.isEmpty()) 0 else counts[preference(code, word, digest)] ?: 0)
                val confirmed = if (counts.isEmpty()) 0 else counts[preference("fix/$raw/$code",word,digest)] ?: 0
                if (learned == 0 && confirmed == 0 && (word.length == 1 || index > 0 && word !in common)) continue
                if (learned == 0 && confirmed == 0 && penalty > 2 && word !in common && raw in words) continue
                val score = (if (word in common) 26 else 0) + (frequency[word] ?: 0) / 4 +
                    (if (custom > 0) 34 else 0) + evidence(learned) * 2 + evidence(confirmed) * 3 +
                    affinity(before,word,counts) - penalty - index * 3
                ranked.add(HanChoice(word,raw.length,code) to score)
            }
        }
        return ranked.sortedByDescending { it.second }.map { it.first }.distinctBy { it.text }.take(3)
    }

    fun choices(input: String, counts: Map<String, Int> = emptyMap(), before: String = ""): List<HanChoice> {
        if (input.isEmpty() || input.length > 64) return emptyList()
        val raw = normalize(input)
        if (counts is LearningLookup) {
            counts.groups((1..minOf(raw.length,32)).map { "@" + raw.take(it) } +
                (1..minOf(8,before.length)).map { before.takeLast(it) + ">" })
            // A learned pair should also work when the user types both words
            // together, not only when picking the second one from suggestions.
            val lookup = linkedSetOf<String>()
            for (end in 1 until raw.length) {
                val head = raw.take(end)
                val tail = raw.drop(end)
                val group = words[head] ?: continue
                val left = group.substringBefore(' ')
                lookup.add(left)
                words[tail]?.splitToSequence(' ')?.forEach {
                    lookup.add(it)
                    lookup.add("$left>$it")
                }
            }
            counts.fetch(lookup)
        }
        // Prefer complete words, then the fewest dictionary segments for a whole sentence.
        val best = arrayOfNulls<String>(raw.length + 1)
        val cost = IntArray(raw.length + 1) { 1000 }
        best[raw.length] = ""
        cost[raw.length] = 0
        for (i in raw.indices.reversed()) {
            for (j in minOf(i + 32, raw.length) downTo i + 1) {
                var rest = best[j] ?: continue
                val group = words[raw.substring(i,j)] ?: continue
                val word = group.substringBefore(' ')
                if (rest.isNotEmpty()) {
                    val next = words[raw.substring(j)]
                    if (next != null && ' ' in next) {
                        rest = next.split(' ').maxBy { affinity(word, it, counts) + (counts[it] ?: 0).coerceAtMost(8) }
                    }
                }
                val score = cost[j] + 10 + (if (word.length == 1) 1 else 0) -
                    (if (rest.isEmpty()) 0 else affinity(word,rest,counts).coerceAtMost(8)) +
                    (if (j == i + 1 && raw[i] in "mn") 100 else 0)
                if (score < cost[i]) {
                    cost[i] = score
                    best[i] = word + rest
                }
            }
        }
        val splits = paths(raw)
        val mixed = mixedHistory(splits, counts)
        val result = linkedSetOf<HanChoice>()
        val personal = counts.keys.asSequence().filter { it.startsWith('@') && it.getOrNull(1) == raw[0] }
            .map { it to it.substringAfter('@').substringBefore(':') }
            .filter { raw.startsWith(it.second) }
            .sortedWith(compareByDescending<Pair<String,String>> { it.second.length }.thenByDescending { counts[it.first] })
            .map { HanChoice(it.first.substringAfter(':'),it.second.length) }.toList()
        result.addAll(personal.filter { it.used == raw.length })
        mixed.keys.sortedByDescending { mixed[it] }.forEach { result.add(HanChoice(it,raw.length)) }
        val exact = words[raw]?.split(' ').orEmpty()
        val partial = completions(raw)
        val complete = listOfNotNull(best[0]?.takeIf { cost[0] < 100 && exact.isEmpty() })
        val direct = when {
            raw.length == 1 && raw[0] !in "aoe" -> partial + exact
            partial.firstOrNull() in common -> exact + partial + complete
            else -> exact + complete + partial
        }
        val contextLetters = contextualLetters(raw, before, counts)
        val short = abbreviated(raw, counts = counts, before = before, splits = splits)
        if (counts is LearningLookup) counts.fetch(direct + short + contextLetters)
        fun priority(word: String) = affinity(before,word,counts) + evidence(counts[word] ?: 0)
        (direct + contextLetters).distinct().sortedByDescending {
            priority(it) + if (it in contextLetters && it == before.takeLast(1)) 4 else 0
        }.take(120)
            .forEach { result.add(HanChoice(it, raw.length)) }
        short.sortedByDescending(::priority).take(48)
            .forEach { result.add(HanChoice(it, raw.length)) }
        if (cost[0] >= 100) best[0]?.let { result.add(HanChoice(it, raw.length)) }
        // Let the user accept a mixed-spelling prefix and correct only the rest.
        if (raw.length > 2) {
            val head = result.firstOrNull()?.text.orEmpty()
            for (n in minOf(16, raw.length - 1) downTo 2) {
                val prefix = raw.take(n)
                if (prefix.last() in "aeiouv" || prefix in words) continue
                val match = abbreviated(prefix, true).firstOrNull { head.startsWith(it) } ?: continue
                result.add(HanChoice(match,n))
                break
            }
        }
        result.addAll(personal.filter { it.used < raw.length })
        for (n in minOf(32, raw.length - 1) downTo 1) {
            val group = words[raw.take(n)] ?: continue
            group.splitToSequence(' ').take(24).forEach {
                result.add(HanChoice(it, n))
            }
        }
        val distinct = result.distinctBy { it.text }
        val completeChoices = distinct.takeWhile { it.used == raw.length }
        val digest = java.security.MessageDigest.getInstance("SHA-256")
        val contextual = before.takeLast(4) + "/" + raw
        if (counts is LearningLookup) counts.fetch(buildList {
            for (item in completeChoices) {
                add(preference(raw,item.text,digest))
                if (before.isNotEmpty()) add(preference(contextual,item.text,digest))
            }
        })
        val scores = if (counts.isEmpty()) emptyList() else completeChoices.mapIndexed { index, item ->
            val hits = counts[preference(raw,item.text,digest)] ?: 0
            val local = if (before.isEmpty()) 0 else counts[preference(contextual,item.text,digest)] ?: 0
            val personalHits = counts["@$raw:${item.text}"] ?: 0
            val strength = maxOf(hits, personalHits, mixed[item.text] ?: 0)
            index.coerceAtMost(16) - evidence(strength) * 2 - evidence(local) * 2
        }
        val sorted = if (scores.isEmpty()) completeChoices else scores.indices.sortedBy { scores[it] }.map { completeChoices[it] }
        val fixes = corrections(raw, counts, before).filterNot { fix ->
            sorted.any { it.text == fix.text } || (raw.last() != raw[raw.lastIndex-1] &&
                distinct.any { it.text == fix.text } && sorted.size > 1)
        }
        val keep = when {
            sorted.isEmpty() -> 0
            exact.isNotEmpty() -> minOf(8, sorted.size)
            sorted.first().text in common || sorted.first() in personal || sorted.first().text.length >= 3 ->
                minOf(4, sorted.size)
            else -> 1
        }
        return (sorted.take(keep) + fixes + sorted.drop(keep) + distinct.drop(completeChoices.size)).distinctBy { it.text }
    }
}
