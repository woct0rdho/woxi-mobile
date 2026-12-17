// Runs a best-effort platform call and drops its exception: a failure here means the
// window, WebView or IME service is already in a lower-level bad state (the activity is
// going away, the renderer is dead, the IME is not running), so there is no app-level
// recovery and the user-visible symptom is what tells them to restart the app or device.
//
// The places where a failure IS ours to handle do not use this helper:
// - `NativeEngine`: failures are left to the worker's error log / the request's error
//   reply so a broken native library surfaces instead of disappearing.
//
// Returns `Unit`, so Kotlin's unused-return-value checker does not report the ignored
// `Result` of a `runCatching` used as a statement. It catches `Exception` rather than
// `Throwable`: an `Error` (out of memory, stack overflow) is not a platform call failing
// harmlessly and must not be hidden.

package com.woctordho.woximobile

internal inline fun ignoreFailure(block: () -> Unit) {
    try {
        block()
    } catch (_: Exception) {
        // Deliberately ignored: see the function comment.
    }
}
