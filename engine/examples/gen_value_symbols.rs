//! Regenerates `data/value_symbols.txt`: built-in symbols that are values, not calls.
//!
//! A named color (`Red`) or shorthand directive (`Dashed`) evaluates to a value
//! (`RGBColor[...]`, `Dashing[...]`). Accepting it from the completion bar must insert
//! the bare name, never `Red[]`. Woxi's registry knows each symbol's arity for callable
//! heads, and the evaluator knows which protected symbols evaluate to a non-call value.
//! A candidate is a built-in with no declared call arity that is not side-effecting and
//! who evaluates to something other than itself. Symbolic constants that evaluate to
//! themselves (`True`, `Automatic`, `Large`, ...) and style tokens are listed by hand in
//! `data/constant_symbols.txt`. The engine merges both files into its `value` metadata.
//!
//! Run from `engine/`:
//!
//! ```sh
//! cargo run --profile fast --example gen_value_symbols -- data/value_symbols.txt
//! ```

fn main() {
    let path = std::env::args().nth(1).unwrap_or_else(|| {
        eprintln!("usage: gen_value_symbols <output path>");
        std::process::exit(2);
    });
    woxi::clear_state();
    let mut names = Vec::new();
    for name in woxi::evaluator::functions::all_builtin_symbol_names() {
        if name.starts_with('$') || name.contains('`') {
            continue;
        }
        if woxi::evaluator::functions::is_side_effecting_builtin(name) {
            continue;
        }
        if woxi::evaluator::dispatch::arg_count::get_arg_count_range(name).is_some() {
            continue;
        }
        let Ok(value) = woxi::interpret_to_expr(name) else {
            continue;
        };
        let same = match &value {
            woxi::syntax::Expr::Identifier(found) | woxi::syntax::Expr::Constant(found) => {
                found == name
            }
            _ => false,
        };
        if same {
            continue;
        }
        // Only actual values: atoms or the value calls a symbol stands for (colors,
        // directives, numeric constants). An expression headed by the symbol itself or
        // by an unrelated evaluating call is not a simple value.
        let text = woxi::syntax::expr_to_input_form(&value);
        names.push((name, text));
    }
    for (name, text) in &names {
        eprintln!("{name}\t{text}");
    }
    names.sort_by(|a, b| a.0.cmp(b.0));
    let body: String = names
        .iter()
        .map(|(name, _)| *name)
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    std::fs::write(&path, body).unwrap();
    println!("{} value symbols written to {path}", names.len());
}
