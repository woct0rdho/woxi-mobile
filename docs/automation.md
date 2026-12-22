# Automation and Debugging

Two ways to drive the app without a finger, the emulator setup used for gesture work, and hot-push web iteration.

## Automation hooks

`MainActivity.handleTestIntent()` reads `woxi_action` / `woxi_arg` intent extras and sends a `"testAction"` event over `window.WoxiBridge` (`NativeBridge.sendTestAction`). When the page is loaded with `?automation=1`, `app.js` subscribes via `onNativeEvent("testAction", ...)` and dispatches to a module-private `runTestAction` imported from `app/src/main/assets/www/js/test-hooks.js` (no global is exposed on `window`):

```pwsh
adb shell am start -n com.woctordho.woximobile/.MainActivity --es woxi_action dump
adb shell am start -n com.woctordho.woximobile/.MainActivity --es woxi_action keys --es woxi_arg Plot
```

The intent hook and JS test hooks are development features enabled only when Gradle builds with `-PwoxiAutomation=true` (`tools/test-device.ps1` and `tools/deploy.ps1` pass it. `Reset-WoxiSession` and `tools/test-3d.ps1` expect a prebuilt `app-debug.apk`). Any build (debug or release) without that property ignores `woxi_action`, omits `?automation=1`, and never fetches `test-hooks.js`.

Actions are queued in order while the page loads and begin running once `hideSplash()` emits `nativeSend("testReady")` (after notebook restore, before `document.fonts.ready` / `fitGraphics` / `focusEntry`. `WoxiClient` loads the native engine lazily on the first request). Each awaited action ends with a `test: done <action>` log line (with any exception logged before the marker). Fire-and-forget or rAF-streamed actions (`plotsweep`, `plotpinch`, `plot3dspin`, `plot3dorbit`, `plot3dpinchmove`, `format`, `formatall`, `multitouch`, `expire`, `slider`) log `test: done` immediately before their background work finishes, so wait for their own completion log line or delay when recording.

Hardware-style keyboard input works the same way: `adb shell input text 'Sin'` injects key events directly like a physical keyboard (the IME is disabled on notebook entries), `adb shell input keyevent KEYCODE_TAB` presses one key, and `adb shell input keycombination 113 54` presses Ctrl+Z. A mixed test types there, taps an in-app key with `keys`, and checks the entry and caret with `dump` and `focus`.

`tools/woxi-session.ps1` wraps this (`Start-WoxiSession`, `Invoke-WoxiAction`, `Invoke-WoxiActionWait`, `Wait-WoxiLog`, `Get-WoxiLog`, `Get-WoxiLogCursor`, `Get-WoxiLogRaw`, `Get-AllLogLines`, `Test-WoxiAlive`, `Test-WoxiRendererBlocked`, `Reset-WoxiSession`) and retries a session until the page answers. It dot-sources `tools/adbfunc.ps1`, which locates `adb` via `WOXI_ADB` (full path), then `PATH`, then `ANDROID_HOME`/`ANDROID_SDK_ROOT`/Android Studio's default SDK, and honors `WOXI_ADB_SERIAL` (otherwise using the single attached device).

Run a multi-step check in PowerShell with `woxi-session.ps1`:

```pwsh
. .\tools\woxi-session.ps1
Start-WoxiSession
Invoke-WoxiActionWait 'insert' 'Plot[Sin[x], {x, -8, 8}]'
Invoke-WoxiActionWait 'evalall'
Invoke-WoxiActionWait 'plotperf'
Get-WoxiLog 'plotperf'
```

`tools/test-device.ps1` builds on it to feed whole expressions through the hook (defaults to `:app:assembleRelease`. Pass `-Debug` for a debug APK):

```pwsh
.\tools\test-device.ps1 -Cases 'Integrate[x^2, x]', 'Plot[Sin[x], {x, -10, 10}]'
```

The emulator's WebView renderer can get stuck in ActivityManager's "process is bad" state (usually after killing or reinstalling the app while the renderer service starts). When that happens `Start-WoxiSession` fails fast instead of sleeping through retries. `Reset-WoxiSession` uninstalls and installs the automation debug APK (a fresh uid) and gets a live session back in a few seconds. Reinstalling over the same uid or restarting the page does not clear that state.

## Entries and text

- `insert <text>` puts the text in the active entry, focuses it, leaves the caret at the end and evaluates it.
- `add <text>` appends a new entry with that source and evaluates it, logging the setup and evaluation timings.
- `type <text>` sets the active entry's text without evaluating it, focusing the field so the typing help sees the live selection. It does not fire input events, so it does not schedule an autosave. Follow it with `adb shell input text ...` to type through the real input path.
- `caret <at>` puts the caret at a character offset. `caret <start>,<end>` selects a range, the way the selection handles would.
- `focus` logs whether the window has the focus that draws the caret (`window=`), which element the DOM focuses (`active=`), whether it is the active entry's textarea, and that textarea's selection.
- `keys <label>` presses a key by its label (or `head` / `shiftLabel` for pad keys), exactly as a tap would: the current page wins, otherwise the first page or bar page with that match. It logs the page, the input, the caret, shift and the entry count.
- `format` formats the active entry. `formatall` formats every entry.
- `wrap <name>` wraps the input in a function (default `Simplify`). `skeleton <name>` inserts the argument skeleton for one (default `Plot`).
- `undo` and `redo` step the active entry's text history and log whether either is still possible.
- `godef` jumps to the definition under the caret.
- `evalall` evaluates every entry in order. The log reports whether there was any input and when the run finished.
- `dom` logs summary counts (`entries`, `withOutput`, `errors`, `svgs`, `maths`, `graphics`, `manipulates`, `title`, `toast`, `inset`).
- `dump` reports one line per entry: its source, how many SVGs it has, the plot trim (`fit=yes WxH` when the ink trim ran, `fit=scene WxH` when the picture is pinned to its layout box, `fit=raw WxH` when it kept its own box, `fit=-` when there is no `.woxi-out-graphic > svg`), `plot=<handle>` with the range it shows and whether it can re-sample/densify, a text preview of the output, how long the engine round trip and rendering took (`engine=..ms render=..ms json=..B`), and optional `| perf=...` when plot perf counters exist.

## Keyboard, sheets, and layout

- `kb` logs the keyboard's state: page, shift, visible height.
- `shift` toggles shift. `shift double` simulates two quick taps, which the adb harness is too slow to produce.
- `swipe <left|right|up|down>` swipes the keyboard pages and logs whether the page changed and the keyboard height.
- `barswipe <left|right>` swipes the action bar above the keyboard (default `left`).
- `multitouch [lost]` reproduces the multi-touch pad case: one finger drags, a second touches the pad, the first finishes the drag. `lost` drops the first pointer's capture (`lostpointercapture`), which used to wedge the pad. Uses synthetic pointer events, because adb cannot inject two fingers at once.
- `theme <system|light|dark>` sets the theme and logs the resolved one.
- `reload` reloads the page, which is how a WebView in a bad state is cleared without reinstalling.
- `sheet` opens the menu. `options` opens the options sheet.
- `slider [fraction]` nudges the first `Manipulate` slider to that fraction of its range (default 0.75), which checks live re-rendering.
- `scrollto <n>` scrolls entry `n` to the top.
- `metrics` logs the input box geometry (wrapped lines must not be clipped), the keyboard geometry (`total`/`pad`/`bar`. A swipe must not resize it), and the title's text start with its `dirty` flag (it must not move when the unsaved dot appears or clears).

## Notebooks

- `save <name>` writes the notebook through the system file picker.
- `loadjson <json>` loads a notebook from JSON text, as if it had been opened.
- `newnotebook` and `newtwice` exercise the name reservation and per-file pending writes. `clearnotebook` discards the current notebook's entries in place (the menu's Clear notebook action).
- `opennotebook <name>` opens an app-private notebook asynchronously (the log line arrives when the read/render finishes and includes `ok`/`superseded`/`failed` and how many ms it took). `deletenotebook [name]` deletes the current or named one. `renamenotebook <old>|<new>` renames one.
- `notebooklist` logs the native file list. `currentnotebook` logs the current filename. `canonicalname <title>` logs what the native side turns that title into as a file name. `dirty` logs whether the current revision has reached an autosave callback.
- `persist` schedules an autosave via `persist()`. `flush` awaits `flushAutosave()`.
- `savebench` measures a standalone `WoxiNotebook.serialize(state)` (`serialize`, `bytes`), calls `persist()`, then runs `flushAutosave()` and logs `save` (synchronous portion of `flushAutosave()`), `write` (until the native write callback resolves), and `total` (`save + write`, excluding the standalone `serialize` pass).
- `serialize` logs a 260-character single-line preview of the serialized notebook JSON.

## Input assistance

- `assist` dumps the context state (`idle`, `signature`, `candidates`, `options`, `iterator`, `value`), the full context decision (`Plot/arg2/2 slots/past`), the candidate prefix and first matches, the caret, the entry text, and the center of every bar key in device pixels, plus a second `metrics:` line with viewport dimensions (`w`, `h`, `dpr`, `clientH`, `vv`, `kb`, `sheet`) and `--woxi-ime-height` in CSS px.
- `assistaccept [name]` accepts a match (the first one by default).
- `assistsheet <matches|call|about|issues>` opens the help sheet on that section (default `matches`). It reports `rows` (insert/template rows), `items` (every row, slot, issue, and about name), and a text preview. `assistclose` closes it.
- `kbkeys` logs the device-pixel center of every visible bar and pad key (labels escaped with `encodeURIComponent`) and every key whose label overflows its button, for real-touch tests and clipping checks.
- `history` logs the entry's undo/redo stack depths.
- `diag` logs the issues the help found: their codes, which have a fix, and the text they were found in.

## Plots

The plot hooks below live in `app/src/main/assets/www/js/plot-hooks.js`, except `expire`, `shotout`, and `rebuild` which live in `app/src/main/assets/www/js/test-hooks.js` (alongside the non-plot actions above). All drive the same controllers a finger does:`
- `plotsweep <dx,dy,frames>` drags at display-frame rate for that many frames and logs how long it took.
- `plotpinch <factor>[,<angle>,<shiftX>,<shiftY>,<frames>]` streams a rAF-paced synthetic two-finger gesture (default horizontal `angle = 0`, `frames = 12`), for a device where `tools/inject-pinch.ps1` (the real touch-panel pinch) is not available. `45` is a uniform pinch, `90` a vertical one, and the shifts move the midpoint during the gesture (for example `plotpinch 2,0,80,40` pans while x zooms).
- `plothold <dx,dy>`, `plotmove <fraction>` and `plotrelease` do the same step by step and leave the finger down, so a screenshot can catch the frame the canvas draws before any answer arrives.
- `plotlatency <ms>` delays every plot answer, which is how a gesture is checked with the engine behind.
- `plotrefine` asks for a re-sample now instead of waiting for the idle timer (or a denser drawing, for a plot whose domain is fixed) and reports whether one was due, using the coverage the samples really have.
- `expire` *(in `test-hooks.js`)* resets the entire engine session (`clear_plot_views`, `woxi::clear_state`, and `clear_usage`, not awaited) without re-evaluating, so the next plot request takes the `ExpiredHandle` path. `plotstate` then reports `status: stale` and the canvas keeps panning its cached samples.
- `plotperf` logs `handle`, `layer` (`on`/`off`), `series`, `gesture` (`yes`/`no`), `frames`, round trip and canvas paint p50/p95 percentiles (`rt`, `paint`), p50 payload `bytes`, `views`/`refines` (with the last re-sample's margin and reason, `pad=<views>/<coverage|resolution>`), coverage `checks` and their answers, the pinned `box` and `scale`, `draws`, `dropped` repaints, `sends`, failures (`failed=<n>:<ename>: <message>/<kind>` with `kind` in `view`/`refine`/`densify`, plus `@x=[...],y=[...]` when a range exists), and `geom` (repaints whose scale differed from the previous one. Must stay `0` during a gesture). `plotperf reset` clears the counters.
- `plotstate` logs what the first plot's controller believes (append `last` to inspect the newest plot instead): `status` (`live`, or `stale`. A disposed controller is gone and the action reports `none`), `density`, `layer`, `prepared`, `series`, `gesture`, `wanted`, `scene`, `shown`, `coverage`, `box` and `scale`, the data `mapping`, the scene's `frame` and `rails`, and a `ticks` summary grouped as `axis:kind` (unlabeled) / `axis:kind:label` (labeled), where `kind` is `a` for an axis tick or `f` for a frame tick.
- `plotscene` logs the scene the canvas is drawing, with coordinates rounded to 0.01 (pass `first` or `last`, plus `full` to include unlabeled minor ticks. By default unlabeled minors are omitted and summarized as `minorTicks`): `box`, `frame`, `rails`, `fs`, `bg`, `dark`, `at`, `lines`, `ticks`, and `texts` (including `ml`). Payloads longer than 3,200 characters are chunked as `plotscene <i>/<total>: ...`. It reads the layer, so it also shows a gesture frame before its markup arrives.
- `plot3dstate [last|first]` logs the 3D controller's camera (including fixed projection distance and perspective flag), scene box, view, sampled coverage, gesture bounds, card, face and line counts, frame count, and last spin timing/`fps`.
- `plot3dperf [reset]` logs the 3D face/line counts, frames, CPU paint median, and the last `plot3dspin` wall time/`fps`. `reset` clears frames, paint samples, and spin counters.
- `plot3dspin <frames>,<radians>` orbits the newest 3D plot for `<frames>` display frames (default `60`) by `<radians>` per frame in azimuth (default `0.01`), logging `plot3dspin: done <frames>` when finished (read elapsed time/`fps` via `plot3dperf` or `plot3dstate`).
- `plot3dpinch <factor>` uniformly zooms the newest 3D plot's data view, like a two-finger pinch.
- `plot3dorbit <dx,dy,frames>` streams a one-finger drag of `dx,dy` CSS px over `frames` display frames through the real pointer path on the newest `.woxi-plot3d` in the DOM. `plot3dpinchmove <factor>,<shiftX>,<shiftY>[,frames[,angleDeg]]` does the same for a two-finger pinch-pan (at screen angle `angleDeg`, default `0`) on the newest `.woxi-plot3d`. Record them with `record-gesture.ps1` and measure every frame with `tools/check-3d-frames.py <video> --shotout x,y,w,h --dpr <dpr>` (or `--card x0,y0,x1,y1` in video pixels): it auto-trims to the card interior, reporting whether the card stayed fixed, the per-frame change inside the card, stalls, jumps, single-frame flips of gray box/label ink, and repeated recorder frames.
- `shotout <n>` *(in `test-hooks.js`)* scrolls entry `n`'s plot card to the top of the viewport above the in-app keyboard and logs the card's rectangle (`x, y, w, h` in viewport CSS px) and the keyboard's top edge. `tools/test-3d.ps1` wraps it with screenshots, arbitrary actions, and a `-Reinstall` flag (in-place `adb install -r` + `am force-stop` + `newnotebook`. Not a fresh-uid uninstall).
- `rebuild` *(in `test-hooks.js`)* runs `renderNotebook()` without re-evaluating: uncached entries (math, text, static graphics, un-dragged `Manipulate`) remount from `entry.items` via `WoxiRender.mountItems`, while entries with cached HTML (interactive `.woxi-plot`, unreadable-answer banners, dragged `Manipulate`) restore from `entry.output` and keep live plot controllers via `seedsOf`.

Gestures are measured frame by frame rather than eyeballed:

```pwsh
.\tools\record-gesture.ps1 -Steps 'wait|1500;swipe|540,860,760,860,600;wait|1500;action|plotperf' -Out $Env:TEMP\swipe.mp4
python tools\check-pan-frames.py $Env:TEMP\swipe.mp4 --card 90,560,1070,1200 --montage $Env:TEMP\frames.png
```

`record-gesture.ps1` injects a real touch swipe (`adb shell input swipe`) or a real two-finger pinch (`tools/inject-pinch.ps1`, which writes the panel's multi-touch protocol and needs root), optionally interleaved with `action|...` and `wait|...` steps. It does not reload the page unless `-Reload` is passed, defaults `-Limit` to `6`, stops `screenrecord` via `pkill -INT screenrecord` 300 ms after the last step, and fails recordings with fewer than 2 frames when `ffprobe` is on `PATH`.

`record-pan.ps1` records synthetic harness actions passed as `;`-separated `action|argument` pairs (e.g. `plotsweep` or `plotpinch`, no `wait`/`swipe`/`pinch`). It calls `Start-WoxiSession` first (reloading the page, so include `evalall|` when recording a saved notebook), defaults `-Limit` to `9`, stops `screenrecord` early via `pkill -INT`, and has no `ffprobe` frame-count check.

`check-pan-frames.py` extracts every frame (with `-nostdin`) and measures (using a `numpy` fast path when installed) the curve's box and step along `--axis x|y` (cross-correlated, `--limit` px so a periodic curve cannot match its own next period), the picture's background box inside `--card` (`--tolerance N`. Skipped automatically when dark-mode card/page contrast is `<= 8` unless `--tolerance` is set), and how far the curve stops short of the reference box. It lists still frames, jumping frames, and card changes, and `--montage` writes the worst frames side by side. `--from`/`--to` select frames, and `--background r,g,b` fixes the picture's fill.

For a single before/after comparison, `tools/check-ink-box.py shot1.png shot2.png ...` prints the box and pixel count of the series color in each screenshot.

## Debugging in emulator

An emulator is the better environment for gesture work: a standard ROM, and it can be rebooted in seconds when the WebView gets itself into a bad state.

```pwsh
# System image and AVD (avdmanager's prompt hangs when not on a TTY, so the AVD is written by hand)
sdkmanager "system-images;android-36;google_apis;x86_64"
# Installed to %UserProfile%\.android\avd\woxi36.ini and woxi36.avd\config.ini, then:
emulator -avd woxi36 -no-snapshot -no-boot-anim -gpu auto

rustup target add x86_64-linux-android
.\tools\build-engine.ps1 -Abi x86_64 -Profile fast

# Drive the emulator instead of the phone
$Env:WOXI_ADB_SERIAL = 'emulator-5554'       # every tools/*.ps1 honors this
adb -s emulator-5554 root                    # google_apis (not playstore) images allow this
.\tools\inject-pinch.ps1 -Cx 588 -Cy 861 -Gap0 130 -Gap1 30   # real two-finger pinch
```

`tools/inject-pinch.ps1` writes the touch panel's multi-touch protocol directly, with both fingers in two slots of the same touchscreen device. That detail matters: Android only merges fingers that arrive on one device, so writing each finger to a different emulator `virtio_input_multi_touch_N` device produces two independent single-finger streams and the web layer never sees a pinch at all.

## Fast web iteration (no apk rebuild)

For CSS/JS/HTML-only changes in the automation debug build, push the changed assets into the running app and reload the page instead of rebuilding and reinstalling:

```pwsh
python tools\push-web.py                              # push all of assets/www and reload
python tools\push-web.py app/src/main/assets/www/js/assist-bar.js
python tools\push-web.py css/app.css --no-reload
python tools\push-web.py --clear --no-reload          # drop hot overrides (use APK assets again)
```

The app serves files from `files/hot/www/` in place of the APK assets when they exist (`BuildConfig.AUTOMATION` only, so release builds never do). All assets also carry `Cache-Control: no-store`, so a reload after an APK update cannot keep an old CSS/JS module alive. Kotlin or Rust/engine changes still need the normal rebuild, install, and `Start-WoxiSession`/`Reset-WoxiSession`.
