# Auto-Save and Notebook File Model

## File model

Each notebook is a real `.ipynb` file in app-private storage, `filesDir/notebooks/`. The default notebook is `Untitled.ipynb`. `New notebook` reserves the next free name (`Untitled 2.ipynb`, ...), and the `Notebooks...` sheet lists the files in that directory (along with any failed snapshot that has not reached disk yet). An untouched new notebook is not written: a single reserved name stays in memory until its first edit or rename, and switching away from it (or starting a new page) releases the reservation. `Clear notebook` empties the current notebook in place, keeping its file name, and saves through normal autosave.

The file name is the notebook title. `NotebookNames.canonical` is the single rule shared by the rename form, imports and lookups: ASCII control characters (`\u0000-\u001F`, `\u007F`) and illegal file-name characters are removed, a trailing `.ipynb` in any case is normalized, and the stem is truncated by UTF-8 bytes with room for `.ipynb` and `.new` so emoji/CJK titles stay within the 255-byte limit.

The Storage Access Framework is the import/export boundary (implemented in `SafTransfer.kt`):
- `Import notebook...` streams the picked document (capped at 50 MB) into a staging file under `cacheDir/pending-imports/`, then hands its `id` and display name to the page so it can be fetched via `/imports/<id>` and validated before allocating a workspace name. The staging file is deleted on close (and stale staging files are swept on page start).
- `Export notebook...` flushes pending edits, then streams directly from `filesDir/notebooks/<name>` (or a tiny fallback payload for an untouched blank notebook) into the chosen SAF `OutputStream`. Export errors are reported separately from cancellation.
- Pending SAF picker state is saved in `MainActivity.onSaveInstanceState`, and results that finish before a recreated page connects are delivered in the `beginPage` reply.

Android app-private storage needs no permission and is included in Auto Backup (`notebooks` and `woxi-files.xml` SharedPreferences) subject to the 25 MB quota. The theme setting (`woxi.settings`) lives in WebView `localStorage` and is excluded from backup.

In the Notebooks sheet, tapping a row opens the notebook. `⋮` opens Rename and Delete. Both dialogs stay modal (buttons disabled, sheet dismiss locked) while the local file operation runs. Rename never overwrites an existing or reserved name. Deleting asks for confirmation. Deleting the current notebook opens the newest remaining one (unless superseded by another open), or creates a fresh `Untitled` when none is left.

## Bridge, writer, and durability

The WebView and Kotlin communicate over a single origin-pinned `WebViewCompat.addWebMessageListener` channel (`window.WoxiBridge`) scoped to `https://woxi.local`. Messages use a short (<100 B) one-line JSON header parsed inline on the UI thread, optionally followed by `\n` and an unescaped raw string payload (for autosave/rename snapshots and engine/plot/query replies), avoiding double-escaping and `evaluateJavascript` compilation. UI/clipboard calls run inline, engine/plot/query calls forward directly to `NativeEngine`, and file operations (including UTF-8 encoding of snapshot payloads) run on a single `woxi-files` background executor in FIFO order. Each `JavaScriptReplyProxy` is bound to its `Document`, and a `PAGE_TOKEN` sent in `beginPage` lets `NativeBridge`, `NotebookFiles` and `NativeEngine` reject stale queued work after a reload.

Notebook reads stream directly from `NotebookFiles` via `shouldInterceptRequest` (`GET /notebooks/<name>`), returning `X-Woxi-Name` and `X-Woxi-Pending` headers with `Cache-Control: no-store`. `openStoredNotebook` awaits `flushAutosave()` before fetching so ordering does not depend on `postMessage` racing `fetch`. All metadata operations (`listNotebooks`, `nextNotebookName`, `canonicalNotebookName`, `beginPage`) are asynchronous RPCs so the renderer thread never blocks on disk I/O.

`NotebookFiles` is a plain synchronous class guarded by a single `@Synchronized` monitor lock (no nested actor thread):
- `autosave.js` is single-flight for debounced saves (`inFlight`), so overlapping edits while a write is running wait until it returns instead of piling up on the writer. Explicit `flush()` (e.g. `onPause`, `pagehide`, notebook switch, export) sends a newer revision immediately onto `woxi-files` without waiting on a round-trip, while skipping an already-submitted revision so `onPause` + `onStop` never duplicate a write.
- `AtomicNotebookFile` writes `<name>.new`, calls `fd.sync()`, atomically renames over the base file, cleans up `.new` on failure, and reports the underlying exception to logcat. On first access, `NotebookFiles` creates the directory and sweeps any orphaned `*.new` files.
- Failed writes stay in `failedWrites` (keyed by filename) so switching notebooks does not lose another file's last edit, and remain visible in `list()` / `lastNotebook()` / `openContent()` (marked `pending = true`) until replaced or committed by `flush()`.
- `autosave.js` debounces edits at 800 ms with a 5 s per-attempt max defer, and notifies once per failing episode without automatic timer retries.

Lifecycle boundaries:
- `Activity.onPause` asks the page to flush over `WoxiBridge` while the WebView is still active. `pagehide` and `visibilitychange` (`hidden`) flush directly from the renderer.
- `Activity.onStop` sends a best-effort flush, pauses the WebView, and performs a bounded `flushAndWait` (1 s) on `woxi-files` so already-handed-off snapshots hit disk before returning.
- `Activity.onDestroy` drains briefly, shuts down the `woxi-files` and `woxi-saf` executors, and destroys the WebView.
- A renderer crash or sudden process kill before `autosave` is posted to `WoxiBridge` still loses the last debounce window.

The notebook DOM renders synchronously on open, skipping hidden-shell `fitGraphics`/`autoGrowAll` passes until `#woxi-app` is visible and fonts are ready. Serialization is compact JSON with a `WeakMap` per-entry cache keyed on source, items, immutable widget array reference, count, and stable `cellId` (repaired in a `WeakMap` without mutating entries, including notebooks containing `Manipulate` panels).

## Format: read broadly, write narrowly

The writer emits nbformat 4.5 with:
- code cells with a stable 8-hex `id` (repaired without mutating the entry when missing or duplicated)
- `source`, `execution_count` and `execute_result`/`stream` outputs
- top-level `metadata.kernelspec` and `metadata.language_info`
- standard `metadata.widgets` when a cell has a supported `Manipulate` panel
- `application/vnd.woxi.plot` for interactive 2D plot metadata, scene, and samples (beside `image/svg+xml`)
- `application/vnd.woxi.plot3d` for interactive 3D plot scenes

It does not write `metadata.title` or a Woxi-specific metadata object. The reader accepts foreign text/MathML/SVG/stream outputs and standard ipywidgets model graphs, ignores `text/html`, and skips non-code cells (reporting how many were skipped). SVG markup is parsed strictly as XML via `DOMParser` (`image/svg+xml`) and scrubbed against a tag allowlist plus attribute blocklist and URL/style validation (allowing only local `#id` fragments and raster `data:image/*` URIs on `<image>`, failing closed if `DOMParser` is unavailable). MathML (`application/mathml+xml`) is likewise parsed via `DOMParser` (`application/xml`) and scrubbed against an explicit allowlist, falling back to plain text if malformed or unavailable. All asset responses also carry a strict Content-Security-Policy (`script-src 'self'`, `object-src 'none'`).

| Engine item | Persisted as |
|---|---|
| typeset text | `execute_result`: `text/plain`, `application/mathml+xml` |
| graphics / 2D plot | `execute_result`: `image/svg+xml`, empty `text/plain` (plus `application/vnd.woxi.plot` with plot metadata, scene, and samples when interactive) |
| 3D plot | `execute_result`: `application/vnd.woxi.plot3d`, `text/plain: ["-Graphics3D-"]` |
| sound (`Play`, `Sound`, `Audio`) | `execute_result`: `audio/<mime>` base64 text, `text/plain` label (or empty) |
| `MusicScore` / graphics with embedded audio | `execute_result`: `image/svg+xml` plus `audio/<mime>`, empty `text/plain` |
| `Manipulate` | standard widget-view MIME plus `metadata.widgets`, `application/mathml+xml`/`image/svg+xml`/`text/plain` fallback |
| `Print` | stdout `stream` |
| warning | stderr `stream` |
| error | stderr `stream` with `Error: ` prefix |
| evaluated, no output | `outputs: []` with a count |

## Manipulate panels

`Manipulate` panels are stored as standard ipywidgets 2.0 state (`VBoxModel`, `HTMLModel`/`LabelModel`, `FloatSliderModel`, `IntSliderModel`, `DropdownModel`, `CheckboxModel` under `@jupyter-widgets/controls` 2.0.0) plus `application/vnd.jupyter.widget-view+json`. The Woxi body is extracted from the cell source via the shared structural walker (`assist-scan.js`'s `walkStructure`, handling nested brackets, `<|...|>` associations, strings and nested comments).

## Restore and session replay

Boot creates `WoxiClient` before calling `beginPage()` (so even a fresh fallback notebook after a renderer reload resets the singleton `NativeEngine`). If `beginPage()` carries a staged SAF import from a recreated activity, it is imported first. Otherwise the last-opened notebook (or newest saved/failed notebook) is fetched and rendered without evaluating. Corrupt files are left untouched, toasted with `Could not open <title>`, and skipped in favor of a fresh in-memory `Untitled`. Pending snapshots loaded on restore/open are written once under the new page's token.

`session.js` rebuilds the interpreter session lazily on the first evaluation, `Manipulate` interaction, or engine-backed plot request by replaying evaluated entries in execution-count order (with null-count evaluated entries appended in notebook order). An entry is evaluated iff it has an integer `executionCount` or at least one output item. There is no separate flag or mutable counter to drift. `replay_statements` also re-registers 2D plot views and 3D resample handles without serializing payloads, and reports them per entry so restored plot controllers can be rebound to the fresh session.

## Triggers

- Input edits, evaluation results, structure changes, clear entry/notebook, duplicate, undo/redo, `Manipulate` updates: trailing 800 ms debounce, 5 s max defer per attempt.
- `Activity.onPause`, `pagehide`, `visibilitychange` (`hidden`): immediate flush handoff. `Activity.onStop`: flush, pause WebView, bounded drain.
- Before import, export, new or stored-file open: flush first (export awaits completion so the file on disk is current before streaming).
- Rename/delete: modal sheet locks until the RPC resolves. Current-notebook rename carries the serialized snapshot directly and restarts autosave if a failed rename leaves unsaved edits.
- Theme changes: saved in `woxi.settings` (`localStorage`). Changing the resolved theme updates `[data-theme]` so MathML and `currentColor` SVGs adapt immediately, re-themes live interactive 2D plots in place via `rethemePlots`, and forwards `setTheme` to the native window and interpreter for newly evaluated cells (without re-evaluating existing cells or triggering notebook autosave).
