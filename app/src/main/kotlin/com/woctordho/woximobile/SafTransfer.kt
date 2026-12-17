// Storage Access Framework import/export boundary.
//
// Exports stream directly from `NotebookFiles` (with a tiny fallback for untouched blank
// notebooks) so multi-megabyte payloads never cross the JS bridge. Imports stream up to
// 50 MB into `cacheDir/pending-imports/` and are served once via `GET /imports/<id>`.
// Picker metadata survives Activity recreation in `savedInstanceState`, and results that
// complete before the recreated page boots are buffered until `onPageReady`.

package com.woctordho.woximobile

import android.net.Uri
import android.os.Bundle
import android.provider.OpenableColumns
import android.util.Log
import android.webkit.WebResourceResponse
import org.json.JSONObject
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.FilterInputStream
import java.io.IOException
import java.io.InputStream
import java.util.UUID
import java.util.concurrent.Executors

internal class SafTransfer(
    private val activity: MainActivity,
    private val openContent: (String) -> NotebookContent?,
    private val sendEvent: (String, JSONObject) -> Boolean,
) {
    companion object {
        private const val TAG = "Woxi"
        private const val IMPORT_DIR = "pending-imports"
        private const val STATE_PENDING_OPEN = "woxi_pending_open"
        private const val STATE_EXPORT_NAME = "woxi_export_name"
        private const val STATE_EXPORT_FALLBACK = "woxi_export_fallback"
        private const val MAX_IMPORT_BYTES = 50L * 1024L * 1024L
        private const val COPY_BUFFER_BYTES = 64 * 1024
        private val IMPORT_ID = Regex("^[0-9a-f-]{1,64}$")
    }

    @Volatile
    private var pendingOpen = false

    @Volatile
    private var pendingExportName: String? = null

    @Volatile
    private var pendingExportFallback: String? = null

    private val resultLock = Any()
    private val bufferedResults = linkedMapOf<String, JSONObject>()

    private val importDir: File by lazy { File(activity.cacheDir, IMPORT_DIR) }
    private val io =
        Executors.newSingleThreadExecutor { runnable ->
            Thread(runnable, "woxi-saf").apply { isDaemon = true }
        }

    fun saveState(outState: Bundle) {
        outState.putBoolean(STATE_PENDING_OPEN, pendingOpen)
        outState.putString(STATE_EXPORT_NAME, pendingExportName)
        outState.putString(STATE_EXPORT_FALLBACK, pendingExportFallback)
    }

    fun restoreState(savedInstanceState: Bundle?) {
        if (savedInstanceState == null) return
        pendingOpen = savedInstanceState.getBoolean(STATE_PENDING_OPEN, false)
        pendingExportName = savedInstanceState.getString(STATE_EXPORT_NAME)
        pendingExportFallback = savedInstanceState.getString(STATE_EXPORT_FALLBACK)
    }

    fun launchOpen() {
        pendingOpen = true
        activity.launchOpenNotebook()
    }

    fun launchExport(
        name: String,
        fallback: String?,
    ) {
        val safe = NotebookNames.canonical(name)
        pendingExportName = safe
        pendingExportFallback = fallback
        activity.launchCreateNotebook(safe)
    }

    fun consumePending(): Pair<JSONObject?, JSONObject?> {
        val pair =
            synchronized(resultLock) {
                val res = bufferedResults.remove("fileImported") to bufferedResults.remove("fileExported")
                res
            }
        if (pair.first == null && !io.isShutdown) {
            io.execute { cleanupImportDir() }
        }
        return pair
    }

    fun onSaveResult(uri: Uri?) {
        val name = pendingExportName
        val fallback = pendingExportFallback
        pendingExportName = null
        pendingExportFallback = null
        if (uri == null) {
            deliver("fileExported", json("status" to "canceled"))
            return
        }
        if (name == null) {
            deliver("fileExported", json("status" to "error", "message" to "Could not export notebook"))
            return
        }
        if (io.isShutdown) return
        io.execute {
            val result =
                try {
                    val out =
                        activity.contentResolver.openOutputStream(uri, "wt")
                            ?: throw IOException("cannot open output stream")
                    out.use { stream ->
                        val content = openContent(name)
                        when {
                            content != null -> content.stream.use { it.copyTo(stream, COPY_BUFFER_BYTES) }
                            fallback != null -> stream.write(fallback.toByteArray(Charsets.UTF_8))
                            else -> throw IOException("notebook not found")
                        }
                    }
                    json("status" to "ok", "name" to (displayName(uri) ?: name))
                } catch (error: Exception) {
                    Log.w(TAG, "export failed", error)
                    json("status" to "error", "message" to "Could not export notebook")
                }
            deliver("fileExported", result)
        }
    }

    fun onOpenResult(uri: Uri?) {
        val expected = pendingOpen
        pendingOpen = false
        if (uri == null) {
            if (expected) deliver("fileImported", json("status" to "canceled"))
            return
        }
        if (io.isShutdown) return
        io.execute {
            val id = UUID.randomUUID().toString()
            val staged = File(importDir, "$id.ipynb")
            val result =
                try {
                    if (!importDir.isDirectory && !importDir.mkdirs()) {
                        throw IOException("cannot create import directory")
                    }
                    val input =
                        activity.contentResolver.openInputStream(uri)
                            ?: throw IOException("cannot open input stream")
                    input.use { src ->
                        FileOutputStream(staged, false).use { dst -> copyBounded(src, dst) }
                    }
                    json("status" to "ok", "id" to id, "name" to (displayName(uri) ?: NotebookNames.FALLBACK_NAME))
                } catch (error: Exception) {
                    staged.delete()
                    Log.w(TAG, "import failed", error)
                    json("status" to "error", "message" to (error.message ?: "Could not read file"))
                }
            deliver("fileImported", result)
        }
    }

    fun openImportResponse(id: String): WebResourceResponse {
        if (!IMPORT_ID.matches(id)) return notFoundResponse()
        val staged = File(importDir, "$id.ipynb")
        if (!staged.isFile) return notFoundResponse()
        val stream =
            try {
                object : FilterInputStream(FileInputStream(staged)) {
                    override fun close() {
                        try {
                            super.close()
                        } finally {
                            staged.delete()
                        }
                    }
                }
            } catch (_: Exception) {
                return notFoundResponse()
            }
        return WebResourceResponse("application/json", "utf-8", 200, "OK", mapOf("Cache-Control" to "no-store"), stream)
    }

    fun shutdown() {
        io.shutdown()
    }

    private fun deliver(
        event: String,
        payload: JSONObject,
    ) {
        synchronized(resultLock) {
            if (!sendEvent(event, payload)) bufferedResults[event] = payload
        }
    }

    private fun cleanupImportDir() {
        try {
            importDir.listFiles()?.forEach { it.delete() }
        } catch (_: Exception) {
            // Best-effort cleanup.
        }
    }

    private fun copyBounded(
        src: InputStream,
        dst: FileOutputStream,
    ) {
        val buffer = ByteArray(COPY_BUFFER_BYTES)
        var total = 0L
        while (true) {
            val read = src.read(buffer)
            if (read < 0) break
            total += read
            if (total > MAX_IMPORT_BYTES) {
                throw IOException("Notebook is larger than ${MAX_IMPORT_BYTES / (1024L * 1024L)} MB")
            }
            dst.write(buffer, 0, read)
        }
    }

    private fun displayName(uri: Uri): String? =
        try {
            activity.contentResolver
                .query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                ?.use { cursor -> if (cursor.moveToFirst()) cursor.getString(0) else null }
        } catch (_: Exception) {
            null
        }
}
