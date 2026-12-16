# Help Data from Woxi Documentation

The typing assistance shows call forms, slot names, slot examples, documentation examples and the manual documentation body. None of those are hand-maintained in this repository any more: they are extracted from the pinned Woxi documentation by `tools/gen-help-data.py` into `engine/data/help.json`, validated against the pinned Woxi interpreter, and served by the engine to the input assistance. This document describes the extraction pipeline. `docs/input_assistance.md` describes how the app consumes the result.

## Source and pin

- Source repository: `https://github.com/ad-si/Woxi`
- Pinned for now: tag `v0.5.0`, commit `1d2a8d38ec8d4502311965dac481df7025354a72` (the commit recorded in the published `woxi 0.5.0` crate's `.cargo_vcs_info.json`)
- License: AGPL-3.0-or-later, the same license as this app
- Pages: `tests/cli//*.md` at that commit

Woxi's crate API has no syntax-form table. `functions.csv` and `get_builtin_function_info` carry a one-line description, `get_arg_count_range` an arity, `takes_options` whether a head takes options, `Options[f]` option defaults, and `tests/SUMMARY.md` the documentation URL path. The documentation markdown itself is not shipped in the crate. The only programmatic form-adjacent metadata is that arity/options pair: the pipeline uses it to mark a trailing-iterator form as repeatable and to supply arity fallback forms for undocumented heads.

The markdown pages are hand-written (not mechanically generated): `scripts/split_function_docs.py` only split old sections into per-function pages, `scripts/build_summary.wls` only generates `SUMMARY.md`/nav, and the site build runs `zensical` over `tests/cli`. The `scrut` code blocks in those pages are executable documentation tests. Their examples are what this pipeline reuses.

At `v0.5.0` the `tests/cli` tree has 1652 markdown files, 1581 function pages covering 1566 symbols, and 3878 `$ wo '...'` example commands. The generated artifact currently contains forms for 1251 heads (1517 forms), examples for 1240 heads (2730 calls), and manual documentation blocks for 1538 heads (6550 blocks).

## Pipeline

- Checkout the pinned docs. `tools/gen-help-data.py` uses `--docs <path>` if given, otherwise fetches a sparse checkout of `tests/cli` at `v0.5.0` into the system temp directory and verifies that `git rev-parse HEAD` equals the pinned commit. It refuses a checkout at another commit.
- Scan markdown. Function pages are files whose first heading is `` # `Name` ``. Pages under `comparison/` are ignored. Each ```scrut fence is read as shell commands (`$ wo '...'`) with the following lines as the expected output. Explicit `` ### `Name[...]` `` headings on the page are collected as candidate forms.
- Extract the documentation body. For every function page the markdown body is converted into read-only blocks for the About card: headings keep their level, paragraphs and `-` lists keep inline markdown, `scrut` fences become example blocks with their code and documented output, and other fences stay code blocks. HTML comments are stripped. The page title is omitted because the card shows the symbol name itself. When a head has two pages (for example `GroupBy` under associations and list grouping), the longest page is used.
- Parse and classify with Woxi's own parser. `engine/examples/docs_probe.rs` runs each example command and each candidate form (as `Name[args]`) through Woxi's parser and returns the calls to the page's head plus structured argument information (number/string/symbol/list/rule, list items, identifiers, rule left-hand side). It also evaluates every example with the pinned Woxi interpreter (`woxi::interpret`, fresh state per example).
- Validate examples. An example is kept only when Woxi's output matches the documented output (exact match, `Null`/empty-input, or a `(regex)` line). At `v0.5.0`, 3701 of 3878 examples match. Examples that expect message text on stdout, read files, or depend on a package fixture do not match and are dropped rather than shipped unverified. Extracted calls to the page's head are evaluated separately in fresh temporary working directories (as scrut isolates blocks): 3131 of 3139 succeed.
- Derive forms from examples. For every validated example, calls to the page head are classified into slots:
  - option rules (capitalized left side or a known option symbol) are dropped from the positional form.
  - an iterator is a list starting with an identifier whose remaining entries are numeric-ish, name bound-like placeholders (`min`, `max`, `step`, ...), or a variable mentioned by another argument. A list of bare identifiers stays a variable list (`Solve[..., {x, y}]`). Iterators are keyed by their element count (2, 3, 4) so `{i, max}`, `{i, min, max}` and `{i, min, max, step}` stay distinct.
  - all other positional slots share a coarse `arg` shape, grouped by argument count and iterator shapes. Slot examples and roles (`expression`, `iterator`, `number`, `data`, `list`, `symbol`) are derived from the witness arguments, and slot names come from roles (with an iterator variable mentioned by the first argument becoming `f`, as in `Plot[f, {x, min, max}]`).
- Merge explicit doc headings. A `` ### `Fn[...]` `` heading is accepted only when the page is a function page and its arguments contain a symbolic placeholder (so `Range[n]` and `Table[expr, n]` pass, while concrete headings such as `Factorial[5]`, `GCD[12, 8]` or `Power[27, 1/3]` are ignored). Its shape is matched to validated example witnesses. The heading supplies the slot spelling (`expr`, `n`, `{i, min, max, step}`) and compatible witnesses supply the concrete examples (a number slot ignores list arguments such as `{3}`). When a page has symbolic headings, those are its canonical forms, plus any extra iterator-bearing forms exercised by validated examples (for example Table's multi-iterator example). Pages without headings use the example-derived forms.
- Mark repeatable iterator forms. `docs_probe.rs` also reports `get_arg_count_range` and `takes_options` for every documented head. A form is marked `"repeat": true` only when the engine confirms an open-ended argument count (`arity[1]` is null), `takes_options(name)` is false, and the form is one positional slot followed exclusively by iterator slots. At `v0.5.0` this selects only Table's multi-dimensional form (`f, {i, min, max}, {j, min, max}`). The client extends that form to calls with more iterators or a trailing comma, deriving extra iterator placeholders from the typed argument shapes and leaving synthesized slots without examples.
- Validate examples. Per-function examples are validated calls to the head, one per form first and then filled from doc order (up to 6).
- Write `engine/data/help.json`. Deterministic compact JSON with the source pin and three maps: `heads` (head -> forms of `{slots: [{text, role, examples}], repeat?: true}`), `examples` (head -> validated call strings), and `docs` (head -> documentation blocks of `paragraph`, `heading`, `list`, `example` and `code`). The engine embeds it with `include_str!` and parses it once. The app never downloads or parses markdown at runtime.

## Fallback for functions without usable docs

The docs do not cover every builtin, and some pages have only a description or a zero-argument example (`Manipulate`, for instance). The engine fills that gap from Woxi's declared argument count (`get_arg_count_range`) in `engine/src/assist/prototypes.rs`: it generates generic forms whose slots are named `arg1`, `arg2`, ... with role `expression` and no invented examples. Finite arities up to 8 with at most four optional positions produce one form per accepted count. Open-ended or larger arities produce one form with the required minimum count (at least one). Zero-argument symbols keep no form (their call insertion is already driven by arity metadata). No examples are created locally: if an example is worth having, it belongs in Woxi's documentation pages, and the next regeneration picks it up.

## Serving to the app

- `prototypes_request` returns `{heads}` from `help.json` once per session. The client stores `heads` as its form table.
- `inspect_request` adds `forms` (docs forms, or the arity fallback) and `examples` (validated doc calls) for the Call card, plus `documentation` (the manual Woxi page blocks) for the About card, to the `_woxi` metadata alongside description, status, attributes, arity, category and option defaults. The About card renders documentation blocks read-only. Forms and validated examples stay input-assistance data for the Call card.
- Variant choice uses the positional argument count of the whole call (not only arguments before the caret, so moving the caret inside a call cannot change its form), picks the largest documented form that fits, and compares typed arguments with slot roles and iterator element counts (`Table[i, {i, 1, 10, 2}]` selects `Table[expr, {i, min, max, step}]`). A form marked repeatable extends beyond its documented slot count for extra iterator arguments (or for the next placeholder after a trailing comma), synthesizing iterator slots such as `{k, min, max}` from the typed argument shapes with no examples. A trailing comma continues into a longer documented form only when the next slot is a typed shape (number/iterator/data/list), leaving a completed form's free expression slot as the options slot. The Call card lists every form with the active one marked.

## Regenerating

```sh
python tools/gen-help-data.py --docs <path-to-Woxi-checkout-at-v0.5.0>
```

Running without `--docs` fetches the pinned sparse checkout into the temp directory. To bump Woxi, update `WOXI_TAG` and `WOXI_COMMIT` in `tools/gen-help-data.py` together with `engine/Cargo.toml` (and `engine/Cargo.lock`), refetch the docs, regenerate `engine/data/help.json`, review its diff and coverage summary, and update the counts in this document if they change. `engine/examples/docs_probe.rs` is the build-time parser/evaluator helper used by the script. The app never invokes it.

## Known limitations

- The docs' explicit form headings are sparse. Most forms are inferred from examples. Forms that no example exercises are not discovered (`Table[expr]` and `{i, {list}}` are supported by Woxi's source but absent from its current doc examples and therefore from our forms. Contribute a documented example upstream to add them). Repeated trailing iterators are the one programmatic extension beyond documented forms, and only when the engine confirms an open argument count and no options.
- Examples that Woxi evaluates with messages on stdout, filesystem state or external fixtures are not kept in the validated per-head example list (the Call card's runnable examples). They remain visible in the About card's manual documentation body, which is extracted directly from the pinned page.
- Option prose is part of the About documentation blocks when the Woxi page has it. Structured option defaults still come from `Options[head]` for the Call card, and allowed option values are not extracted (the client keeps its small safe-value table for chips).
- The output is only as good as the pinned docs. This is preferred over maintaining a parallel set of curated local examples.
