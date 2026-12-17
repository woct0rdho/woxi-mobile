// Single origin-pinned bridge exposed to the web layer as `window.WoxiBridge` via AndroidX
// `WebMessageListener`.
//
// Wire format: a short (<100 B) one-line JSON header parsed inline on the UI thread,
// optionally followed by `\n` and an unescaped raw string payload (encoded off the UI thread
// for autosave/rename, or forwarded straight to `NativeEngine` for plot/query). Notebook
// reads stream via `shouldInterceptRequest` (`GET /notebooks/<name>`).

package com.woctordho.woximobile

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.net.Uri
import android.os.Bundle
import android.util.Log
import android.webkit.WebResourceResponse
import android.webkit.WebView
import androidx.webkit.JavaScriptReplyProxy
import androidx.webkit.WebMessageCompat
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayInputStream
import java.io.File
import java.util.concurrent.Executors
import java.util.concurrent.FutureTask
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.TimeUnit

internal fun json(vararg pairs: Pair<String, Any?>): JSONObject =
    JSONObject().apply {
        for ((key, value) in pairs) {
            if (value != null) put(key, value)
        }
    }

internal fun notFoundResponse(): WebResourceResponse =
    WebResourceResponse(
        "text/plain",
        "utf-8",
        404,
        "Not Found",
        mapOf("Cache-Control" to "no-store"),
        ByteArrayInputStream(ByteArray(0)),
    )

class NativeBridge(
    private val activity: MainActivity,
) {
    companion object {
        const val BRIDGE_NAME = "WoxiBridge"
        private const val TAG = "Woxi"
        private const val PREFS_FILES = "woxi-files"
        private const val LAST_NOTEBOOK = "last_notebook"
        private const val NOTEBOOK_DIR = "notebooks"
    }

    @Volatile
    private var webView: WebView? = null

    @Volatile
    private var activeReply: JavaScriptReplyProxy? = null

    @Volatile
    private var activeToken: String? = null

    private var pendingBack: ((Boolean) -> Unit)? = null
    private var pendingBackTimeout: Runnable? = null

    private val fileIo =
        Executors.newSingleThreadExecutor { runnable ->
            Thread(runnable, "woxi-files").apply { isDaemon = true }
        }

    private val filesLazy =
        lazy {
            val prefs = activity.getSharedPreferences(PREFS_FILES, Context.MODE_PRIVATE)
            NotebookFiles(
                dir = File(activity.filesDir, NOTEBOOK_DIR),
                preference =
                    object : NotebookPreference {
                        override fun getLast(): String? = prefs.getString(LAST_NOTEBOOK, null)

                        override fun setLast(name: String?) {
                            prefs
                                .edit()
                                .apply {
                                    if (name == null) remove(LAST_NOTEBOOK) else putString(LAST_NOTEBOOK, name)
                                }.apply()
                        }
                    },
                warn = { message, error ->
                    if (error != null) Log.w(TAG, message, error) else Log.w(TAG, message)
                },
            )
        }

    private val files: NotebookFiles
        get() = filesLazy.value

    private val saf =
        SafTransfer(
            activity = activity,
            openContent = { name -> files.openContent(name) },
            sendEvent = { event, payload -> sendEventObject(event, payload) },
        )

    fun saveState(outState: Bundle) = saf.saveState(outState)

    fun restoreState(savedInstanceState: Bundle?) = saf.restoreState(savedInstanceState)

    fun onSaveResult(uri: Uri?) = saf.onSaveResult(uri)

    fun onOpenResult(uri: Uri?) = saf.onOpenResult(uri)

    fun openImportResponse(id: String): WebResourceResponse = saf.openImportResponse(id)

    fun attach(view: WebView): Boolean {
        if (!WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER)) {
            Log.w(TAG, "WebView does not support WEB_MESSAGE_LISTENER")
            return false
        }
        webView = view
        clearReply()
        val token = "attached-" + System.nanoTime()
        activeToken = token
        NativeEngine.beginPage(token)
        if (filesLazy.isInitialized()) onFileIo { files.beginPage(token) }
        WebViewCompat.addWebMessageListener(view, BRIDGE_NAME, setOf(MainActivity.ORIGIN)) {
            _,
            message,
            sourceOrigin,
            isMainFrame,
            replyProxy,
            ->
            if (!isMainFrame || sourceOrigin.toString() != MainActivity.ORIGIN) return@addWebMessageListener
            if (message.type != WebMessageCompat.TYPE_STRING) return@addWebMessageListener
            val raw = message.data ?: return@addWebMessageListener
            try {
                handleMessage(raw, replyProxy)
            } catch (error: Exception) {
                Log.w(TAG, "bridge message failed", error)
            }
        }
        return true
    }

    fun clearReply() {
        activeReply = null
        completeBack(false)
    }

    fun canDispatchEvent(): Boolean = activeReply != null

    fun sendInsets(
        top: Int,
        bottom: Int,
        ime: Int,
    ) = sendEvent("insets", "top" to top, "bottom" to bottom, "ime" to ime)

    fun requestFlush() = sendEvent("flush")

    fun sendTestAction(
        action: String,
        argument: String,
    ) = sendEvent("testAction", "action" to action, "argument" to argument)

    fun requestBack(onResult: (Boolean) -> Unit) {
        val reply = activeReply ?: return onResult(false)
        completeBack(false)
        pendingBack = onResult
        val timeout = Runnable { completeBack(false) }
        pendingBackTimeout = timeout
        post(reply, json("event" to "back").toString())
        webView?.postDelayed(timeout, 500L)
    }

    fun flushAutosave() {
        if (filesLazy.isInitialized()) onFileIo { files.flush() }
    }

    fun flushAndWait(timeoutMs: Long = 1000L) {
        if (!filesLazy.isInitialized() || fileIo.isShutdown) return
        try {
            val task = FutureTask<Unit> { files.flush() }
            fileIo.execute(task)
            task.get(timeoutMs, TimeUnit.MILLISECONDS)
        } catch (_: Exception) {
            // Bounded best-effort wait on background/shutdown.
        }
    }

    fun shutdown(timeoutMs: Long = 500L) {
        clearReply()
        webView = null
        saf.shutdown()
        flushAutosave()
        fileIo.shutdown()
        try {
            fileIo.awaitTermination(timeoutMs, TimeUnit.MILLISECONDS)
        } catch (_: InterruptedException) {
            Thread.currentThread().interrupt()
        }
    }

    fun openNotebookResponse(rawName: String): WebResourceResponse {
        val content =
            try {
                files.openContent(rawName)
            } catch (error: Exception) {
                Log.w(TAG, "openNotebookResponse failed", error)
                null
            } ?: return notFoundResponse()
        val headers =
            mapOf(
                "Cache-Control" to "no-store",
                "X-Woxi-Name" to Uri.encode(content.name),
                "X-Woxi-Pending" to if (content.pending) "1" else "0",
            )
        return WebResourceResponse("application/json", "utf-8", 200, "OK", headers, content.stream)
    }

    private fun handleMessage(
        raw: String,
        reply: JavaScriptReplyProxy,
    ) {
        val nl = raw.indexOf('\n')
        val header = JSONObject(if (nl < 0) raw else raw.substring(0, nl))
        val id = if (header.has("id")) header.optInt("id", -1) else -1
        val op = header.optString("op")
        val token = header.optString("t")

        if (op == "beginPage") {
            handleBeginPage(reply, id, token)
            return
        }
        if (token != activeToken) {
            replyError(reply, id, "stale page")
            return
        }

        when (op) {
            "log" -> Log.w(TAG, "web: " + header.optString("message"))
            "focusWebView" -> webView?.requestFocus()
            "testReady" -> activity.onTestPageReady()
            "setImeAllowed" -> activity.setImeAllowed(header.optBoolean("enabled"))
            "setTheme" -> activity.applyTheme(header.optString("theme"))
            "backResult" -> completeBack(header.optBoolean("handled"))
            "setClipboard" -> writeClipboard(header.optString("text"))
            "getClipboard" -> replyOk(reply, id, "text" to readClipboard())
            "setCurrentNotebook" -> handleSetCurrent(header.optString("name"), token)
            "autosave" -> handleAutosave(reply, id, header.optString("name"), raw, nl, token)
            "flushAutosave" -> onFileIo { handleFlush(reply, id) }
            "listNotebooks" -> onFileIo { replyOk(reply, id, encodeList(files.list())) }
            "nextNotebookName" -> handleNextName(reply, id, header.optString("base"))
            "canonicalNotebookName" -> replyOk(reply, id, "name" to NotebookNames.canonical(header.optString("title")))
            "renameNotebook" -> handleRename(reply, id, header, raw, nl, token)
            "deleteNotebook" -> handleDelete(reply, id, header.optString("name"), token)
            "openFile" -> saf.launchOpen()
            "exportFile" -> saf.launchExport(header.optString("name"), header.optString("fallback").ifEmpty { null })
            "engine" -> handleEngine(reply, id, header, token)
            "plot" -> NativeEngine.plotRequest(tail(raw, nl), token) { replyRaw(reply, id, it) }
            "query" -> NativeEngine.query(tail(raw, nl), token) { replyRaw(reply, id, it) }
            else -> replyError(reply, id, "unknown op: $op")
        }
    }

    private fun handleBeginPage(
        reply: JavaScriptReplyProxy,
        id: Int,
        token: String,
    ) {
        completeBack(false)
        activeToken = token
        activeReply = reply
        NativeEngine.beginPage(token)
        val (queuedImport, queuedExport) = saf.consumePending()
        activity.pushInsetsToWeb()
        onFileIo {
            files.beginPage(token)
            val last = files.lastNotebook()?.let { json("name" to it.name, "pending" to it.pending) }
            replyOk(reply, id, "last" to last, "pendingImport" to queuedImport, "pendingExport" to queuedExport)
        }
    }

    private fun handleSetCurrent(
        name: String,
        token: String,
    ) = onFileIo { files.setCurrent(name, token) }

    private fun handleAutosave(
        reply: JavaScriptReplyProxy,
        id: Int,
        name: String,
        raw: String,
        nl: Int,
        token: String,
    ) = onFileIo {
        val bytes = (if (nl < 0) "" else raw.substring(nl + 1)).toByteArray(Charsets.UTF_8)
        replyOk(reply, id, "ok" to files.autosave(name, bytes, token))
    }

    private fun handleFlush(
        reply: JavaScriptReplyProxy,
        id: Int,
    ) {
        files.flush()
        replyOk(reply, id, "ok" to true)
    }

    private fun handleNextName(
        reply: JavaScriptReplyProxy,
        id: Int,
        base: String,
    ) = onFileIo { replyOk(reply, id, "name" to files.nextName(base)) }

    private fun handleRename(
        reply: JavaScriptReplyProxy,
        id: Int,
        header: JSONObject,
        raw: String,
        nl: Int,
        token: String,
    ) {
        val oldName = header.optString("oldName")
        val newName = header.optString("newName")
        onFileIo {
            val bytes = if (nl < 0) null else raw.substring(nl + 1).ifEmpty { null }?.toByteArray(Charsets.UTF_8)
            val res = files.rename(oldName, newName, bytes, token)
            replyOk(
                reply,
                id,
                "ok" to res.ok,
                "oldName" to res.oldName,
                "newName" to res.newName,
                "message" to res.message,
                "written" to res.written,
            )
        }
    }

    private fun handleDelete(
        reply: JavaScriptReplyProxy,
        id: Int,
        name: String,
        token: String,
    ) = onFileIo {
        val error = files.delete(name, token)
        replyOk(reply, id, "ok" to (error == null), "name" to NotebookNames.canonical(name), "message" to (error ?: ""))
    }

    private fun handleEngine(
        reply: JavaScriptReplyProxy,
        id: Int,
        header: JSONObject,
        token: String,
    ) = NativeEngine.request(
        header.optString("kind"),
        header.optString("input"),
        header.optString("body"),
        header.optString("bindings"),
        token,
    ) { replyRaw(reply, id, it) }

    private fun encodeList(entries: List<NotebookSummary>): JSONArray =
        JSONArray().apply {
            for (entry in entries) {
                put(json("name" to entry.name, "modified" to entry.modified, "size" to entry.size))
            }
        }

    private fun writeClipboard(text: String) =
        ignoreFailure {
            val clipboard = activity.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
            clipboard.setPrimaryClip(ClipData.newPlainText("Woxi", text))
        }

    private fun readClipboard(): String =
        try {
            val clipboard = activity.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
            val clip = clipboard.primaryClip
            if (clip != null && clip.itemCount > 0) clip.getItemAt(0).coerceToText(activity).toString() else ""
        } catch (_: Exception) {
            ""
        }

    private fun completeBack(handled: Boolean) {
        pendingBackTimeout?.let { webView?.removeCallbacks(it) }
        pendingBackTimeout = null
        val callback = pendingBack ?: return
        pendingBack = null
        callback(handled)
    }

    private fun onFileIo(block: () -> Unit) {
        try {
            fileIo.execute {
                try {
                    block()
                } catch (error: Exception) {
                    Log.w(TAG, "file task failed", error)
                }
            }
        } catch (_: RejectedExecutionException) {
            // Bridge is shutting down.
        }
    }

    private fun tail(
        raw: String,
        nl: Int,
    ): String = if (nl < 0) "{}" else raw.substring(nl + 1)

    private fun replyOk(
        reply: JavaScriptReplyProxy,
        id: Int,
        vararg pairs: Pair<String, Any?>,
    ) = replyOk(reply, id, json(*pairs))

    private fun replyOk(
        reply: JavaScriptReplyProxy,
        id: Int,
        result: Any?,
    ) {
        if (id >= 0) post(reply, json("id" to id, "ok" to true, "result" to result).toString())
    }

    private fun replyRaw(
        reply: JavaScriptReplyProxy,
        id: Int,
        raw: String,
    ) {
        if (id >= 0) post(reply, "{\"id\":$id,\"ok\":true,\"raw\":true}\n$raw")
    }

    private fun replyError(
        reply: JavaScriptReplyProxy,
        id: Int,
        message: String,
    ) {
        if (id >= 0) post(reply, json("id" to id, "ok" to false, "error" to message).toString())
    }

    private fun sendEvent(
        event: String,
        vararg pairs: Pair<String, Any?>,
    ) {
        sendEventObject(event, json(*pairs))
    }

    private fun sendEventObject(
        event: String,
        payload: JSONObject,
    ): Boolean {
        val reply = activeReply ?: return false
        post(reply, JSONObject(payload.toString()).put("event", event).toString())
        return true
    }

    private fun post(
        reply: JavaScriptReplyProxy,
        message: String,
    ) {
        activity.runOnUiThread { ignoreFailure { reply.postMessage(message) } }
    }
}
