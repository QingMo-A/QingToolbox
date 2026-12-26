package com.qingtoolbox.android

import org.junit.Assert.*
import org.junit.Test

class KeySlideTest {
    @Test fun overlappingLettersAreCommittedOnceInPressOrder() {
        val keys = PendingLetter<Any>()
        val first = Any()
        val second = Any()
        val selected = Any()
        keys.begin(first, first)
        assertSame(first,keys.finish())
        keys.begin(second, selected)
        assertNull(keys.finish(first))
        assertSame(selected,keys.finish(second))
        assertNull(keys.finish(second))
        keys.begin(first, first)
        keys.finish(first) // cancel or long press
        assertNull(keys.finish())
    }
    @Test fun onlyLetterEdgesRespondToPrediction() {
        val likely = setOf('i','y')
        assertEquals(1,hotKeyOffset(.96f,'u','y','i',likely))
        assertEquals(-1,hotKeyOffset(.03f,'u','y','i',likely))
        assertEquals(0,hotKeyOffset(.5f,'u','y','i',likely))
        assertEquals(0,hotKeyOffset(.01f,'u',null,'i',likely))
        assertEquals(0,hotKeyOffset(.97f,'u','y','i',likely + 'u'))
        assertEquals(0,hotKeyOffset(.97f,'u','y','i',emptySet()))
    }
    @Test fun previewAndPanels() {
        assertTrue(caseHint('q',"Q").contains("大写"))
        assertTrue(caseHint('q',"q").contains("小写"))
        assertEquals("，" to "。", punctuation(true))
        assertEquals("," to ".", punctuation(true, true))
        assertEquals("," to ".", punctuation(false))
        KeyPanel.symbols.forEach { assertEquals(it.items.size,it.items.distinct().size) }
        assertTrue(KeyPanel.symbols.flatMap { it.items }.distinct().size >= 400)
        val emoji = java.io.File("src/main/assets/emoji.txt").useLines { KeyPanel.emojiPages(it) }.flatMap { it.items }
        assertEquals(3944,emoji.distinct().size)
        assertTrue("❤️" in emoji && "👨‍👩‍👧‍👦" in emoji)
    }
    @Test fun learningAndClipboardPrivacy() {
        val chat = android.text.InputType.TYPE_CLASS_TEXT or android.text.InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        assertFalse(blocksPersonalization(chat,0))
        assertTrue(blocksPersonalization(chat,android.view.inputmethod.EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING))
        assertTrue(blocksPersonalization(chat or android.text.InputType.TYPE_TEXT_VARIATION_PASSWORD,0))
        assertFalse(KeyboardClipboard.allowed("123456"))
        assertFalse(KeyboardClipboard.allowed("你的验证码为 699110"))
        assertTrue(KeyboardClipboard.allowed("普通文字"))
    }
    @Test fun letterCommitsOnce() {
        val key = KeySlide(12,'q')
        key.begin(16f)
        assertEquals(0,key.move(30f))
        assertNull(key.value)
        key.hold()
        key.move(30f)
        assertEquals("Q",key.value)
        key.move(2f)
        assertEquals("q",key.finish(false))
        assertNull(key.finish(false))
        key.begin(16f)
        key.hold()
        key.move(34f)
        assertNull(key.finish(true))
    }

    @Test fun cursorTracksDistanceAndReverses() {
        val key = KeySlide(12,null)
        key.begin(60f)
        assertEquals(0,key.move(30f))
        key.hold()
        assertEquals(0,key.move(51f))
        assertEquals(-2,key.move(34f))
        assertEquals(0,key.move(32f))
        assertEquals(3,key.move(72f))
        assertNull(key.finish(false))
    }
}
