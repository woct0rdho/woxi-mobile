package com.woctordho.woximobile

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class NotebookNamesTest {
    @Test
    fun illegalCharactersAreRemovedAndTheExtensionIsNormalized() {
        assertEquals("AB C.ipynb", NotebookNames.canonical("A/B: C"))
        assertEquals("foo.ipynb", NotebookNames.canonical("foo.ipynb"))
        assertEquals("foo.ipynb", NotebookNames.canonical("foo.IPYNB"))
        assertEquals("MyNote.ipynb", NotebookNames.canonical("  My:Note  "))
        assertEquals("Untitled.ipynb", NotebookNames.canonical(""))
        assertEquals("Untitled.ipynb", NotebookNames.canonical("   "))
        assertEquals("Untitled.ipynb", NotebookNames.canonical("."))
        assertEquals("Untitled.ipynb", NotebookNames.canonical(".."))
        assertEquals("ab.ipynb", NotebookNames.canonical("a\u0000\u0007\nb\u007F"))
        assertEquals("foo.ipynb", NotebookNames.canonical("foo.ipynb\u0000"))
        assertEquals("Untitled.ipynb", NotebookNames.canonical("..ipynb"))
    }

    @Test
    fun theStemIsTruncatedByUtf8BytesLeavingRoomForTheTempSuffix() {
        val ascii = NotebookNames.canonical("x".repeat(400))
        val stem = ascii.removeSuffix(NotebookNames.EXTENSION)
        assertEquals(NotebookNames.MAX_STEM_BYTES, stem.toByteArray(Charsets.UTF_8).size)
        assertTrue(
            ascii.toByteArray(Charsets.UTF_8).size + AtomicNotebookFile.TEMP_SUFFIX.length <= 255,
        )

        val emoji = "\uD83D\uDE00".repeat(100)
        val limited = NotebookNames.canonical(emoji)
        val emojiStem = limited.removeSuffix(NotebookNames.EXTENSION)
        assertTrue(emojiStem.toByteArray(Charsets.UTF_8).size <= NotebookNames.MAX_STEM_BYTES)
        assertTrue(emojiStem.codePoints().allMatch { it == 0x1F600 })
    }

    @Test
    fun canonicalNamesAreStable() {
        for (raw in listOf("A/B: C", "foo.IPYNB", "x".repeat(400), "\uD83D\uDE00".repeat(100))) {
            val once = NotebookNames.canonical(raw)
            assertEquals(once, NotebookNames.canonical(once))
        }
    }
}
