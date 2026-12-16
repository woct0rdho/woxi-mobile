//! Help data and definitions: generated forms and examples from the pinned Woxi docs
//! (`engine/data/help.json`), programmatic fallbacks for undocumented symbols, and where
//! a notebook symbol is defined.

use crate::assist::complete::{byte_to_utf16, entry_hash, symbol_table};
use crate::json::{json_escape, json_string_array};
use crate::plot::expr::for_each_child;

use serde_json::{json, Value};
use std::cell::RefCell;
use std::sync::LazyLock;
use woxi::syntax::Expr;

/// The generated docs artifact (`tools/gen-help-data.py`). It contains the forms and
/// examples extracted from the pinned Woxi documentation. Loaded once.
static HELP: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../data/help.json"))
        .expect("engine/data/help.json is generated valid JSON")
});

/// Generated forms for the frontend: one table for all documented heads, served once
/// per session.
pub(crate) fn prototypes_content(_json: &str) -> String {
    static REPLY: LazyLock<String> = LazyLock::new(|| {
        let heads = HELP.get("heads").cloned().unwrap_or_else(|| json!({}));
        format!("{{\"heads\":{heads}}}")
    });
    REPLY.clone()
}

/// The generated forms of a head from the docs artifact, or `None` when the docs did
/// not yield a validated form for it.
pub(crate) fn forms_for(name: &str) -> Option<Value> {
    HELP.get("heads")?.get(name).cloned()
}

/// The validated documentation examples of a head (calls to the head extracted from the
/// page's `scrut` examples).
pub(crate) fn examples_for(name: &str) -> Vec<String> {
    HELP.get("examples")
        .and_then(|examples| examples.get(name))
        .and_then(|list| list.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// The manual documentation body blocks extracted from the head's Woxi page: headings,
/// paragraphs, lists and documented examples. Empty when the page has only a title.
pub(crate) fn documentation_for(name: &str) -> Value {
    HELP.get("docs")
        .and_then(|docs| docs.get(name))
        .cloned()
        .unwrap_or_else(|| json!([]))
}

/// A generic form list derived from Woxi's declared argument count, for builtins the
/// docs do not cover (or whose docs only contain no-argument examples). Slots have no
/// invented examples. The frontend shows them as `arg1`, `arg2`, ...
pub(crate) fn fallback_forms(name: &str) -> Option<Value> {
    let (min, max) = woxi::evaluator::dispatch::arg_count::get_arg_count_range(name)?;
    if max == 0 {
        return None;
    }
    let lo = min.max(1);
    let mut counts = Vec::new();
    if max == usize::MAX {
        counts.push(lo.min(6));
    } else if max <= 8 && max - lo <= 4 {
        for count in lo..=max {
            counts.push(count);
        }
    } else {
        counts.push(lo.min(6));
    }
    let forms: Vec<Value> = counts
        .into_iter()
        .map(|count| {
            let slots: Vec<Value> = (1..=count)
                .map(|index| {
                    json!({
                        "text": format!("arg{index}"),
                        "role": "expression",
                        "examples": [],
                    })
                })
                .collect();
            json!({ "slots": slots })
        })
        .collect();
    Some(Value::Array(forms))
}

/// Forms for a symbol: docs-derived first, else the arity fallback. `None` for
/// zero-argument symbols and symbols with neither docs nor a known arity.
pub(crate) fn help_forms(name: &str) -> Option<Value> {
    forms_for(name).or_else(|| fallback_forms(name))
}

pub(crate) fn collect_patterns(expr: &Expr, names: &mut Vec<String>) {
    fn add_pattern_name(names: &mut Vec<String>, name: &str) {
        if !name.is_empty() && !names.iter().any(|known| known == name) {
            names.push(name.to_string());
        }
    }
    match expr {
        Expr::Pattern { name, .. } => {
            add_pattern_name(names, name);
            return;
        }
        Expr::PatternOptional { name, default, .. } => {
            add_pattern_name(names, name);
            if let Some(default) = default {
                collect_patterns(default, names);
            }
            return;
        }
        Expr::PatternTest { name, test, .. } => {
            add_pattern_name(names, name);
            collect_patterns(test, names);
            return;
        }
        _ => {}
    }
    for_each_child(expr, &mut |child| collect_patterns(child, names));
}

/// The pattern names bound by a definition's left-hand side: the parameters that are
/// in scope in its body, which is what completion should offer first there.
pub(crate) fn parameters_of(statement: &str) -> Vec<String> {
    let Ok(expr) = woxi::syntax::string_to_expr(statement) else {
        return Vec::new();
    };
    let target = match &expr {
        Expr::FunctionCall { name, args }
            if matches!(
                name.as_str(),
                "Set" | "SetDelayed" | "TagSet" | "TagSetDelayed" | "UpSet" | "UpSetDelayed"
            ) =>
        {
            args.first()
        }
        _ => Some(&expr),
    };
    let mut names = Vec::new();
    if let Some(target) = target {
        collect_patterns(target, &mut names);
    }
    names
}

/// The serialized definition rows of one entry, as a JSON array.
fn entry_definition_rows(code: &str) -> String {
    use woxi::lsp::analysis;

    let tokens = analysis::tokenize(code);
    let definitions = analysis::find_definitions(code, &tokens);
    let rows: Vec<String> = definitions
        .iter()
        .map(|definition| {
            let parameters = parameters_of(&code[definition.full_range.0..definition.full_range.1]);
            let parameters: Vec<String> = parameters
                .iter()
                .map(|name| format!("\"{}\"", json_escape(name)))
                .collect();
            let start = byte_to_utf16(code, definition.name_range.0);
            let end = byte_to_utf16(code, definition.name_range.1);
            let full_start = byte_to_utf16(code, definition.full_range.0);
            let full_end = byte_to_utf16(code, definition.full_range.1);
            format!(
                "{{\"name\":\"{}\",\"kind\":\"{}\",\"start\":{},\"end\":{},\"full\":[{},{}],\"params\":[{}]}}",
                json_escape(&definition.name),
                match definition.kind {
                    analysis::DefinitionKind::Function => "function",
                    analysis::DefinitionKind::Variable => "variable",
                },
                start,
                end,
                full_start,
                full_end,
                parameters.join(",")
            )
        })
        .collect();
    format!("[{}]", rows.join(","))
}

thread_local! {
    // Entry index -> (text hash, serialized definition rows). An edit in one entry only
    // re-parses that entry. An unchanged entry reuses its rows. A notebook edit that
    // shifts entry indexes compares hashes and misses, so stale rows cannot be served.
    static DEFINITION_ROWS: RefCell<Vec<(u64, String)>> = const { RefCell::new(Vec::new()) };
}

/// Where each symbol of a notebook is defined, per entry, with the definition's
/// character range and its parameters. One request for the whole notebook, debounced
/// by the caller.
pub(crate) fn definitions_content(json: &str) -> String {
    let codes = json_string_array(json, "codes");
    let entries: Vec<String> = DEFINITION_ROWS.with(|cache| {
        let mut cache = cache.borrow_mut();
        let old = std::mem::take(&mut *cache);
        let mut old = old.into_iter();
        let mut next = Vec::with_capacity(codes.len());
        let mut entries = Vec::with_capacity(codes.len());
        for code in &codes {
            let hash = entry_hash(code);
            let rows = match old.next() {
                Some((known, rows)) if known == hash => rows,
                _ => entry_definition_rows(code),
            };
            entries.push(rows.clone());
            next.push((hash, rows));
        }
        *cache = next;
        entries
    });
    format!("{{\"entries\":[{}]}}", entries.join(","))
}

pub(crate) fn catalog_content() -> String {
    // `$Version` is Woxi's own identity. The wrapper crate version says
    // nothing about the interpreter whose symbols this is.
    let version = woxi::interpret_to_expr("$Version")
        .ok()
        .and_then(|expr| match &expr {
            Expr::String(text) => Some(text.trim_start_matches("Woxi ").to_string()),
            _ => None,
        })
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| "unknown".to_string());
    format!(
        "{{\"version\":\"{}\",\"total\":{}}}",
        json_escape(&version),
        symbol_table().len()
    )
}
