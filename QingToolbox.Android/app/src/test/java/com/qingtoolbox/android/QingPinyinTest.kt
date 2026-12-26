package com.qingtoolbox.android

import org.junit.Assert.*
import org.junit.Test

// In-memory fixture using the same strict streaming decoder as migration and restore.
private class WordCounts(saved: String) {
    private val counts = linkedMapOf<String,Int>()
    init { LearningFormat.read(saved.reader(),true) { k,v -> counts[k] = v.toInt() } }
    fun record(key: String) { counts[key] = (counts[key] ?: 0) + 1 }
    fun snapshot() = counts.toMap()
    fun encode() = counts.entries.joinToString("\n") { "${it.key} ${it.value}" }
    fun backup() = LearningFormat.HEADER + encode()
    fun merge(other: WordCounts) {
        for ((k,v) in other.counts) counts[k] = maxOf(counts[k] ?: 0,v)
    }
    companion object {
        fun restore(data: String) = WordCounts("").apply {
            LearningFormat.read(data.reader()) { k,v -> counts[k] = v.toInt() }
        }
    }
}

class QingPinyinTest {
    private class Indexed(
        val all: Map<String, Int>,
        val engine: QingPinyin? = null,
        val loaded: MutableMap<String, Int> = mutableMapOf()
    ) : LearningLookup, Map<String,Int> by loaded {
        override fun fetch(keys: Collection<String>) {
            for (k in keys) all[k]?.let { loaded[k] = it }
        }
        override fun groups(groups: Collection<String>) {
            fetch(all.keys.filter { LearningFormat.group(it) in groups })
        }
        override fun mixed(initials: Set<String>) {
            val dict = engine ?: return
            fetch(all.keys.filter { it.startsWith('@') && dict.phraseInitials(it) in initials })
        }
        override fun prefix(code: String) {
            fetch(all.keys.filter { it.startsWith("@$code") })
        }
    }
    @Test fun indexedHistoryFindsCustomWordsContextAndConfirmedCorrections() {
        val engine = QingPinyin(sequenceOf("ni 你 泥","hao 好 号","nihao 你好","nihae 拟好","wa 瓦 哇"))
        val all = mapOf("@hanhanyu:憨憨鱼" to 41, "憨憨鱼>早上好" to 15, "憨憨鱼>晚上好" to 40,
            engine.selectionKey("wa","哇") to 12001,engine.selectionKey("wa","瓦") to 40,
            engine.correctionKey("nihap","nihae","拟好") to 18,
            engine.contextKey("泥","hao","号") to 30, "无关>记录" to 700)
        val window = Indexed(all)
        assertEquals("憨憨鱼",engine.choices("hanhanyu",window).first().text)
        assertFalse(window.containsKey("无关>记录"))
        assertEquals("憨憨鱼",engine.choices("hanhanyy",Indexed(all)).first().text)
        assertEquals("拟好",engine.choices("nihap",Indexed(all)).first().text)
        assertEquals("你好",engine.choices("nihap").first().text)
        assertEquals("哇",engine.choices("wa",Indexed(all)).first().text)
        assertEquals("号",engine.choices("hao",Indexed(all),"泥").first().text)
        assertEquals("晚上好",engine.nextWords("憨憨鱼",Indexed(all)).first())
        val phrase = QingPinyin(sequenceOf("yu 鱼","tang 糖 汤"))
        assertEquals("鱼糖",phrase.choices("yutang").first().text)
        assertEquals("鱼汤",phrase.choices("yutang",Indexed(mapOf("鱼>汤" to 80))).first().text)
        assertTrue('y' in engine.likelyLetters("hanhan",Indexed(all)))
    }

    @Test fun decoderPreservesLegacyAndLargeCounts() {
        val rows = mutableMapOf<String,Long>()
        LearningFormat.read("今天 9\n我>想 5".reader(),true) { k,v -> rows[k]=v }
        LearningFormat.read("QingInput-1\n@hanhanyu:憨憨鱼 3000000000".reader()) { k,v -> rows[k]=v }
        assertEquals(3,rows.size)
        assertEquals(3000000000L,rows["@hanhanyu:憨憨鱼"])
        assertTrue(runCatching { LearningFormat.read("QingInput-1\n今天 0".reader()) { _,_ -> } }.isFailure)
    }
    private val dict=QingPinyin(sequenceOf("ni 你 泥","hao 好 号","nihao 你好","ma 吗","wo 我"))
    @Test fun phrasesAndPrefixes() {
        assertEquals(HanChoice("你好",5),dict.choices("nihao").first())
        assertEquals(HanChoice("你好吗",7),dict.choices("nihaoma").first())
        assertTrue(dict.choices("nih").contains(HanChoice("泥",2)))
        assertTrue(dict.choices("").isEmpty())
        assertTrue(dict.choices("w".repeat(65)).isEmpty())
    }
    @Test fun partialEditsAndSeparateCommitsRespectBoundaries() {
        val chain = SelectionChain()
        chain.accept("xi","嘻",false,"x")
        assertFalse("@xix:嘻哈" in chain.accept("ha","哈",true,confirmedSyllable=true))
        chain.reset()
        chain.accept("xi","嘻",false,"x")
        assertFalse("@xix:嘻嘻" in chain.accept("xi","嘻",true,confirmedSyllable=false))
        chain.reset()
        chain.accept("diannao","电脑",true)
        val next = chain.accept("duan","端",true)
        assertTrue("电脑>端" in next)
        assertEquals("@diannaoduan:电脑端",chain.suffixCandidate?.key)
        chain.reset()
        assertNull(chain.suffixCandidate)
        assertFalse("电脑>端" in chain.accept("duan","端",true))
        assertNull(chain.suffixCandidate)
    }

    @Test fun mixedSpellingsPreservePronunciationAndFavorFrequentChoices() {
        val d = QingPinyin(sequenceOf("chong 重","zhong 重 中","qing 青 庆","qiu 球","qu 去"))
        val history = mapOf("@chongqing:重庆" to 9, "@zhongqing:中青" to 5, "@zhongqiu:中球" to 1)
        assertEquals("重庆", d.choices("chongq",Indexed(history,d)).first().text)
        assertEquals("中青", d.choices("zq",Indexed(history,d)).first().text)
        assertFalse(d.choices("zhongq",Indexed(history,d)).any { it.text == "重庆" && it.corrected == null })
        assertFalse(d.choices("zqu",Indexed(history,d)).any { it.text == "中球" && it.corrected == null })
    }

    @Test fun bundledDictionary() {
        val priors = java.io.File("src/main/assets/qing-pinyin.freq").readBytes()
        val dict = java.io.File("src/main/assets/qing-pinyin.txt").useLines { QingPinyin(it, priors) }
        val repeated = SelectionChain()
        val firstXi = dict.choices("xix").first { it.text == "嘻" && it.used == 2 }
        assertTrue(repeated.accept("xi",firstXi.text,false,"x").isEmpty())
        assertTrue(dict.choices("x",before="嘻").take(3).any { it.text == "嘻" })
        val picked = repeated.accept("xi","嘻",true,confirmedSyllable=dict.isSyllable("xi","嘻"))
        assertTrue(picked.containsAll(listOf("@xix:嘻嘻","@xixi:嘻嘻","嘻>嘻")))
        val savedXi = picked.associateWith { 1 }
        assertEquals("嘻嘻",dict.choices("xix",Indexed(savedXi,dict)).first().text)
        assertEquals("嘻",dict.choices("x",Indexed(savedXi,dict),"嘻").first().text)
        assertEquals("嘻嘻",dict.choices("xix",Indexed(mapOf("@xixi:嘻嘻" to 4),dict)).first().text)
        val desktop = WordCounts("")
        repeat(5) { SelectionChain().accept("diannaoduan","电脑端",true).forEach(desktop::record) }
        val desktopHistory = WordCounts.restore(desktop.backup()).snapshot()
        for (code in listOf("diannduan","diannaod","dnd","dnaoduan","diannaoduan")) {
            val candidates = dict.choices(code,Indexed(desktopHistory,dict))
            assertEquals("$code: ${candidates.take(4)}",HanChoice("电脑端",code.length),candidates.first())
            assertEquals(1,candidates.count { it.text == "电脑端" })
        }
        assertFalse(dict.choices("dianniuduan",Indexed(desktopHistory,dict)).any { it.text=="电脑端" && it.corrected==null })
        assertTrue(dict.choices("x",before="嘻").none { it.text == "端" })
        val historyForName = WordCounts("")
        val chain = SelectionChain()
        var raw = "hanhanyu"
        for (part in listOf("憨","憨","鱼")) {
            val choice = dict.choices(raw,historyForName.snapshot()).first { it.text == part }
            val spelling = raw.take(choice.used)
            raw = raw.drop(choice.used)
            chain.accept(spelling, choice.text, raw.isEmpty()).forEach(historyForName::record)
        }
        val reloaded = WordCounts.restore(historyForName.backup()).snapshot()
        assertEquals(HanChoice("憨憨鱼",8),dict.choices("hanhanyu",reloaded).first())
        assertTrue(HanChoice("憨憨鱼",8) in dict.choices("hanhanyuma",reloaded))
        assertFalse(dict.choices("hanhanyu").first().text == "憨憨鱼")
        val page = dict.choices("zhendy")
        val repeat = dict.choices("keykey")
        assertEquals(repeat.take(5).toString(), HanChoice("可以可以",6),repeat.first())
        assertEquals("你好你好",dict.choices("nihnih").first().text)
        assertTrue(dict.choices("haodhaod").any { it.text == "好的好的" })
        for ((typo, expected) in mapOf("nihaoo" to "你好", "nihap" to "你好",
            "kyei" to "可以", "zongguo" to "中国", "shurfa" to "输入法", "zhonggou" to "中国")) {
            val top = dict.choices(typo).take(7)
            assertTrue("$typo: $top",top.any { it.text == expected && it.used == typo.length })
        }
        assertEquals("重构",dict.choices("zhonggou").first().text)
        assertTrue(repeat.none { it.text == "科研科研" })
        assertEquals("可以",dict.choices("kyei").first().text)
        assertEquals("憨憨鱼",dict.choices("hanhanyy",reloaded).first().text)
        assertTrue(dict.choices("mei").take(8).all { it.corrected == null })
        val custom = mapOf("@hanhanyu:憨憨鱼" to 5, "@hanhanyu:汉汉鱼" to 1)
        assertEquals("憨憨鱼",dict.choices("hanhanyu",custom).first().text)
        assertTrue(dict.choices("hanhanyy",custom).take(5).any { it.text=="憨憨鱼" && it.corrected=="hanhanyu" })
        assertTrue('y' in dict.likelyLetters("hanhan", custom))
        assertEquals("哇",dict.choices("wa",mapOf(dict.selectionKey("wa","哇") to 5,
            dict.selectionKey("wa","瓦") to 1,dict.contextKey("你","wa","瓦") to 1),"你").first().text)
        val learned = WordCounts("")
        assertEquals("瓦",dict.choices("wa").first().text)
        repeat(5) {
            learned.record(dict.selectionKey("wa","哇"))
            learned.record("哇")
            assertEquals("哇",dict.choices("wa",learned.snapshot(),"哇".repeat(it+1)).first().text)
        }
        assertEquals("哇",dict.choices("wa",WordCounts(learned.encode()).snapshot()).first().text)
        assertEquals(listOf("真的呀","真的有","真的要","真的耶"),page.take(4).map { it.text })
        for (input in listOf("zhendey","zhendya","zhendeya")) {
            val items = dict.choices(input).map { it.text }
            assertEquals("真的呀",items.first())
            assertEquals(items.distinct(),items)
            assertFalse("阵地亚" in items)
        }
        assertEquals("你知道",dict.choices("nizd").first().text)
        val memory = WordCounts("")
        repeat(3) { memory.record(dict.selectionKey("zhendy","真的耶")) }
        assertFalse(memory.backup().contains("真的耶"))
        val restored = WordCounts.restore(memory.backup()).snapshot()
        assertEquals("真的耶",dict.choices("zhendy",restored).first().text)
        assertEquals("真的呀",dict.choices("zhendey",restored).first().text)
        assertEquals(dict.selectionKey("qu","区"),dict.selectionKey("qv","区"))
        val personal = mapOf(dict.contextKey("真的","y","要") to 4)
        assertEquals("要",dict.choices("y",personal,"真的").first().text)
        assertEquals(dict.choices("y",before="今天"),dict.choices("y",personal,"今天"))
        assertEquals(page.take(10).toString(),HanChoice("真的呀",6),page.first())
        assertTrue(page.none { it.text in listOf("震旦一","震荡一","这尿道炎","这呢大衣","真代码","真待遇") })
        assertTrue(HanChoice("真的",5) in page)
        assertEquals("你好世界",dict.choices("nihaoshijie").first().text)
        assertEquals("输入法",dict.choices("shurufa").first().text)
        assertTrue(dict.choices("nv").any { it.text == "女" })
        assertEquals(HanChoice("没",1),dict.choices("m").first())
        assertEquals("你",dict.choices("n").first().text)
        assertEquals("你好",dict.choices("nih").first().text)
        assertEquals(listOf("没有","没用","美元"),dict.choices("meiy").take(3).map { it.text })
        val history = WordCounts("")
        history.record("美元")
        history.record("没用")
        history.record("美元")
        val saved = WordCounts(history.encode()).snapshot()
        assertEquals(HanChoice("美元",4),dict.choices("meiy",saved).first())
        assertTrue(dict.isWord("meiy","美元"))
        assertFalse(dict.isWord("nihaoma","你号码"))
        assertEquals("没有",dict.choices("meiyou",saved).first().text)
        assertEquals(HanChoice("你看看",4),dict.choices("nikk").first())
        for (head in listOf("w","wo")) for (middle in listOf("k","kan")) for (tail in listOf("k","kan")) {
            val typed = head + middle + tail
            assertEquals(typed, HanChoice("我看看", typed.length),dict.choices(typed).first())
        }
        assertEquals("你看看",dict.choices("nikank").first().text)
        assertTrue(dict.choices("woxiangx").any { it.text == "我想想" })
        assertTrue(dict.choices("shuruf").any { it.text == "输入法" })
        assertEquals("为什么",dict.choices("wsm").first().text)
        assertTrue(dict.choices("weism").any { it.text == "为什么" })
        for (input in listOf("shenmdongxi","shenmedongxi","shenmdx","shenmdongx")) {
            assertEquals(input, HanChoice("什么东西",input.length),dict.choices(input).first())
        }
        assertEquals("我去",dict.choices("woqv").first().text)
        assertEquals("需要",dict.choices("xvyao").first().text)
        for (initial in "jqxy") {
            assertEquals(dict.choices(initial+"u"),dict.choices(initial+"v"))
        }
        assertTrue(dict.choices("lv").any { it.text == "绿" })
        assertTrue(dict.isWord("qv","区"))
        assertEquals("区",dict.choices("qv",mapOf("区" to 4)).first().text)
        assertEquals("东西",dict.choices("dx",before="什么").first().text)
        assertEquals("大学",dict.choices("dx",before="我想上").first().text)
        assertEquals("大雪",dict.choices("dx",before="下").first().text)
        assertEquals("信息",dict.choices("xx",before="发").first().text)
        assertEquals("学习",dict.choices("xx",before="认真").first().text)
        assertEquals("大雪",dict.choices("daxue",before="下").first().text)
        assertEquals("上大学",dict.choices("shangdx").first().text)
        assertEquals("下大雪",dict.choices("xiadx").first().text)
        assertEquals("下大雪",dict.choices("xiadaxue").first().text)
        for (input in listOf("shenmwany","shenmewany","shenmwanyi","shenmewanyi","shenmwy")) {
            val top = dict.choices(input)
            assertEquals("$input: ${top.take(4)}",HanChoice("什么玩意",input.length),top.first())
        }
        assertEquals("玩意",dict.choices("wany",before="什么").first().text)
        assertEquals("万一",dict.choices("wanyi").first().text)
        assertTrue(HanChoice("什么",5) in dict.choices("shenmwany"))
        assertTrue(dict.choices("shenmwany").count { it.text.startsWith("什么") && it.used == 9 } > 1)
    }
    @Test fun nextWordAfterCommit() {
        assertEquals(listOf("了","啊","吗"),dict.nextWords("还没有").take(3))
        assertEquals("时间",dict.nextWords("有没有").first())
        val key = requireNotNull(dict.predictionKey("没有","吗"))
        assertEquals("吗",dict.nextWords("没有",mapOf(key to 3)).first())
        assertEquals("的",dict.nextWords("好",mapOf(key to 3)).first())
        assertTrue(dict.nextWords("").isEmpty())
        assertEquals(listOf("机"),QingPinyin(sequenceOf("shouji 手机")).nextWords("手"))
    }
    @Test fun learnsOutsideDictionaryAndRespectsBoundaries() {
        val chain = SelectionChain()
        val memory = WordCounts("")
        fun pick(spelling: String, text: String, end: Boolean = true) {
            chain.accept(spelling,text,end).forEach(memory::record)
        }
        pick("han","憨")
        pick("han","憨")
        pick("yu","鱼")
        assertEquals("憨憨鱼",dict.choices("hanhanyu",memory.snapshot()).first().text)
        pick("haoya","好呀")
        repeat(3) { memory.record("鱼>汤") }
        assertEquals("好呀",dict.nextWords("憨憨鱼",memory.snapshot()).first())
        chain.reset()
        pick("han","憨", false)
        chain.reset()
        pick("ma","吗")
        assertFalse(memory.snapshot().containsKey("@hanma:憨吗"))
        for (word in listOf("面包","咖啡","咖啡")) {
            chain.reset()
            pick("niunai","牛奶")
            pick("",word)
        }
        val saved = WordCounts.restore(memory.backup()).snapshot()
        assertEquals(listOf("咖啡","面包"),dict.nextWords("喝牛奶",saved).take(2))
        assertFalse("咖啡" in dict.nextWords("早饭",saved))
        assertTrue(runCatching { WordCounts.restore("QingInput-1\n@123:坏词 1") }.isFailure)
    }
    @Test fun largeBackupsKeepOldAndNewRowsAndHighCounts() {
        val memory = WordCounts("@hanhanyu:憨憨鱼 5\n今天>下雨 7")
        repeat(20000) { memory.record(dict.selectionKey("test$it","你")) }
        repeat(12000) { memory.record("今天>下雨") }
        val file = memory.backup()
        assertTrue(file.length > 256*1024)
        val restored = WordCounts.restore(file).snapshot()
        assertEquals(20002,restored.size)
        assertEquals(5,restored["@hanhanyu:憨憨鱼"])
        assertEquals(12007,restored["今天>下雨"])
        assertEquals(1,restored[dict.selectionKey("test0","你")])
        assertTrue(evidence(120000) > evidence(12000))
        assertTrue(runCatching { WordCounts.restore(file + "\n" + "a".repeat(2000)) }.isFailure)
    }
    @Test fun mergeIsIdempotentAndKeepsLegacyCounts() {
        val memory = WordCounts("今天 9\n我>想 5")
        val exported = WordCounts("今天 4\n明天 6").backup()
        repeat(2) { memory.merge(WordCounts.restore(exported)) }
        assertEquals(mapOf("今天" to 9,"我>想" to 5,"明天" to 6),memory.snapshot())
        assertTrue(runCatching { WordCounts.restore("QingInput-1\n今天 nope") }.isFailure)
        assertTrue(runCatching { WordCounts.restore("other") }.isFailure)
    }
}
