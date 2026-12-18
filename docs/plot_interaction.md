# Plot Interaction

## Scope

This page describes how a plot on the phone is drawn and how gestures change it: the one mechanism behind every interactive plot, what a picture the engine sends has to satisfy, what it costs, and how each claim is tested. Numbers marked 'device' were measured on the emulator (Android 16, API 36, x86_64).

JavaScript is under `app/src/main/assets/www/js/`, Kotlin under `app/src/main/kotlin/com/woctordho/woximobile/`, and the engine is `engine/src/`. The web layer is ES modules, loaded by one `<script type="module">`. The plot modules are type-checked as JavaScript (`js/types.js` holds the JSDoc shapes, `pnpm types`) and covered by `tests/plot-maths.test.js`, `tests/plot-props.test.js`, `tests/plot-metrics.test.js`, `tests/plot-ticks.test.js`, `tests/notebook.test.js` and the engine tests (`plot/tests/` and `plot/scene/tests/`).

## Design

Every interactive plot is the scene plus the samples, drawn by one canvas. There is no second rendering path. The same `paint` runs at rest and while a finger is down:
- The engine renders the picture and extracts a scene from its SVG (`plot/scene/`): the frame rectangle, the data rectangle, the background, the frame style, lines (axes, grid lines, and fixed partial-frame or chart edges), ticks with their values and the labels the renderer printed, static texts (titles and axis labels, with their rotation. A multi-line label arrives as one text per line), and the picture's own `box` (its viewBox). Numbers are in the picture's user units. A tick's value is in the drawing space the samples use (data units, or their logarithm on a log axis).
- The engine also sends the samples (`plot/frame.rs`): per contiguous in-domain run of each series, base64 `u16` pairs (via the `base64` crate) on a shared grid over the drawing range, plus color, width, dashing, opacity, filling (`axis`, `bottom`, `top`, `value`, or single-run `series`), and markers. `NaN`, non-finite, non-positive log-axis points, and automatic-exclusion pole jumps (mirroring Woxi's `is_pole_jump` in `functions/plot.rs:1511` unless `Exclusions` disables automatic exclusions) split a series into separate runs instead of stitching across poles/gaps (`Plot[1/x]`, `Plot[Tan[x]]`, `Plot[Sqrt[x^2-1]]`, `Plot[Floor[x]]`, `LogPlot[Sin[x]]`). Baked `PlotSource::mesh_marks` are emitted as grouped scatter entries.
- The client draws the scene and the samples on one canvas (`js/plot-layer.js`). It caches the SVG's rect (refreshed on mount, `ResizeObserver`, and SVG swap) so normal pan/zoom frames perform zero layout reads or redundant style writes. When a rest-time `plot_view` reply brings fresh archival SVG, only the hidden `<svg>` node is replaced beneath the live canvas (`replaceSvg`) so there is no blank teardown frame.
- Rich static expression labels (`PlotLabel`, `AxesLabel`, `FrameLabel` emitted by Woxi as embedded nested `<svg>` pictures) are paired with their `PlotSource::options` expressions, compiled through `crate::mathml::expr_to_mathml`, and rendered in a cached, `pointer-events: none` `.woxi-plot-labels` MathML overlay scaled via CSS `transform: scale(...)` (keeping `font-size: var(--woxi-fs-md)`). Inline styled `<tspan>` runs (such as `10<tspan baseline-shift="super">4</tspan>`) and XML entities (`&lt;`, `&amp;`, `&#215;`, ...) are preserved in `u` runs and drawn directly on the canvas.
- The scene is also the contract. A picture with an element the scene cannot express - a raster, an `Epilog` primitive, a legend, an unmatched nested `<svg>` (e.g. a stacked-fraction tick label) - is not registered at all: no handle, no canvas, and the SVG stays a still picture. Likewise a call whose options add such shapes (`Prolog`, `Epilog`, unbaked `Mesh`, `MeshStyle`, `MeshFunctions`, `ExclusionsStyle`, `ColorFunction`, `PlotLabels`, `PlotLegends`, `RegionFunction`, `MultiaxisArrangement`, `PlotLayout`, `PlotHighlighting`, `Callout`, `ClippingStyle`, `PlotRangeClipping -> False`, `"Marketing"`/`"Business"` `PlotTheme`, infinite `PlotRange`, or non-linear/non-log `ScalingFunctions` such as `"Reverse"` or `"Reciprocal"`) is refused before its picture is read.

The markup the engine sends with every picture is inserted hidden: it is what the notebook saves, not what the app shows. What is saved never contains a canvas or `.woxi-plot-labels` overlay (`markupOf` strips both and shows the SVG). Theme toggles call `rethemeScene` to swap only Woxi's pinned default light/dark palette in the current frame while leaving explicit user colors untouched. A rebuilt notebook seeds its plots from the samples and scenes still in memory (and the first scene's layout) and draws synchronously when laid out. A reopened notebook restores the saved picture without evaluating it.

## Layout: the frame is the plot area

The first scene fixes the layout: its frame's shape, `refWidth` (its `viewBox` width), and the rails and the bands its labels need. Every later scene is mapped onto that layout (`normalize` in `js/plot-layer.js`): a per-axis scale (`sx`, `sy`) takes the new frame and data rectangle onto the pinned frame, while font sizes, stroke widths, dashes, tick mark lengths, label offsets, and `box[2]` scale by `refWidth / scene.box[2]` instead of `min(sx, sy)`. That prevents ~9% font/stroke jumps when Woxi narrows `frame[2]` inside a fixed 3600-unit `viewBox` for wider tick labels (e.g. `1.0` -> `-100.0`).

Why this is needed: Woxi lays a picture out again at every range, and the margins depend on the tick labels. A framed plot whose y labels grow from "1.0" to "-1.0" comes back with a frame a few percent wider (measured on device: 3352 -> 3415 user units for the same card) and with the frame's left edge moved by 83 units (~1.5 px). A plot with an explicit `PlotRange` whose y axis crosses zero moves the frame from 232 to 5 user units when the axis stops being pinned - a 6 % jump of the frame. Pinning the first layout removes both: the curve moves, the frame does not.

The frame's shape is pinned a second way: the client sends the frame's height over width with every view request (`aspect`), and the engine lays the crop out with `AspectRatio -> aspect`. A square contour stays square, a user's `AspectRatio -> 1/2` stays 1/2, and a crop cannot come back at the renderer's default 1/φ. A two-axis picture is evaluated at the view instead of cropped, so it keeps its own options. Both are normalized by the same rule afterward.

The engine-side half of the same rule: a view's picture must yield a scene, or the view fails and the client keeps the scene it has. A range is never half-applied. That is the right trade for a picture the grammar does not cover, though a transient refusal appears as a held scene until the range changes. The controller latches the refused range and job kind (`refused` in `js/plot-interact.js`) so it does not keep retrying the same failing range, and `plotperf` reports it under `failed=` with the job kind and refused range.

## Rails: room inside the frame for a stuck axis

An unframed plot draws its axes at their values: the origin (`{0, 0}` by default, or the user's `AxesOrigin`). When a pan takes the origin out of the view, Woxi draws that axis on the range's edge or on the plot range's boundary, but the scene's line still carries the origin (`v`), never the edge it was clamped to. That is what keeps a stuck axis still: an origin outside the current view clamps to the same rail on every answer, a scene that arrives one answer late cannot move it, and when the view brings the origin inside the axis moves in from the rail without a jump.

The client keeps every non-band axis label inside the frame (unframed axis labels that Woxi already placed in an outer picture margin move to bands instead, see below): `layoutOf` measures, for each side, the farthest an axis label reaches from its axis (the label's own box, offset included) and the farthest a tick mark reaches on the side it points to, and reserves that much rail inside the frame. `axisPosition` clamps an axis line to the rails, so a stuck axis never comes closer to the frame's border than its labels (or its marks) need, and the labels stay between the axis and the border. The rail is plot area: the curve is drawn under it and the labels are painted last.

A label never changes sides: its side is the one in the scene (`a`, `dx`, `dy`. A y label at `dx < 0` stays left of its axis wherever the axis is). A mark never changes direction either: the mark rail is measured from every axis tick, labeled or not, so a stuck axis stops far enough inside the frame for the marks the renderer drew. Frame ticks are not clamped: their base is on the frame and their labels are outside it.

Label metrics are the renderer's: the line box is Woxi's own (Arial ascent 1854/2048 em, line height 2288/2048 em, from `plot_padding.rs`), the advance table is vendored from the same file, and `tests/plot-metrics.test.js` pins the widths to the numbers Woxi's padding tests assert. The device measures the Atkinson Hyperlegible Next face the saved SVG uses (see `docs/fonts.md`, waiting for `document.fonts.ready` before it evaluates a restored notebook). The vendored table lives in `tests/plot-metrics-fallback.js` and is installed by the headless tests, not shipped in the app.

## Bands: room outside the frame for labels that are always outside

Some labels are outside the picture by construction: the labels of a frame tick (Woxi prints them outside the edge the tick sits on), static texts (`FrameLabel`, `PlotLabel`) the renderer placed beyond the frame, and unframed axis labels that Woxi placed beyond a frame edge inside an explicit outer margin of the initial picture (e.g. `Histogram`, `LogPlot`, `ReImPlot`, `DiscretePlot`, or a plot whose initial range excludes zero). Keeping those edge-placed axis labels in outer bands instead of internal rails leaves the axis at the frame edge so it does not sit on top of solid bars or curves.

Likewise, `AxesLayout::Chart`'s default left vertical axis (always pinned to `x_range.0` by Woxi's `Show`) is emitted as a fixed `'f'` edge line so its ticks stay in the left band instead of drifting during a pan and snapping back on lift. `layoutOf` reserves a band outside the frame on exactly the sides they occur, and `boxOf` adds the bands to the padding to make the card. The edge is the scene's (`tick.s`), not inferred from the base: a frame's stroke is centered on its outline and a tick can start a stroke's width inside the rectangle.

A label centered near the edge's end overhangs the frame along that edge, so that side's band grows too - the same room Woxi's own padding reserves (`along_x`/`along_y`). A band exists only when such a label does: a centered unframed plot without outer labels has none, and a framed plot with labels on the left and bottom has none on the right or top. Such a label is drawn at its scene offset and clamped to the card so a wider value cannot leave it. The clamp uses the ink's box about the label's baseline, not the layout's box about the tick base, or it would count the offset twice and push a bottom label back into the frame.

Why not resize the frame per answer: the frame's shape and the card's shape must not change under a gesture (I4). The rails and bands are measured once, from the first picture - the shape the user saw. A label whose width changes a little during a pan (Woxi's re-typesetting) still fits the slack in its rail or band. A much wider one (for example `"-1.0"` growing to `"-100.0"`) is clamped into the card so it stays readable, though it can overlap the frame by a few pixels. The widest label an axis will ever show cannot be known from Woxi's initial picture, and widening the card later would break I4.

## Which sides Woxi can put a frame label on

`FrameTicks -> {{left, right}, {bottom, top}}` chooses the edges (Mathematica's order). `All` labels all four and `None` none. Woxi prints the label of every chosen edge outside that edge and lays the picture out with margins for it (measured: `{{None, All}, {None, All}}` puts the right labels at x = 3388 and the top labels at y = 90.8 around a frame at [5, 142]-[3357, 2213]). Unframed `Ticks` has no side option in Woxi - its labels are always left of the y axis and below the x axis - and there is no `TickLabelPositioning` option, so these are the sides the client has to support. The scene carries them: a frame tick's base is on its edge (as far as the stroke reaches), its label's `dx`/`dy` points outward, and `tick.s` names the edge the band grows on.

## Ticks follow their axes, and axes stay in their rails

A tick is one of two kinds, and the scene says which (`k`): `'a'` hangs off an axis line, `'f'` sits on the frame. A line is `'a'` when it is an axis (it has ticks, or it is the unique horizontal/vertical line on an unframed plot when `Ticks -> None`), `'g'` when it is a grid line (drawn at its data value), and `'f'` when it is a fixed partial-frame or default chart-left edge (pinned to its frame side). Axis and grid lines follow their values when the view moves. An axis tick's base is the position `axisPosition` gives its line for the current view, clamped to the rails. Its position along the axis is its value through the view's mapping, and axis ticks are clipped to the trimmed axis span so marks do not extend past a clamped perpendicular axis into its label area.

A frame tick's base is its frame edge and its `s` says which edge that is. Its position along the edge is also its value through the view, so a pinch or a pan moves the tick along the frame with the curve at display rate instead of leaving it at the position of the answer it came from. (`at` is where the scene's own view put it. The layout uses it to reserve the room a label centered near an edge's end overhangs.) The scene fits its position-to-value map in the drawing space: on a log axis the view's bounds are converted to decades first, or a tick labeled 0.05 would come back at +1.3 instead of -1.3 and would be drawn at the top of the axis instead of the bottom.

Both kinds place their labels with one rule: the label's `dx`/`dy` from the tick, an along-edge fit check, and a clamp. Only the area differs: an axis label backed by a rail belongs inside the frame, while a frame label or an axis label backed by an outer band belongs in the card. A label that would cross the end of its area along the edge is left out. The band reserves a frame or band-backed axis label's overhang, so it passes there.

A log axis's origin is its low end (the left of an x axis, the bottom of a y axis), which is where `axisPosition` puts an axis line with a log coordinate. A linear axis whose origin left the view is clamped to the near rail. The ticks stay on the line and the labels stay in their rail (or outer band, when the initial picture placed them outside the frame).

## Gestures

A gesture turns finger pixels into a new view (a data range) through the same mapping the canvas draws with (`dataMapping`), never through the frame - a contour's data rectangle is inset from its frame by `PlotRangePadding`, and scaling a drag by the frame would move the plot 4 % short of the finger. One finger pans (`panViewFrom`). Two fingers scale about the data point between them at the start (`zoomAxesViewFrom`) and then pan by the midpoint's movement, so a two-finger drag that keeps the gap still moves the plot and a spread that keeps the midpoint still zooms it. The pointer coordinates arrive in page pixels and the mapping is relative to the SVG, so the pinch takes the SVG's corner off first (`pinchAnchor`), avoiding a 6 px vertical offset from `.woxi-out-graphic { padding: 6px 0 }`.

The line through the two fingers when the second lands chooses the zoom: within `PINCH_AXIS_DEGREES` (15°) of horizontal only x is scaled, within 15° of vertical only y, and anything else scales both axes by the same factor, preserving the data aspect at the start of the gesture (which may already be different from the initial plot's). The mode is latched until both fingers lift. A twist is ignored, because a 2D view is never rotated. The gesture keeps its own range: every move is applied to that, not to what the picture shows, so an answer still in flight cannot make a drag lose distance. A tap (a finger that does not move) asks for nothing.

While a finger is down, every display frame is repainted locally at the gesture's view. When engine-driven ticks, grid lines, or two-axis re-evaluations are needed, the engine is asked for a scene at the same view as fast as it answers, with at most one request in flight (queued work dispatches immediately when a reply arrives, or on the next frame via `pump`). A gesture frame asks for the scene only (`"picture": false`). The markup is brought back at rest, so the live session has a picture of the range the user left.

The saved `.ipynb` keeps the picture from the evaluation until the entry is evaluated again. A plot is attached only when the evaluation that produced it (or a notebook rebuild) handed the controller that evaluation's samples: a saved picture whose handle belongs to an earlier app session is left as a still picture instead of sending a request against a dead handle.

An evicted or forgotten handle puts the controller in `stale`: the engine is not asked again, the canvas keeps panning the scene and samples it has, and a re-evaluation of the entry is what registers a live handle. It never falls back to the hidden SVG. A scene is applied to the canvas as soon as it arrives, with or without markup: the canvas reads the scene from the plot's handle, so a scene that only updated the controller's copy would leave the ticks of an older picture on screen while the curve moved.

A re-sample is pre-warmed on the first move that reaches `REFINE_NEAR` (0.3 of a view) instead of waiting behind a `plot_view` reply, and is sent with a directional pad (`pd: [lo, hi]`, plus `pdy` for two-axis plots) biased 75%/25% toward the signed pan velocity (each side still clamped to 4 views for 1D and 1 view for 2D). On 1D curve heads (`Plot`, `Log*Plot`, `ReImPlot`), the engine raises `PlotPoints` proportionally (`50 * (1 + padLo + padHi)`, clamped to `50..400`) when total padding exceeds 2 views without shrinking an explicit user `PlotPoints`.

For `ParametricPlot`/`PolarPlot`, `needsDensify` scales the threshold by `ZOOM_IN^(level + 1)` across both axes and uses conservative `PlotPoints` steps (`800 / 1200 / 1600`, since Woxi 0.5.0 adaptively refines up to `max(500, n) * 64`). Top-level `p = Plot[...]` assignments are unwrapped to their RHS at capture time, and plot calls containing impure heads (`Print`, `Echo`, `Sow`, `Increment`, `Set`, `EvaluationMonitor`, etc.) are refused.

For automatic linear axes (`scene.at[i] === true`), `js/plot-ticks.js` mirrors Woxi 0.5.0's `tick_step_below` / `minor_tick_divisions` / `format_axis_tick` locally at 60 fps during gestures (pinned by `tests/plot-ticks.test.js` against `tests/fixtures/ticks.json`), skipping both the engine's second padded `Show` render and per-frame gesture `plot_view` IPC when neither grid lines nor two-axis re-evaluations are present (a single rest-time `plot_view` still runs on lift for the archival SVG). Log axes (whose placement uses Woxi's 800-line ``Charting`ScaledTicks`` port) and custom-tick axes keep `at[i] === false` and use the engine's padded render + `Scene::absorb_ticks`.

An absorbed label is kept only when it is exactly the text the view's own labels give it (plain decimal labels. Custom, exponent and log labels are left off). Otherwise the mark enters early and its label arrives with the first view scene that includes it, so a new tick never flashes a different format for one answer. The samples' own margin is the re-sample's `pad` (above), which can be larger than the tick render's. A two-axis plot is not rendered twice (that would evaluate a range four times the area). Its ticks arrive with the next answer. A picture reply (no `"picture": false`) holds only the ticks inside its range, because the markup it carries has to match the range it claims.

At rest `reconcile()` asks for whatever is owed: a re-sample when the samples' coverage comes within `REFINE_NEAR` (0.3) of a view of the view on either axis (a fixed parameter domain is densified instead, up to `DENSIFY_MAX_LEVEL` 3), and a scene when the scene on screen is not at the current view, and a picture when the markup does not show the current range. The re-sample is sent with the margin policy above. The initial layer's coverage is seeded from the registration reply, so a rebuilt plot starts from what it already has. That is the "whole picture at rest" rule: a plot the user is not touching always has a picture at the range it shows, with curves and labels, and a lift ends with exactly that.

A logarithmic axis needs no separate layout path: its origin is its low end (`axisPosition` clamps it to the low rail or outer band), and its ticks travel through the same scene pipeline (kept engine-driven because log tick placement stays in Woxi). What stays is the domain rule: a log range must remain positive, because Woxi draws an axis-less picture for a range through zero (which yields no scene) and the `u16` sample grid bounds how many decades are worth drawing. The client repairs a stored view at the first touch and the engine repairs any request (`LOG_FALLBACK_DECADES` in `plot/handle.rs`), so the reply reports a drawable range and the next gesture starts from it. A bound at the wall stops that axis while the other keeps moving.

## What Woxi can customize, and what is interactive

The scene is extracted from the picture, so an option is supported exactly when the picture it produces is a scene. Checked on the device (screenshots) and in `plot/scene/tests/`:

| Option | Supported | How it shows |
|---|---|---|
| `Frame -> True`, `FrameStyle` | yes | the frame is a closed polyline. Its color and width travel in `fs` |
| `Axes`, `AxesStyle`, `AxesOrigin` | yes | axes are value lines with their own color and width |
| `Ticks -> Automatic / None / {...}` | yes | ticks are the picture's tick marks plus the texts printed for them. Custom labels are kept verbatim |
| `TicksStyle`, `LabelStyle` | yes | a tick carries its color and width. A label its color and size |
| `FrameTicks`, `FrameTicksStyle` | yes | the ticks of every chosen edge. Labels stay on the side Woxi printed them (left/bottom, or right/top) |
| `AxesLabel`, `FrameLabel`, `PlotLabel` | yes | static texts (with inline `<tspan>` runs and XML entities) or, when given a non-string math expression embedded as a nested `<svg>`, native MathML rendered via `.woxi-plot-labels` |
| `AspectRatio`, `ImageSize` | yes | the frame and box change. The first scene pins both |
| `PlotStyle` (color, `Thick`, `Dashed`, `Opacity`) | yes | carried by the samples (color, width, dash pattern) |
| `PlotMarkers`, `ListPlot` points | yes | automatic markers are in the samples with the glyph's filled/outlined shape (`●■◆▲▼` vs `○□◇△▽`). A scatter without markers draws its dots from the samples rather than parsing SVG circles (which are ignored. That is why unbaked `Mesh` options are refused at the option level instead of letting their circles vanish, while baked `PlotSource::mesh_marks` are emitted as grouped scatter entries). A marker glyph the renderer draws as a path stays a picture |
| `Filling`, `FillingStyle` | yes | `axis`, `value`, `bottom`, `top`, and single-run `series` (`Filling -> {1 -> {2}}`) |
| `GridLines`, `GridLinesStyle` | yes | grid lines are value lines, dashed as drawn |
| `PlotRange`, `PlotRangePadding` | yes | the view starts at the drawn range. A pan replaces the range while it lasts. The crop is rendered with `PlotRangePadding -> None` so the frame is exactly the requested view (Woxi 0.5.0's `Show` otherwise keeps the plot's padding, which put the frame a few percent outside the range) |
| `LogPlot`, `LogLinearPlot`, `LogLogPlot`, `ScalingFunctions -> "Log"` | yes | samples and ticks are in log drawing space. Non-positive points split into finite runs (e.g. `LogPlot[Sin[x]]`) and `10^e` superscripts render as inline runs |
| `ReImPlot`, `ComplexContourPlot`, `Histogram`, `ListPolarPlot`, `ComplexListPlot`, `DiscretePlot`, `SmoothHistogram`, `ListFitPlot`, `NicholsPlot`, `NyquistPlot`, single-panel `BodePlot`, `QuantilePlot`, `ProbabilityPlot`, `ProbabilityScalePlot` | yes | `ReImPlot` and `ComplexContourPlot` re-sample on pan/zoom. The rest pan/zoom from cached `PlotSource` data |
| `Exclusions` | yes | breaks the curve with `NaN` gaps and `is_pole_jump` pole splits, which `frame.rs` splits into separate runs (`ExclusionsStyle` stays a still picture) |
| `ListStepPlot`, `DateListPlot` | no | `ListStepPlot` emits no `PlotSource`. `DateListPlot` stores its date-axis formatter in a private thread-local so a `Show` crop loses date ticks |
| `Prolog`, `Epilog`, unbaked `Mesh`, `MeshStyle`, `MeshFunctions`, `ExclusionsStyle`, `ColorFunction`, `PlotLabels`, `PlotLegends`, `RegionFunction`, `MultiaxisArrangement`, `PlotLayout`, `PlotHighlighting`, `Callout`, `ClippingStyle`, `PlotRangeClipping -> False`, `"Marketing"`/`"Business"` `PlotTheme`, infinite `PlotRange`, non-linear/non-log `ScalingFunctions` | no | the plot stays a still picture (option-level refusal, before the SVG is read) |
| `DensityPlot`, `ArrayPlot`, `Graphics` primitives, rasters, insets | no | the picture has an element the scene cannot express (SVG-level refusal) |

`ContourPlot` and `ComplexContourPlot` are interactive when their picture is a scene: the data rectangle is read directly from Woxi 0.5.0's root `data-plot-frame="x0 x1 y0 y1 px0 py0 pw ph"` attribute (`frame::picture_rect`), which eliminates polyline-bbox quantization jitter and supports zero-width contours like `ContourPlot[x == 0, ...]`.

The client's rendering of the same grammar: the background covers the box. Value lines are clipped to the frame. An axis line is clamped to its rails (and trimmed against a clamped perpendicular axis), a grid line is drawn at its value, and a fixed `'f'` line stays on its frame edge. The frame is drawn only when the picture really has one (an unframed plot's data area is the extents of its axes, and drawing a rectangle there would add ink the renderer never put on the page).

Ticks and labels are drawn at their values through the view's mapping, an axis tick on its clamped axis and a frame tick along its edge, and their labels share the placement, fit and clamp rule with the area chosen by kind (rail-backed axis labels inside the frame, frame labels and band-backed axis labels in their bands). Static texts (and rotated labels) are drawn where the renderer put them, in user units.

## Protocol

Messages follow Jupyter's shape (`msg_type` + `content`, a reply with `status` and `ename`/`evalue` on error). The plot messages are `plot_view`, `plot_refine`, `plot_densify` and `plot_release`.

```jsonc
// plot_view
{"handle": 7, "x": [x0, x1], "y": [y0, y1], "aspect": 0.618,
 "picture": false}       // only during a gesture: no svg in the reply

// plot_refine (symmetric `pad` or asymmetric `pd`/`pdy` in views)
{"handle": 7, "x": [x0, x1], "y": [y0, y1], "pad": 2.5, "pd": [1.25, 3.75], "pdy": [1, 1]}

// plot_densify
{"handle": 7, "level": 1}
```

```jsonc
// reply plot payload
{"id": 7, "x": [...], "y": [...], "d": [...], "dy": [...] | null, "s": true, "dn": false,
 "scene": {"box": [...], "frame": [...], "rect": [...], "bg": "#FFFFFF", "fs": {...},
           "lines": [...], "ticks": [...], "texts": [...], "at": [true, true], "dark": false}}
```

`x`/`y` is what the picture shows (not what the finger wants). `d`/`dy` is the range the samples cover: the iterator's domain (Woxi's `data_x_range`), not the picture's padded range, so a `PlotRange` wider than the iterator leaves space the samples do not have and a pan into it asks for a re-sample. `s` says the plot has iterators to re-sample and `dn` that it can be densified. A reply that carries samples (`"data"`) describes the data grid, the series and their styles. A reply that carries a picture (`"svg"`) is complete on its own. A re-sample reply carries samples only and claims no range for a picture.

The scene's fields:

| Field | Meaning |
|---|---|
| `box` | the picture's viewBox `[x, y, w, h]`. `normalize` pins its width to `refWidth` (scaling strokes, fonts, dashes, tick lengths, and offsets by `refWidth / scene.box[2]`), and its width is what the sample stroke/dash/marker fractions are scaled by |
| `frame` | the frame (data area) `[x, y, w, h]` in user units |
| `rect` | the data rectangle in range order `[x0, y_of_lowest, x1, y_of_highest]`. The lowest data value maps to the larger user y, because SVG y grows down |
| `bg` | the picture's background color |
| `fs` | the frame's style `{c, w}`, absent when the picture has no frame |
| `lines` | lines `{o: "x"/"y", v, k, c, w, d}` - `o: "x"` is vertical, `o: "y"` is horizontal. `k` is `"a"` for an axis (`v` is its drawing-space origin: 0, `AxesOrigin`, or `0` on a log axis, not the clamped edge), `"g"` for a grid line (`v` is its drawing-space value), or `"f"` for a fixed partial-frame or chart-left edge (`v` is `0` for left/top or `1` for right/bottom). `d` is the optional dash array |
| `ticks` | `{o, v, at, k, b, e, s, c, w, l}` - `o` is the axis the tick is on (an x tick's mark is vertical), `v` its value, `at` its position along that axis. `b..e` is the mark across the axis in user units. `k` is `"a"` (hangs off an axis line) or `"f"` (sits on a frame edge, with `s` naming the edge). `l` is its optional label `{t, u, dx, dy, a, s, c}` (offsets from the base. Optional `u` holds inline styled runs `{t, sh, sc, i, b, c, dx}` when not plain text) |
| `texts` | `{t, u, ml, x, y, a, s, c, i, b, o, r}` - a static text (optional `u` styled runs, `ml` MathML markup for embedded expression labels, `i` italic, `b` bold, `o` opacity when `< 1`). `r = {a, x, y}` is a rotation about that anchor. A multi-line renderer label is one text per line, each at its own baseline |
| `at` | `[bool, bool]` indicating whether the x and y axes use automatic linear ticks eligible for local synthesis in `js/plot-ticks.js` |
| `dark` | `bool` indicating whether the scene uses Woxi's dark theme palette, used by `rethemeScene` on theme toggles |

## Invariants

| Invariant | Enforced | Checked |
|---|---|---|
| At every display frame while a finger is down, the curve is drawn at the finger's range. | `plot-layer.paint` maps the samples through the view. `requestDraw` on every pointer move | `tools/check-pan-frames.py` over a `record-gesture.ps1` swipe: a step every frame it repaints |
| At rest the markup is a whole picture at the range it shows. | `reconcile()`, asked after every answer and at the end of every gesture | `plotstate`'s `shown` inside `coverage.d`, `frames` on the release reply |
| A lift changes neither the range nor the frame. | the gesture keeps its own view. The release asks for that view. The scene is drawn in the pinned layout | `plotstate` before/after a 0-px swipe (no request) and across a swipe, the frame's box in the recording |
| Pan and zoom change no frame or box aspect, whatever the renderer lays out. | `normalize` (first layout) and the `aspect` sent with every view | `plot-props.test.js`'s layout case, the frame's bbox across a pan through a label-width change |
| The curve reaches the frame where the data continues. | pre-warmed directional padding (`pd`/`pdy`, default `SAMPLE_PAD` half a view, first gesture 2.5 views, capped at 4 for 1D / 1 for 2D). The canvas clips to the data rectangle | the curve's ink against the frame after a pan (`check-pan-frames.py`'s "short by") |
| A stuck axis keeps its labels and marks inside its rail (or outer band if initially outside the frame). A frame label stays outside the frame. | `axisPosition` clamps to `rails` (inside the frame), frame and initially edge-placed axis labels are drawn in `bands` (outside it), and neither side is ever flipped | `plot-props.test.js`'s rail, band, and mark tests, screenshots at both rails, with `FrameTicks -> All`, and on `Histogram`/`LogPlot`/`ReImPlot` |
| A log axis never shows a non-positive bound. | `positiveView` (client), `drawable_view` (engine), `LOG_FALLBACK_DECADES` | `a_log_axis_is_never_asked_for_a_range_through_zero`, `plot-maths.test.js` |
| The data-to-screen map is never mirrored. | one `dataMapping` (`a > 0`, `d < 0`). One `Draw` in the engine (Woxi reports contour points in data space) | the mapping tests, `a_two_axis_plot_sends_its_points_unmirrored` |
| One finger pans. Two fingers pan and scale (x, y or both according to the initial finger line). Never both paths. | `onMove`'s pinch branch requires two pointers. `pinchMode`/`zoomAxesViewFrom` latch the axis mode | `plot-maths.test.js`, a real pinch (`inject-pinch.ps1`) and `plotpinch` angles |
| One rule per kind of plot, from one place. | `Samples` (engine) and the scene's `rect`/`box` (client) | the one/two-axis mapping tests |
| Nothing is throttled below the rate the device answers. | at most one request in flight, dispatched immediately on reply or queued on the next frame (`pump`), no other cap | `plotperf`'s `views`/`frames` against a gesture's duration |
| A constant is a protocol value, a measured quantity or a documented rule. | `tests/fixtures/protocol.json` (read by both languages) and each constant's comment | `the_protocol_constants_match_the_fixture_the_client_reads`, `plot-maths.test.js` |
| A picture the scene cannot express is a still picture, not an approximation. | `scene()` returns `None`. `register_plot` does not register. `unmodeled_options` refuses the call | `a_picture_the_scene_cannot_express_is_not_interactive`, the device's `dump` (`plot=` absent) |
| Every interactive picture is drawn in the first picture's layout. | `layoutOf`/`normalize` on every scene. The box comes from the frame plus the bands, and the SVG's CSS aspect is pinned | `plot-props.test.js`'s "a later scene is drawn in the first scene's layout", `plotperf`'s `geom=0` across a gesture |
| The ticks and labels move with their axes and stay current at display rate, not only when the next markup lands. | a tick's kind (`k`) says whether it follows an axis (`"a"`, clamped to the rails) or a frame edge (`"f"`). Automatic linear axes synthesize ticks locally (`js/plot-ticks.js`). Custom-tick and log axes apply each arriving scene and absorb ahead-ticks from a padded `Show` render | `tests/plot-ticks.test.js`, `a_gesture_frame_brings_the_ticks_just_outside_the_view`, `plot-props.test.js`'s tick/line tests, a frame-by-frame recording of a swipe |

## Anti-drift: what keeps the two sides honest

The engine reads Woxi's picture grammar and the client reads the engine's scene. Shared fixtures and pinning tests cover both sides, so a Woxi upgrade cannot silently change the contract:
- `tests/fixtures/protocol.json` - the constants both languages use (`u16_max`, `sample_pad`, `log_fallback_decades`, `refine_near`, `zoom_in`, `densify_max_level`, `max_refine_pad`, `two_axis_max_refine_pad`). Read by `plot/frame.rs`'s protocol test and by `tests/plot-props.test.js`.
- `tests/fixtures/scenes.txt` - one fingerprint per statement in `plot/scene/tests/grammar.rs`'s `GRAMMAR`: the box, frame and data rectangle rounded to 0.1, the frame style, the counts of lines, ticks, labeled ticks, texts, dashed lines and rotated texts, and the labels. It is Woxi's picture grammar as the scene reads it. `WOXI_UPDATE_FIXTURES=1 cargo test --lib --profile fast the_scene_grammar_matches_the_fixture` rewrites it so the diff is reviewed rather than absorbed.
- `tests/fixtures/scene.json` - one whole scene of a framed plot with a rotated frame label and dashed grid lines, written by the same regeneration. `tests/plot-props.test.js` reads it and asserts every field the canvas draws (including a frame tick's edge `s` and along-edge position `at`), so a renamed or dropped field in either language fails a test.
- The label metrics are vendored from Woxi's `plot_padding.rs` (Arial advances, ascent and line height) in `tests/plot-metrics-fallback.js`. `tests/plot-metrics.test.js` pins the widths to the values Woxi's own padding tests assert, so a Woxi change fails a test instead of quietly changing the rails.
- `tests/fixtures/ticks.json` - linear automatic tick positions, labels, and minor counts across 12 unframed and framed ranges (including thin-space grouping, shared scientific mantissa decimals, and the `10^-5` decimal/scientific boundary), generated from live Woxi 0.5.0 by `plot/scene/tests/pinning.rs` and checked character-for-character by `tests/plot-ticks.test.js`.
- `engine/src/plot/scene/tests/pinning.rs` - pins Woxi 0.5.0's light/dark theme palettes (mirrored by `rethemeScene`), `data-plot-frame`, `dominant-baseline="central"` on right framed y-ticks, `NaN`/log-domain/pole-jump (`is_pole_jump`) run splitting, XML entity unescaping, log superscript runs, `SeriesFilling::Series`, MathML labels, `Histogram`'s pinned left axis, and the new supported plot heads.
- `engine/src/plot/tests/views.rs` (`deep_pinch_views_render_without_failure`) - sweeps deep pinch-in ranges on `Plot[Sin[x], {x, -5, 5}]` (up to `71,000x` uniform zoom, asymmetric single-axis zooms, zero-touching and `1e-15` spans, light/dark themes, `Frame -> True` with `GridLines -> Automatic`) and `LogPlot[Exp[x], {x, -5, 5}]` to guard against intermediate-range `RenderFailed` regressions.

## Testing a gesture

A gesture is measured frame by frame, not by its end points:
- `tools/record-gesture.ps1 -Steps 'wait|1500;swipe|540,860,760,860,600;wait|1500;action|plotperf'` records the screen while injecting a real touch swipe (`adb shell input swipe`) or a real two-finger pinch (`tools/inject-pinch.ps1`, which writes the touch panel's multi-touch protocol). `action|...` steps drive the app's own harness. It does not reload the page by default, so the plot's appearance is not part of the recording, and it stops `screenrecord` with `pkill -INT screenrecord` 300 ms after the last step instead of waiting out the full `--time-limit`.
- `tools/record-pan.ps1` does the same for synthetic harness actions such as `plotsweep` and rAF-paced `plotpinch` (optional 5th argument `frames`, default 12), calling `Start-WoxiSession` first (which reloads the page, so include `evalall` in `-Steps` when recording a saved notebook) and stopping `screenrecord` early via `pkill -INT`.
- `tools/check-pan-frames.py <video>` extracts the frames (with `-nostdin`) and measures, per frame (using a `numpy` fast path when installed): the curve's blue ink (its box and column/row profile), the step it took (cross-correlated to the previous frame, limited to `--limit` px so a periodic curve cannot match its own next period), the picture's background box (`--card`, `--background`, `--tolerance`. Skipped automatically when dark-mode card/page contrast is `<= 8` to avoid H.264 YUV420 noise), and the curve's shortfall against the reference box. It reports still frames, jumping frames and card changes, and `--montage` writes the worst frames side by side. A frame in the recording may repeat or skip the app's repaint. The tool compares PNG bytes to tell a repeated frame from a stall.
- `plotperf` reports the counters a gesture problem needs: `frames`, `views`/`refines` (with the last re-sample's margin and reason, `pad=<views>/<coverage|resolution>`), `checks` and their answer, `rt` and `paint` percentiles, payload bytes (the picture and the samples. A scene-only gesture frame carries neither and counts 0), `box`/`scale`, `draws`, `dropped`, `sends`, `failed=<n>:<ename>: <message>/<kind> @x=[...],y=[...]` (the kind and range say which view or re-sample was refused) and `geom` (repaints whose scale differed from the previous one - a visual jump of everything the canvas drew. It must stay 0 during a gesture. The box is pinned at mount).
- `plotstate` prints the first plot's controller state (append `last` for the newest plot): `status`, `layer`, `prepared`, `series`, `gesture`, `wanted`, `scene`, `shown`, `coverage`, `box`, `scale`, the data `mapping`, the scene's `frame` and `rails`, and the tick summary.
- `plotscene` prints the scene the canvas is drawing, rounded (pass `first` or `last`, plus `full` to include unlabeled minor ticks. By default unlabeled minors are omitted and summarized as `minorTicks`): `box`, `frame`, `rails`, `fs`, `bg`, `at`, `dark`, `lines`, `ticks`, and `texts` (including `ml`). Output longer than 3,200 characters is chunked as `plotscene i/N:` to avoid `logcat` truncation. It reads the layer, so it also works for a gesture frame that has no markup.

## What it costs

Measured on the emulator this project's gesture work uses (Android 16, API 36, x86_64, 1080x2400). A `plotsweep` of 90 display frames takes 1493-1498 ms, so the WebView's rAF is ~60 Hz and the canvas repaints while the finger moves. `plotperf` reads `draws` (canvas paints), `views` (scenes applied), `rt` (request sent to answer applied, including JNI and the bridge) and `paint`.

The table below is the engine-driven per-frame `plot_view` baseline (measured before local linear auto-tick synthesis). For plain linear auto-tick plots without grid lines, gestures now send 0 `plot_view` requests and only 1 rest-time `plot_view` on lift for the archival SVG (on a 40-step `plotsweep` of `Plot[Sin[x], {x, -5, 5}]`: 40-43 draws, 0 gesture `views`, 1 rest-time `view`, 2 coverage refines at `pad=2.5`, `paint` p50/p95 `0/2-5 ms`, 0 card changes/jumps/blank frames).

| Plot, 90-frame sweep | Draws | Answers | rt p50/p95 | paint | Note |
|---|---|---|---|---|---|
| `Plot[Sin[100 x], {x, 0, 30}]` (a usual plot with re-sampling) | 93 (60 fps) | 60, 1 refine (`pad 1`, coverage) | 3/5 ms | <1 ms | the refine re-evaluates the call and does not stall the draw |
| `Plot[Sin[x], {x, -5, 5}, Frame -> True, FrameTicks -> All]` | 93 (60 fps) | 60, 1 refine | 3/5 ms | <1 ms | one render per gesture frame: the padded render is skipped |
| `ListPlot[Table[{x, Sin[x]}, {x, 0, 100, 0.02}], Joined -> True]` (5001 points) | 92 (60 fps) | 60 | 4/6 ms | <1 ms | |
| the same with 50001 points | 93 (60 fps) | 59 | 12/15 ms | 1 ms | 20/30 ms and 47 answers before the polyline parse fix |
| `ContourPlot[x^2 + y^2 == 4, {x, -3, 3}, {y, -3, 3}]` (two-axis) | 63 (60 fps) | 40, 1 refine (`pad 1`, coverage) | 5/6 ms | <1 ms | a view re-evaluates the call, see below |

The `draws` column is the interaction rate: the curve, axes, frame and the positions of every tick are recomputed and painted every display frame. The `answers` column is the rate at which the tick text and the saved picture are replaced. On a normal plot that is 25-33 ms behind at worst, and a 50k-point list gets ~40 answers/s. Only the text is on that rate. The tick positions move with the curve at the draw rate.

Why a two-axis view re-evaluates the captured call while a one-axis view is a `Show` crop: a one-axis picture is faithfully croppable - `Show` with the requested range, no padding and the frame's aspect draws the same stored curve clipped to that range, and the frame is the data rectangle, which is what the client maps the view onto. For a two-axis plot, a `Show` crop preserves orientation and shape (`ContourPlot[y == 2 - x^2, ...]` stays upright on a 3600x3510 canvas), but its merged `PlotSource` still carries the original plot's ranges and points rather than the crop's. Re-evaluating the call at the requested view gives the view's own ranges and samples.

Evaluating the call at the view is what keeps the orientation, shape and data rectangle right. The cost is one call evaluation per answer (5 ms p50 on the measured unfilled circle contour, while the canvas still draws from the samples at 60 fps). For heavy fields, cropping stored contours in `O(points)` would beat re-evaluating the field if Woxi also updated the merged `PlotSource` range (see the upstream asks below).

Two per-frame costs found by this profiling were fixed:
- `parse_picture` collected every point of every polyline into a `Vec<(&str, &str)>` to decide whether it was a two-point segment, the five-point frame or a series. A 50k-point curve therefore allocated ~50k pairs on every rendered gesture frame. It now peeks at six tokens: a long series is recognized without being parsed, and only a short segment, a frame (or a rare longer non-series polyline) has its points read. The 50k `ListPlot` went from 20/30 ms to 12/15 ms per answer, and from 47 to 59 answers per 90 frames. Draws stayed at 60 fps.
- `render_view` cloned the stored graphic - with every source point - for a two-axis view, which never reads it: that path re-evaluates the captured call. Only a one-axis crop clones the graphic now.

Remaining known costs, left in place because the interaction still draws at 60 fps and the simple part is done:
- a one-axis crop still clones the stored graphic into `Show` (the entry must keep its own copy). For a 50k-point list that is ~0.8 MB per answer, and Woxi's re-render is O(points) in any case.
- `paintSeries` copies the whole `Path2D` per paint, because a uniform stroke under a non-uniform data-to-user transform cannot be drawn with a canvas transform. At 50k points paint is 1 ms p50.

A long-running or loaded emulator measured much slower (p50 33-172 ms, p95 200+ ms). Reboot it before drawing conclusions from a latency number, and always set `plotlatency 0` (`plotlatency` is harness state in the page, not a build option). The 3-4 s latency the held-gesture tests use is what makes labels look frozen. It is not part of the implementation.

## Upstream asks to `ad-si/Woxi` (deferred)

Rather than duplicating large renderer subsystems in this repository, the following belong in `woxi` itself:
- Marching-squares contour quality: use the asymptotic decider for ambiguous saddle cells and chain collinear segments directly inside `woxi` instead of post-processing SVG polylines.
- Unshaded dark-mode scalar contours: `ContourPlot[x^2 - y^2, {x, -2, 2}, {y, -2, 2}, ContourShading -> None]` draws near-black lines on the `#1A1A1A` dark background in Woxi 0.5.0.
- `Show` merged range in `PlotSource`: `Show[contour, PlotRange -> ...]` renders the crop correctly in 0.5.0, but its `PlotSource` retains the original contour's `x_range`/`y_range`. Updating it would let two-axis plots crop instead of re-evaluating on every `plot_view`.
- `PlotSource` coverage: scalar `ContourPlot` and `ListStepPlot` do not emit a `PlotSource` (and `DateListPlot` keeps its `DATE_AXIS` formatter in a `pub(crate)` thread-local rather than `PlotSource`), so they stay still pictures until `woxi` exports that data.

## Open ideas (deferred)

- Keep sample layers. A re-sample replaces the client's only layer. Retaining the last few layers (plus a decimated far layer) would make panning back instantaneous during fast flings.
- An engine worker or far cache. A re-sample is a full Woxi `Plot` evaluation and shares the engine's serial request stream. For expensive calls, a background worker (a second session, hard because Woxi's evaluator is thread-local and user definitions live in the session) or a cache rendered wide at registration would keep the serial stream free for views. Not worth it for `Sin`. The protocol has the `pad` hook for it.
- A gap metric. `check-pan-frames.py` measures ink, which on a zoom-out shrinks with the data's amplitude and is not a coverage gap. A per-frame `gapPx` from `coverage` vs `wanted`, and `refineAsks`/`refineSent`/`refineMs`, would make the margin tunable on the device. `plotperf`'s `checks/asks` and `pad` are the current proxies.
- Raster plot interaction. `DensityPlot` and `ArrayPlot` pictures are pixels by construction, so they stay still pictures. Supporting pan and zoom would require a separate range and color-map model rather than the vector scene.
