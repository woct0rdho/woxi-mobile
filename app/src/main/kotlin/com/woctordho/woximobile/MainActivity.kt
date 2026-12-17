// Single-activity WebView shell.
//
// The whole experience (engine + notebook UI + keyboard + plots) lives in
// `assets/www`. Assets are served over a local HTTPS origin via [WebViewAssetLoader] so that
// web workers, `fetch`, WebGL and storage behave exactly like a normal secure web origin
// (a `file://` origin would break worker creation and storage APIs).

package com.woctordho.woximobile

import android.annotation.SuppressLint
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.util.Log
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import android.webkit.ConsoleMessage
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.FrameLayout
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.webkit.WebViewAssetLoader
import java.io.File
import java.io.FileInputStream

class MainActivity : ComponentActivity() {
    companion object {
        private const val TAG = "Woxi"
        const val ORIGIN = "https://woxi.local"
        const val APP_URL = "$ORIGIN/assets/www/index.html"
        const val NOTEBOOK_MIME = "application/x-ipynb+json"
        private const val LOAD_RETRY_MS = 5000L
        private const val MAX_LOAD_ATTEMPTS = 4
        private val ASSET_HEADERS =
            mapOf(
                "Cache-Control" to "no-store, no-cache, must-revalidate",
                "Content-Security-Policy" to
                    "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; " +
                    "img-src 'self' data: blob:; media-src 'self' data: blob:; " +
                    "font-src 'self' data:; connect-src 'self'; object-src 'none'; " +
                    "base-uri 'none'; frame-ancestors 'none'",
            )
    }

    private lateinit var webView: WebView
    private lateinit var container: FrameLayout
    private val bridge = NativeBridge(this)

    private var pageLoaded = false
    private var loadAttempts = 0
    private val loadRetry = Runnable { if (!pageLoaded) loadWithRetries() }

    // Test actions wait in this queue until the page says it is ready (see handleTestIntent).
    private val pendingTestActions = ArrayDeque<Pair<String, String>>()
    private var testReady = false

    // The notebook editor brings its own keyboard. Keep the Android soft keyboard out of
    // the main UI: a custom WebView refuses input connections while this is false, which
    // also stops a hardware/IME key injection from opening Gboard over the in-app pad.
    // Sheet text fields (rename) call `setImeAllowed(true)` through the bridge.
    @Volatile
    private var imeAllowed = false

    internal fun setImeAllowed(enabled: Boolean) {
        if (imeAllowed == enabled) return
        imeAllowed = enabled
        runOnUiThread {
            if (!::webView.isInitialized) return@runOnUiThread
            val imm = getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager
            ignoreFailure { imm.restartInput(webView) }
            if (enabled) {
                // 0 is the modern replacement for the deprecated SHOW_IMPLICIT flag.
                ignoreFailure { imm.showSoftInput(webView, 0) }
            } else {
                ignoreFailure { imm.hideSoftInputFromWindow(webView.windowToken, 0) }
            }
        }
    }

    // Current system-bar and IME insets in pixels. The web layer reads these via the bridge.
    var insetTopPx = 0
        private set
    var insetBottomPx = 0
        private set
    var insetImePx = 0
        private set

    private val createNotebookLauncher =
        registerForActivityResult(ActivityResultContracts.CreateDocument(NOTEBOOK_MIME)) { uri ->
            bridge.onSaveResult(uri)
        }

    private val openNotebookLauncher =
        registerForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
            bridge.onOpenResult(uri)
        }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        bridge.restoreState(savedInstanceState)
        createWebView()
        if (!bridge.attach(webView)) {
            showStartupProblem()
            return
        }
        // The web layer loads the last app-private notebook. Outputs are restored from the
        // file. The interpreter session is rebuilt lazily on first evaluation.
        loadApp()
        setupBackHandling()
        handleTestIntent(intent)
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        bridge.saveState(outState)
    }

    override fun onResume() {
        super.onResume()
        if (::webView.isInitialized) webView.onResume()
    }

    override fun onPause() {
        // Ask the page to hand its pending snapshot to the native writer while the
        // activity is still in the foreground. Keep the WebView unpaused until onStop so
        // the renderer can process the flush message promptly.
        bridge.requestFlush()
        super.onPause()
    }

    override fun onStop() {
        bridge.requestFlush()
        if (::webView.isInitialized) webView.onPause()
        bridge.flushAndWait()
        super.onStop()
    }

    override fun onDestroy() {
        bridge.shutdown()
        if (::webView.isInitialized) {
            ignoreFailure {
                webView.removeCallbacks(loadRetry)
                (webView.parent as? ViewGroup)?.removeView(webView)
                webView.destroy()
            }
        }
        super.onDestroy()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handleTestIntent(intent)
    }

    // Automation hook used during development: `adb shell am start -n
    // com.woctordho.woximobile/.MainActivity --es woxi_action save` runs the matching
    // action in the web layer. Harmless in normal use (no extra -> no-op).
    //
    // An action waits for the page to be usable instead of for a fixed delay: the web layer
    // reports when boot has finished (after the engine starts), and actions that arrive while
    // the page is loading - on launch, or after a `reload` - are queued in order for that
    // moment. When the page is already up, an action runs at once.
    private fun handleTestIntent(intent: Intent?) {
        if (!BuildConfig.AUTOMATION) return
        val action = intent?.getStringExtra("woxi_action") ?: return
        val argument = intent.getStringExtra("woxi_arg") ?: ""
        Log.w(TAG, "test action: $action $argument")
        if (!testReady) {
            pendingTestActions.addLast(action to argument)
            return
        }
        runTestAction(action, argument)
    }

    private fun runTestAction(
        action: String,
        argument: String,
    ) {
        bridge.sendTestAction(action, argument)
    }

    // Called by the web layer once boot has finished (NativeBridge.testReady).
    internal fun onTestPageReady() {
        runOnUiThread {
            testReady = true
            while (pendingTestActions.isNotEmpty()) {
                val (action, argument) = pendingTestActions.removeFirst()
                runTestAction(action, argument)
            }
        }
    }

    @SuppressLint("SetJavaScriptEnabled")
    private fun createWebView() {
        // A WebView ignores View padding when it renders its content, so the
        // system-bar insets are applied to a plain container view instead.
        val root = FrameLayout(this)
        val wv =
            object : WebView(this@MainActivity) {
                override fun onCreateInputConnection(outAttrs: EditorInfo): InputConnection? {
                    if (!imeAllowed) return null
                    return super.onCreateInputConnection(outAttrs)
                }
            }
        root.addView(
            wv,
            FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            ),
        )
        wv.setBackgroundColor(0xFF14161A.toInt())
        WebView.setWebContentsDebuggingEnabled(BuildConfig.DEBUG)

        with(wv.settings) {
            javaScriptEnabled = true
            domStorageEnabled = true
            allowFileAccess = false
            allowContentAccess = false
            // All gestures (pan/zoom/rotate on plots) are handled by the web layer.
            setSupportZoom(false)
            mediaPlaybackRequiresUserGesture = false
            textZoom = 100
            // The action bar shrinks long chip labels below the platform's default 8 px
            // minimum. Without this the label stops shrinking there and clips.
            minimumFontSize = 1
            minimumLogicalFontSize = 1
            cacheMode = WebSettings.LOAD_DEFAULT
            mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
        }

        val assetLoader =
            WebViewAssetLoader
                .Builder()
                .setDomain("woxi.local")
                .addPathHandler("/assets/", WebViewAssetLoader.AssetsPathHandler(this))
                .build()

        wv.webViewClient =
            object : WebViewClient() {
                override fun shouldOverrideUrlLoading(
                    view: WebView,
                    request: WebResourceRequest,
                ): Boolean {
                    val url = request.url
                    if (url.host == "woxi.local" && url.scheme.equals("https", ignoreCase = true)) {
                        return false
                    }
                    if (url.scheme.equals("https", ignoreCase = true) ||
                        url.scheme.equals("http", ignoreCase = true)
                    ) {
                        ignoreFailure { startActivity(Intent(Intent.ACTION_VIEW, url)) }
                    }
                    return true
                }

                override fun shouldInterceptRequest(
                    view: WebView,
                    request: WebResourceRequest,
                ): WebResourceResponse? {
                    val url = request.url
                    val path = url.path ?: ""
                    val encodedPath = url.encodedPath ?: ""
                    if (url.host == "woxi.local" && request.method.equals("GET", ignoreCase = true)) {
                        if (encodedPath.startsWith("/notebooks/")) {
                            return bridge.openNotebookResponse(Uri.decode(encodedPath.removePrefix("/notebooks/")))
                        }
                        if (encodedPath.startsWith("/imports/")) {
                            return bridge.openImportResponse(encodedPath.removePrefix("/imports/"))
                        }
                    }
                    // Automation builds can serve hot-reloaded web assets pushed to
                    // files/hot/www by `tools/push-web.py`: JS/CSS layout edits need no
                    // APK rebuild, reinstall or app restart, so the WebView renderer is
                    // never cycled just to see a style change.
                    if (BuildConfig.AUTOMATION && url.host == "woxi.local") {
                        val prefix = "/assets/www/"
                        if (path.startsWith(prefix)) {
                            val relative = path.removePrefix(prefix)
                            if (!relative.contains("..")) {
                                val hot = File(filesDir, "hot/www/$relative")
                                if (hot.isFile) {
                                    Log.w(TAG, "hot web: $relative")
                                    val mime =
                                        when {
                                            relative.endsWith(".js") -> "text/javascript"
                                            relative.endsWith(".css") -> "text/css"
                                            relative.endsWith(".html") -> "text/html"
                                            relative.endsWith(".ttf") -> "font/ttf"
                                            relative.endsWith(".otf") -> "font/otf"
                                            relative.endsWith(".woff2") -> "font/woff2"
                                            relative.endsWith(".png") -> "image/png"
                                            else -> "application/octet-stream"
                                        }
                                    val response =
                                        WebResourceResponse(mime, "utf-8", FileInputStream(hot))
                                    response.responseHeaders = ASSET_HEADERS
                                    return response
                                }
                            }
                        }
                    }
                    val response = assetLoader.shouldInterceptRequest(url) ?: return null
                    // A reinstall over the existing app can leave WebView reusing an old
                    // CSS/JS module by URL. No-store keeps the APK's own assets fresh too.
                    response.responseHeaders = (response.responseHeaders ?: emptyMap()) + ASSET_HEADERS
                    return response
                }

                override fun onPageStarted(
                    view: WebView,
                    url: String,
                    favicon: android.graphics.Bitmap?,
                ) {
                    Log.w(TAG, "page started: " + url)
                    // A reload starts a page that is not ready yet: test actions wait
                    // for the next ready report.
                    testReady = false
                    pageLoaded = false
                    bridge.clearReply()
                }

                override fun onPageFinished(
                    view: WebView,
                    url: String,
                ) {
                    Log.w(TAG, "page finished: " + url)
                    pageLoaded = true
                    view.removeCallbacks(loadRetry)
                    // The page can now receive the insets it needs for the keyboard padding.
                    pushInsetsToWeb()
                }

                override fun onReceivedError(
                    view: WebView,
                    request: WebResourceRequest,
                    error: android.webkit.WebResourceError,
                ) {
                    Log.w(
                        TAG,
                        "resource error: " + request.url + " main=" + request.isForMainFrame +
                            " " + error.errorCode + " " + error.description,
                    )
                }

                override fun onReceivedHttpError(
                    view: WebView,
                    request: WebResourceRequest,
                    response: WebResourceResponse,
                ) {
                    Log.w(TAG, "http error: " + request.url + " " + response.statusCode)
                }

                override fun onRenderProcessGone(
                    view: WebView,
                    detail: android.webkit.RenderProcessGoneDetail,
                ): Boolean {
                    Log.w(TAG, "WebView renderer gone (crashed=" + detail.didCrash() + ")")
                    // The dead renderer cannot run its pagehide listener, but snapshots that
                    // already reached the bridge can still be committed before replacement.
                    bridge.flushAutosave()
                    recreateWebView()
                    return true
                }
            }

        wv.webChromeClient =
            object : WebChromeClient() {
                override fun onConsoleMessage(message: ConsoleMessage): Boolean {
                    Log.w(TAG, "console: ${message.message()} (${message.sourceId()}:${message.lineNumber()})")
                    return true
                }
            }

        // Edge-to-edge: keep content clear of the status bar and cutouts. The bottom
        // inset is not applied here - the keyboard extends behind the navigation bar
        // and insets its own content via the --woxi-inset-bottom CSS variable, so no blank
        // strip appears between the keyboard and the system buttons.
        ViewCompat.setOnApplyWindowInsetsListener(root) { v, insets ->
            val bars =
                insets.getInsets(
                    WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout(),
                )
            v.setPadding(bars.left, bars.top, bars.right, 0)
            insetTopPx = bars.top
            insetBottomPx = bars.bottom
            insetImePx = insets.getInsets(WindowInsetsCompat.Type.ime()).bottom
            pushInsetsToWeb()
            insets
        }

        container = root
        webView = wv
        setContentView(root)
    }

    private fun loadApp() {
        // A cache-busting query keeps Chromium from reusing a stale cached entry for
        // the notebook page.
        loadAttempts = 0
        pageLoaded = false
        webView.removeCallbacks(loadRetry)
        loadWithRetries()
    }

    // On some ROMs the WebView's renderer process never starts, so no load ever reports
    // back (the platform refuses to spawn it again for this app uid, which only a reboot
    // or a reinstall clears). Reload a few times in case the renderer is merely slow,
    // and otherwise say what is wrong instead of showing an empty window.
    private fun loadWithRetries() {
        if (loadAttempts >= MAX_LOAD_ATTEMPTS) {
            Log.w(TAG, "giving up after $MAX_LOAD_ATTEMPTS load attempts")
            showStartupProblem()
            return
        }
        Log.w(TAG, "load attempt ${loadAttempts + 1}/$MAX_LOAD_ATTEMPTS")
        val automation = if (BuildConfig.AUTOMATION) "&automation=1" else ""
        webView.loadUrl(
            APP_URL + "?t=" + System.currentTimeMillis() + "&r=" + loadAttempts + automation,
        )
        loadAttempts++
        webView.removeCallbacks(loadRetry)
        webView.postDelayed(loadRetry, LOAD_RETRY_MS)
    }

    // Replaces a dead WebView (see [WebViewClient.onRenderProcessGone]).
    private fun recreateWebView() {
        ignoreFailure {
            webView.removeCallbacks(loadRetry)
            (webView.parent as? ViewGroup)?.removeView(webView)
            webView.destroy()
        }
        createWebView()
        if (bridge.attach(webView)) {
            loadApp()
        } else {
            showStartupProblem()
        }
    }

    private fun showStartupProblem() {
        val message =
            android.widget.TextView(this).apply {
                setPadding(48, 120, 48, 48)
                textSize = 16f
                setTextColor(0xFFE6E9EE.toInt())
                setBackgroundColor(0xFF14161A.toInt())
                text = getString(R.string.startup_failed)
            }
        setContentView(message)
    }

    private fun setupBackHandling() {
        onBackPressedDispatcher.addCallback(
            this,
            object : OnBackPressedCallback(true) {
                override fun handleOnBackPressed() {
                    fun fallThrough() {
                        isEnabled = false
                        try {
                            onBackPressedDispatcher.onBackPressed()
                        } finally {
                            isEnabled = true
                        }
                    }
                    if (!pageLoaded || !bridge.canDispatchEvent()) {
                        fallThrough()
                        return
                    }
                    // The web layer closes the panel on top and answers whether it did.
                    // If nothing was open, the press falls through to the system.
                    bridge.requestBack { handled ->
                        if (!handled && !isFinishing && !isDestroyed) fallThrough()
                    }
                }
            },
        )
    }

    // services used by NativeBridge

    // Hands the current insets to the web layer over the message bridge.
    fun pushInsetsToWeb() {
        bridge.sendInsets(insetTopPx, insetBottomPx, insetImePx)
    }

    // Applies the resolved theme ('light' | 'dark') to everything outside the web layer:
    // window background (visible before the page paints), system-bar icon contrast, and
    // the interpreter's typesetting colors.
    fun applyTheme(theme: String) {
        val dark = theme != "light"
        val background = if (dark) 0xFF1E1E1E.toInt() else 0xFFECECEC.toInt()
        ignoreFailure { container.setBackgroundColor(background) }
        ignoreFailure { window.setBackgroundDrawable(android.graphics.drawable.ColorDrawable(background)) }
        val controller = WindowInsetsControllerCompat(window, window.decorView)
        ignoreFailure {
            controller.isAppearanceLightStatusBars = !dark
            controller.isAppearanceLightNavigationBars = !dark
        }
        NativeEngine.setDark(dark)
    }

    fun launchCreateNotebook(name: String) {
        createNotebookLauncher.launch(name)
    }

    fun launchOpenNotebook() {
        openNotebookLauncher.launch(arrayOf("*/*"))
    }
}
