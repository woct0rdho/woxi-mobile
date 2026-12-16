//! Inspect: the description, status, attributes, arity and options of one symbol.

use crate::assist::complete::{
    category_of, cursor_of, identifier_at_cursor, is_builtin_name, is_symbol_name, status_name,
};
use crate::assist::prototypes::{documentation_for, examples_for, help_forms};
use crate::json::{json_escape, json_field_text};
use woxi::syntax::Expr;

/// The options a symbol takes with their declared defaults, in declaration order.
/// `Options[f]` is evaluated through `interpret_to_expr`, which does not record
/// `Out[]` history.
pub(crate) fn options_of(name: &str) -> Vec<(String, String)> {
    if !is_symbol_name(name) {
        return Vec::new();
    }
    let Ok(value) = woxi::interpret_to_expr(&format!("Options[{name}]")) else {
        return Vec::new();
    };
    let Expr::List(rules) = &value else {
        return Vec::new();
    };
    let mut options = Vec::new();
    for rule in rules.iter() {
        // Options may be declared with a delayed rule (`DisplayFunction :> ...`), which
        // Woxi 0.4 uses for several of Plot's defaults.
        let (pattern, replacement) = match rule {
            Expr::Rule {
                pattern,
                replacement,
            }
            | Expr::RuleDelayed {
                pattern,
                replacement,
            } => (pattern, replacement),
            _ => continue,
        };
        if let Expr::Identifier(option) = pattern.as_ref() {
            let default = woxi::syntax::expr_to_input_form(replacement);
            options.push((option.clone(), default));
        }
    }
    options
}

/// The attributes a symbol carries (`HoldAll`, `Listable`, ...). Read through
/// `Attributes[...]`, which does not record `Out[]` history. They are the part of a
/// symbol's behavior an experienced user actually reasons about: whether its
/// arguments are evaluated is often the whole question.
pub(crate) fn attributes_of(name: &str) -> Vec<String> {
    if !is_symbol_name(name) {
        return Vec::new();
    }
    // The built-in table is static. Evaluating `Attributes[name]` for it would run the
    // interpreter on every inspect. User symbols still need the evaluation.
    if is_builtin_name(name) {
        return woxi::evaluator::get_builtin_attributes(name)
            .to_vec()
            .into_iter()
            .map(String::from)
            .collect();
    }
    let Ok(value) = woxi::interpret_to_expr(&format!("Attributes[{name}]")) else {
        return Vec::new();
    };
    let Expr::List(items) = &value else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| match item {
            Expr::Identifier(name) => Some(name.clone()),
            _ => None,
        })
        .collect()
}

pub(crate) fn inspect_content(json: &str) -> String {
    let code = json_field_text(json, "code").unwrap_or_default();
    let cursor = cursor_of(json, &code);
    let name = identifier_at_cursor(&code, cursor);
    if !is_symbol_name(name) {
        return "{\"found\":false,\"metadata\":{}}".to_string();
    }

    let description = woxi::evaluator::functions::get_builtin_function_info(name)
        .map(|info| info.description.to_string())
        .unwrap_or_default();
    // `found` is what the About card uses to decide between the builtin's card and the
    // notebook's own definition. A user-defined symbol is reported by `definitions_request`,
    // not by the builtin registry. It must not be presented as a builtin with an empty
    // description. The metadata is still filled in: the call card uses a user head's arity
    // and options even when it has no builtin documentation.
    let found = is_builtin_name(name);
    let category = category_of(name);
    let options = options_of(name);
    let arity = woxi::evaluator::dispatch::arg_count::get_arg_count_range(name);
    let arity_json = match arity {
        Some((min, max)) if max == usize::MAX => format!("[{min},null]"),
        Some((min, max)) => format!("[{min},{max}]"),
        None => "null".to_string(),
    };

    let default_json: Vec<String> = options
        .iter()
        .map(|(option, default)| {
            format!("[\"{}\",\"{}\"]", json_escape(option), json_escape(default))
        })
        .collect();
    let attribute_json: Vec<String> = attributes_of(name)
        .iter()
        .map(|attribute| format!("\"{}\"", json_escape(attribute)))
        .collect();
    // Docs-derived forms (or the arity fallback) and validated doc examples feed the
    // Call card. documentation_for is the manual Woxi page body for the About card.
    // forms_for is also served in bulk by prototypes_request.
    let forms_json = help_forms(name)
        .map(|forms| forms.to_string())
        .unwrap_or_else(|| "null".to_string());
    let example_json: Vec<String> = examples_for(name)
        .iter()
        .map(|code| format!("\"{}\"", json_escape(code)))
        .collect();
    let documentation_json = documentation_for(name).to_string();
    format!(
        "{{\"found\":{},\"metadata\":{{\"_woxi\":{{\"name\":\"{}\",\"description\":\"{}\",\"status\":\"{}\",\"attributes\":[{}],\"category\":\"{}\",\"arity\":{},\"optionDefaults\":[{}],\"forms\":{},\"examples\":[{}],\"documentation\":{}}}}}}}",
        found,
        json_escape(name),
        json_escape(&description),
        status_name(name),
        attribute_json.join(","),
        json_escape(category),
        arity_json,
        default_json.join(","),
        forms_json,
        example_json.join(","),
        documentation_json
    )
}
