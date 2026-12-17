// Synchronous, lock-guarded owner of app-private notebook files.
//
// Callers invoke it from a single background executor (`NativeBridge.fileIo`) for writes and
// mutations, or directly from Chromium's IO / SAF threads for `openContent`. One monitor lock
// serializes disk access, failed-write retention, the single untouched-notebook reservation,
// and the last-opened preference without a nested actor thread or coalescing queue.

package com.woctordho.woximobile

import java.io.ByteArrayInputStream
import java.io.File
import java.io.InputStream

internal interface NotebookPreference {
    fun getLast(): String?

    fun setLast(name: String?)
}

internal data class NotebookSummary(
    val name: String,
    val modified: Long,
    val size: Long,
)

internal data class NotebookContent(
    val name: String,
    val stream: InputStream,
    val pending: Boolean,
)

internal data class LastNotebook(
    val name: String,
    val pending: Boolean,
)

internal data class RenameResult(
    val ok: Boolean,
    val oldName: String,
    val newName: String,
    val message: String = "",
    val written: Boolean = false,
)

internal class NotebookFiles(
    private val dir: File,
    private val preference: NotebookPreference,
    private val warn: (String, Throwable?) -> Unit = { _, _ -> },
    private val now: () -> Long = System::currentTimeMillis,
    private val writeFile: (File, ByteArray) -> Boolean = { file, bytes ->
        AtomicNotebookFile.write(file, bytes) { err -> warn("autosave failed: ${file.name}", err) }
    },
) {
    companion object {
        const val FALLBACK_NAME = NotebookNames.FALLBACK_NAME
        private const val FIRST_NUMBERED_SUFFIX = 2
    }

    private class FailedWrite(
        val bytes: ByteArray,
        val modified: Long,
    )

    private var initialized = false
    private var activePageToken: String? = null
    private var reservedName: String? = null
    private val failedWrites = linkedMapOf<String, FailedWrite>()

    @Synchronized
    fun beginPage(pageToken: String) {
        ensureInitialized()
        activePageToken = pageToken
        if (reservedName != null && reservedName !in failedWrites) {
            reservedName = null
        }
    }

    @Synchronized
    fun setCurrent(
        name: String,
        pageToken: String,
    ) {
        if (activePageToken != pageToken) return
        ensureInitialized()
        val safe = NotebookNames.canonical(name)
        if (reservedName != null && reservedName != safe && !hasFileOrFailed(reservedName!!)) {
            reservedName = null
        }
        preference.setLast(safe)
    }

    @Synchronized
    fun autosave(
        name: String,
        bytes: ByteArray,
        pageToken: String,
    ): Boolean {
        if (activePageToken != pageToken) return false
        ensureInitialized()
        val safe = NotebookNames.canonical(name)
        return commit(safe, bytes, now())
    }

    @Synchronized
    fun flush() {
        ensureInitialized()
        for ((name, failed) in failedWrites.entries.toList()) {
            commit(name, failed.bytes, failed.modified)
        }
    }

    @Synchronized
    fun rename(
        oldName: String,
        newName: String,
        explicitBytes: ByteArray?,
        pageToken: String,
    ): RenameResult {
        val old = NotebookNames.canonical(oldName)
        val target = NotebookNames.canonical(newName)
        if (activePageToken != pageToken) return RenameResult(false, old, target, "stale page")
        ensureInitialized()

        val failed = failedWrites.remove(old)
        val bytes = explicitBytes ?: failed?.bytes
        val oldFile = File(dir, old)
        val targetFile = File(dir, target)
        val result =
            when {
                old == target -> {
                    renameSame(oldFile, old, target, bytes)
                }

                targetFile.exists() || target == reservedName || target in failedWrites -> {
                    RenameResult(false, old, target, "a notebook with that name already exists")
                }

                !oldFile.isFile && bytes == null -> {
                    RenameResult(false, old, target, "notebook not found")
                }

                bytes != null && !writeFile(oldFile, bytes) -> {
                    RenameResult(false, old, target, "could not save the notebook")
                }

                !oldFile.renameTo(targetFile) -> {
                    RenameResult(false, old, target, "could not rename the notebook", written = bytes != null)
                }

                else -> {
                    AtomicNotebookFile.cleanupTemps(oldFile)
                    AtomicNotebookFile.cleanupTemps(targetFile)
                    RenameResult(true, old, target, written = bytes != null)
                }
            }

        if (result.ok) {
            if (reservedName == old || reservedName == target) reservedName = null
            if (preference.getLast() == old) preference.setLast(target)
        } else if (!result.written && failed != null) {
            failedWrites[old] = failed
        }
        return result
    }

    // Returns `null` on success or a user-facing error message on failure.
    @Synchronized
    fun delete(
        name: String,
        pageToken: String,
    ): String? {
        if (activePageToken != pageToken) return "stale page"
        ensureInitialized()
        val safe = NotebookNames.canonical(name)
        val failed = failedWrites.remove(safe)
        if (AtomicNotebookFile.delete(File(dir, safe))) {
            if (reservedName == safe) reservedName = null
            if (preference.getLast() == safe) preference.setLast(null)
            return null
        }
        if (failed != null) failedWrites[safe] = failed
        return "could not delete the notebook"
    }

    @Synchronized
    fun list(): List<NotebookSummary> {
        ensureInitialized()
        val byName = linkedMapOf<String, NotebookSummary>()
        dir
            .listFiles { f -> f.isFile && f.name.endsWith(NotebookNames.EXTENSION, ignoreCase = true) }
            ?.forEach { f -> byName[f.name] = NotebookSummary(f.name, f.lastModified(), f.length()) }
        for ((name, failed) in failedWrites) {
            byName[name] = NotebookSummary(name, failed.modified, failed.bytes.size.toLong())
        }
        return byName.values.sortedByDescending { it.modified }
    }

    @Synchronized
    fun nextName(base: String): String {
        ensureInitialized()
        val first = NotebookNames.canonical(base)
        val existing = dir.list()?.toHashSet() ?: emptySet()

        fun available(n: String) = n !in existing && n != reservedName && n !in failedWrites
        val chosen =
            if (available(first)) {
                first
            } else {
                val stem = first.dropLast(NotebookNames.EXTENSION.length)
                generateSequence(FIRST_NUMBERED_SUFFIX) { it + 1 }
                    .map { index ->
                        val suffix = " $index"
                        val budget = NotebookNames.MAX_STEM_BYTES - suffix.toByteArray(Charsets.UTF_8).size
                        NotebookNames.truncateUtf8(stem, budget).trimEnd() + suffix + NotebookNames.EXTENSION
                    }.first(::available)
            }
        reservedName = chosen
        return chosen
    }

    @Synchronized
    fun lastNotebook(): LastNotebook? {
        ensureInitialized()
        val stored = preference.getLast()?.let(NotebookNames::canonical)?.takeIf(::hasFileOrFailed)
        val name = stored ?: list().firstOrNull()?.name ?: return null
        return LastNotebook(name, name in failedWrites)
    }

    @Synchronized
    fun openContent(name: String): NotebookContent? {
        ensureInitialized()
        val safe = NotebookNames.canonical(name)
        failedWrites[safe]?.let {
            return NotebookContent(safe, ByteArrayInputStream(it.bytes), pending = true)
        }
        val stream = AtomicNotebookFile.openStream(File(dir, safe)) ?: return null
        return NotebookContent(safe, stream, pending = false)
    }

    private fun ensureInitialized() {
        if (initialized) return
        dir.mkdirs()
        AtomicNotebookFile.cleanupAllTemps(dir)
        initialized = true
    }

    private fun commit(
        name: String,
        bytes: ByteArray,
        modified: Long,
    ): Boolean {
        val ok = writeFile(File(dir, name), bytes)
        if (ok) {
            failedWrites.remove(name)
            if (reservedName == name) reservedName = null
        } else {
            failedWrites[name] = FailedWrite(bytes, modified)
        }
        return ok
    }

    private fun renameSame(
        file: File,
        old: String,
        target: String,
        bytes: ByteArray?,
    ): RenameResult =
        when {
            bytes == null -> RenameResult(true, old, target)
            writeFile(file, bytes) -> RenameResult(true, old, target, written = true)
            else -> RenameResult(false, old, target, "could not save the notebook")
        }

    private fun hasFileOrFailed(name: String): Boolean = File(dir, name).isFile || name in failedWrites
}
