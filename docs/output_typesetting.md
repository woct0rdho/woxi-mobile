# Output Typesetting

## Scope

This page is about how an evaluated result is drawn. It does not touch input, the keyboard, or plot interaction. Everything below was checked against the current sources and against the engine crate (`woxi` 0.5.0), and the screenshots were taken on the emulator (Android 16, API 36, x86_64, WebView 133, 393*827 CSS, dpr 2.75).

The relevant sources are:
- `app/src/main/assets/www/css/app.css` (`.woxi-out-math`, `.woxi-out-text`, `.woxi-out-graphic`, `.woxi-out-warning`)
- `app/src/main/assets/www/js/notebook.js` (`.ipynb` `application/mathml+xml` + graphic `image/svg+xml` persistence)
- `app/src/main/assets/www/js/render-output.js` (item -> sanitized DOM via `document.importNode`)
- `app/src/main/kotlin/com/woctordho/woximobile/MainActivity.kt` (external `http`/`https` link routing via `shouldOverrideUrlLoading`)
- `engine/src/eval.rs` (evaluation and item assembly)
- `engine/src/manipulate.rs` (`Manipulate` math/graphic views)
- `engine/src/mathml/` (`mod.rs`, `boxes.rs`, `tokens.rs`, `style.rs`, `numbers.rs`, `tests.rs` - box form -> MathML Core)
- `engine/src/output.rs` (output item shape)
- `engine/src/svg.rs` (`is_drawing_svg` and `normalize_graphic_ink` for non-math graphics)
- `engine/src/warnings.rs` (warning deduplication and W1 span formatting)

## Design

Mathematical results are rendered exclusively via native MathML Core (requires Chromium WebView 109+. The old `engine/src/typeset.rs` SVG spacing pass, `supportsMathML()` probe, and `woxi-svg` compatibility path were removed). For each evaluated expression (`result.expr`, falling back to `woxi::get_last_output()`), `engine/src/mathml/` converts it directly to MathML Core using Woxi's public `expr_to_box_form`, `expr_to_box_form_traditional`, and `display_form_boxes_in` APIs, recursively rewriting nested `StyleForm` to `Style`, plus a mirrored `strip_number_precision_markers` pass (reusing `woxi::functions::math_ast::plain_bigfloat_digits`). The result is emitted under a `20_000`-token / `200`-depth budget alongside plain `text` (with no redundant `svg`). Expressions that `expr_to_mathml` declines (such as `InputForm`/`FullForm` or inputs exceeding the budget) render as plain text in `.woxi-out-text`:
- Non-serif default (`StandardForm`) & tiered type scale: All WebView font sizes follow five UI tiers (`--woxi-fs-xs: 11px`, `--woxi-fs-sm: 12px`, `--woxi-fs-md: 14px`, `--woxi-fs-lg: 16px`, `--woxi-fs-xl: 20px`) plus `--woxi-fs-display: 32px` (splash wordmark), enforced by `tests/typography.test.js` (allowing only relative `em`/`%` optical tweaks, dynamic `Style[..., FontSize -> ...]`, and `Keyboard.fitKeys` shrinking). Entry inputs (`.woxi-entry-input`), MathML (`.woxi-out-math math`), plain-text/print outputs (`.woxi-out-text`, `.woxi-out-print`), the action bar (including `Eval`), and the primary 7/10-column keypad all share `14px` (`--woxi-out-size` aliases `--woxi-fs-md`. `fn` keys on the pad and `4`/`6`-column keys start at `--woxi-fs-sm`).
- `<math display="block">` uses bundled `FiraMath-Regular.otf` (v0.3.4, SIL OFL 1.1) as its primary OpenType `MATH` table font for stretchy delimiters, radicals, large operators, script shifts, italic correction, and true sans-serif single-letter Latin italics (`text-transform: math-italic`). Identifiers (`<mi>`), digits (`<mn>`) and text (`<mtext>`, with `white-space: pre` to preserve multi-space runs) keep `Woxi Greek` + `Atkinson Hyperlegible Mono` (retaining slashed `0` and full Latin/Greek disambiguation). Single Greek letters emit `class="wm-up" mathvariant="normal"` so Blink does not convert them to Mathematical Italic Greek codepoints. `ⅆ ⅇ ⅈ ⅉ ⅅ` emit solid bold upright `.wm-ds`. `〚 〛 ⟦ ⟧ ⧴` use `.wm-fb` (`Woxi Mono Fallback`). Multi-character ASCII operators (`==`, `!=`, `<=`, `>=`, `:=`, `&&`, `||`, `/.`, `//.`, `/;`, `;;`, `::`, `..`, `...`, `<|`, `|>`, etc.) and spacing accents absent from Fira Math (`^`, `~`, `˙`) use `.wm-mono-op`. A serif math face (e.g. Latin Modern Math) is deferred until `TraditionalForm` is built as a display mode.
- Radicals, bars, delimiters & multiline strings: Because Blink places Fira Math's radical vinculum tightly at `RadicalVerticalGap` (0.096-0.142 em) and lets the remaining glyph height hang below the baseline, `msqrt > mrow` and `mroot > mrow:first-child` add `padding: 0.18em 0.08em 0 0` to open top clearance, give italic radicands a slight vinculum overhang, and lift the radical's lower tip. Because Fira Math ships no horizontal stretch assembly for macron/overline (`U+00AF`/`U+203E`), `OverBar`/`UnderBar` render with CSS borders (`.wm-overbar`/`.wm-underbar`) while `⏞`/`⏟`/`⏜`/`⏝`/`⎴`/`⎵` use Fira Math's native stretchy `GlyphAssembly`. Symmetric bars (`|` and `‖`) are paired context-sensitively in `boxes.rs` (opening in prefix position, closing after a value when matching the stack top, with unpaired standalone `|`/`‖` marked `stretchy="false"`) so `|a/b| + ‖v‖` and `||a| - b|` stretch independently while infix `a | b | c` (`Alternatives`) stays unpaired. Multiline quoted strings and `RowBox`es with newlines split into `<mtable class="wm-lines">` with `<mspace>` placeholders for blank lines and vertical cell padding so rows do not collide.
- Formatting containers & wrappers: `MatrixForm`, `TableForm` (including `TableHeadings`), `Grid` (`Frame -> All|True`, `Dividers -> All|Center|True`, uniform or per-column `Alignment`, `Background`, `FrameStyle`), `Row`, `Column` (with `Alignment`), `Framed` (`FrameStyle`, `Background`, `RoundingRadius`, `FrameMargins`), `Highlighted` (`Background`), `StyleForm`, lists containing them, and `TraditionalForm`/`StandardForm`/`FormBox`/`Style`/`StyleForm`/`HoldForm` wrappers around them are intercepted in `eval.rs` (`math_container_to_mathml`, single AST budget walk) before Woxi routes them to `InterpretResult::graphics`, rendering as semantic `<mtable>`/`<mrow>` MathML.
- `BaseForm[x, b]` (`2..=36`, integers, big integers, finite reals, and lists) is also formatted directly in `engine/src/mathml/` (subscript `<msub>` except base 10) because Woxi 0.5.0's `expr_to_box_form` leaves `BaseForm` unformatted. `<mtd>` leaves center alignment bare (preserving Blink's UA `-internal-center`) and uses `.wm-al`/`.wm-ar` with `-webkit-left`/`-webkit-right` for left/right alignment. Unframed matrices and single-column binomials tighten outer horizontal cell padding so enclosing parentheses sit close to their entries. `Entity` templates render via theme-aware `.wm-entity` pills. Containers with unsupported options (or graphics carrying embedded audio) fall back to `None` and stay graphic SVG.
- Hyperlinks: `TemplateBox[..., "HyperlinkURL"]` emits `href` on `<mrow class="wm-link">` only for whitespace-free `http://`/`https://` URLs (re-validated in `render-output.js`). `MainActivity.shouldOverrideUrlLoading` keeps `https://woxi.local` inside the WebView and opens external `http`/`https` links via `ACTION_VIEW` while blocking all other external schemes.
- Non-math graphics & drawing panels: `Graphics`, `Graphics3D`, `Image`, `Sound`, `Audio`, `MusicScore`, `QuestionObject`, `Legended`, `Show`, `Manipulate`, `Dataset`, charts, `GraphicsBox`/`Graphics3DBox`, and textual form wrappers (`FullForm`, `InputForm`, `CForm`, `TeXForm`, `FortranForm`) return `None`. Drawing SVGs (root `font-size`, e.g. `QuestionObject`) are detected by `engine/src/svg.rs` (`is_drawing_svg`) and emitted directly as `graphics` items. `eval.rs` checks `result.result == "\0"` before inspecting `output_svg` so `Print[...]` never leaks a stray `Null`. `normalize_graphic_ink` rewrites default `black`/`#e0e0e0` ink to `currentColor` on transparent non-plot SVGs (skipping SVGs with an explicit opaque light/dark background `<rect>`). Non-plot transparent monospace graphic SVGs receive `.woxi-out-scroll` so wide fallback tables scroll instead of shrinking.
- Instant theme switching & `.ipynb` persistence: MathML inherits `color: var(--woxi-text)` and transparent non-plot SVGs use `currentColor`, so `theme.js` does not call `evaluateAll()` on theme change. `notebook.js` persists `application/mathml+xml` + `text/plain` for `text` items and `image/svg+xml` (+ optional audio) for `graphics` items.
- DOM mounting & incremental updates: Both MathML and SVG are parsed strictly with `DOMParser` and scrubbed against explicit tag/attribute allowlists (`SAFE_MATHML_TAGS`/`SAFE_MATHML_ATTRS`, `SAFE_SVG_TAGS`). `mountItems()` and `mountManipulateView()` swap sanitized nodes into the page using `document.importNode(node, true)` (skipping `XMLSerializer` + `innerHTML` re-parsing for nodes with an explicit namespace). `entries.js` / `editor.js` insert and remove single entries (`insertEntryDom`, `removeEntryDom`) instead of calling `renderNotebook()`, and only cells with interactive `.woxi-plot` controllers (or unreadable-answer banners / dragged `Manipulate` controls) cache serialized HTML in `entry.output`.
- `Manipulate` views: `engine/src/manipulate.rs` encodes/decodes JSON via `serde_json` and returns `Rendered::Math { text, mathml }`, `Rendered::Graphic(svg)` (including drawing SVGs via `is_drawing_svg`), `Rendered::Text(text)`, or `None` when `result == "\0"`. `manipulateHtml` uses a plain `.woxi-manipulate-view` wrapper so math views get `.woxi-out-math` instead of inheriting `.woxi-out-graphic` sizing.
- Warnings (W1 style): `engine/src/warnings.rs` strips duplicate lines mirrored into `stdout` (e.g. `Part::partw` plus its preceding blank line) and collapses Woxi's 2D ASCII-art `1/0` and `0^-3` warnings into 1D inline spans (`"g"` bold mono tag, `"t"` UI-font prose, `"c"` inline mono expression), while keeping complex multi-line indented warnings inside `.woxi-warn-pre` (horizontal scroll). `render-output.js` provides a matching tag/pre fallback for plain-text `stderr` reloaded from `.ipynb`.

## What Phase A fixed (historical. Superseded by MathML Core)

### The metric the layout assumes is not the metric the device rendered

0.632 em is exactly the advance of Atkinson Hyperlegible Mono (units per em 1000, every glyph 632, verified with `fontTools`). The font arrives inside the Woxi crate and is now bundled by the app, so the cell the layout reserves and the advance the device draws are the same number.

Before that, Android resolved `monospace` to DroidSansMono (0.600 em) and had no U+2192 `→` at all, so the arrow came from a proportional fallback font about 0.9 em wide, and the `1` at x = 17.7 px landed on its head. The same drift applied to every run: digit groups, italic words, superscripts.

`→` is not an exotic case: it is the operator a rule result is made of. Atkinson Mono covers `π ∑ ∫ ∞ ± × ÷ ≤ ≥ ≠ ≈ √` but not `→ ← ↔ θ λ ∈ ⊂ ⊆ ∪ ∩ ∅ ∀ ∃ ⊕ ⊗`, which is what the DejaVu subset is for.

### The CSS forced every result to one height

```
.woxi-out-math .woxi-svg { height: 1.35em; width: auto; max-width: 100%; }
```

1.35 em of the 15 px body text is 20.25 px. The layout figures, measured from the actual SVGs:

| Result | SVG size | Scale to 20.25 px | Glyph size |
|---|---|---|---|
| `x -> 1` | 27*15 | 1.35x | 18.9 px |
| `1/2 + x^2` | 45*37 | 0.55x | 7.7 px |
| `TraditionalForm[Sum[1/n^2, ...]]` (`π²/6`) | 20*39 | 0.52x | 7.3 px |
| `Sqrt[x^2 + y^2] + Sin[x]^2` | 132*22 | 0.92x | 12.9 px |
| `N[Pi, 30]` | 275*15 | 1.35x | 18.9 px |

A simple result was drawn 35 % larger than the input text while a fraction was drawn at half size, so the same expression class changed size by a factor of 2.6 depending on how many rows it had. On the device the `π²/6` result was unreadable next to its own input.

### The spacing of an unknown operator

Up to Woxi 0.4.0 the layout's `operator_space` table spaced only the glyphs it listed (`= < > ≤ ≥ + - ∧ ∨ ...`): it did not know the ASCII spellings the StandardForm box formatter emitted for the same relations (`==`, `!=`, `<=`, `>=`, `===`, `=!=`, `<>`, `&&`, `||`, `+=`, `:=`, ...) and did not know the private-use codepoints the box formatter used for rules (`U+F522` -> `→`, `U+F51F` -> `⧴`) even though it listed the public `U+2192`/`U+29F4` glyphs. A result like `x -> 1` was therefore drawn as three adjacent cells: `x→1`.

Woxi 0.5.0 spaces the rule arrows (public and private-use) and infix `|` itself, at `0.60` and `0.34` cell. It still leaves the ASCII relation spellings flush, so the spacing pass still supplies those, at the tier of the glyph they stand for: `0.44` for equalities and the ASCII assignments and `0.34` for `&&`/`||` and `|`. The token list is explicit, not a character class, so an operator the table does not name (`f'[x]`, `a[[1]]`) keeps the gap the layout chose. It acts only when the token ends exactly where the next operand begins, which is how it leaves the operators the layout already spaced - including `TraditionalForm`'s and the ones 0.5.0 now spaces itself - alone.

### The client guessed the layout scale

`render-output.js` re-expressed the SVG size in em by dividing by the largest `font-size` it could find in the drawing. That is the layout's 14 px only as long as no run is styled larger: `Style[x, 24]` was scaled by 15/24 instead of 15/14, drawing a 24 px glyph at 15 px, and `Style[x, 24] + y` shrank the `y` to 8.75 px. The pass now records the size the layout was asked for on the root element (`data-woxi-font-size`), and the client divides by that.

### The result draws at the layout size

Recording the base was not enough: the em was resolved against the body text of 15 px, so a typeset result drew 7 % larger than its layout while a plain-text result stayed at 14 px. `.woxi-out-math` now sets `font-size: 14px`, so 1 em is one layout pixel. `x -> 1` occupies the layout's 38*15 px with 14 px glyphs, a `Style[x, 24]` run stays 24 px, and the `.woxi-out-text` fallback and a `Print` line use the same size.

### A picture keeps its size, only a plot fills the card

Every graphics SVG used to be stretched to the card (`width: 100%`), which turned `Grid[{{a, b}, {c, d}}]` from 32*32 into 347 px wide with 150 px letters and a `Framed[x]` into a 347*457 box. A picture now keeps the size its renderer gave it and shrinks only when it is wider than the card. Only a plot (`.woxi-plot`) fills the width and takes the card's rounded corners. A `QuestionObject` panel is a picture too, so a long question shrinks to the card instead of scrolling sideways with the Submit button off-screen.

### The face follows the drawing

Plot labels are measured with Atkinson Next, so they are drawn with it. But `.woxi-out-graphic svg text` also matched two kinds of text that are not plot labels: the typeset SVG nested in a `Framed` box and the rows of a panel, both laid out in 0.632 em cells. They were drawn proportionally over mono positions, overflowing their own box (a 21-digit framed number measured 163.9 wide in a 186 box). A document that names `monospace` - on its root or on each run - now gets the mono stack. Everything else in a graphic keeps Next.

### The last glyphs without a face

`〚` and `〛` (U+301A/U+301B, the Part brackets) were in neither bundled face, so the system fallback drew each one em wide inside a 0.602 em cell and `a[[1]]` put the `1` under the opening bracket. The subset already carried the mathematical double brackets `⟦` `⟧` at the same advance. Those two codepoints now map onto them.

### A Manipulate view reads like a result

A `Manipulate` whose body is not a graphic used to show a bare `<span>` in the UI font. It now uses `.woxi-out-text`, the same face and size as a result, and the live update builds the same markup as the first render (`manipulateView`), so a slider change cannot change the typography. A body that is a graphic still fills its view.

### Distinguishing Greek from Latin without color or marks

`WoxiGreek-Regular.ttf` (Alegreya Medium `wght=500` with `Ο`/`ο` spliced from Iosevka LGC, generated by `tools/make-greek-font.py`, ~69 KB, SIL OFL 1.1) supplies Greek (`U+0370-03FF`, `U+1F00-1FFF`) at the same 0.632 em advance and vertical metrics as Atkinson Hyperlegible Mono. It sits ahead of Atkinson in `--woxi-mono`, `--woxi-prose` and `PLOT_FONT` (`plot-metrics.js`) via `unicode-range` because Atkinson includes four Greek glyphs (`Δ`, `Ω`, `μ`, `π`). This keeps Latin and Greek visually distinct in both single- and multi-letter identifiers (`B[n, k]` vs `Β[x, y]`, `A1` vs `Α1`, `O2` vs `Ο2`, `o1` vs `ο1`, `Sin` vs `SΙn`) across the keyboard, entry input, typeset/plain-text outputs, `Grid`/`Framed`, plots and `Manipulate` labels, without reserving text color, dots or underlines.

Alegreya maps `ϑ` (`U+03D1`), `ϕ` (`U+03D5`), `ϖ` (`U+03D6`) and `ϰ` (`U+03F0`) to the same outlines as `θ`, `φ`, `π` and `κ`, so those four are omitted and fall through to `Woxi Mono Fallback` alongside `ϒ` (`U+03D2`), `ϱ` (`U+03F1`) and `ϵ` (`U+03F5`). Both `Woxi Greek` and those seven fallback codepoints register their upright files for `font-style: italic` so single-letter Latin stays italicized while Greek stays upright. Entry inputs, code-inserting keys and assist code snippets share `--woxi-mono` so Latin and Greek match between input and output, while non-literal UI chrome and command controls (`Eval`, `Undo`/`Redo`/`Insert`/`Delete`, `Cut`/`Copy`/`Paste`/`Format`, `+N`/`⋯`, warning chip, issue quick-fix chips, entry numbers and sound file labels) use the UI font `--woxi-ui` (`'Woxi Greek', 'Atkinson Hyperlegible Next', system-ui, sans-serif`) to distinguish actions from literal input. Narrow 4- and 6-column key labels start at `--woxi-fs-sm` (`12px`) and shrink dynamically in `Keyboard.fitKeys` (sharing the same mechanism as context-bar chips and signatures) only when a label overflows its cell width, so `autoGrowAll()` and `keyboard.fit()` run after `hideSplash()`, `document.fonts.ready`, font `loadingdone`, and window `resize`.

## What Woxi can display

- `StandardForm` is the default. `output_svg` comes from `expr_to_box_form`, except where `generate_output_svg` declines to typeset at all: Graphics/Image results (they have their own SVG), `FullForm`/`InputForm`/`CForm`/`TeXForm`/`FortranForm` (printed as text), `RawBoxes`/`DisplayForm` (their contents are already boxes) and `QuestionObject` (a drawn panel, not a box layout).
- `TraditionalForm[expr]` typesets through the dedicated traditional box path. A probe of `TraditionalForm[Sum[1/n^2, {n, 1, Infinity}]]` renders a stacked `π²/6` (π as a glyph), and `TraditionalForm[Sin[x]^2]` renders `sin²(x)`. The interpreter then keeps the box form itself as the last output (`FormBox[RowBox[...], TraditionalForm]`), and the printed result text remains `TraditionalForm[...]`. So it works for display, but it is a wrapper in the input rather than a display setting, and `%` sees a box expression.
- `InputForm[expr]` prints its content as text and skips the SVG.
- `TeXForm`, `FullForm`, `CForm` and `FortranForm` also skip the SVG, but in this printing path the result text is the wrapper itself (`TeXForm[1/2 + x]`), while the converted value only becomes the interpreter's last output. They are not a display path today.
- `expr_to_tex(&Expr)` is public (`woxi::functions::string_ast::expr_to_tex`) and produces TraditionalForm-flavored TeX: `x\to 1`, `\frac{13}{21}`, `\sqrt{x^2+y^2}`, `\cos ^2(y)`, `\left(\begin{array}{cc}...\end{array}\right)`, `\begin{cases}...\end{cases}`, `\binom{n}{k}`. It reorders terms the way TraditionalForm does (`x^2 + 3x + 2` becomes `3 x+x^2+2`), a few heads come out as `\text{SeriesData}`, and a form wrapper is not unwrapped.
- There is no front-end output-form setting: no `$OutputForm`, `FormatType` or equivalent. `output_svg` has no option for the form.
- Sound results (`Play`, `Sound`, `Audio`) are a separate `sound` item: the engine passes Woxi's base64 audio and MIME to the client, which renders a native `<audio controls>` player sized to the card and following the theme's `color-scheme`. `MusicScore` keeps its SVG and carries its audio as an embedded player. `render-output.js` wires the SVG's own `.music-button` play/stop buttons and swaps its `.music-play`/`.music-pause` glyphs. The smaller sound box Woxi draws inside layouts (`sound_svg`) is static SVG and its `woxi-btn-` hit rect is not wired.

## Plot text

Plot SVGs are a different pipeline: `<text x=... y=... font-family="sans-serif" font-size="100">` at a canvas around 4000 px wide, scaled down to the card width by CSS. Ticks and labels are short plain strings (`1`, `-1.0`, `x`, `WWWWWW`). Each is a single anchored run, so there is no intra-label kerning problem - only the font choice and the width estimates.

Those estimates are written against the faces the SVG is meant to be drawn with: `plot_padding::tick_label_width` uses an Arial table (its test says "Arial's width, but Atkinson's ink"), while `exported_text_extent` and `keep_text_in_view` use Atkinson Hyperlegible Next advances and left side bearings, i.e. the face Woxi's own rasterizer substitutes. The app resolves `sans-serif` to Roboto, so none of those tables matched what the device drew. Pinning plot text to the bundled Atkinson Next makes the device match them exactly. That is the first CSS rule (`.woxi-out-graphic svg text`). A document that names `monospace` keeps the mono stack, because its cells were measured that way.

The same rule cannot be made right for grid text: `Grid`/`TableForm` cells are measured with the 0.632 em advance but the renderer names `sans-serif`, so a wide string (`"MMMMMMMMMM"`) is drawn wider than the column it was measured for. That is an upstream fix (name `monospace` for a cell laid out on the cell grid, or measure with the face it names). Maths inside labels (a `Plot` label built from boxes) still goes through Woxi's inline text renderer and is out of scope here.

## Why we moved off the SVG spacing pass

Phase A previously patched Woxi's flattened SVG in `engine/src/typeset.rs` because `strip_number_precision_markers` and `group_digits_str` are `pub(crate)` in `woxi` and box strings had no relation-margin unit. Re-deriving rows, fractions, radicals and frames from `<g transform>` coordinates was brittle (~1,600 lines) and could not fix stacked boxes, italic overhang, or theme ink cleanly. Mirroring the display-number formatter in `engine/src/mathml/numbers.rs` and targeting native MathML Core removed `typeset.rs`, `supportsMathML()`, and `woxi-svg` altogether, leaving only `engine/src/svg.rs` (`is_drawing_svg` and `normalize_graphic_ink`) for non-math graphics.

## What modern web front ends do

- Jupyter, Colab and VSCode notebooks carry the result as `text/latex` (and `text/plain`, `text/html`) in the output's MIME bundle. The front end typesets the LaTeX. JupyterLab uses MathJax 3, the Markdown previews in VSCode and most static-site generators use KaTeX. The engine never renders the math itself.
- KaTeX resolves every box to HTML/CSS up front (fast, no reflow, needs the TeX and the fonts). MathJax is slower and larger but covers more LaTeX and can emit SVG paths, which removes font dependence at the cost of size.
- Wolfram Cloud does what Woxi does: boxes are typeset on the server, not in the client.

The transferable lesson is the MIME bundle (a portable `text/latex` next to `text/plain`), not a particular library.

## Options

| Option | Quality | Effort | Size | Risk |
|---|---|---|---|---|
| A. Keep Woxi's SVG, bundle fonts, fix the CSS height, normalize the spacing | Mono/typewriter, but correct spacing, readable fractions, same look on every device | Small: four font files, a few CSS rules, em sizing, one engine pass | ~270 KB (Atkinson Mono regular+bold, Next variable, fallback subset) | Font licensing, synthetic italics, missing glyphs beyond the fallback, a parser to maintain |
| B. A + TeX path with KaTeX | Proportional math, TeX spacing, π/sin, scalable, consistent. TraditionalForm look | Medium: `tex` in the engine item, KaTeX bundle, fallback chain, a display-form decision | ~0.8 MB (JS + CSS + fonts) | TeX coverage of `expr_to_tex`, TraditionalForm reordering changes what a result looks like, output persistence |
| C. MathJax instead of KaTeX | Same as B, more coverage, SVG output is font-independent | Medium-large | 1.5 MB+ | Startup cost, weight on a phone |
| D. Own the box layout (a KaTeX-shaped row model over `expr_to_box_form`) | Exact structure: radicals, nested fractions, grids. Spacing decided in box space | Large: the display formatter above plus a layout for every box type, or an upstream hook | none | Two sources of truth for the digits until the formatter is upstreamed |
| E. Box -> MathML Core rendered natively (chosen) | Non-serif `StandardForm` with `MATH`-table spacing/delimiters, `Woxi Greek` intact, semantic/copyable, no JS engine, instant theming | Medium: Rust converter (`engine/src/mathml/`), `Fira Math`, mirrored display-number formatter | ~180 KB (`FiraMath-Regular.otf`) | Requires WebView 109+ (no legacy SVG-math fallback). Mirrored number formatter until upstreamed |

Nothing in B/C is a substitute for A: a TeX renderer would be judged against a baseline that currently draws a fraction at half size.

## Phase A: make the current renderer right

- Bundled the four faces under `app/src/main/assets/www/fonts/` with their licenses. Provenance and the regeneration script are in `fonts/README.md`. The fallback also carries a composed `⧴` (the delayed rule), which neither source face has, and maps the Part brackets `〚` `〛` onto its `⟦` `⟧`. Without those, the system fallback drew each glyph wider than the one cell the layout reserves and the operand after it nearly touched it.
- Pinned the SVG text to those faces: `.woxi-out-math .woxi-svg text` to the mono stack and `.woxi-out-graphic svg text` to Atkinson Next. The second rule is what makes `plot_padding`'s Next-based measurements true on the device. A document in a graphic that names `monospace` keeps the mono stack, so the math inside a `Framed` box and the rows of a panel stay on their cells.
- Replaced the fixed height with the layout's own scale: the pass records the font size the layout was asked for on the root element, and `typesetSvg` rewrites the SVG `width`/`height` to em against it. `.woxi-out-math` sets that size (14 px), so a one-line result draws at its layout size, a fraction is taller, and a `Style[..., 24]` run stays larger. Wide results scroll instead of shrinking. A document the pass refused has no recorded size and keeps its pixels. There is no guessed fallback.
- Kept the synthesized oblique for `font-style="italic"` (Atkinson Mono has no italic file). The advance is unchanged, so the layout holds.
- Two entry points instead of a flag: `typesetSvg` (em, mono face) and `graphicSvg` (pixels, plot face), so a call site cannot pair the wrong size unit with the wrong container. A document that drew itself (a root font size, which is how a `QuestionObject` panel arrives) is shown as a picture instead.
- A picture keeps its own size and shrinks only when it is wider than the card. Only a plot fills. `fitGraphics` trims the graphic's own root SVG only, so a nested typeset SVG keeps the scale its host gave it, and a frame's outline is no longer stretched past the box's edge.
- A `Manipulate` view reports its value as text when the body is not a graphic, in the same face and size as a result (`manipulateView` is shared by the first render and the live update), instead of putting a typeset SVG in a box that holds pictures.
- Normalized the horizontal spacing (`engine/src/typeset.rs`): products get the layout's thin space, unspaced operator tokens the margin of the tier their glyph has in `operator_space` (`|` at the `0.34` tier since Woxi 0.5.0 spaces it itself), fractions a re-centered bar (nested ones included), and a radical's content is re-spaced with its vinculum shortened to the new width. Pictures and `TraditionalForm`'s spaced tokens are left alone. The group transform stays in the attribute list (one copy, re-emitted in place), so a document that does not move is byte-identical. 30 unit tests, including idempotence, a re-emission check, a thin-space check against the layout and a corpus pinning that every supported output parses.
- Checked on the emulator (dark and light) with `x -> 1`, `x :> 1`, `1/2 + x^2`, `(3 x)/2`, `√(x²+y²) + Sin[x]²`, `π²/6`, a 30-digit integer, `N[Pi, 30]`, a list, `Expand[(x+y)^10]`, a radical with a product inside and outside it, a fraction with a radical, `Hold[a | b]`, a matrix (`MatrixForm` and a nested list), a `Grid`, a `Framed` number, a held `Part`, a short and a long `QuestionObject` panel, a labeled plot and a `Manipulate`.

## MathML Core

We chose Option E (Rust `box -> MathML Core` with `Fira Math`) over Option B (`expr_to_tex` + KaTeX) because `woxi::functions::string_ast::tex_identifier_bare` collapses confusable Greek letters (`Α, Β, Ε, Ζ, Η, Ι, Κ, Μ, Ν, Ο, Ρ, Τ, Χ, ο`) to Latin and `alpha` to `\alpha`, reorders terms into `TraditionalForm`, and locks KaTeX's layout metrics to Computer Modern serif. See "What happens today" above for the implemented Stage 1 and Stage 2 details.

## Upstream asks to `ad-si/Woxi` (deferred)

Changes worth proposing upstream to `ad-si/Woxi` so `woxi-mobile` can drop duplicated workarounds and fix gaps in the interpreter:
- Expose display-box & number formatting helpers: make `display_boxes(expr: &Expr) -> Expr` (or `strip_number_precision_markers`, `group_digits_str`, `style_forms_as_style`, and `base_form_digits`) `pub` and format `BaseForm` inside `expr_to_box_form`, so `engine/src/mathml/` does not have to mirror rounding/grouping/scientific-notation/radix formatting.
- Allow opting out of `generate_output_svg` in `interpret_with_stdout`: currently Woxi always builds and captures `output_svg` on every evaluation even when the frontend renders MathML exclusively.
- Theme-neutral (`currentColor`) SVG output option: allow transparent formatting-container graphics to emit `currentColor` instead of hardcoding `black` or `#e0e0e0`, letting `engine/src/svg.rs` drop `normalize_graphic_ink`.
- Structured / 1D messages without `stdout` duplication: avoid mirroring emitted messages like `Part::partw` (and a preceding blank line) into both `InterpretResult::stdout` and `InterpretResult::warnings`, and emit structured/1D message payloads rather than pre-rendered 2D ASCII art (`1/0`, `0^-3`).
- Fix `Print[...]` `output_svg` when `result == "\0"`: skip generating `<text>Null</text>` in `output_svg` when the evaluated result is the suppressed sentinel `"\0"`.
- Fix `Grid` cell measurement and `{..., Highlighted[...]}` routing: emit `monospace` (or measure with the emitted proportional face) in `Grid`/`TableForm` SVGs so wide strings do not overflow, and stop routing lists containing `Highlighted[...]`/`Row`/`Column` through lossy plain-string formatting.
- Fix `HoldForm[<|a -> 1, b :> 2|>]` box formatting: preserve associations cleanly in `expr_to_box_form` when held.
- Fix `render_stretchy_delim` half-stroke clipping: inset horizontal arms of stretchy `[`, `]`, `⌊`, `⌋`, `⌈`, `⌉` by half a stroke width instead of drawing right on `y = 0` / `y = height`.
- Remove pre-comma `0.2 ch` gap and expand `operator_space`: drop the extra leading space before `,` in `layout_box`, add ASCII operator spellings to `operator_space`, and emit a thin space between `Times` factors instead of a full cell.
- Fix `Style[..., Background -> Yellow]` dark-mode contrast: choose a readable dark foreground when an explicit light `Background` is applied without an explicit `FontColor` in dark mode.
- Fix `tex_identifier_bare` folding Greek to Latin: stop mapping `Α, Β, Ε, Ζ, Η, Ι, Κ, Μ, Ν, Ο, Ρ, Τ, Χ, ο` to ASCII Latin lookalikes if `expr_to_tex` is later used for export or `TraditionalForm`.
- Consolidate `thread_local!` statics to fit Android's TLS key limit: 
  - On Android Bionic, `PTHREAD_KEYS_MAX` is 128 per process (shared with Bionic, ART, and Chromium WebView), and Rust's `*-linux-android` targets allocate one `pthread_key_t` per `thread_local!` (no native ELF TLS or emutls on either `x86_64` or `aarch64`). `woxi` 0.5.0 declares 252 `thread_local!` statics across 182 blocks (187 `const`, 65 non-`const`), producing 387+ distinct `StaticKey` initializers in `libwoxi_jni.so` including dependencies and `std`. Evaluating enough distinct expressions in one process exhausts the pool and aborts inside `evaluateAll` with `fatal runtime error: out of TLS keys, aborting` (bypassing `catch_unwind` because `rtabort!` calls `libc::abort` directly, and never deleted by `clear_state()`). 
  - Consolidating `woxi`'s per-thread state into one (or a handful of) `thread_local!` state struct(s) fixes it on stable Rust for all Android API levels (`minSdk = 24`). Until then, `engine/build.rs` and `engine/src/tls.rs` work around it by wrapping `pthread_key_{create,delete}` and `pthread_{get,set}specific` via `-Wl,--wrap=...` inside `libwoxi_jni.so` to multiplex up to 4,095 keys onto a single real Bionic `pthread_key_t`.

## Line breaks, indentation and large outputs (deferred)

Small-screen layout still needs work beyond glyph facing and spacing: long expressions, nested calls, options, lists, matrices, fractions, sums and rules currently rely on horizontal scrolling or a single wide row. We need to add semantic line breaks, continuation indentation and vertical alignment, especially on phones with limited screen width.

The entry input and the output should preferably follow the same rules: a wrapped/indented multiline input (`Plot[Sin[x],` then `{x, -5, 5}]`, or a nested list/options block) should feel like the same layout system as a multiline typeset result (`Grid`, `MatrixForm`, fractions, nested lists, `Solve` rules). Today they are unrelated: the entry is a plain textarea (soft wrap only, no indentation or alignment) and outputs are Woxi SVGs laid out on one line (`.woxi-out-math` scrolls horizontally. Long lists and matrices stay one row).

This is hard to get right aesthetically in general: many expressions have no single natural break point, operator precedence and call nesting constrain indentation, and a phone has much less width than a desktop notebook. Expect heuristics with conservative fallbacks (keep an expression on one line when it fits), not a universal algorithm. When we start this work we may probe Mathematica's GUI with computer use to see its conventions for wrapping, indentation, operator alignment and matrix/list layout. Beware that Mathematica's GUI carries a lot of technical debt and desktop assumptions. It is a reference for the good ideas, not a target to imitate slavishly, and we may do better with phone-specific rules.

We also need a size policy for really large outputs: instead of rendering an enormous list, matrix, expression or graphic in full, show a cheap summary like Mathematica's large-output summary (type/shape/dimensions/byte size, a short preview of first/last elements, and an explicit "show all" / expand action). The summary must be cheap to compute and render, should not transfer/parse the full payload until the user asks to expand, and should preserve the complete value for copy/export or later expansion.

This needs agreement on thresholds and on what the engine sends (e.g. length/dimensions/byte size/truncated preview) before implementing. Today the engine sends every result in full. `MoleculePlot3D["caffeine"]` (a 5.2 MB static SVG / 5.6 MB JSON that stalls the WebView for seconds) is one example of why this matters.

## Other deferred features

- Rich outputs inside the input assistance sheet's About tab (wait until notebook typesetting matures)
- A more traditional math-serif look, paired with an output form toggle
