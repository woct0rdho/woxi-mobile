//! Build-time helper for `tools/gen-help-data.py`.
//!
//! Reads a JSON batch of Woxi expressions from the pinned Woxi documentation,
//! parses each one to find calls to a given function head (with structured argument
//! info for form classification), and evaluates expressions through the pinned Woxi
//! interpreter. Run with:
//!
//! ```sh
//! cargo run --profile fast --example docs_probe -- <input.json> <output.json>
//! ```
//!
//! This is a development tool. The app never invokes it.

use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::fs;
use woxi::syntax::Expr;

macro_rules! walk_children {
    ($expr:expr, $visit:ident) => {
        match $expr {
            Expr::List(items) => {
                for item in items {
                    $visit(item);
                }
            }
            Expr::FunctionCall { args, .. } => {
                for arg in args {
                    $visit(arg);
                }
            }
            Expr::BinaryOp { left, right, .. } => {
                $visit(left);
                $visit(right);
            }
            Expr::UnaryOp { operand, .. } => $visit(operand),
            Expr::Comparison { operands, .. } => {
                for operand in operands {
                    $visit(operand);
                }
            }
            Expr::CompoundExpr(items) => {
                for item in items {
                    $visit(item);
                }
            }
            Expr::Association(pairs) => {
                for (key, value) in pairs {
                    $visit(key);
                    $visit(value);
                }
            }
            Expr::Rule {
                pattern,
                replacement,
            }
            | Expr::RuleDelayed {
                pattern,
                replacement,
            } => {
                $visit(pattern);
                $visit(replacement);
            }
            Expr::ReplaceAll { expr, rules } | Expr::ReplaceRepeated { expr, rules } => {
                $visit(expr);
                $visit(rules);
            }
            Expr::Map { func, list }
            | Expr::Apply { func, list }
            | Expr::MapApply { func, list } => {
                $visit(func);
                $visit(list);
            }
            Expr::PrefixApply { func, arg } => {
                $visit(func);
                $visit(arg);
            }
            Expr::Postfix { expr, func } => {
                $visit(expr);
                $visit(func);
            }
            Expr::Part { expr, index } => {
                $visit(expr);
                $visit(index);
            }
            Expr::CurriedCall { func, args } => {
                $visit(func);
                for arg in args {
                    $visit(arg);
                }
            }
            Expr::Function { body } => $visit(body),
            Expr::NamedFunction { body, .. } => $visit(body),
            Expr::PatternOptional {
                default: Some(default),
                ..
            } => $visit(default),
            Expr::PatternOptional { default: None, .. } => {}
            Expr::PatternTest { test, .. } => $visit(test),
            Expr::Integer(_)
            | Expr::BigInteger(_)
            | Expr::Real(_)
            | Expr::BigFloat(..)
            | Expr::String(_)
            | Expr::Identifier(_)
            | Expr::Slot(_)
            | Expr::SlotSequence(_)
            | Expr::Pattern { .. }
            | Expr::Constant(_)
            | Expr::Raw(_)
            | Expr::Image { .. }
            | Expr::Graphics { .. } => {}
        }
    };
}

fn for_each_child(expr: &Expr, f: &mut impl FnMut(&Expr)) {
    walk_children!(expr, f);
}

fn collect_identifiers(expr: &Expr, out: &mut BTreeSet<String>) {
    if let Expr::Identifier(name) = expr {
        out.insert(name.clone());
    }
    for_each_child(expr, &mut |child| collect_identifiers(child, out));
}

fn is_number(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::Integer(_)
            | Expr::BigInteger(_)
            | Expr::Real(_)
            | Expr::BigFloat(..)
            | Expr::Constant(_)
    )
}

fn simple_kind(expr: &Expr) -> &'static str {
    match expr {
        Expr::Integer(_)
        | Expr::BigInteger(_)
        | Expr::Real(_)
        | Expr::BigFloat(..)
        | Expr::Constant(_) => "number",
        Expr::String(_) => "string",
        Expr::Identifier(_) => "symbol",
        Expr::List(_) => "list",
        Expr::Rule { .. } | Expr::RuleDelayed { .. } => "rule",
        _ => "other",
    }
}

fn arg_info(expr: &Expr) -> Value {
    let text = woxi::syntax::expr_to_input_form(expr);
    let mut ids = BTreeSet::new();
    collect_identifiers(expr, &mut ids);
    let identifiers: Vec<String> = ids.into_iter().collect();
    let mut info = Map::new();
    info.insert("text".into(), text.into());
    info.insert("identifiers".into(), json!(identifiers));

    match expr {
        Expr::Integer(_)
        | Expr::BigInteger(_)
        | Expr::Real(_)
        | Expr::BigFloat(..)
        | Expr::Constant(_) => {
            info.insert("kind".into(), "number".into());
        }
        Expr::String(_) => {
            info.insert("kind".into(), "string".into());
        }
        Expr::Identifier(_) => {
            info.insert("kind".into(), "symbol".into());
        }
        Expr::List(items) => {
            info.insert("kind".into(), "list".into());
            info.insert("items".into(), json!(items.len()));
            let first_ident = match items.first() {
                Some(Expr::Identifier(name)) => Some(name.clone()),
                _ => None,
            };
            info.insert("first_ident".into(), json!(first_ident));
            let all_numbers = !items.is_empty() && items.iter().all(is_number);
            info.insert("all_numbers".into(), json!(all_numbers));
            let item_kinds: Vec<&str> = items.iter().map(simple_kind).collect();
            info.insert("item_kinds".into(), json!(item_kinds));
            let all_symbols =
                !items.is_empty() && items.iter().all(|item| matches!(item, Expr::Identifier(_)));
            info.insert("all_symbols".into(), json!(all_symbols));
            let all_rules = !items.is_empty()
                && items
                    .iter()
                    .all(|item| matches!(item, Expr::Rule { .. } | Expr::RuleDelayed { .. }));
            info.insert("all_rules".into(), json!(all_rules));
        }
        Expr::Rule { pattern, .. } | Expr::RuleDelayed { pattern, .. } => {
            info.insert("kind".into(), "rule".into());
            let lhs = match pattern.as_ref() {
                Expr::Identifier(name) => Some(name.clone()),
                _ => None,
            };
            info.insert("lhs".into(), json!(lhs));
        }
        _ => {
            info.insert("kind".into(), "other".into());
        }
    }
    Value::Object(info)
}

fn find_calls(expr: &Expr, head: &str, out: &mut Vec<Value>) {
    if let Expr::FunctionCall { name, args } = expr {
        if name == head {
            let args_json: Vec<Value> = args.iter().map(arg_info).collect();
            out.push(json!({
                "code": woxi::syntax::expr_to_input_form(expr),
                "args": args_json,
            }));
        }
    }
    for_each_child(expr, &mut |child| find_calls(child, head, out));
}

fn parse_calls(code: &str, head: &str) -> Result<Vec<Value>, String> {
    let mut calls = Vec::new();
    for statement in woxi::split_into_statements(code) {
        let trimmed = statement.trim();
        if trimmed.is_empty() {
            continue;
        }
        match woxi::syntax::string_to_expr(trimmed) {
            Ok(expr) => find_calls(&expr, head, &mut calls),
            Err(error) => return Err(format!("{error:?}")),
        }
    }
    Ok(calls)
}

fn evaluate(code: &str) -> Value {
    let result = std::panic::catch_unwind(|| {
        woxi::clear_state();
        woxi::interpret(code)
    });
    match result {
        Ok(Ok(output)) => json!({"ok": true, "output": output}),
        Ok(Err(error)) => json!({"ok": false, "error": format!("{error}")}),
        Err(_) => json!({"ok": false, "error": "panic"}),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: docs_probe <input.json> <output.json>");
        std::process::exit(2);
    }
    let input_text = fs::read_to_string(&args[1]).expect("read input");
    let input: Value = serde_json::from_str(&input_text).expect("parse input");
    // Documentation examples include file-system tests (WriteString, DeleteFile, ...).
    // Each evaluation gets its own subdirectory below the temp directory that holds the
    // probe output (scrut also isolates each block), so examples cannot depend on each
    // other's leftovers or leave files in the repository. The generator cleans up the
    // whole temp directory afterwards.
    let work_base = std::path::Path::new(&args[2])
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .map(std::path::Path::to_path_buf)
        .unwrap_or_else(|| std::path::PathBuf::from("."));

    let mut heads_out = Vec::new();
    if let Some(names) = input.get("heads").and_then(|v| v.as_array()) {
        for item in names {
            let Some(name) = item.as_str() else {
                continue;
            };
            let arity = woxi::evaluator::dispatch::arg_count::get_arg_count_range(name);
            let arity_json = match arity {
                Some((min, max)) => json!([
                    min,
                    if max == usize::MAX {
                        Value::Null
                    } else {
                        json!(max)
                    }
                ]),
                None => Value::Null,
            };
            let takes_options = woxi::evaluator::dispatch::arg_count::takes_options(name);
            heads_out.push(json!({
                "name": name,
                "arity": arity_json,
                "takes_options": takes_options,
            }));
        }
    }

    let mut analyze_out = Vec::new();
    if let Some(items) = input.get("analyze").and_then(|v| v.as_array()) {
        for item in items {
            let id = item.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let head = item.get("head").and_then(|v| v.as_str()).unwrap_or("");
            let code = item.get("code").and_then(|v| v.as_str()).unwrap_or("");
            let result = std::panic::catch_unwind(|| parse_calls(code, head));
            match result {
                Ok(Ok(calls)) => analyze_out.push(json!({"id": id, "calls": calls})),
                Ok(Err(error)) => analyze_out.push(json!({"id": id, "calls": [], "error": error})),
                Err(_) => analyze_out.push(json!({"id": id, "calls": [], "error": "panic"})),
            }
        }
    }

    let mut eval_out = Vec::new();
    if let Some(items) = input.get("evaluate").and_then(|v| v.as_array()) {
        for (index, item) in items.iter().enumerate() {
            let id = item.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let code = item.get("code").and_then(|v| v.as_str()).unwrap_or("");
            let safe_id: String = id
                .chars()
                .map(|ch| {
                    if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
                        ch
                    } else {
                        '_'
                    }
                })
                .collect();
            let case_dir = work_base.join(format!("case-{index}-{safe_id}"));
            let _ = fs::create_dir_all(&case_dir);
            let _ = std::env::set_current_dir(&case_dir);
            let mut result = evaluate(code);
            if let Some(object) = result.as_object_mut() {
                object.insert("id".into(), id.into());
            }
            eval_out.push(result);
        }
    }

    let output = json!({
        "heads": heads_out,
        "analyze": analyze_out,
        "evaluate": eval_out
    });
    fs::write(&args[2], serde_json::to_string(&output).expect("serialize")).expect("write output");
}
