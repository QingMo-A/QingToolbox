package com.qingtoolbox.android

internal fun caseHint(letter: Char, selected: String?) = when (selected) {
    null -> "← ${letter.lowercase()} 小写    大写 ${letter.uppercase()} →"
    letter.uppercase() -> "$selected   大写"
    else -> "$selected   小写"
}

internal fun punctuation(chinese: Boolean, half: Boolean = false) = if (chinese && !half) "，" to "。" else "," to "."

internal data class KeyPanel(val title: String, val items: List<String>, val emoji: Boolean = false) {
    companion object {
        fun emojiPages(rows: Sequence<String>) = rows.map { row ->
            KeyPanel(row.substringBefore(' '), row.substringAfter(' ').split(' '), true)
        }.toList()

        private fun symbols(name: String, glyphs: String) =
            KeyPanel(name, glyphs.filterNot(Char::isWhitespace).map(Char::toString).distinct())

        val CHINESE = symbols("中文", "，。？！、：；…“”‘’（）《》【】〈〉—·～￥「」『』〔〕〖〗〝〞﹏﹃﹄︵︶﹁﹂．／＼＠＃％＆＊＋＝－＿｜｀＾＄＂＇＜＞［］｛｝")
        val ENGLISH = symbols("英文", ",.?!:;'\"()[]{}<>/\\@#&_-~$%*+=|^\u0060…–—‘’“”¡¿«»‹›·•†‡")
        val symbols = listOf(CHINESE, ENGLISH,
            symbols("数学", "+−×÷=≠≈±<>≤≥%‰√π∞°²³^*|∑∏∫∮∂∇∝∴∵∠∟⊥∥≡≌≒∼∽≪≫∧∨¬∀∃∈∉∋∅∩∪⊂⊃⊆⊇⊕⊗∓∛∜∆∣∤∶∷′″‴ℕℤℚℝℂ"),
            symbols("数字", "①②③④⑤⑥⑦⑧⑨⑩⑪⑫⑬⑭⑮⑯⑰⑱⑲⑳⓪❶❷❸❹❺❻❼❽❾❿ⅠⅡⅢⅣⅤⅥⅦⅧⅨⅩⅪⅫⅰⅱⅲⅳⅴⅵⅶⅷⅸⅹⅺⅻ〇壹贰叁肆伍陆柒捌玖拾佰仟萬億"),
            symbols("分数", "½⅓⅔¼¾⅕⅖⅗⅘⅙⅚⅐⅛⅜⅝⅞⅑⅒⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁼⁽⁾ⁿ₀₁₂₃₄₅₆₇₈₉₊₋₌₍₎"),
            symbols("箭头", "←↑→↓↖↗↘↙↔↕⇐⇑⇒⇓⇔⇕↩↪↺↻⇆⇄⇅⇵↶↷↰↱↲↳↴↵⇧⇩⇦⇨⇪➜➔➤➢➣➥⟵⟶⟷⤴⤵"),
            symbols("单位", "℃℉°％‰㎜㎝㎞㎡㎥㎎㎏㏄㎖ℓ㎐㎑㎒㎓㎾㎽㎇㎆㎅ΩμÅ㏑㏒¥￥$€£¢₩₹₽₿฿₫₴₱₺₦₡₲₭₮₸₼₾¤©®™℗№"),
            symbols("图形", "○●◎◉◯◐◑◒◓□■▣▤▥▦▧▨▩◇◆◈△▲▽▼◁◀▷▶◢◣◤◥☆★✦✧✩✪✫✬✭✮✯✰♡♥♧♣♤♠♢♦✓✔✕✖✗✘☐☑☒✿❀❁❃❋☀☁☂☃☾♀♂♪♫♬♭♮♯"),
            symbols("希腊", "αβγδεζηθικλμνξοπρστυφχψωςΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡΣΤΥΦΧΨΩ"),
            symbols("拼音", "āáǎàēéěèīíǐìōóǒòūúǔùǖǘǚǜüêńňǹḿĀÁǍÀĒÉĚÈĪÍǏÌŌÓǑÒŪÚǓÙǕǗǙǛÜˉˊˇˋ˙"),
            KeyPanel("颜文字", listOf("^_^",">_<","T_T","QAQ","OvO","UwU","QwQ","-_-","(≧▽≦)","(╥﹏╥)","(｡◕‿◕｡)","(ง •_•)ง","(￣▽￣)","( •̀ ω •́ )✧","(づ￣ ³￣)づ","¯\\_(ツ)_/¯"))
        )
    }
}
