# Vendored data

`functions.csv` is copied from https://github.com/ad-si/Woxi , release 0.5.0 . It is not modified.

The engine reads only the `name` and `rank` columns: the rank is Woxi's own ordering of how fundamental each symbol is (rank 1 `List`, 2 `Rule`, 3 `Times`, ..., 21 `Plot`, 22 `Sin`), which the completion list uses as a prior so frequent names come first and rare ones stay out of the way. Descriptions, status and the rest arrive at run time through the interpreter's public API, so this copy only has to be refreshed when the symbol registry changes.

`option_symbols.txt` is generated from the interpreter itself, not downloaded. Woxi has no static per-function option table (its LSP and documentation do not carry one): the only per-function data is `Options[f]`, which evaluates the rules each function declares. The file is the union of the left-hand names of `Options[f]` over every symbol Woxi's `takes_options` accepts: 2078 heads take options, 43 declare at least one, and together they name 144 distinct option symbols. `examples/gen_option_symbols.rs` writes it. Rerun it when Woxi's option declarations change:

```sh
cargo run --profile fast --example gen_option_symbols -- data/option_symbols.txt
```

`value_symbols.txt` is also generated from the interpreter. It lists built-in symbols that are values rather than calls: named colors (`Red` -> `RGBColor[1, 0, 0]`), shorthand style directives (`Dashed`, `Thick`, ...) and similar protected symbols Woxi evaluates to a non-call value without taking arguments. Every built-in with no declared call arity, not side-effecting, that evaluates to something other than itself is included. `constant_symbols.txt` is the hand-curated complement: symbolic constants and style tokens that evaluate to themselves (`True`, `Automatic`, `Large`, `Pi`, `TraditionalForm`, ...). The engine merges both lists and labels every name `value: true` in the completion metadata, so accepting one inserts the bare name rather than `Red[]` or `Pi[]`. Regenerate `value_symbols.txt` with:

```sh
cargo run --profile fast --example gen_value_symbols -- data/value_symbols.txt
```

`help.json` is generated (not hand-written) from the pinned Woxi documentation by `tools/gen-help-data.py`: see `docs/doc_extraction.md` for the source pin (`v0.5.0`, commit `1d2a8d38ec8d4502311965dac481df7025354a72`), the extraction/validation rules, the output schema and regeneration. It holds the call forms, slot roles/examples, validated documentation examples, and the manual documentation body blocks that the engine serves through `prototypes_request` and `inspect_request`. The app never downloads or parses docs at runtime. A form may carry `"repeat": true` when the pinned Woxi engine confirms an open arity and no options for a form with trailing iterators. The client extends that form for calls with more iterators without adding examples. The engine adds arity-derived generic forms for builtins the docs do not cover, with no invented examples.

The completion uses the option list for one thing: a name that is an option symbol is inserted bare (`Axes`), never as a call (`Axes[]`). In a call's options region a chip marked as an option symbol also gets the `->`, even when Woxi declares no options for that head. The set of a single head's options still comes from `Options[head]` at run time (cached for built-ins), so it reflects that head's declarations, not this list. Those declarations carry a default value only: Woxi has no allowed-values data for an option, so the bar offers an option's declared default plus a small curated table of safe values (see `docs/input_assistance.md`).
