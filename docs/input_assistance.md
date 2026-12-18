# Input Assistance

Portrait phones only. Measured on the emulator (1080*2400 px, 440 dpi, 393*873 dp, WebView viewport 393*827) or in a host probe against the interpreter.

## Action bar

One row, one state, still 51 dp - it is the action bar's first page, so nothing moves:

```
| 1  Plot[Sin[x], {x, -5, 5},               |
*-------------------------------------------*
| Eval |       f, {x, min, max}        | ⌫  |  signature (opens/closes the Call card)
| Eval | Plot | Plot3D |PlotRange| +86 | ⌫  |  candidates, dimmed by status
| Eval | {x, 0, Pi} |{x, 0, 2*Pi}| ⚠ 1 | ⌫  |  iterator + an issue
| Eval |   False    |    True    | ⚠ 1 | ⌫  |  option value + an issue
| Eval |   myFunc   |     f2     | ⚠ 2 | ⌫  |  idle: defined functions + issues
```

- On the context page, `buildBar` sizes the grid dynamically (`repeat(N, 1fr)`): candidate and option rows have 4-6 equal buttons (including `+N`/`⋯`), value rows have 3-6, iterator rows have 3-5 (at most two iterator chips, no overflow key), and the default idle bar keeps 4 equal keys (5 with a warning chip). On the signature row (6 columns), Eval and Back each keep 1 column, any warning chip keeps 1 column, and the function signature spans the remaining columns (4 normally, 3 with a warning), because a signature is semantically different from a chip choice and can be long.
- Chip labels, 5- and 6-column pad keys, and signature labels shrink dynamically in `Keyboard.fitKeys` from their type-scale ceilings (down to `5.5 px` for chips and pad keys, `5 px` for the signature, see `docs/fonts.md` for the tier sizes and WebView minimum-font-size settings) instead of changing the column width or truncating (`FrameLabel`, `{x, -2*Pi, 2*Pi}`, `PlotPoints`, `AlignmentPoint` all fit and stay recognizable). Eval, Back, `+N`, `⋯`, and `⚠ N` never shrink. The signature shows the active slot in full and shortens the other slots to their first item (`{x}`), so the current argument is readable even for `Plot3D`. Pad keys are 44 dp high and action-bar keys 46 dp, closer to the 48 dp touch guideline.
- Signature shows the chosen form's slots with the current one highlighted. Tapping the signature opens the Call card on its Call page. Tapping it again closes the card (there is no separate argument-progress key: the highlighted slot already shows where the caret is in the form). The options row's sheet button (`+N` when some options are hidden, `⋯` when every unused option is already shown) does the same for the call whose options are being edited. Neither shows an arrow: every card-opening key opens the card on its page, switches to its page when the card is open on another page, and closes the card when that page is already shown. The Call card's heading is the function name alone. The highlighted slot row marks the current argument.
- Candidates show up to three names and always make 4, 5 or 6 equal buttons: Eval, 1-3 chips, the sheet button (`+N` when matches are hidden, `⋯` when every match is already shown. Both open the Matches tab), Back. A warning chip costs one chip slot, so with a warning the row shows at most two chips and still totals six at most. Names that are not implemented are dimmed, and a parameter of the definition the caret is in comes first with "parameter of this definition" (re-ranked per caret, even on a cached match list). When completion applies but has no answer, the bar shows the default action row instead of an empty one.
- Options start with the call's declared `Options[...]` and append any non-duplicate curated options that the interactive scene accepts (`mergedOptions` in `assist-inspect.js`, from `CURATED_OPTIONS` in `prototypes.js`), with names already written in the call filtered out. For heads where Woxi declares no `Options[...]` (`Plot3D`, `ContourPlot`, and other scene heads), the curated list ensures an empty options slot is not a dead idle row.
- A rule's empty value (`Frame -> |`, `PlotRange -> |`, `PlotStyle -> |`) is the value row: the option's declared default from `Options[f]` comes first when it is a plain symbol name (a boolean default also offers its counterpart), followed by a small curated table of safe values (`Automatic`, `All`, `Full`, `Red`/`Blue`/`Dashed`, `"Orthographic"`, ...). Typing an identifier in a value still completes, with the option's values ranked first. Accepting a value symbol (`Red`, `Dashed`, `Thick`) inserts the bare name, never `Red[]`, because the engine marks symbols that evaluate to a value or stand for a constant (`engine/data/value_symbols.txt` and `constant_symbols.txt`).
- Iterator offers up to two of the slot's examples when the caret is inside an empty `{}` in an iterator slot. Slot examples come from the validated docs examples of that form (see `docs/doc_extraction.md`), so `Table`'s `{i, max}` offers `{i, 5}` and other documented forms carry their own examples, while `Plot`'s iterator offers `{x, 0, Pi}` and `{x, 0, 2*Pi}`. A chip fills that pair (it replaces the `{}`, it is not inserted between the braces).
- Issues adds one amber chip (`⚠ 2`) when the engine found something in finished input (spelling, unsupported built-ins, syntax, and the registry's argument counts). A warning belongs to the text it was found in, so it disappears as soon as the text changes.

When idle, the bar shows up to two functions defined in the notebook (the newest definitions) in place of the fixed Plot/Solve keys one for one (with one definition the row is `Eval | myFunc | Plot | ⌫`), so the user's own vocabulary is one tap away and the default bar keeps four equal keys (five when a warning chip is shown).

The state is chosen by the caret's context, in this order: inside a string or a comment nothing applies. Inside a rule's value (`Frame -> {1, |}`, `Frame -> -`, `Frame -> T`) the value position wins: an empty value is the value row, an identifier being typed still completes (with the option's values ranked first), and a delimiter, sign or number leaves the bar idle. It never shows the options row again until the value ends at a comma. A name being typed is always completion (a `Fra` in a call's options slot completes `Frame`, it does not show option rows).

An argument that contains only the option prefix is the options slot: the caret is past the form's slots (or in an `options`-role slot. Generated forms currently omit explicit options slots), or the head has no generated form but Woxi declares options (or the head has curated interactive-scene options) and the caret is past its finite arity, or far enough past the minimum when the arity is open-ended. The current argument must be empty apart from the prefix. `Plot[..., 1 + |]` is an expression in the options position, not a new option, and a numeric literal such as `1|` is not an option prefix either.

An empty iterator `{}` is the iterator row. Any other caret inside a call is the signature. Outside a call the bar is idle. `Assist.contextFor` is the one place that decides this. Variant choice counts positional arguments only: an option after a two-argument form (`Solve[x^2 == 1, x, |]`) is the options slot of the two-argument form, not the three-argument `domain` overload.

The requests that fill a state (completion, options, diagnostics) never switch it. A late answer is applied only while the caret still asks for it: a completion list is dropped when the prefix is no longer before the caret, an options answer when the caret moved out of the options slot, and a warning is dropped when the text changed. A repaint from a late warning (`refreshBar`) follows the same context decision, so a warning arriving while the iterator row is showing adds its warning chip to that row instead of turning it back into the signature.

## The bar and the menu

The bar is the keyboard's first pages. Every page uses an equal-width grid (`repeat(N, 1fr)`): the fixed pages (cell and text) have 4 equal keys each, and the context page sizes to the active row (4-6 for candidate/option rows, 3-6 for value rows, 3-5 for iterator rows, and 6 columns on the signature row where the signature spans 4 columns, or 3 beside a warning). The menu is the sheet behind the Menu button: the split follows the notebook apps, the toolbar holds what is used while writing a cell and the menu holds what changes the whole notebook or is rare.

| Bar page | Keys | Why there |
|---|---|---|
| 1 (context) | Eval, the function chips / signature, `⌫` | every keystroke updates it |
| 2 (cell) | Undo, Redo, Insert, Delete | no keyboard shortcuts on a phone. Insert and Delete are the two cell edits, next to each other |
| 3 (text) | Cut, Copy, Paste, Format | selection edits, plus normalizing the entry |

The clipboard keys read and write the Android clipboard, the same one the hardware Ctrl+C/X/V use: the bridge is an access path (the Web clipboard APIs need permissions and user activation a WebView does not reliably give), not a second clipboard.

| Menu | Why not the bar |
|---|---|
| `New notebook`, `Notebooks...`, `Import notebook...`, `Export notebook...` | file-level, rare. Notebooks live as autosaved `.ipynb` files in app-private storage (with Rename and Delete inside `Notebooks...`). Import and export use the Android Storage Access Framework (see `docs/autosave.md`) |
| Evaluate notebook | JupyterLab Run > Run All / Mathematica Evaluation > Evaluate Notebook: notebook-wide, slow, done once |
| Format notebook | the notebook-wide counterpart of the bar's Format |
| Go to definition | navigation, used occasionally. The About card also has a tappable "defined in entry N" for user-defined (non-builtin) symbols (plain text when shadowing a builtin) |
| Duplicate entry, Clear entry, Clear notebook | they create or wipe a whole cell or the notebook (JupyterLab has Create/Delete cells in Edit, not the toolbar). Clear notebook is red like the Delete key and keeps the file name |

Four keys is still why Undo/Redo/Insert/Delete is the cell page: a fifth key would land in a second row that is clipped.

Every fixed page is defined in `keyboard-pages.js`'s `BARS`. Page 1 is the context page: the assist stores its keys on the `Keyboard` instance (`setBarKeys`) and `buildBar` reads them. `BARS` keeps the idle fallback shown before the assist binds. Page 2's buttons do not change, only their state: the app answers `handlers.keyState` with `dim` for Undo/Redo when the entry's history is empty, and `refreshKeyStates` rewrites the classes of the buttons on screen without replacing them (a button that disappears under a finger never fires its click).

The cell and text pages are one-shot commands: after Undo/Redo/Cut/Copy/Paste/Format, a new or deleted entry, focusing another entry, or any typing (pad key or hardware keyboard), the bar returns to the context page. Swiping to page 2 or 3 therefore cannot leave typing without its signature, completion and warning row.

## Assistance sheet

Four tabs, opened by the sheet button (`+N`/`⋯`, Matches page), the function signature or the options row's `+N`/`⋯` button (Call page), or the warning chip (`⚠ N`, Issues page). Every card-opening key opens the card on its page, switches to its page when the card is open on another page, and closes the card when that page is already shown:
- Matches - the long list, with description, status and documentation category per row.
- Call - the call being edited: the form in use with one row per slot, its role and the example arguments from the validated docs examples (tapping an example replaces that slot. A repeatable iterator form extends to additional iterators). The current argument's name and its example chips sit inside a thin accent-blue frame, and the name is blue to match the highlighted slot in the signature button. `Insert skeleton` stays outside that frame so the current argument and the all-arguments action are visually distinct. When a head has more than one form, every form is listed with the active one marked (tapping another switches form), followed by `Insert skeleton`, validated Woxi doc examples for the head (tapping replaces the entire entry and evaluates it), and the head's options (already-set ones marked. Tapping one appends it to the call's options region. While an option name is being typed in the call's options slot, the list narrows to options containing that text).
- About - the read-only reference card for a symbol after running code: status (`implemented`, `partially implemented`, `not implemented`, `not supported`), attributes spelled out (`HoldAll` -> "arguments are not evaluated"), arity when Woxi has it, the manually written Woxi documentation page (sections, paragraphs, lists, and non-clickable examples with their documented output), and the entry that defines a user symbol. The metadata description is used only when the page has no documentation prose. There is no documentation URL, no insert skeleton, no separate generated option list (the page's own Options section is part of the documentation), and no clickable form/example/option input shortcuts in this card: those belong to the Call card and the bar.
- Issues - spelling (`Replace with Plot`), unsupported built-ins, argument-count mismatches (`Sin` -> "`Sin` expects 1 argument, got 0") and syntax errors with a short actionable message. Rows are in source order and tapping one selects its range in the entry and closes the sheet, so the problem is brought into view. Nothing is shown while the entry is unfinished.

The Call card's `Insert skeleton` replaces the call it describes with the skeleton of its head (`Plot[Sin[x], {x, 0, 1}]` -> `Plot[f, {x, 0, Pi}]`, first placeholder selected). The About card is a read-only documentation view with no input shortcuts.

The sheet includes a top pill drag handle (`.woxi-sheet-handle`) and supports swipe-down-to-dismiss from either the handle or header (`attachSheetDrag` in `sheet-drag.js`, threshold `clamp(25% height, 56px, 100px)` or flick `>= 24px` at `>= 0.45 px/ms`, preserving horizontal tab scrolling), tapping the dimmed scrim, or tapping the top-right `Close` button (which closes the card from any page and from states reached by typing while the card is open).

## Function buttons

Every key and chip whose label is a Wolfram function does the same two things, whether it sits on a pad page, in the action bar or in the completion row:

| Gesture | No selection | Selection |
|---|---|---|
| Tap | insert the call with empty brackets, caret inside (`Integrate[]`) | replace the selection with the same |
| Hold | insert the call with every slot named, wrapping the operand to the right of the caret (`Plot[Sin[x], {x, 0, Pi}]`) | wrap the selection (`Plot[x^2, {x, 0, Pi}]`) |

Details that keep it predictable:
- Chips also replace the name being typed on both presses. A pad key leaves the text before the caret alone. With a selection, the chip replaces the typed name and the selection.
- "The operand to the right" is a function call, an identifier, a number, a string or a bracketed group, measured by bracket matching. Nothing to the right means the placeholders stay and the first one is selected. The left side is never guessed: selecting it is the way to wrap it (`x + 1 // N` is the usual composition).
- No argument shape lives in a key. The tap always inserts `Name[]`. A key marked `call` only says that the tap is a call. The arguments a function needs come from the generated help data (`engine/data/help.json`, see `docs/doc_extraction.md`. Arity-derived fallback forms for undocumented symbols), so a chip, a pad key and the sheet's insert skeleton cannot disagree.
- A function whose arity is exactly zero (`NotebookDirectory`, the Mathieu group symbols) cannot wrap anything: the hold falls back to the tap, so `NotebookDirectory[]` is inserted with the caret after the brackets and the text to the right is left alone.
- Constants and literals keep the tap meaning on hold. `Pi`, `E`, `Infinity`, `Full`, `Center`, `Top`, `TraditionalForm`, `$Name`, a session variable or an iterator chip such as `{x, 0, Pi}` are values, not calls. Holding them does nothing extra. Keys without `call` (those that insert a fixed string) behave the same way.
- An option symbol is a name, not a call. Accepting `Axes` inserts `Axes`, never `Axes[]`. In a call's options region it inserts `Axes -> ` instead (the same edit as the options row's chips). The engine marks option symbols from `engine/data/option_symbols.txt`, generated from Woxi's own `Options[f]` declarations, so it can tell `Axes` from `Sin` even when the caret is not in a call. A zero-argument function still gets its brackets (`NotebookDirectory[]`), because `[]` is what makes it evaluate. Value symbols (`Red`, `Dashed`, `Thick`, `Thin`, ...) and symbolic constants (`Pi`, `True`, `Full`, `Large`, `TraditionalForm`, ...) are likewise bare names: the engine marks built-in symbols that evaluate to a value in `engine/data/value_symbols.txt` and the curated constants in `engine/data/constant_symbols.txt`, so accepting `Red` inserts `Red` and `Pi` inserts `Pi`, not `Red[]`/`Pi[]`, and holding them does nothing extra.
- A hold with no second action is performed on release, as the tap it is. Performing it while the finger is still down looks the same to the user but not to the WebView: the end of the gesture takes the focus and the caret away from the text the press just placed (`Sin` on an empty entry, `Plot`'s selected placeholder).
- Letters, digits and operators are not function buttons. They insert their label, and letter keys that carry a variant (`alt` / `shiftAlt`, shown as a dim top-right hint) insert that variant on hold (consuming one-shot Shift). A delimiter pair (`( )`, `[ ]`, `{ }`, `" "`) wraps a selection - `(x + 1)` from a selected `x + 1` - which is what a bracket key is for.

The keyboard handles presses with delegated pointer events on the pad and action-bar surfaces (touch, pen and mouse), with pointer capture on the surface and `touch-action: none`. A press fires the hold after 380 ms, cancels the pending hold on 10 px of movement (so a flick is still a flick), and turns a drag past 26 px into a page slide. The tap runs on release, and a hold that wrote its second action suppresses the tap and hands release to `onHoldRelease` (which restores the entry's focus). A pointer stream that disappears without a pointerup (`lostpointercapture` or `pointercancel`) resets the surface instead of wedging it. A synthesized click with `detail` 0 (accessibility activation) still presses the key.

## Keyboard pages

Nine pages of four key rows each, defined in `keyboard-pages.js`: `math` is the home page (digits, arithmetic, `x`, `y`, `Pi`, the five common function keys, `( )`, `,`, `.`, `=`, and the right-caret key). Up from `math` is `letters` and then `greek`. Down is `plot` and then `linalg`. Left is `functions` and then `algebra`. Right is `symbols` and then `data`. Every horizontal-axis page swipes up to `letters` and down to `plot`, and every vertical-axis page swipes left to `functions` and right to `symbols`.

Columns are semantic families that stay aligned across pages: `math` column 1 `Sin / Cos / Tan / Log` continues as `functions` column 1 `ArcSin / ArcCos / ArcTan / Log10`, and `math` column 6 `/ * - +` continues as `symbols` column 1 `/ * - +`.

`functions` holds the elementary numeric functions (`N`, `Abs`, `Exp`, `Gamma`, complex, rounding, extrema, binomial) and constants (`E`, `I`, `Infinity`, `*Degree`).

`algebra` holds solving (`Solve`, `NSolve`, `DSolve`, `NDSolve`), calculus (`D`, `Integrate`, `NIntegrate`, `Limit`), sums/series (`Sum`, `Product`, `Series`, `Residue`), paired rewriting columns (`Simplify`, `Expand`, `Factor`, `Together` beside `FullSimpl` for `FullSimplify`, `ComplexExp` for `ComplexExpand`, `TrigReduce`, and `Apart`), and inequalities/roots/optimization (`Reduce`, `FindRoot`, `Minimize`, `Maximize`).

`data` sits right of `symbols` in six columns for standalone data, statistics, probability and session tools: lists (`Table`, `Range`, `Length`, `Sort`), summaries (`Total`, `Mean`, `Median`, `StdDev` for `StandardDeviation`), data & fitting (`Tally`, `Quartiles`, `Correl` for `Correlation`, `Fit`), random sampling (`RandInt`, `RandReal`, `RandSample`, `RandVar`), probability (`PDF`, `CDF`, `Expect` for `Expectation`, `Prob` for `Probability`), and session/formatting tools (`Clear`, `TeXForm`, `Rationalize`, `Timing`).

`plot` sits below `math` in five columns: curves/surfaces (`Plot`, `Plot3D`, `ParamPlot` for `ParametricPlot`, `ParamPlot3D` for `ParametricPlot3D`), polar/data/charts (`PolarPlot`, `ListPlot`, `MatrixPlot`, `Histogram`), contours and fields (`ContourPlot`, `ContourPlot3D`, `DensityPlot`, `VectorPlot`), scene/graphics/graphs (`Show`, `Graphics`, `Graphics3D`, `Graph`), and audio/interactive (`Play`, `ListPlay`, `Spectrogram`, `Manipulate`).

`linalg` sits below `plot` in six columns, pairing standalone linear algebra and vectors on the left (`Det`, `Inverse`, `Transpose`, `MatrixForm`, `RowReduce`, `LinearSolve`, `NullSpace`, `Norm`, `Eigensystem`, `MatrixPower`, `SVD`, `Cross`) with concise-output number theory and combinatorics on the right (`FactorInt` for `FactorInteger`, `Prime`, `NextPrime`, `ContFrac` for `ContinuedFraction`, `GCD`, `LCM`, `PowerMod`, `ChineseRem` for `ChineseRemainder`, `BaseForm`, `EulerPhi`, `PartitionsP`, `Multinomial`). Abbreviated labels across `algebra`, `data`, `plot`, and `linalg` carry `head` so both tap insertion and hold-to-insert skeleton lookup use the full Wolfram symbol name.

`letters` is a 4x10 QWERTY layout with symmetric Shift keys at the ends of row 3, `,` to the right of `m` (Shift gives `_`), unpaired `[` `]` to the left of the six-cell centered space bar (Shift gives `{` `}`), and `←` `→` caret keys to its right. Long-press inserts standalone Latin-derived math letters (`d` -> `ð`, shifted `D` -> `Ð`, `h` -> `ℏ`, `l` -> `ℓ`, `o` -> `∅`, `p` -> `℘`, shifted `I` -> `ℑ`, shifted `R` -> `ℜ`).

`greek` sits above `letters` in eight columns: rows 1-3 arrange all 24 Greek letters in alphabetical order (`α`-`ω`, Shift gives `Α`-`Ω`), with variant forms on long-press (`ε` -> `ϵ`, `θ` -> `ϑ`, `κ` -> `ϰ`, `π` -> `ϖ`, `ρ` -> `ϱ`, `σ` -> `ς`, `υ` -> `ϒ`, `φ` -> `ϕ`, `ω` -> `℧`). Row 4 pairs symmetric Shift keys around archaic Greek (`ϝ`/`Ϝ`, `ϛ`/`Ϛ`, `ϟ`/`Ϟ`, `ϡ`/`Ϡ`) and Hebrew (`ℵ`/`ℷ`, `ℶ`/`ℸ`).

`plot` uses five columns, the word pages (`algebra`, `functions`, `data`, `linalg`) six, `math` and `symbols` seven, `greek` eight, and `letters` ten. Every page keeps four rows, so swiping never changes the keyboard height.

`symbols` is a composition palette: its seven columns are single-character bases (`/ * - +`, `= : ; !`, `< > & |`, `@ ~ # ^`, `_ ? ' .`, the pair keys `( )` `[ ]` `{ }` `" "`, and `\`, `$`, `%`, the precision mark). A multi-character Wolfram operator is typed by tapping its characters in order (`-` `>` for `->`, `:` `=` for `:=`, `=` three times for `===`, `/` `.` for `/.`, `@` `@` for `@@`, `/` `@` for `/@`, `;` `;` for `;;`, `/` `;` for `/;`, `<` `|` `|` `>` for `<| |>`). Double-tapping `[ ]` gives `[[|]]` for Part because the pair inserts `[|]` with the caret inside. The backslash sits at the top right, symmetric with `/` at the top left. Comma is not repeated on `symbols` (it composes with nothing. Comma is on `math` and `letters`, and period is on `math` and `symbols`).

## Backspace

Backspace (`⌫`) deletes one character, or a whole empty pair (`()`, `[]`, `{}`, `""`, `<||>`) when the caret sits inside it: `Integrate[]` collapses to `Integrate` in one tap, so a call key doubles as a name key.

The `←` (on `letters`) and `→` (on `math` and `letters`) keys move the caret one character left or right (a selection collapses to its start or end), clamped to the text bounds. They have no skip-over or bracket awareness. The `[ ]`, `{ }`, `( )` and `" "` pair keys live on the symbols page (`( )` is also on the math page), and the math page has no bracket key, so moving out of an auto-inserted closer is just `→`. The keys that show symbols rather than Wolfram text - Backspace (`⌫`), `←`/`→`, Shift (hollow one-shot, filled locked), Enter and Space - draw their icons as SVGs from one 24x24 grid, so they share stroke width, size and centering across fonts and devices.

## Where the caret is

The caret is the textarea's own, drawn by the WebView. The app does not draw a second one. Two Android facts decide whether it is visible:
- A caret is drawn only while the window has the focus, and a WebView takes the window focus only when a finger lands in it. A notebook that has just opened - or one whose menu, sheet or file picker has just closed - can have a focused textarea (`document.activeElement`) and still show no caret at all. `focusInput` (called by `focusEntry`) therefore asks the shell for the window focus (`nativeSend("focusWebView")` over `window.WoxiBridge`, handled via `WebView.requestFocus()`) whenever it is missing, at boot and after a notebook is opened, so the caret is there before the first tap in the text.
- Pressing a control gives that control the DOM focus, and a focused button draws no caret. Every key, every sheet row and the Menu/Options buttons cancel the press's default action (the `keepFocus` helper, or the same listener written into each key), so the entry keeps the focus while the user types, opens a sheet or accepts a suggestion. `closeSheet` gives the focus back when something else took it (the native file picker, a window switch).

With the focus kept, the field's own selection is the source of truth for the bar, for every key and for copy/cut. A caret moved with the handle and a range dragged over text are the same native selection the next key replaces or wraps, exactly as native typing would, and a tap in the textarea and a key press act on the same caret.

Two mechanical details make that hold:
- A caret-handle drag fires `selectionchange` and nothing else. No click, no keyup, no `select`. The app therefore listens on the document, records the new selection on the entry and refreshes the bar (coalesced at 40 ms, so a drag is one refresh at the end rather than sixty in flight).
- A command writes the value and then places the caret, which the native code does not follow: a caret below the last visible line of a capped field would sit outside the box, in a field scrolled to its start. `revealCaret` recycles the focus (blur, then focus - without `preventScroll`, which cancels the scroll inside the field too) after the value has grown, and only for a focused field whose content overflows, so a caret that is already on screen stays put.

A field can still lose the focus on purpose: a plot drag or a `Manipulate` slider owns the finger. Every entry keeps its own `selStart`/`selEnd`, updated on `selectionchange`, `input` and every programmatic edit, and the next key or command gives the field the focus back (`focusInput`) before it edits, so the caret reappears where the text went. A rebuilt entry (open, restore, or `rebuild`. Inserting, deleting, and duplicating only add or remove a single entry DOM node without rebuilding siblings) puts its stored selection back, so rebuilding no longer drops the caret at the end of the text.

One reader (`selectionOf`) serves every path that inserts, deletes, copies or accepts, so those cannot drift apart again. A function key or a suggestion replaces a selection on a tap and wraps it on a hold, which is why the bar can happily show completion for the text before a selection (`sxyz` with `xyz` selected completes `s`).

Requests carry the caret they were computed for, not a fresh read when the answer is due: a drag can move the caret while a completion waits out its 50 ms debounce, and a reply for another position would describe the wrong text.

## Undo/redo

Programmatic edits (keys, accepted suggestions, auto-closed brackets, skeletons) are invisible to the textarea's own undo stack, so the app keeps one per entry: 100 steps, and one step is one word of the expression - an identifier, a number, an operator, or one structural edit (a chip, a skeleton, a bracket pair). A backspace run undoes word by word.

A step ends at:
- a separator character (whitespace, `,` `;` brackets/angle brackets, `+ - * / ^ = ! & | @ # : ' " ~ ? %`), so typing `x+1` gives `x+` and `1` - identifier characters (`_`, `$`, `` ` ``) are not separators, so `x_`, `$Name` and ``Ctx`Name`` stay whole.
- a pause (700 ms), which is a new thought.
- a caret jump: a key pressed somewhere other than where the last step ended starts a new step.
- a kind change: typing, deleting, and a structural edit never merge with each other.
- a selection: replacing one is always its own step.

The snapshot also keeps the selection it replaced, so undo puts a replaced selection back (as VSCode does). Redo does the same in reverse. `Undo` and `Redo` live on bar page 2 and are dimmed when there is nothing to undo or redo respectively - the state comes from the app's own stack, which is exact, because every edit on this keyboard goes through it (a hardware keyboard's edits are captured by `beforeinput`. A native history event from the WebView is canceled and routed to the same stack).

Why not the browser's stack? Every in-app key writes the textarea's value from script, which the browser's undo stack does not see at all. It also dies with the textarea on a full notebook rebuild (open, restore, or reload/rebuild), and it exposes no `canUndo`/`canRedo` for the bar's dim state. The hardware shortcuts are routed to this stack instead (see Hardware keyboard), so the field never has two histories.

Why not the editor models? VSCode pushes an undo stop from every cursor-moving command (`pushStackElement` in `coreCommands.ts`), so a typing run between caret moves is one step. Vim groups per typed command (`:help undo-blocks`), which for `i ... Esc` is the whole insert. Both are tuned for a keyboard and a large file. Here every key is an explicit tap on a short expression, and the common repair is "undo the last name/number I tapped", so the step is the word. `Ctrl-G u`-style finer control has no key on this keyboard. A shorter pause is the way to ask for a smaller step.

## Hardware keyboard

The notebook editor never opens the Android soft keyboard. The shell's WebView returns no `InputConnection` while the editor owns the focus (`MainActivity` gates it with an `imeAllowed` flag. `inputmode="none"` alone was not enough: an IME/hardware key injection still brought Gboard up over the in-app pad). Hardware key events still reach the WebView and edit the entry (a physical keyboard works without showing Gboard), and the caret, the selection, the assist bar and the clipboard are the native ones, so the two input methods interleave freely: a letter typed after the `Sin` key lands inside `Sin[]`, and an in-app key pressed while Shift+arrows made a selection replaces that selection exactly like a tap.

The Rename notebook sheet is the one text field that enables the connection: focusing `.woxi-sheet-input` sends `setImeAllowed` (`enabled: true`) over `window.WoxiBridge`, Gboard opens for the name, and blurring or closing the sheet sends `enabled: false` to hide it again and restore editor focus.

| Key | What it does |
|---|---|
| characters, Backspace/Delete, arrows, Home/End | native editing. Edits are recorded by `beforeinput` into the app's history (coalescing typed characters and deletions by word within 700 ms like in-app keys. Pastes stay their own step), so the bar's Undo/Redo stay exact. A native history undo/redo is canceled and routed to the app's stack, never applied twice |
| Enter | the Eval key (`submitActive`) |
| Ctrl+Z / Ctrl+Shift+Z / Ctrl+Y (or Meta) | the app's Undo/Redo, so there is one history |
| Ctrl+A / Ctrl+C / Ctrl+X / Ctrl+V | native editing, on the same Android clipboard as the bar's Cut/Copy/Paste |
| Tab / Shift+Tab | kept in the entry: a focused key draws no caret and swallows the next letter |
| Escape | closes the sheet on top (the assistance sheet first, then Menu/Options), like Android's Back |

A modal sheet (Menu, Options) blurs the entry while it is open, so a physical keyboard does not edit the hidden entry behind it. Escape closes the sheet on top. The assistance sheet is deliberately not modal to typing: its list filters as the entry changes.

What is not the same as the app keyboard:
- The bar's Delete deletes the entry. The hardware Delete deletes the next character, as in any text field. (The hardware Backspace is the bar's `⌫`.)
- A physical `Sin` types the letters. It does not insert the call. The completion bar offers `Sin[]` as it does after app-key typing.
- Shift and Caps Lock are the platform's: they do not light the app keyboard's Shift key and do not change what its keys insert. The app's `letters` and `greek` pages keep their own one-shot/locked state.
- Shift+Enter is not intercepted (the app keyboard's newline key is `⏎` on the `letters` page), so the field inserts a newline where the WebView reports the Shift modifier. Enter alone evaluates.
- The math editor has no IME connection, so IME composition (CJK input, predictive text) only applies in sheet text fields such as Rename. Those fields use the browser's own undo history.

## Identifier matching

The matcher is tiered, because a phone bar shows three suggestions and a sheet shows a page: the order decides whether the feature helps or gets in the way. VSCode's fuzzy scorer and fzf's boundary bonuses were the reference, but Wolfram names have one useful structure - CamelCase words - and that is what the tiers exploit.

| Tier | Query | Example | Why |
|---|---|---|---|
| 0 | exact name, any case | `sin` | `Sin` |
| 1 | prefix | `Plo` | `Plot`, `Plot3D`, ... |
| 2 | CamelCase initials, closest initials first | `PP` | `PlotPoints` before `PrimePi` |
| 3 | substring at a word start | `Range` | `PlotRange`, `DataRange` |
| 4 | abbreviation of whole words: the query splits at its capitals and each piece must start a word, skipping letters inside it | `Rng`, `PltRng`, `pts` | `Range`, `PlotRange`, `...Points` |
| 5 | substring anywhere (last resort) | `otran` | `PlotRange` |

Within a tier, ties break by call-option priority, plain names before ``Context`Symbol``/`$Name`, session symbols, names already used in the notebook, and then the frequency prior: Woxi's registry sorts its symbols by how fundamental they are (`List` 1, `Rule` 2, `Times` 3, ... `Plot` 21, `Sin` 22), which is the closest thing to a usage count it has. The engine vendors that table (`engine/data/functions.csv`, copied verbatim, only the `name` and `rank` columns are read) and bands it: ranks 1-99 share band 0, then one band per thousand, and unranked names come last. So `pts` gives `PlotPoints`, not `PetersenGraph`, and `ListP` gives `ListPlot` before `ListPlay` - both are the registry's answer, not a guessed popularity list. Within the same band and match quality, a shorter name wins (`Integer` before `IntegerQ`), then implemented before unimplemented, then alphabetical order. Frequency is what keeps `Int` on `Integrate` rather than `Integer`.

Noise rules, each of which came from a query that went wrong:
- Substrings need three characters. Two letters are everywhere: `pl` appears inside every `...Plot` name, and `pp` inside `Append`. Abbreviations also start at three characters, so `si` is a prefix query (`Sin`, `Simplify`, ...) rather than every word that starts with S and contains an i later. Two-letter CamelCase initials (`PP`) and prefixes (`Pl`, `S`) still answer through their own tiers.
- An abbreviation must start words. `pts` reads `...Points` or `Petersen`, but it cannot pick letters across word middles, which is what a plain fuzzy subsequence does and what made `Plo` return 400 names.
- The weakest tier (a mid-word substring) is a fallback. It appears only when the sharper tiers leave fewer than three candidates, so typing a prefix never grows a mid-word tail. Whole-word abbreviations such as `Rng` are sharp and are always candidates.
- Rare names need a specific query. Names in the tail of the registry (rank 3000 and beyond), and unranked names longer than 20 characters, are matched only when the fragment is four characters, is the exact name, or abbreviates every word (`RngFlt`), or when the notebook already uses the name. A session symbol is never hidden by this rule: it is the user's own vocabulary, however long. Three letters then stay quiet - `Ran` gives `Range`, `RandomReal`, `RandomColor` without `RangeFilter` - while `Rang` or `RngFlt` still reach it.
- "Already used" reflects the current notebook. The frontend sends every entry with a typing-help request, the engine tokenizes the notebook only when its text changed, and a name removed from the notebook loses the boost again.
- Package-qualified names and system variables last. ``Context`Symbol`` and `$Name` are real, but they are not what a phone user is typing. They stay in the sheet, after the plain names of the same tier.
- In a call's options region, that call's own options come first. The frontend knows when the argument is only the option prefix (or an empty options slot - the same context that shows the options row) and sends the head and the options already written with the completion request.
- The engine asks Woxi for `Options[head]` (cached for builtins, invalidated by an evaluation) and breaks ties inside the tier: an option the call does not name yet, then one it already names (repeating it is legal but rarely intended), then everything else. A better match still wins, so an option cannot outrank the name actually being typed, and the rare-name gate is skipped for options - the call has already said they are valid here. `Options[f]` is the only per-function option data Woxi ships, and its coverage is uneven (`Plot` declares about sixty, `Plot3D` declares none), so the boost only applies where Woxi knows the options.

Results on the device, which is how the rules were tuned:

| Typed | First suggestions |
|---|---|
| `sin` | `Sin`, `Sinc`, `Sinh` |
| `Tbl` | `Table`, `TableForm`, `ParallelTable` |
| `manip` | `Manipulate`, `Manipulator`, `ManipulateVideo` |
| `Dens` | `DensityPlot`, `DensityPlot3D`, `DensityHistogram` |
| `Plt` | `Plot`, `ListPlot`, `PlotRange` |
| `PP` | `PlotPoints`, `PrimePi`, `PolarPlot` |
| `pts` | `PlotPoints`, `StreamPoints`, `FourierParameters` |
| `ListP` | `ListPlot`, `ListPlot3D`, `ListPointPlot3D` |
| `Vec` | `VectorQ`, `VectorPlot`, `VectorAngle` |
| `Int` | `Integrate`, `Integer`, `IntegerQ` |
| `Rng` | `Range`, `PlotRange`, `DataRange` |
| `Rng` with `RangeFilter` used earlier in the entry | `RangeFilter`, `Range`, `PlotRange` |
| `Ran` / `Rang` | `Range`, ... / `Range`, `RangeFilter`, `PlotRange` |
| `Fr` inside `Sin[` | `Frame`, `FreeQ`, `Framed`, `FrameLabel` - no options context, so no boost |
| `Fr` in `Plot[Sin[x], {x, -5, 5}, ` | `Frame`, `FrameLabel`, `FrameStyle`, `FrameTicks`, `FrameTicksStyle`, then `FreeQ` |
| `Fra` after `Frame -> True, ` | `FrameLabel`, `FrameStyle`, `FrameTicks`, `FrameTicksStyle`, then `Frame` (already set), then `Framed` |
| `Frame` after `Frame -> True, ` | `Frame` (an exact name still wins), then the other options |
| `As` in `Sum[i, {i, 1, 10}, ` | `Assumptions` (a `Sum` option) first |

The remaining ambiguity is between neighbors of the same band (`Integer` versus `Integers`, `Contours` versus `ContourPlot`), which length, implementation status, or alphabetical order settles. That is a coin flip, not a wrong answer.

## Help data

Call forms, slot roles, slot examples, validated examples and the manual documentation body are not curated in this repository. `engine/data/help.json` is generated from the pinned Woxi documentation (tag `v0.5.0`) by `tools/gen-help-data.py`, validated with the pinned Woxi parser and interpreter, and served by the engine through `prototypes_request` (all forms) and `inspect_request` (a head's forms, validated examples and documentation blocks).

`docs/doc_extraction.md` describes the source, extraction rules, validation, fallback for undocumented builtins, and how to regenerate. The only tables left in `prototypes.js` are app-policy choices: which options keep the interactive scene renderer live (`CURATED_OPTIONS`) and which option values are safe one-tap chips (`OPTION_VALUES`). Value-versus-call classification comes from engine metadata (`engine/data/value_symbols.txt` and `constant_symbols.txt`).

Variant choice counts the positional arguments of the whole call (even when the caret is in an earlier argument), picks the largest documented form that fits (else the smallest), and compares typed arguments with each same-arity form's slot roles and iterator element counts. A form marked repeatable (Table's multi-iterator form) extends to calls with more iterators, synthesizing `{k, min, max}`-style slots from the typed iterator shapes (or the next placeholder on a trailing comma) with no invented examples.

A trailing comma continues into a longer documented form only when the next slot is a concrete typed shape (number, iterator, data, list). An untyped slot (`expression` or `symbol`) stays the options slot of the completed form (`Solve[x^2 == 1, x, |]`). The Call card lists every form with the active one marked. Roles are shapes, not types: `expression`, `iterator`, `option`, `options`, `number`, `data`, `list`, `symbol`.

## Session awareness

- Parameters of the definition the caret is in lead the completion list. `definitions_request` sends every entry's text once (debounced) and answers, per entry, each definition's name, kind, character range and the pattern names on its left-hand side (parsed with Woxi's own parser, so `f[x_, y_]` gives `x` and `y`). The cached match list stores the unranked base answer and applies parameter (and option-value) ranking per caret, so moving the caret between two places in the same entry that share a prefix still ranks the active definition's parameters first.
- When the bar is idle, the two most recently defined functions of the notebook replace the fixed Plot/Solve keys, so a user symbol is one tap from the bar.
- Session symbols already come from the engine (`get_defined_names`), so a function defined three entries up completes with no extra work. The notebook's used vocabulary includes session symbols as well as builtins, so a user-defined name that appears in the text gets the same "used" boost. The About card adds "defined in entry N" when it can see the definition.

## Diagnostics

`diagnostics_request` runs Woxi's own analysis (`lsp::analysis`), in-process, plus the registry's argument-count check:
- gating: the engine reports `status: incomplete` and returns no items for unfinished input, so a half-typed call never turns amber. A rule with no value before its closer (`Frame -> ]`, `(1 + )`) and an operator followed only by closing brackets are unfinished too. `diagnostics_request` carries the caret (`cursor_pos`): a call that still has fewer positional arguments than its declared minimum and contains the caret (`Sin[]` right after tapping a function key, `Plot[Sin[x]]` while the range is still to be typed) gets no arity warning. `&` is postfix Function, not a trailing infix operator waiting for an operand, so a finished pure function (`#^2 &`, `Plott[#] &`) is complete and gets diagnostics.
- debounce: 350 ms after the last keystroke, only when the text changed.
- kinds: `spelling` (with a `fix` edit built from `spelling_suggestion`, e.g. "`Plott` is not a known symbol; did you mean `Plot`?" and a "Replace with Plot" button), `unsupported` (a built-in Woxi does not run: "`Name` is not implemented in Woxi yet" or "`Name` is not supported by Woxi"), `syntax` (short actionable messages derived from Woxi's error range and token stream, never its grammar rule names: missing function name before `[`, unmatched or mismatched brackets, unexpected operators such as `*` after `+`, missing operands, or "Invalid syntax".
  - The row does not say "here" because tapping it selects the issue's range), and `arity`: a closed call whose positional argument count is outside Woxi's declared arity for the head (`Sin[]` -> "`Sin` expects 1 argument, got 0", `Sin[x, y]` -> "`Sin` expects 1 argument, got 2", variable forms "expects at least/at most N arguments, got M"). Option rules such as `Frame -> True` are not positional arguments, positional rules such as `Limit`'s `x -> x0` still are. Rows show backticked symbol names as inline code and are ordered by position in the entry.
- ranges: every item carries a UTF-16 `range` in the entry. Tapping an Issues row selects that range and closes the sheet.
- pull-only: the engine never pushes, because a push would interrupt an edit.

## Protocol

Eight messages, one envelope (`{msg_type, content}` in, `{msg_type, status, content}` out), all history-neutral. Offsets crossing the bridge (`cursor_pos`, definition ranges and diagnostic fix ranges) are JavaScript UTF-16 code-unit offsets. The engine converts them to and from the byte offsets Woxi's parser uses:

| Message | Answer |
|---|---|
| `complete_request` | matches, cursor span, `metadata.total`, and per-item metadata (under `metadata._jupyter_types_experimental` and `metadata._woxi`): `docstring` (description), `category`, `status`, `type` (`function`/`variable`), `arity` when Woxi knows it, `option` (an option symbol such as `Axes`), `callOption` (an option of the call in context, which accepts with `->`) and `value` (a built-in symbol that evaluates to a value/directive such as `Red`, inserted bare). In a call's options region the request also carries `context_head` and `context_used`. The engine probes `Options[head]` (cached for builtins) to rank that call's options first. `notebook_codes` carries every entry, so "used in the notebook" follows the current text instead of accumulating names from earlier requests. The engine caches symbol tokens per entry so one changed entry re-tokenizes only that entry. Session symbols that shadow a builtin appear once |
| `inspect_request` | under `metadata._woxi`: `found`, `name`, `category`, description, `status`, attributes, arity, `optionDefaults`, `forms` (docs-derived or arity fallback), `examples` (validated doc calls) and `documentation` (manual Woxi page blocks) |
| `is_complete_request` | `complete` / `incomplete` / `invalid` |
| `diagnostics_request` | `status` plus items with severity, code, message, `range` and an optional `fix`. The request carries `cursor_pos` so a call the caret is still inside and that is short of its minimum arity stays quiet |
| `prototypes_request` | generated forms for every documented head, loaded once from `engine/data/help.json` |
| `definitions_request` | per entry: definitions with name range, full range and parameters. The engine caches each entry's serialized rows by its text hash, so an edit re-parses only the changed entry |
| `format_request` | the formatted text of each code, through Woxi's formatter |
| `catalog_request` | symbol count and `$Version` (with any leading `"Woxi "` prefix stripped) |

`complete_request` keeps Jupyter's shape: `cursor_start`/`cursor_end` are the completion span and `_jupyter_types_experimental[].text` repeats the name. The bar replaces the whole identifier itself, so it reads `matches`, `type`, `docstring`, `metadata._woxi`, and `metadata.total` rather than that span.

Priorities: NORMAL for everything the user is waiting on, BACKGROUND for the one-off catalog. Gesture frames still overtake both.

## Test hooks

`assist` (context state, context decision, candidates prefix and matches, caret, the stored selection, text, issues, definitions, bar key positions in device pixels, plus the current `--woxi-ime-height` in CSS px on its second `metrics:` line), `assistaccept`, `assistsheet` (tab, reports the item count and a text preview too), `assistclose`, `type` (set text without evaluating), `keys` (a key by label), `caret` (`<at>` or `<start>,<end>`), `focus` (window focus, DOM focus and the entry's selection), `skeleton`, `wrap`, `diag`, `undo`, `redo`, `format`, `formatall`, `godef`, `kbkeys` (device-pixel centers of every visible bar and pad key, plus keys whose label overflows its button.

Labels are `encodeURIComponent`-escaped so a label with spaces or braces stays one token), `history` (undo/redo stack depths), and `metrics` (entry-box, keyboard, and title geometry). `assistsheet` reports `rows` (clickable rows with `data-assist-insert`/`data-assist-template`) plus `items` and `text` (a preview of the panel), which covers rows (such as slots, options, About, and Issues) that lack `data-assist-insert`/`data-assist-template`.

Device pixels, not CSS: the WebView is inset by the status bar, so a tap coordinate is `inset.top + css * dpr`.

## Open ideas (deferred)

- Association keys (`assoc["..."]`). Woxi stores associations in a separate value store. `lookup_env_as_expr` deliberately returns just the symbol for them, so reading the keys would mean evaluating user code while typing. Only a literal `<|...|>` in the same entry could be read safely, which is a narrow enough case to skip for now.
- Go to definition is in the menu and in the About card. "Find references" is still absent (the jump is the useful half).
- Option values cover the declared default and a small curated table of safe values (`True`/`False`, `Automatic`, `All`, `Full`, `Red`/`Blue`/`Dashed`/`Thick`, `"Orthographic"`, ...), not a complete allowed-values list. Woxi exposes only `Options[f]`, one declared default per option (`Frame` -> `False`, `Axes` -> `True`, `PlotRange` -> `{Full, Automatic}`), and its LSP, documentation and source have no per-option set of allowed values and no `AllowedValues`-style API. A complete list would need an upstream API/table or a much larger curated table with provenance. `Method -> "..."` and arbitrary option expressions still have to be typed.
- Overlay squiggles, bracket matching and ghost text need a mirrored layer under the textarea. Everything above lives in the bar and the sheet instead.
