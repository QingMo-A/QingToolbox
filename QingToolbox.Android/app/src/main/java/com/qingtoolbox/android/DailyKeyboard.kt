package com.qingtoolbox.android

import android.content.Context
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.text.InputType
import android.view.Gravity
import android.view.HapticFeedbackConstants
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.TextView
import java.util.concurrent.Executors

internal fun blocksPersonalization(type: Int, options: Int): Boolean {
    if (type and InputType.TYPE_MASK_CLASS != InputType.TYPE_CLASS_TEXT) return true
    if (options and EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING != 0) return true
    // NO_SUGGESTIONS is not a request for incognito mode.
    return when (type and InputType.TYPE_MASK_VARIATION) {
        InputType.TYPE_TEXT_VARIATION_PASSWORD, InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD,
        InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD, InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS,
        InputType.TYPE_TEXT_VARIATION_WEB_EMAIL_ADDRESS, InputType.TYPE_TEXT_VARIATION_URI -> true
        else -> false
    }
}

internal class DailyKeyboard(private val ime: QingInputService) : LinearLayout(ime) {
    private val prefs = ime.getSharedPreferences("daily_keyboard", Context.MODE_PRIVATE)
    private val density = resources.displayMetrics.density
    private fun dp(n: Int) = (density * n).toInt()
    private val palettes = listOf(
        listOf("#F7F8FA","#FFFFFF","#E4E9F4","#434A56","#426AC7"),
        listOf("#131A25","#303B4D","#222C3D","#F3F7FF","#376ACF"),
        listOf("#D9EEE7","#F7FFFC","#B7DCD1","#133F38","#007F6C"),
        listOf("#F3E5EF","#FFFBFF","#E8CEE1","#492841","#A5457E"))
    private var theme = prefs.getInt("theme", 0).coerceIn(palettes.indices)
    private fun color(i: Int) = Color.parseColor(palettes[theme][i])
    private var heightDp = prefs.getInt("height", 52).coerceIn(40,64)
    private var font = prefs.getInt("font", 19).coerceIn(15,25)
    private var numbers = prefs.getBoolean("numbers", false)
    private var half = prefs.getBoolean("halfChinese", false)
    private var haptics = prefs.getBoolean("haptics", true)
    private var learn = prefs.getBoolean("learn", true)
    private var privateField = true
    private var chinese = true
    private var plain = false
    private var numeric = false
    private var shift = false
    private var symbols = false
    private var settings = false
    private var toolsOpen = false
    private var panel: KeyPanel? = null
    private val emoji by lazy { context.assets.open("emoji.txt").bufferedReader().useLines(KeyPanel::emojiPages) }
    private val clipboard = KeyboardClipboard(ime)
    private var clipboardOpen = false
    private var editorSession = 0
    private var preview: TextView? = null

    private fun clearPreview() {
        preview?.let { overlay.remove(it) }
        preview = null
    }

    private fun showCase(button: TextView, letter: Char, selected: String?) {
        val bubble = preview ?: TextView(context).apply {
            gravity = Gravity.CENTER
            setTextColor(Color.WHITE)
            typeface = Typeface.DEFAULT_BOLD
            background = GradientDrawable().apply {
                setColor(color(4))
                cornerRadius = dp(12).toFloat()
            }
            val rect = android.graphics.Rect()
            button.getDrawingRect(rect)
            offsetDescendantRectToMyCoords(button, rect)
            val w = minOf(dp(148), this@DailyKeyboard.width)
            val h = minOf(dp(40), rect.top)
            val left = (rect.centerX() - w / 2).coerceIn(0, this@DailyKeyboard.width - w)
            layout(left, rect.top - h, left + w, rect.top)
            this@DailyKeyboard.overlay.add(this)
            preview = this
        }
        bubble.textSize = if (selected == null) 13f else 17f
        bubble.text = caseHint(letter, selected)
        bubble.measure(android.view.View.MeasureSpec.makeMeasureSpec(bubble.width, android.view.View.MeasureSpec.EXACTLY),
            android.view.View.MeasureSpec.makeMeasureSpec(bubble.height, android.view.View.MeasureSpec.EXACTLY))
        bubble.layout(bubble.left, bubble.top, bubble.right, bubble.bottom)
    }
    private var raw = ""
    private var choices = emptyList<HanChoice>()
    @Volatile private var revision = 0L
    private var pendingChoices = false
    private var candidateTask: java.util.concurrent.FutureTask<List<HanChoice>>? = null
    private var likely = emptySet<Char>()
    private var expandPending = false
    private var smartTouch = prefs.getBoolean("smartTouch", true)
    private var bar: LinearLayout? = null
    private var badge: TextView? = null
    private var spelling: TextView? = null
    private var info: EditorInfo? = null
    private val connection get() = ime.currentInputConnection
    private val landscape get() = resources.configuration.orientation == android.content.res.Configuration.ORIENTATION_LANDSCAPE

    init {
        orientation = VERTICAL
        KeyboardMemory.warm(ime.applicationContext)
        if (dictionary == null) {
            val app = ime.applicationContext
            worker.execute {
                if (dictionary == null) dictionary = runCatching {
                    val priors = runCatching { app.assets.open("qing-pinyin.freq").use { it.readBytes() } }.getOrNull()
                    app.assets.open("qing-pinyin.txt").bufferedReader().useLines { QingPinyin(it, priors) }
                }.getOrNull()
                dictionary?.let { KeyboardMemory.indexPhrases(app,it) }
                post { if (isAttachedToWindow) updateBar() }
            }
        }
    }
    private var preceding = ""
    private val chain = SelectionChain()
    fun reset() {
        candidateTask?.cancel(false)
        candidateTask = null
        clearTap()
        revision++
        pendingChoices = false
        expandPending = false
        likely = emptySet()
        suggestions = emptyList()
        closeGrid(); raw = ""; choices = emptyList(); preceding = ""; chain.reset()
    }
    private fun dismissPrediction() {
        chain.reset()
        if (preceding.isNotEmpty()) {
            preceding = ""
            updateBar()
        }
    }
    fun remoteChanged() {
        if (isAttachedToWindow) {
            toolsOpen = false
            settings = false
            drawKeys()
        }
    }
    fun start(editor: EditorInfo?) {
        editorSession++
        clipboardOpen = false
        info = editor
        reset()
        val type = editor?.inputType ?: 0
        val kind = type and InputType.TYPE_MASK_CLASS
        numeric = kind in listOf(InputType.TYPE_CLASS_PHONE, InputType.TYPE_CLASS_DATETIME, InputType.TYPE_CLASS_NUMBER)
        plain = numeric || kind == InputType.TYPE_NULL || (type and InputType.TYPE_MASK_VARIATION) in listOf(
            InputType.TYPE_TEXT_VARIATION_PASSWORD, InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD,
            InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD, InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS,
            InputType.TYPE_TEXT_VARIATION_WEB_EMAIL_ADDRESS, InputType.TYPE_TEXT_VARIATION_URI)
        chinese = !plain && prefs.getBoolean("chinese", true)
        privateField = editor == null || blocksPersonalization(type, editor.imeOptions)
        symbols = numeric
        panel = null
        shift = false
        toolsOpen = false
        settings = false
        drawKeys()
    }

    private fun row(h: Int) = LinearLayout(context).apply {
        gravity = Gravity.CENTER
        this@DailyKeyboard.addView(this, LayoutParams(-1,dp(h)))
    }
    private fun LinearLayout.key(label: String, weight: Float = 1f, style: Int = 1,
                                 size: Int = font, action: () -> Unit): TextView {
        val k = TextView(context).apply {
            text = label
            gravity = Gravity.CENTER
            textSize = size.toFloat()
            setSingleLine()
            typeface = Typeface.create("sans-serif", Typeface.NORMAL)
            if (weight > 0f && style != 0) elevation = density * 1.2f
            setTextColor(if (style == 4) Color.WHITE else color(3))
            background = android.graphics.drawable.StateListDrawable().apply {
                fun shape(i: Int) = GradientDrawable().apply {
                    cornerRadius = dp(7).toFloat()
                    setColor(if (i == 0) Color.TRANSPARENT else color(i))
                    if (weight > 0f && i in 1..2) setStroke(1, (color(3) and 0xffffff) or 0x33000000)
                }
                addState(intArrayOf(android.R.attr.state_pressed), shape(when(style) { 4 -> 3; 2 -> 1; else -> 2 }))
                addState(intArrayOf(), shape(style))
            }
            setOnClickListener {
                tapFeedback()
                action()
            }
        }
        addView(k, LayoutParams(if (weight == 0f) -2 else 0, -1, weight).apply {
            val gap = if (weight == 0f) 0 else dp(2)
            setMargins(gap,dp(3),gap,dp(3))
        })
        if (weight == 0f) k.setPadding(dp(12),0,dp(12),0)
        if (label == "⌫") {
            // Suppress Android's extra long-press buzz. Each actual repeat gets one key tick.
            k.isHapticFeedbackEnabled = false
            val repeat = object : Runnable {
                override fun run() {
                    if (!k.isPressed || !k.isAttachedToWindow) return
                    tapFeedback()
                    erase()
                    if (k.isAttachedToWindow) k.postDelayed(this,65)
                }
            }
            k.setOnTouchListener { _, event ->
                when (event.actionMasked) {
                    MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> k.removeCallbacks(repeat)
                }
                false
            }
            k.setOnLongClickListener {
                repeat.run()
                true
            }
        }
        return k
    }

    private fun tapFeedback() {
        if (haptics) performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
    }

    private fun TextView.icon(res: Int, description: String) {
        val side = dp(if (landscape) 27 else 31)
        val glyph = requireNotNull(context.getDrawable(res)).mutate()
        glyph.setTint(currentTextColor)
        glyph.setBounds(0,0,side,side)
        contentDescription = description
        text = ""
        val gap = dp(6)
        setPadding(gap,0,gap,0)
        setCompoundDrawables(glyph,null,null,null)
        if ((layoutParams as LayoutParams).weight > 0f) {
            addOnLayoutChangeListener { _, left, _, right, _, _, _, _, _ ->
                val inset = ((right-left-side)/2).coerceAtLeast(0)
                if (inset != paddingLeft) setPadding(inset,0,inset,0)
            }
        }
    }

    private fun moveCursor(steps: Int) {
        if (steps == 0) return
        finishComposition()
        val code = if (steps < 0) KeyEvent.KEYCODE_DPAD_LEFT else KeyEvent.KEYCODE_DPAD_RIGHT
        repeat(kotlin.math.abs(steps)) { ime.sendDownUpKeyEvents(code) }
    }

    // Commit overlapping taps in down order, even if the second finger lifts first.
    private val pendingLetter = PendingLetter<TextView>()
    private fun clearTap() { pendingLetter.finish() }
    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_POINTER_DOWN) {
            pendingLetter.owner?.cancelLongPress()
            pendingLetter.finish()?.performClick()
        }
        if (event.actionMasked == MotionEvent.ACTION_CANCEL) clearTap()
        return super.dispatchTouchEvent(event)
    }

    private fun TextView.letterTarget(x: Float, letter: Char): TextView {
        if (!smartTouch || !chinese || privateField || shift || likely.isEmpty() || width <= 0) return this
        val row = parent as? LinearLayout ?: return this
        val index = row.indexOfChild(this)
        fun neighbor(i: Int) = if (i in 0 until row.childCount) row.getChildAt(i).tag as? Char else null
        val offset = hotKeyOffset(x / width, letter, neighbor(index-1), neighbor(index+1), likely)
        return row.getChildAt(index+offset) as TextView
    }

    private fun TextView.slide(letter: Char? = null) {
        val label = text
        val gesture = KeySlide(dp(12).coerceAtLeast(1), letter)
        setOnLongClickListener {
            pendingLetter.finish(this)
            gesture.hold()
            if (letter != null) showCase(this, letter, null)
            text = if (letter == null) "←  光标  →" else "↔"
            true
        }
        isHapticFeedbackEnabled = this@DailyKeyboard.haptics
        setOnTouchListener { _, event ->
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    gesture.begin(event.x)
                    if (letter != null && chinese && !shift) {
                        pendingLetter.begin(this, letterTarget(event.x,letter))
                    }
                }
                // Two fingers on the same key share a child touch target in Android.
                MotionEvent.ACTION_POINTER_DOWN -> if (letter != null && chinese && !shift && !gesture.active) {
                    letterTarget(event.getX(event.actionIndex), letter).performClick()
                }
                MotionEvent.ACTION_MOVE -> if (gesture.active) {
                    moveCursor(gesture.move(event.x))
                    gesture.value?.let {
                        if (text.toString() != it) {
                            text = it
                            if (letter != null) showCase(this, letter, it)
                        }
                    }
                }
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> if (gesture.active) {
                    if (event.actionMasked == MotionEvent.ACTION_UP) moveCursor(gesture.move(event.x))
                    val output = gesture.finish(event.actionMasked == MotionEvent.ACTION_CANCEL)
                    if (letter != null) clearPreview()
                    text = label
                    if (output != null) {
                        put(output)
                        if (shift) { shift = false; drawKeys() }
                    }
                } else if (letter != null && chinese && !shift) {
                    cancelLongPress()
                    isPressed = false
                    val tap = pendingLetter.finish(this)
                    if (event.actionMasked == MotionEvent.ACTION_UP) tap?.performClick()
                    return@setOnTouchListener true
                }
            }
            false
        }
    }

    private fun drawClipboard(h: Int, page: Int = 0, confirm: Boolean = false, disable: Boolean = false) {
        revision++
        clearTap()
        removeAllViews()
        val session = editorSession
        row(if (landscape) 36 else 44).apply {
            key("返回",style=2,size=14) { clipboardOpen=false; drawKeys() }
            if (!privateField && clipboard.enabled) {
                if (confirm) {
                    key("取消",size=14) { drawClipboard(h,page) }
                    key(if (disable) "确认清空并关闭" else "确认清空",2f,4,14) {
                        if (disable) clipboard.enable(false) else clipboard.clear()
                        drawClipboard(h)
                    }
                } else {
                    key("清空",size=14) { drawClipboard(h,page,true) }
                    key("关闭历史",1.4f,2,14) { drawClipboard(h,page,true,true) }
                }
            }
        }
        fun notice(msg: String) = TextView(context).apply {
            text = msg
            setTextColor(color(3))
            textSize = 14f
            setPadding(dp(18),0,dp(18),0)
            gravity = Gravity.CENTER
        }
        if (privateField || !clipboard.enabled) {
            val hint = if (privateField) "当前输入框不显示或保存剪贴板历史。"
                else "只记录使用此按钮粘贴的普通文本，每条最多 4096 字符。记录仅存本机，不自动过期。请勿粘贴敏感信息。"
            addView(notice(hint),LayoutParams(-1,dp(h)*3))
            if (!privateField) row(h).key("开启剪贴板历史",style=4,size=15) {
                clipboard.enable(true); drawClipboard(h)
            } else row(h).key("返回键盘",size=15) { clipboardOpen=false; drawKeys() }
            return
        }
        val scroll = android.widget.ScrollView(context)
        val body = LinearLayout(context).apply { orientation = VERTICAL }
        scroll.addView(body,android.widget.FrameLayout.LayoutParams(-1,-2))
        addView(scroll,LayoutParams(-1,dp(h)*3))
        val nav = row(h)
        clipboard.list(page) { entries ->
            post {
                if (!clipboardOpen || session != editorSession || scroll.parent !== this || privateField) return@post
                if (entries.isEmpty() && page > 0) { drawClipboard(h,page-1); return@post }
                if (entries.isEmpty()) body.addView(notice("还没有记录。单击剪贴板粘贴后，文本会出现在这里。"),LayoutParams(-1,dp(h)*3))
                for (entry in entries.take(12)) {
                    val line = LinearLayout(context)
                    body.addView(line,LayoutParams(-1,dp(h)))
                    line.key(entry.text,size=14) {
                        finishComposition()
                        if (connection?.commitText(entry.text,1) == true) {
                            clipboard.remember(entry.text)
                            clipboardOpen=false
                            drawKeys()
                        }
                    }.apply {
                        gravity = Gravity.CENTER_VERTICAL or Gravity.START
                        ellipsize = android.text.TextUtils.TruncateAt.END
                        setPadding(dp(12),0,dp(12),0)
                    }
                    line.key("删除",0f,2,13) { clipboard.remove(entry.id); drawClipboard(h,page) }
                }
                nav.key("上一页",style=2,size=14) { drawClipboard(h,page-1) }.isEnabled = page > 0
                nav.addView(notice("第 ${page+1} 页"),LayoutParams(0,-1,1f))
                nav.key("下一页",style=2,size=14) { drawClipboard(h,page+1) }.isEnabled = entries.size > 12
            }
        }
    }

    private fun drawKeys() {
        revision++
        clearTap()
        closeGrid()
        expandButton = null
        clearPreview()
        removeAllViews()
        bar = null
        badge = null
        spelling = null
        setBackgroundColor(color(0))
        val active = RemoteControl.session.value?.controlling?.value == true
        if (active && prefs.getBoolean("compact", true) && !settings && !toolsOpen && !clipboardOpen && raw.isEmpty()) {
            addView(ime.remoteBar(), LayoutParams(-1,-2))
            row(36).key("展开手机键盘", style=0, size=14) {
                prefs.edit().putBoolean("compact",false).apply(); drawKeys()
            }
            return
        }
        val h = if (landscape) minOf(40,heightDp) else heightDp
        if (clipboardOpen) {
            drawClipboard(h)
            return
        }
        panel?.let { current ->
            val tabs = HorizontalScrollView(context).apply { isHorizontalScrollBarEnabled = false }
            addView(tabs, LayoutParams(-1,dp(if (landscape) 36 else 44)))
            val strip = LinearLayout(context)
            tabs.addView(strip,android.widget.FrameLayout.LayoutParams(-2,-1))
            with(strip) {
                (if (current.emoji) emoji else KeyPanel.symbols).forEach { page ->
                    val tab = key(page.title,0f,if (current == page) 4 else 0,14) {
                        panel = page
                        drawKeys()
                    }
                    if (current == page) tabs.post { tabs.scrollTo(tab.left - (tabs.width-tab.width)/2,0) }
                }
            }
            val gridView = android.widget.GridView(context).apply {
                numColumns = if (current.title == "颜文字") 3 else if (landscape) 12 else 8
                adapter = object : android.widget.BaseAdapter() {
                    override fun getCount() = current.items.size
                    override fun getItem(position: Int) = current.items[position]
                    override fun getItemId(position: Int) = position.toLong()
                    override fun getView(position: Int, recycled: android.view.View?, parent: android.view.ViewGroup) =
                        (recycled as? TextView ?: TextView(context).apply {
                            layoutParams = android.widget.AbsListView.LayoutParams(-1,dp(h))
                            setTextColor(color(3))
                            gravity = Gravity.CENTER
                            setSingleLine()
                            setAutoSizeTextTypeUniformWithConfiguration(9,if (current.emoji) 24 else 19,1,android.util.TypedValue.COMPLEX_UNIT_SP)
                        }).apply { text = getItem(position) }
                }
                setOnItemClickListener { _, view, index, _ ->
                    if (haptics) view.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
                    put(current.items[index])
                }
            }
            addView(gridView,LayoutParams(-1,dp(h)*3))
            row(h).apply {
                key("返回",1.5f,2,15) { panel = null; drawKeys() }
                key(if (current.emoji) "符号" else "表情",1.5f,2,15) {
                    panel = if (!current.emoji) emoji.first() else if (chinese && !half) KeyPanel.CHINESE else KeyPanel.ENGLISH
                    drawKeys()
                }
                key("空格",3f,1,15) { put(" ") }.slide()
                key("⌫",1.5f,2,20) { erase() }
            }
            return
        }
        val scroll = HorizontalScrollView(context).apply { isHorizontalScrollBarEnabled = false; isFillViewport = true }
        row(if (landscape) 36 else 46).apply {
            background = GradientDrawable().apply { cornerRadius = dp(9).toFloat(); setColor(color(2)) }
            (layoutParams as LayoutParams).setMargins(dp(4),dp(2),dp(4),dp(4))
            setPadding(dp(5),0,dp(5),0)
            key(if (toolsOpen || settings) "‹" else "",0f,4,19) {
                when {
                    settings -> settings = false
                    toolsOpen -> toolsOpen = false
                    else -> toolsOpen = true
                }
                drawKeys()
            }.apply {
                contentDescription = if (toolsOpen || settings) "返回" else "Qing 输入工具"
                typeface = Typeface.DEFAULT_BOLD
                if (!toolsOpen && !settings) {
                    badge = this
                    val logo = context.getDrawable(R.drawable.ic_qkey_logo)
                    background = GradientDrawable().apply { shape = GradientDrawable.OVAL; setColor(color(4)) }
                    val side = dp(if (landscape) 28 else 34)
                    logo?.setBounds(0,0,side,side)
                    setPadding(dp(2),0,dp(2),0)
                    setCompoundDrawables(logo,null,null,null)
                }
            }
            if (!toolsOpen && !settings) {
                val paste = key("",0f,0,13) {
                    finishComposition()
                    val text = if (privateField) null else clipboard.capture()
                    if (text != null) {
                        if (connection?.commitText(text,1) == true) clipboard.remember(text)
                    } else connection?.performContextMenuAction(android.R.id.paste)
                }
                paste.icon(R.drawable.ic_qkey_copy, "粘贴，长按查看剪贴板历史")
                paste.setOnLongClickListener {
                    clipboardOpen = true
                    drawKeys()
                    true
                }
            }
            addView(scroll, LayoutParams(0,-1,1f))
            if (!toolsOpen && !settings) {
                expandButton = key("",0f,0) {
                    when {
                        grid != null -> closeGrid()
                        pendingChoices -> expandPending = true
                        choices.isNotEmpty() || suggestions.isNotEmpty() -> openGrid()
                        else -> ime.requestHideSelf(0)
                    }
                }.apply { icon(R.drawable.ic_qkey_hide,"收起键盘") }
            }
        }
        bar = LinearLayout(context).also { scroll.addView(it, android.widget.FrameLayout.LayoutParams(-2,-1)) }
        updateBar()
        if (toolsOpen && !settings) {
            row(h).apply {
                key("外观与偏好",size=15) { settings = true; drawKeys() }
                key("切换键盘",size=15) { ime.getSystemService(InputMethodManager::class.java).showInputMethodPicker() }
            }
            row(h).apply {
                key("",style=2) { moveCursor(-1) }.icon(R.drawable.ic_qkey_left,"光标左移")
                key("",style=2) { moveCursor(1) }.icon(R.drawable.ic_qkey_right,"光标右移")
                key("收起键盘",2f,2,15) { ime.requestHideSelf(0) }
            }
            if (active) row(h).apply {
                key("精简",size=14) { finishComposition(); prefs.edit().putBoolean("compact",true).apply(); toolsOpen=false; drawKeys() }
                key("结束远控",size=14) { RemoteControl.session.value?.stop() }
            } else row(h).addView(TextView(context).apply {
                text = "长按字母：左滑小写 · 右滑大写\n长按空格：左右滑动移动光标"
                gravity = Gravity.CENTER
                textSize = 12f
                setTextColor(color(3))
            })
            row(h).key("返回键盘",style=4,size=15) { toolsOpen=false; drawKeys() }
            return
        }
        if (settings) {
            row(h).apply {
                listOf("雾蓝","夜幕","薄荷","莓果").forEachIndexed { i, name ->
                    key(name,style=if(theme==i) 4 else 1,size=15) {
                        theme=i; prefs.edit().putInt("theme",i).apply(); drawKeys()
                    }
                }
            }
            row(h).apply {
                key("矮一点",size=15) { heightDp=maxOf(40,heightDp-4); save() }
                key("键高 ${heightDp}dp",1.6f,0,14) { heightDp=52; save() }
                key("高一点",size=15) { heightDp=minOf(64,heightDp+4); save() }
            }
            row(h).apply {
                key("A−") { font=maxOf(15,font-2); save() }
                key("字号 $font",1.6f,0,14) { font=19; save() }
                key("A+") { font=minOf(25,font+2); save() }
            }
            row(h).apply {
                key(if(numbers) "隐藏数字" else "数字行",size=13) { numbers=!numbers; save() }
                key(if(smartTouch) "热区：开" else "热区：关",size=13) {
                    smartTouch = !smartTouch
                    prefs.edit().putBoolean("smartTouch",smartTouch).apply()
                    drawKeys()
                }
                key(if(haptics) "振动：开" else "振动：关", size=14) {
                    haptics = !haptics
                    prefs.edit().putBoolean("haptics", haptics).apply()
                    drawKeys()
                }
                key(if(learn) "记忆：开" else "记忆：关", size=14) {
                    learn = !learn
                    dismissPrediction()
                    prefs.edit().putBoolean("learn", learn).apply()
                    drawKeys()
                }
            }
            return
        }
        if (numbers && !symbols && !landscape) letters("1234567890",40)
        letters(if(symbols) "1234567890" else "qwertyuiop",h)
        letters(if(symbols) "@#¥%&-+()" else "asdfghjkl",h)
        row(h).apply {
            key(if(symbols) "ABC" else "⇧",1.5f,if(shift) 4 else 2,17) {
                finishComposition()
                if(symbols) symbols=false else shift=!shift
                drawKeys()
            }
            (if(symbols) "!?/:;_=" else "zxcvbnm").forEach { letter(it) }
            key("⌫",1.5f,2,20) { erase() }
        }
        row(h).apply {
            key("符",1.25f,2,17) {
                finishComposition()
                panel = if (chinese && !half) KeyPanel.CHINESE else KeyPanel.ENGLISH
                drawKeys()
            }
            key(if(plain) "切换" else if(chinese) "中/英" else "英/中",1.25f,1,13) {
                finishComposition()
                if (plain) ime.getSystemService(InputMethodManager::class.java).showInputMethodPicker()
                else {
                    chinese=!chinese; shift=false; symbols=false
                    prefs.edit().putBoolean("chinese",chinese).apply(); drawKeys()
                }
            }
            val (comma, period) = punctuation(chinese && !symbols, half)
            key(comma) { put(comma) }
            key(if(chinese) "空 格" else "space",2.55f,2,15) { if(raw.isEmpty()) put(" ") else chooseFirst() }.slide()
            key(period) { put(period) }
            key(if(symbols) "ABC" else "123",1.25f,1,14) { finishComposition(); symbols=!symbols; drawKeys() }
            val action = (info?.imeOptions ?: 0) and EditorInfo.IME_MASK_ACTION
            val name = when(action) {
                EditorInfo.IME_ACTION_SEARCH -> "搜索"
                EditorInfo.IME_ACTION_SEND -> "发送"
                EditorInfo.IME_ACTION_NEXT -> "下项"
                EditorInfo.IME_ACTION_DONE -> "完成"
                else -> "↖"
            }
            key(name,1.4f,2,if(name == "↖") 20 else 14) {
                if(raw.isNotEmpty()) { connection?.commitText(raw,1); reset(); updateBar() }
                else { dismissPrediction(); ime.sendKeyChar('\n') }
            }
        }
    }
    private fun save() {
        prefs.edit().putInt("height",heightDp).putInt("font",font).putBoolean("numbers",numbers).apply()
        drawKeys()
    }
    private fun letters(s: String, h: Int) {
        row(h).apply {
            if (s.length == 9) setPadding(resources.displayMetrics.widthPixels / 20,0,resources.displayMetrics.widthPixels / 20,0)
            s.forEach { letter(it) }
        }
    }
    private fun LinearLayout.letter(c: Char) {
        val button = key(if(shift) c.uppercase() else c.toString()) {
            if(chinese && !symbols && !shift && c in 'a'..'z') {
                if(raw.length < 64) { raw+=c; compose() }
            } else {
                put(if(shift) c.uppercase() else c.toString())
                if(shift) { shift=false; drawKeys() }
            }
        }
        if (c in 'a'..'z') {
            button.tag = c
            // Paint the original gaps inside the key so touches there are not lost.
            val bounds = button.layoutParams as LayoutParams
            button.background = android.graphics.drawable.InsetDrawable(button.background,
                bounds.leftMargin, bounds.topMargin, bounds.rightMargin, bounds.bottomMargin)
            bounds.setMargins(0,0,0,0)
            button.layoutParams = bounds
            button.slide(c)
        }
    }
    private fun put(text: String) { finishComposition(); connection?.commitText(text,1) }
    private fun erase() {
        if(raw.isNotEmpty()) {
            raw=raw.dropLast(1)
            if (raw.isEmpty()) { chain.reset(); preceding = "" }
            compose()
        }
        else { dismissPrediction(); ime.sendDownUpKeyEvents(KeyEvent.KEYCODE_DEL) }
    }
    private fun compose() {
        connection?.setComposingText(raw,1)
        if(raw.isEmpty()) connection?.finishComposingText()
        updateBar()
    }
    fun finishComposition() {
        if(raw.isEmpty()) { dismissPrediction(); return }
        connection?.commitText(currentFirst()?.takeIf { it.used==raw.length && it.corrected == null }?.text ?: raw,1)
        reset()
        updateBar()
    }
    // Space or punctuation may arrive before the worker has published this spelling.
    private fun currentFirst(): HanChoice? {
        if (!pendingChoices) return choices.firstOrNull()
        // Reuse the in-flight ranking instead of recomputing it or querying SQLite on the UI thread.
        val result = runCatching { candidateTask?.get(24, java.util.concurrent.TimeUnit.MILLISECONDS) }.getOrNull()
        return (result ?: dictionary?.choices(raw, before = if (privateField) "" else preceding))?.firstOrNull()
    }

    private fun chooseFirst() {
        val choice=currentFirst()
        if(choice==null) finishComposition() else choose(choice)
    }
    private fun choose(choice: HanChoice) {
        if (choice.used !in 1..raw.length) return
        if (connection?.commitText(choice.text,1) != true) return
        if (learn && !privateField) dictionary?.let { dict ->
            val input = choice.corrected ?: raw.take(choice.used)
            val code = dict.normalize(input)
            KeyboardMemory.record(ime.applicationContext, buildList {
                add(dict.selectionKey(input, choice.text))
                if (choice.corrected != null) add(dict.correctionKey(raw, code, choice.text))
                if (preceding.isNotEmpty()) add(dict.contextKey(preceding, input, choice.text))
                if (dict.isWord(input, choice.text)) add(choice.text)
                addAll(chain.accept(code, choice.text, choice.used == raw.length,
                    remaining = dict.normalize(raw.drop(choice.used)),
                    confirmedSyllable = choice.corrected == null && dict.isSyllable(code, choice.text)))
            }, chain.suffixCandidate)
        }
        raw=raw.drop(choice.used)
        showAfter(choice.text)
    }

    private fun showAfter(text: String) {
        preceding = if (privateField) "" else (preceding + text).takeLast(8)
        if (raw.isNotEmpty()) compose() else updateBar()
    }

    private var expandButton: TextView? = null
    private var grid: LinearLayout? = null
    private var suggestions = emptyList<String>()

    private fun closeGrid() {
        val sheet = grid ?: return
        grid = null
        removeView(sheet)
        for (i in 1 until childCount) getChildAt(i).visibility = VISIBLE
        expandButton?.rotation = 0f
        expandButton?.contentDescription = "展开候选"
    }

    private fun selectPrediction(word: String) {
        closeGrid()
        if (connection?.commitText(word,1) == true) {
            if (learn && !privateField) {
                val keys = chain.accept("", word, true)
                if (keys.isNotEmpty()) KeyboardMemory.record(ime.applicationContext, keys)
            }
            showAfter(word)
        }
    }

    private fun openGrid() {
        val list = if (raw.isEmpty()) suggestions.map { HanChoice(it,0) } else choices
        if (list.isEmpty()) return
        val heightPx = (1 until childCount).sumOf { getChildAt(it).layoutParams.height.coerceAtLeast(0) }
        if (heightPx == 0) return
        for (i in 1 until childCount) getChildAt(i).visibility = GONE
        expandButton?.rotation = 180f
        expandButton?.contentDescription = "返回键盘"
        val sheet = LinearLayout(context)
        grid = sheet
        addView(sheet, LayoutParams(-1,heightPx))
        val scroll = android.widget.ScrollView(context)
        val rows = LinearLayout(context).apply { orientation = VERTICAL }
        scroll.addView(rows, android.widget.FrameLayout.LayoutParams(-1,-2))
        sheet.addView(scroll, LayoutParams(0,-1,1f))
        val rail = LinearLayout(context).apply { orientation = VERTICAL }
        sheet.addView(rail, LayoutParams(dp(52),-1))
        val rowHeight = maxOf(dp(36),heightPx/5)
        fun render(items: List<HanChoice>) {
            rows.removeAllViews()
            scroll.scrollTo(0,0)
            var index = 0
            while (index < items.size) {
                val line = LinearLayout(context)
                rows.addView(line, LayoutParams(-1,rowHeight))
                val start = index
                var slots = 0
                while (index < items.size) {
                    val item = items[index]
                    val span = when {
                        item.text.length > 6 -> 4
                        index < 2 || item.text.length > 3 -> 2
                        else -> 1
                    }
                    if (slots + span > 4) break
                    line.key(item.label(),span.toFloat(),if (index == 0) 2 else 1,17) {
                        closeGrid()
                        if (item.used == 0) selectPrediction(item.text) else choose(item)
                    }.apply {
                        setAutoSizeTextTypeUniformWithConfiguration(10,17,1,android.util.TypedValue.COMPLEX_UNIT_SP)
                        if (item.text.length > 8) { setSingleLine(false); maxLines = 2 }
                    }
                    slots += span
                    index++
                    if (start == 0 && index == 2) break
                }
            }
        }
        render(list)
        fun control(label: String, description: String, action: () -> Unit) =
            rail.key(label,style=2,size=16,action=action).apply {
                layoutParams = (layoutParams as LayoutParams).also { it.width = -1; it.height = 0 }
                contentDescription = description
            }
        control("⌫","退格") {
            closeGrid()
            erase()
            if (pendingChoices) expandPending = true
            else if (raw.isNotEmpty() && choices.isNotEmpty()) openGrid()
        }
        val pageHeight = rowHeight * (heightPx / rowHeight).coerceAtLeast(1)
        control("↑","上一页") { scroll.smoothScrollBy(0,-pageHeight) }
        control("↓","下一页") { scroll.smoothScrollBy(0,pageHeight) }
        val singles = list.filter { it.text.length == 1 }
        if (singles.isNotEmpty() && singles.size < list.size) {
            var onlySingles = false
            lateinit var filter: TextView
            filter = control("单字","切换单字与全部候选") {
                onlySingles = !onlySingles
                filter.text = if (onlySingles) "全部" else "单字"
                render(if (onlySingles) singles else list)
            }
        }
        if (raw.isNotEmpty()) control("EN","输入原始拼音") {
            if (connection?.commitText(raw,1) == true) { reset(); updateBar() }
        }
    }

    private fun HanChoice.label() = if (corrected != null) "≈$text" else text

    private fun updateBar() {
        val version = ++revision
        candidateTask?.cancel(false)
        candidateTask = null
        choices = emptyList()
        suggestions = emptyList()
        likely = emptySet()
        pendingChoices = false
        expandPending = false
        closeGrid()
        val target=bar ?: return
        if (toolsOpen || settings) {
            target.removeAllViews()
            target.addView(TextView(context).apply {
                text = if (settings) "外观与偏好" else when {
                    privateField -> "输入工具 · 隐私模式，不学习"
                    learn -> "输入工具 · 选词记忆已开启"
                    else -> "输入工具 · 选词记忆已关闭"
                }
                gravity = Gravity.CENTER_VERTICAL
                setPadding(dp(10),0,0,0)
                setTextColor(color(3))
            }, LayoutParams(-2,-1))
            return
        }
        (target.parent as? HorizontalScrollView)?.scrollTo(0,0)
        val dict = dictionary
        val input = raw
        val before = if (privateField) "" else preceding
        val useHistory = learn && !privateField
        val predictKeys = smartTouch && !privateField
        if (input.isNotEmpty()) {
            badge?.visibility = GONE
            // Update only the spelling while ranking. Previous candidates remain visible
            // but their revision guards prevent committing them for the new spelling.
            if (spelling == null) {
                target.removeAllViews()
                spelling = target.key("",0f,2,14) {
                    if (target === bar && raw.isNotEmpty()) {
                        connection?.commitText(raw,1)
                        reset()
                        updateBar()
                    }
                }
            }
            spelling?.text = input.take(14)
        } else if (spelling != null) {
            // A committed spelling must not be tappable while predicting the next word.
            spelling?.visibility = GONE
            spelling = null
        }
        if (dict == null || input.isEmpty() && (before.isEmpty() || !chinese || symbols)) {
            renderBar(target, version)
            return
        }
        pendingChoices = true
        val task = java.util.concurrent.FutureTask<List<HanChoice>> {
            if (version != revision) return@FutureTask emptyList()
            val counts = if (useHistory) KeyboardMemory.lookup() else emptyMap()
            if (version != revision) return@FutureTask emptyList()
            val next = if (input.isEmpty()) runCatching { dict.nextWords(before, counts) }.getOrDefault(emptyList()) else emptyList()
            val hot = if (predictKeys) runCatching { dict.likelyLetters(input, counts) }.getOrDefault(emptySet()) else emptySet()
            if (version != revision) return@FutureTask emptyList()
            val result = runCatching { dict.choices(input, counts, before) }
                .recoverCatching { dict.choices(input,before=before) }.getOrDefault(emptyList())
            if (version != revision) return@FutureTask emptyList()
            post {
                if (version != revision || target !== bar || !isAttachedToWindow) return@post
                pendingChoices = false
                suggestions = next
                likely = hot
                choices = result
                renderBar(target, version)
                if (expandPending) openGrid()
            }
            result
        }
        candidateTask = task
        worker.execute(task)
    }

    private val relayChanged: () -> Unit = {
        if (raw.isEmpty() && !privateField && !clipboardOpen && !toolsOpen && !settings &&
            suggestions.isEmpty() && !pendingChoices) updateBar()
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        ClipboardRelay.changed = relayChanged
    }

    override fun onDetachedFromWindow() {
        if (ClipboardRelay.changed === relayChanged) ClipboardRelay.changed = null
        super.onDetachedFromWindow()
    }

    private fun renderBar(target: LinearLayout, version: Long) {
        val predictions = suggestions
        // Publish the complete result in a single UI pass, never an empty intermediate frame.
        val keep = if (spelling != null) 1 else 0
        if (target.childCount > keep) target.removeViews(keep, target.childCount - keep)
        badge?.visibility = if (raw.isNotEmpty() || predictions.isNotEmpty()) GONE else VISIBLE
        expandButton?.contentDescription = if (choices.isNotEmpty() || predictions.isNotEmpty()) "展开候选" else "收起键盘"
        with(target) {
            if(raw.isNotEmpty()) {
                choices.take(16).forEachIndexed { i,choice ->
                    key(choice.label(),0f,if(i==0) 4 else 0,17) {
                        if (revision == version) choose(choice)
                    }.apply {
                        if (choice.corrected != null) contentDescription = "纠错：${choice.text}，拼音 ${choice.corrected}"
                    }
                }
            } else if (predictions.isNotEmpty()) {
                key("×",0f,2,18) { if (revision == version) dismissPrediction() }
                predictions.forEach { word ->
                    key(word,0f,0,17) {
                        if (revision == version) selectPrediction(word)
                    }
                }
            } else {
                if (!privateField) ClipboardRelay.source(ime)?.let { source ->
                    key("来自 $source · 粘贴",0f,4,13) {
                        if (!privateField && version == revision) {
                            ClipboardRelay.paste(ime)?.let { connection?.commitText(it, 1) }
                        }
                    }
                }
                key("",0f,0) {
                    panel = emoji.first()
                    drawKeys()
                }.icon(R.drawable.ic_qkey_face,"Emoji 表情")
                key("",0f,0) {
                    ime.getSystemService(InputMethodManager::class.java).showInputMethodPicker()
                }.icon(R.drawable.ic_qkey_layout,"切换输入法")
                if (chinese && !symbols) key(if (half) "半角" else "全角",0f,0,13) {
                    half = !half
                    prefs.edit().putBoolean("halfChinese",half).apply()
                    drawKeys()
                }
            }
        }
    }
    companion object {
        @Volatile private var dictionary: QingPinyin? = null
        private val worker = Executors.newSingleThreadExecutor()
    }
}
