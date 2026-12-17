// Canonical app-private notebook file names. The rename form, imports and every lookup go
// through `canonical`: control and illegal file-name characters are removed, a trailing
// `.ipynb` in any case is normalized, and the stem is truncated by UTF-8 bytes so the file
// plus the `.new` temp suffix fit the 255-byte file-name limit.

package com.woctordho.woximobile

internal object NotebookNames {
    const val EXTENSION = ".ipynb"
    const val FALLBACK_NAME = "Untitled.ipynb"
    private const val FALLBACK_STEM = "Untitled"

    private const val MAX_FILENAME_BYTES = 255
    private val ILLEGAL_CHARACTERS = Regex("[\\u0000-\\u001F\\u007F\\\\/:*?\"<>|]")
    val MAX_STEM_BYTES: Int =
        MAX_FILENAME_BYTES -
            EXTENSION.toByteArray(Charsets.UTF_8).size -
            AtomicNotebookFile.TEMP_SUFFIX.toByteArray(Charsets.UTF_8).size

    fun canonical(name: String): String {
        var base = ILLEGAL_CHARACTERS.replace(name, "").trim()
        if (base.endsWith(EXTENSION, ignoreCase = true)) {
            base = base.dropLast(EXTENSION.length).trimEnd()
        }
        if (base.isEmpty() || base == "." || base == "..") return FALLBACK_NAME
        val stem = truncateUtf8(base, MAX_STEM_BYTES).trimEnd()
        return (stem.ifEmpty { FALLBACK_STEM }) + EXTENSION
    }

    fun truncateUtf8(
        value: String,
        maxBytes: Int,
    ): String {
        if (value.toByteArray(Charsets.UTF_8).size <= maxBytes) return value
        val out = StringBuilder()
        var used = 0
        var index = 0
        while (index < value.length) {
            val codePoint = value.codePointAt(index)
            val width = Character.charCount(codePoint)
            val bytes = utf8Length(codePoint)
            if (used + bytes > maxBytes) break
            out.append(value, index, index + width)
            used += bytes
            index += width
        }
        return out.toString()
    }

    private fun utf8Length(codePoint: Int): Int =
        when {
            codePoint <= 0x7F -> 1
            codePoint <= 0x7FF -> 2
            codePoint <= 0xFFFF -> 3
            else -> 4
        }
}
