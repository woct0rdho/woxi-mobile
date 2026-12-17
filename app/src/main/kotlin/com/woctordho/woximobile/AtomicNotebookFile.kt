// Checked temp-file replacement for one notebook file.
//
// `androidx.core.util.AtomicFile.finishWrite` returns Unit and only logs sync or rename
// failures, so this helper makes commit failure observable and reports the cause.
// Callers are serialized by `NotebookFiles`. The replacement lambda is injectable so JVM
// tests on Windows can replace an existing file. Production always uses atomic rename.

package com.woctordho.woximobile

import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.IOException
import java.io.InputStream

internal object AtomicNotebookFile {
    const val TEMP_SUFFIX = ".new"

    fun write(
        file: File,
        bytes: ByteArray,
        onError: (Exception) -> Unit = {},
    ): Boolean = write(file, bytes, onError) { temp, base -> temp.renameTo(base) }

    internal fun write(
        file: File,
        bytes: ByteArray,
        onError: (Exception) -> Unit = {},
        replace: (File, File) -> Boolean,
    ): Boolean {
        val parent = file.parentFile
        if (parent == null || (!parent.isDirectory && !parent.mkdirs())) {
            onError(IOException("cannot create directory for ${file.name}"))
            return false
        }

        val temp = File(parent, file.name + TEMP_SUFFIX)
        return try {
            FileOutputStream(temp, false).use { out ->
                out.write(bytes)
                out.fd.sync()
            }
            if (!replace(temp, file)) {
                temp.delete()
                onError(IOException("rename failed for ${file.name}"))
                return false
            }
            true
        } catch (error: IOException) {
            temp.delete()
            onError(error)
            false
        } catch (error: SecurityException) {
            temp.delete()
            onError(error)
            false
        }
    }

    fun openStream(file: File): InputStream? =
        try {
            cleanupTemps(file)
            if (file.isFile) FileInputStream(file) else null
        } catch (_: Exception) {
            null
        }

    fun read(file: File): ByteArray? =
        try {
            openStream(file)?.use { it.readBytes() }
        } catch (_: Exception) {
            null
        }

    fun delete(file: File): Boolean =
        try {
            val parent = file.parentFile ?: return !file.exists()
            if (file.exists() && (!file.isFile || !file.delete())) return false
            deleteTemp(parent, file.name)
            !file.exists()
        } catch (_: Exception) {
            false
        }

    fun cleanupTemps(file: File) {
        val parent = file.parentFile ?: return
        deleteTemp(parent, file.name)
    }

    fun cleanupAllTemps(dir: File) {
        try {
            dir.listFiles { entry -> entry.isFile && entry.name.endsWith(TEMP_SUFFIX) }?.forEach {
                it.delete()
            }
        } catch (_: Exception) {
            // Best-effort startup sweep.
        }
    }

    private fun deleteTemp(
        parent: File,
        name: String,
    ) {
        File(parent, name + TEMP_SUFFIX).delete()
    }
}
