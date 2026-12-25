# 3D Plot and Interaction

## Scope

This page describes the interactive 3D plotting subsystem: how the engine extracts and resamples 3D geometry from Woxi 0.5.0, how the client renders unlimited 3D plots on a single shared WebGL2 context, how camera, axes, labels, and out-of-range gestures work, what it costs on the device, and how every Woxi-mirrored invariant is pinned by tests. Device measurements were taken on the emulator (Android 16, API 36, `x86_64`, `1080*2400`, `dpr = 2.75`, WebView 133, `fast` profile).

## Architecture

### End-to-end pipeline

```
WL source
  -> deferred fast path (eval.rs): evaluate_expr_to_expr (skips Woxi's CPU SVG pass for eligible 3D heads)
  -> scene3d extraction (center-relative f32 rebasing, crease-aware snorm8 normals,
     u16/u32 indexed opaque/alpha meshes, deduplicated indexed lines, GPU-instanced primitives,
     exact Woxi 0.5.0 lighting/options/labels, optional LRU resample handle)
  -> compact JSON item ("plot3d", base64 little-endian typed arrays)
  -> client Plot3D controller (1 lightweight 2D display canvas per card)
  -> singleton offscreen WebGL2 renderer (sharedGL, 16-scene GPU buffer LRU, WBOIT, GPU instancing)
  -> blit WebGL2 -> 2D canvas + crisp 2D ticks + MathML PlotLabel / AxesLabel overlay
```

- Deferred 3D symbolic fast path (`engine/src/eval.rs`): Woxi 0.5.0 always builds its 2-5.5 MB CPU painter's-algorithm SVG during `woxi::evaluate` before returning. For eligible pure 3D top-level statements (including `x = ...` assignments and `Manipulate[...]` bodies), `eval.rs` evaluates symbolically via `woxi::evaluator::evaluate_expr_to_expr`, extracts the `plot3d` scene directly from the resulting `Graphics3D` expression, and updates `$History`/In/Out without ever running Woxi's CPU SVG pass. If an expression uses an unmodeled option or unsupported primitive (or produces warnings/prints), it falls back cleanly to standard `woxi::evaluate`.
- Silent session replay (`replay_statements`): When restoring a saved notebook's kernel state (`session.js` -> `woxi-client.js::replay`), the engine evaluates each prior cell symbolically via `evaluate_expr_to_expr` instead of rendering SVGs or 3D scenes for historical cells. Replaying a notebook containing `MoleculePlot3D["caffeine"]` and variable definitions takes ~5 ms instead of hundreds of milliseconds and multi-megabyte SVG allocations.
- Large static SVG fallback (`render-output.js`): When a 3D picture intentionally falls back to static SVG (e.g., `Mesh -> All`, `DensityPlot3D`, `Epilog`), static non-plot SVGs >= 200 KB are converted to a `blob:` URL and mounted in `<img class="woxi-graphic-img">` instead of inserting tens of thousands of inline SVG DOM nodes into WebView. `revokeImages()` frees blob URLs whenever an entry is replaced, removed, or cleared.
- `Manipulate` 3D (`manipulate.rs`, `entries.js`, `plot3d.js`): `Manipulate` evaluates 3D bodies through `Rendered::Plot3D` and emits interactive `plot3d` cards. When a slider or control moves, `entries.js` calls `WoxiPlot3d.attachScene` -> `controller.updateScene(nextScene)` in place, swapping GPU geometry buffers in 1 frame while preserving the user's current camera orbit (`az`, `el`).

### Scene binary payload

`engine/src/scene3d/` emits a compact JSON item (persisted in `.ipynb` as `application/vnd.woxi.plot3d` alongside `text/plain: ["-Graphics3D-"]` for Jupyter interoperability):
- Center-relative `f32` rebasing (`origin`, `scale`): Every vertex, line endpoint, and instance center is stored as `(p - origin) / scale` where `origin` is the view center and `scale` is the view half-span. This preserves full precision on large-offset or narrow-span scenes (e.g. `x ∈ [1e6, 1e6 + 1e-3]`), while the vertex shader maps local coordinates back to data space via `uOrigin + pos * uScale` before mapping into the live normalized box.
- Rust-computed crease-aware normals: `geometry.rs` computes per-vertex normals in Rust with an ~60 deg (`cos < 0.5`) crease split (preserving sharp cuboid/polyhedron edges while smoothly shading curved surfaces) and packs them as signed normalized `i8` (`snorm8`, 3 bytes/vertex - 4x smaller than `f32` normals, zero JS normal computation).
- Indexed opaque & transparent meshes (`mesh.opaque`, `mesh.alpha`): Triangles are split at extraction time into opaque (`alpha == 255`) and transparent (`alpha < 255`, supporting 4-argument `RGBColor[r,g,b,a]`, `Opacity[a]`, and `Directive[...]`). Vertices are deduplicated and indexed with `u16` when <= 65,535 vertices (halving index bytes) or `u32` otherwise. Uniform-color meshes send a single 4-element `u` array instead of a per-vertex color buffer.
- Deduplicated indexed lines (`lines`): Shared mesh/boundary vertices are interned into indexed `u16`/`u32` line segments with uniform-color compression.
- GPU-instanced primitives (`inst`): `Sphere`, `Cylinder`, `Cone`, `Cuboid`, `Tube` (cylinders + spherical elbow joints), `Arrow` (shaft lines + cone heads), and `Point` are packed as compact fixed-stride instance records (`20-32` bytes/instance) and rendered via WebGL2 `drawElementsInstanced` against shared low-overhead unit meshes (`icosphere`, `cylinder`, `cone`, `cube`, `point sprite`). Transparent instances are split in `plot3d-geometry.js` and routed through the same WBOIT pass as transparent meshes.
- Resample handle (`id`, `resample`): Pure resamplable plots register in a 32-entry thread-local LRU (`scene3d/handle.rs`) and emit `"id"` plus `"resample"` (`"domain2d"`, `"domain3d"`, or `"densify"`).

### Shared WebGL2 renderer & WBOIT (`plot3d-gl.js`)

Android WebView enforces a ~8-context WebGL cap and silently evicts older contexts when notebooks hold many 3D plots. Instead of one WebGL2 context per card:
- Every `.woxi-plot3d` card owns one lightweight 2D `<canvas class="woxi-plot3d-canvas">`.
- A single offscreen WebGL2 renderer (`sharedGL` in `plot3d-gl.js`) owns all compiled shader programs, shared unit-primitive meshes, WBOIT render targets, and a 16-scene GPU buffer LRU (`WeakMap`/keyed by controller `sceneKey`, recreating GPU buffers on demand if an offscreen scene is scrolled back into view).
- Each frame renders the active scene into the offscreen WebGL2 canvas, blits it onto the card's 2D canvas via `ctx.drawImage(glCanvas, ...)`, and draws the 2D ticks and labels directly on top. Creating 18+ 3D plots in a single notebook keeps every plot alive and crisp.
- Shaders & precision: All shaders use `precision highp float`, true homogeneous perspective (`gl_Position = vec4(sx, sy, z, w)` with `w = 1.0 - depth / dist` so depth interpolation and fragment clipping are perspective-correct), and `gl.polygonOffset(1.0, 1.0)` on filled surfaces so mesh/boundary lines never z-fight at grazing angles.
- Exact Woxi 0.5.0 lighting: Fragment shading implements Woxi 0.5.0's two-sided view-space multi-light Blinn-Phong rig (`Lighting -> "Neutral"` / `"Standard"` / `"Accent"` / `"ThreePoint"` / `None` / explicit light lists, `Specularity`, `Glow`, plus head-specific default rigs for surfaces, solids, and molecules).
- Order-Independent Transparency (WBOIT): Transparent triangles and transparent GPU instances render without CPU per-frame triangle sorting using 2-pass Weighted Blended OIT (McGuire & Bavoil, McGuire weight function): accumulation (`RGBA16F`, `gl.FUNC_ADD` `ONE, ONE`) + revealage (`R8`/`RGBA16F`, `ZERO, ONE_MINUS_SRC_COLOR`), gated by `EXT_color_buffer_half_float` / `EXT_color_buffer_float` and explicit per-FBO `checkFramebufferStatus === FRAMEBUFFER_COMPLETE` checks, with automatic alpha-blended fallback when float render targets are unavailable.

## Supported Heads, Options, and Pinning Tests

### Supported 3D heads

| Head | Geometry | Deferred fast path | Resample mode | Notes |
|---|---|---|---|---|
| `Plot3D` | Indexed/literal mesh + mesh/boundary lines | Yes | `domain2d` | Unclamped X/Y pan & zoom resample. Z unclipped (`PlotRange -> {x, y, All}`) during resample |
| `ComplexPlot3D` | Indexed mesh + boundary lines | Yes | `domain2d` | Matches Woxi 0.5.0 (`Abs[f[x + I y]]` delegation) |
| `ContourPlot3D` | Indexed mesh + mesh lines | Yes | `domain3d` | Unclamped 3-axis pan & zoom resample. Empty-space regions return valid empty coverage |
| `RegionPlot3D` | Indexed mesh | Yes | `domain3d` | Unclamped 3-axis pan & zoom resample |
| `ParametricPlot3D` | Surface mesh or 1-iter curve lines | Yes | `densify` (2-iter) | Zooming past `0.45x` span triggers one-time `PlotPoints` densification |
| `SphericalPlot3D` | Indexed mesh + lines | Yes | `densify` | Honors `BoxRatios`, automatic 2% padding, zoom densification |
| `RevolutionPlot3D` | Indexed mesh + lines | Yes | None | Fixed domain |
| `ListPlot3D` | Indexed mesh (`a-c` quad diagonal) + lines | Yes | None | Matches Woxi's `a-c` diagonal split |
| `ListPointPlot3D` | GPU-instanced `Point` sprites | Yes | None | Compact 20 B/point |
| `DiscretePlot3D` | Indexed cuboids/stems + lines | Yes | None | Handles Woxi's `EdgeForm[Directive[...]]` & `Null` placeholders |
| `VectorPlot3D` | GPU-instanced arrows (`Line` + `Cone`) | Yes | None | 432 arrows in ~20 KB JSON (vs. 5.3 MB SVG) |
| `MoleculePlot3D` | GPU-instanced `Sphere` + `Cylinder` | Yes | None | Caffeine: 82 instances in 4.3 KB JSON (vs. 5.6 MB SVG) |
| `PolyhedronData` | Exact-coordinate mesh (incl. radicals/trig) | Yes | None | Evaluates `Sqrt`/`Sin`/`Cos`/`Tan`/`Abs` in `expr_opts.rs` |
| `Graphics3D` | Meshes, lines, `Sphere`, `Cylinder`, `Cone`, `Cuboid`, `Tube`, `Arrow`, `Point` | Yes | None | Supports nested list scoping & `Directive[...]` |

### Option matrix

Every head uses an explicit allowlist in `engine/src/scene3d/options.rs`. Any option the scene cannot represent faithfully (or any `RuleDelayed` option) falls back to Woxi's static SVG rather than silently dropping visual features.

| Option group | Status | Behavior |
|---|---|---|
| `ViewPoint` (finite, infinite, symbolic `"Above"`, `"Front"`, `"Left"`, ...), `ViewProjection` (`"Perspective"`, `"Orthographic"`), `ViewVertical`, `ViewAngle`, `ViewCenter`, `SphericalRegion` | Interactive | Exact initial camera basis, FOV (`ViewAngle`), screen center shift (`ViewCenter`), and bounding-sphere fit (`SphericalRegion`) |
| `PlotRange`, `PlotRangePadding`, `BoxRatios`, `Boxed`, `Axes` (bool or `{bx, by, bz}`), `ImageSize`, `FaceGrids` (`All`/`True`/`None`) | Interactive | Head-specific Woxi rules (`Plot3D` X/Y intersection, `BoxRatios` honored on heads Woxi honors, `Boxed -> False` hides only box edges while keeping axes, `FaceGrids` drawn on the 3 back faces only) |
| `Background` | Interactive | Custom hex background preserved across light/dark theme toggles (`customBg: true`), with relative-luminance ink contrast (`luma > 128` -> dark ink, else light ink) |
| `PlotLabel`, `AxesLabel` | Interactive | Plain text or MathML compiled via `crate::mathml::expr_to_mathml` (positioned via `.woxi-plot3d-title` and `.woxi-plot3d-labels`) |
| `Lighting`, `Specularity`, `Glow`, `PlotStyle`, `Opacity`, `ColorFunction`, `ColorFunctionScaling` | Interactive | Per-vertex/per-face RGBA, Woxi lighting presets + custom directional/ambient/point lights, specular exponent, glow, and WBOIT transparency |
| `Mesh` (`Automatic`/`None`/`False`/count), `MeshStyle`, `BoundaryStyle` | Interactive | Structure lines + `Plot3D` boundary edges (`BoundaryStyle -> None` omits boundary. Custom `BoundaryStyle` color applied) |
| `Mesh -> All`, `MeshFunctions`, custom `MeshShading`, `Filling`, `RegionFunction`, `Ticks` (custom), `PlotLegends`, `PlotLabels`, `AspectRatio` (on plot heads), `Texture`, `Prolog`, `Epilog`, 3D `Text`, `DensityPlot3D`, `StreamPlot3D`, `Image3D` | Static SVG | Falls back cleanly to static SVG (mounted via `blob:` `<img>` when >= 200 KB) |

### Woxi 0.5.0 pinning tests

All mirrored Woxi 0.5.0 semantics are pinned against live Woxi output in `engine/src/scene3d/tests.rs` (199 Rust lib tests total) and JS tests (252 JS tests total):
- Surface color palette (`SURFACE_COLORS`), automatic 2% padding, `Boxed`/`Axes`/`BoxRatios` per-head policy, camera presets, lighting rigs, custom background luminance contrast, initial padded coverage, empty-region resample, and `Manipulate` 3D updates.
- Scene fingerprint fixture at `tests/fixtures/scenes3d.txt` (regenerate with `WOXI_UPDATE_FIXTURES=1 cargo test --manifest-path engine/Cargo.toml --lib --profile fast --locked scene_fingerprint_matches_fixture -- --test-threads=1`).
- Shared tick formatter/step generator pinned against Woxi in `tests/plot-ticks.test.js` (`tests/fixtures/ticks.json`).

## Camera, Axes, Layout, and Gestures

- Data view vs. fixed box vs. sample coverage: The outer card size is fixed once from `ImageSize` and the box's rotation envelope (`projectedEnvelope` / `envelopeAspect`, capped at Woxi's `1.2` height-to-width ratio). `fitProjection` reserves worst-case label room once via `labelPads` (including zoomed tick specimen `"-0.025"` and any `AxesLabel`) so neither the box nor any label ever jumps or clips off the card while orbiting or zooming.
- Smooth view-dependent axes & back-face grids (`plot3d-axes.js`):
  - The Z-axis is always pinned to the leftmost silhouette vertical edge, so adjacent vertical edge handoffs occur on the same silhouette side with zero left-to-right cross-screen teleports during a 360 deg orbit.
  - X/Y edges and top/bottom face selection (switching smoothly to the top face when viewing from underneath, `el < 0`) use depth hysteresis (`EDGE_HYSTERESIS = 0.08`, ~5 deg deadband) to eliminate flicker near axis-aligned angles.
  - `FaceGrids -> All` renders grid lines strictly on the 3 back faces (`x = -nearX * bx`, `y = -nearY * by`, `z = zFace * bz`), rebuilding the box/grid vertex buffer only when `view` or the back-face triplet changes.
  - Tick values and formatting share `plot-ticks.js` with 2D (`TICKS_MAX_INTERVALS = 6`).
- Gestures (`plot3d.js`):
  - One-finger drag: Turntable orbit (`az`, `el` clamped to `±1.5 rad`) around the fixed box center. Sets `viewChanged = false` and never triggers a resample on lift.
  - Two-finger pinch/drag: Viewport-parallel box-center-plane translation plus range zoom (twist ignored). On pinch start, `pinchAxis3D` checks the finger line against each 3D axis's screen direction (`(basis.right[k], -basis.up[k])`): an axis qualifies only when it is not close to perpendicular to the screen (`len >= 0.5`, i.e., >= 30 deg from the view ray), and locks onto that single axis when the finger line is within `15 deg` (`PINCH_AXIS_DEGREES`, matching 2D) and no other qualifying axis lies within `20 deg` (`PINCH_AMBIGUITY_DEGREES`). Otherwise all three axes zoom isotropically. Both single-axis and isotropic zoom scale the data range inside the fixed box without resizing the box itself. On static heads, clamped per zoomed axis to `bounds` and `5%` minimum span. On `domain2d`/`domain3d` heads, unclamped down to `1e-4x` initial span.
  - Debounced single-flight resample (`plot3d_resample`): When fingers lift after a view-changing gesture (`viewChanged === true`) that moves past `coverage` or zooms > `2.2x` finer than `coverage` (or > `1/0.45x` on `densify` heads), a 160 ms debounced single-flight request fetches fresh geometry with a 25% margin per resampled axis and atomically swaps GPU buffers while leaving live `view` and `camera` untouched (zero frame jump). Panning `ContourPlot3D`/`RegionPlot3D` into empty space cleanly returns an empty mesh covering the requested domain so panning back restores the surface without redundant requests.
  - Double-tap: Instantly restores initial camera, initial view, and cached `initialGeom` with zero engine calls.
  - Lifecycle & restore: Controller disposal calls `plot3d_release` to free the engine handle and drops its `sharedGL` cache entry. A reopened notebook restores the saved scene immediately for local orbit/zoom/pan. Its saved engine handle is provisional (`handleBound: false`) until session replay re-registers the 3D resample handle and rebinds the controller, so out-of-range resampling and densification work after restart without pressing Eval. Unbound controllers never send `plot3d_resample` or `plot3d_release` against stale saved ids.

## Measured Performance

Measured live on `emulator-5554` (Android 16 API 36, `x86_64`, WebView 133, `fast` profile):

| Workload | Before (Engine / Render / Payload) | Current (Engine / Render / Payload) | Live Paint / FPS |
|---|---|---|---|
| `Plot3D[Sin[x] Cos[y], ...]` (5k tris, 1.9k segs) | 80 ms / 152 ms / 230 KB | 73 ms / 3 ms / 138 KB | 0.4-0.5 ms / 53-58 FPS |
| `Plot3D` transparent WBOIT (`Opacity[0.55]`) | CPU sort / 230 KB | 78 ms / 3 ms / 138 KB | 0.4 ms / 58 FPS (0 ms CPU sort) |
| `ContourPlot3D` gyroid (`PlotPoints -> 35`, 24.5k tris, 28.8k segs) | 1,336 ms / 383 ms / 2.59 MB | 785 ms / 10 ms / 766 KB | 0.5 ms / 56 FPS |
| `MoleculePlot3D["caffeine"]` (82 GPU instances) | 247 ms / 711 ms / 5.58 MB SVG | 24 ms / 2 ms / 4.28 KB | 0.2 ms / 57 FPS (37x faster, 1,300x smaller) |
| `VectorPlot3D` (432 GPU instances) | 315 ms / 673 ms / 5.31 MB SVG | 171 ms / 4 ms / 19.6 KB | 0.4 ms / 59 FPS |
| `Graphics3D` mixed primitives | 121 ms / 454 ms / 2.63 MB SVG | 5 ms / 3 ms / 1.26 KB | 0.3 ms / 58 FPS |
| `ListPointPlot3D` (95 pts) | static SVG | 6 ms / 1 ms / 3.7 KB | 0.2 ms / 58 FPS |
| `PolyhedronData["Icosahedron"]` | static SVG | 31 ms / 1 ms / 2.6 KB | 0.2 ms / 58 FPS |
| `ParametricPlot3D` torus (densify `5k -> 12.5k` tris) | static or non-densifying | 5k -> 12.5k tris on 3x zoom | 0.4 ms / 57 FPS |
| Static fallback `Mesh -> All` (1.62 MB SVG) | inline SVG DOM stall | `blob:` `<img>` (`svgs=0`, 180 ms) | Smooth scrolling |
| Cold-restart silent replay (`MoleculePlot3D` + `k = 7`, eval `k * 6`) | full SVG re-render (~300+ ms) | `setup=5 ms`, `eval=18 ms` | Zero wasted rendering |

Additional live checks:
- 90-frame full-revolution orbit (`tools/check-3d-frames.py`): card fixed at `(0, 106, 954, 955)`, 0 jumps, 0 single-frame gray-ink side flips.
- 18-plot WebGL context stress test: Creating 18 live 3D plots in one notebook kept cell #1 alive and crisp (0 WebGL context evictions).

### Emulator vs. modern high-end phone estimate

The x86_64 emulator on a desktop/laptop host is roughly the same order of magnitude for 3D plotting, with two opposing factors:
- CPU (Woxi sampling + Rust extraction): A modern flagship mobile ARM64 core (Snapdragon 8 Gen 3 / 8 Elite, Dimensity 9400) is typically ~1.0-1.8x slower in single-thread throughput than a desktop/laptop x86_64 CPU running KVM/WHPX, and mid-range phones are ~2-3x slower (so the 785 ms gyroid `ContourPlot3D` is ~0.9-1.4 s on a flagship phone, while `Plot3D` / `MoleculePlot3D` remain well under 150 ms).
- GPU (WebGL2 rendering + 2D blit): The emulator routes WebGL2 through ANGLE + host GPU virtualized pipes, which adds noticeable IPC/blit overhead compared to native tile-based mobile GPUs. For 5k-25k triangles + instanced primitives at mobile card resolution (~950*950 px), a modern flagship Adreno/Immortalis GPU is typically ~0.5-1.5x (comparable or faster) than the emulator and easily sustains 60-120 FPS. Mid-range mobile GPUs may be ~2-4x slower on heavy transparent WBOIT overdraw, still well inside the 16.7 ms frame budget given our 0.4-0.5 ms emulator paint times.

## Consistency with 2D

Shared with 2D (`docs/plot_interaction.md`):
- Rust owns Woxi evaluation, option allowlisting (`expr_opts.rs`), geometry/sample extraction, and resamplable handle LRU. JS owns layout, rendering, tick generation (`plot-ticks.js`), and gestures.
- Option-allowlist discipline (never silently drop unsupported options), MathML expression labels (`crate::mathml::expr_to_mathml`), fixed card layout with zero gesture-time jumps, and `plot3d_resample` / `plot3d_release` on the shared plot RPC channel.

Genuinely 3D-specific:
- Singleton offscreen WebGL2 renderer (`sharedGL`), `snorm8` crease-aware normals, GPU instancing, WBOIT transparency, turntable orbit vs. center-plane range pan/zoom, leftmost-silhouette Z-axis + hysteresis, and back-face `FaceGrids`.

## Upstream asks to `ad-si/Woxi` (deferred)

- `woxi::set_skip_3d_svg(bool)` (or a symbolic-only evaluation option): Lets `woxi::evaluate` skip the 2-5.5 MB CPU 3D SVG renderer cleanly for any expression that evaluates to `Graphics3D`, removing the need for our `;`-appended deferred fast-path heuristic.
- `Plot3D` `PlotPoints` support: Woxi 0.5.0 currently uses a fixed 50*50 grid for `Plot3D` regardless of `PlotPoints`. Honoring `PlotPoints` would enable higher-detail static and zoom-refined surfaces.
- `ComplexPlot3D` phase coloring: Woxi 0.5.0 currently delegates `ComplexPlot3D[f[z], ...]` to `Plot3D[Abs[f[x + I y]], ...]` without an `Arg`-based `ColorFunction`.
