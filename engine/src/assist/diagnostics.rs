//! Diagnostics: Woxi's own analysis of one entry, with the fix a spelling hint implies,
//! plus the argument counts of calls the registry gives an exact arity for.

use crate::assist::complete::{byte_to_utf16, cursor_of, is_call_option};
use crate::assist::status::is_complete_status;
use crate::json::{json_escape, json_field_text};

/// Syntax, spelling and unsupported-symbol problems in one entry, from Woxi's own
/// forgiving tokenizer and parser.
///
/// Unfinished input has no diagnostics: while a call is still being typed, every
/// missing bracket would be an error. The reply says so with `status: incomplete`
/// instead, which the caller can ignore.
pub(crate) fn diagnostics_content(json: &str) -> String {
    use woxi::lsp::analysis;

    let code = json_field_text(json, "code").unwrap_or_default();
    let cursor = cursor_of(json, &code);
    let status = is_complete_status(&code);
    if status == "incomplete" {
        return "{\"status\":\"incomplete\",\"items\":[]}".to_string();
    }

    let tokens = analysis::tokenize(&code);
    let definitions = analysis::find_definitions(&code, &tokens);
    let mut rows: Vec<(usize, String)> = Vec::new();
    let mut has_syntax = false;
    for item in analysis::diagnostics(&code, &tokens, &definitions) {
        if item.code == "syntax" {
            has_syntax = true;
        }
        let severity = match item.severity {
            analysis::Severity::Error => "error",
            analysis::Severity::Warning => "warning",
            analysis::Severity::Information => "info",
        };
        // A spelling hint already carries the name it meant, but as prose. Look the
        // suggestion up again so the frontend gets an edit instead of a sentence.
        let mut fix = String::new();
        if item.code == "spelling" {
            if let Some(token) = analysis::symbol_at(&tokens, item.range.0) {
                let name = token.text(&code);
                if let Some(suggestion) = analysis::spelling_suggestion(name) {
                    fix = format!(
                        ",\"fix\":{{\"label\":\"Replace with {}\",\"insert\":\"{}\",\"start\":{},\"end\":{}}}",
                        json_escape(suggestion),
                        json_escape(suggestion),
                        byte_to_utf16(&code, token.start),
                        byte_to_utf16(&code, token.end)
                    );
                }
            }
        }
        let mut range = item.range;
        let message = if item.code == "syntax" {
            // Woxi's pest message lists grammar rule names. Keep its location and
            // derive a short message from the token structure instead.
            let (text, adjusted) = syntax_message(&code, &tokens, item.range);
            range = adjusted;
            text
        } else {
            item.message
        };
        let range_start = byte_to_utf16(&code, range.0);
        let range_end = byte_to_utf16(&code, range.1);
        rows.push((
            range.0,
            format!(
                "{{\"severity\":\"{severity}\",\"code\":\"{}\",\"message\":\"{}\",\"range\":[{range_start},{range_end}]{fix}}}",
                json_escape(item.code),
                json_escape(&message)
            ),
        ));
    }
    // Argument counts only make sense once the entry parses: an unfinished call is
    // already quiet, and a syntax error is reported alone (the registry's arity table
    // describes valid calls, not partial text).
    if status == "complete" && !has_syntax {
        for (start, end, message) in arity_issues(&code, &tokens, cursor) {
            let range_start = byte_to_utf16(&code, start);
            let range_end = byte_to_utf16(&code, end);
            rows.push((
                start,
                format!(
                    "{{\"severity\":\"warning\",\"code\":\"arity\",\"message\":\"{}\",\"range\":[{range_start},{range_end}]}}",
                    json_escape(&message)
                ),
            ));
        }
    }
    // Present issues in source order rather than analysis-kind order.
    rows.sort_by_key(|(start, _)| *start);
    let items: Vec<String> = rows.into_iter().map(|(_, row)| row).collect();
    format!(
        "{{\"status\":\"{status}\",\"items\":[{}]}}",
        items.join(",")
    )
}

/// Calls whose positional argument count is outside the range Woxi's registry declares.
/// Option rules (`Frame -> True`) are not positional arguments when the head declares the
/// option. A positional rule such as `Limit`'s `x -> x0` still counts. Only calls with a
/// closing bracket are checked, so a half-typed call never warns. A call that still has
/// too few positional arguments and contains the caret is unfinished too: an empty call
/// key (`Sin[]`) or the first argument of `Plot[Sin[x]]` is not a problem yet.
fn arity_issues(
    code: &str,
    tokens: &[woxi::lsp::analysis::Token],
    cursor: usize,
) -> Vec<(usize, usize, String)> {
    use woxi::evaluator::dispatch::arg_count::get_arg_count_range;
    use woxi::lsp::analysis::TokenKind;

    let mut out = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        if token.kind != TokenKind::Symbol {
            continue;
        }
        let head = token.text(code);
        let Some(open) = tokens.get(index + 1) else {
            continue;
        };
        if open.text(code) != "[" {
            continue;
        }
        let Some(close) = matching_close(tokens, index + 1) else {
            continue;
        };
        let Some((min, max)) = get_arg_count_range(head) else {
            continue;
        };
        // The caret between the brackets of a call that still needs more positional
        // arguments is unfinished input, not a mistake: a function key inserts `Sin[]`
        // with the caret inside, and `Plot[Sin[x]]` is the middle of typing the range.
        let close_token = &tokens[close];
        let caret_inside = cursor >= open.end && cursor <= close_token.start;
        // Split the call's own arguments at its top-level commas. An empty argument
        // (`f[x, ]`) is the one being typed and is not counted.
        let mut positional = 0usize;
        let mut segment_start = index + 2;
        let mut depth = 0usize;
        let finalize = |from: usize, to: usize, positional: &mut usize| {
            if from >= to {
                return;
            }
            let first = &tokens[from];
            let option_rule = first.kind == TokenKind::Symbol
                && tokens.get(from + 1).is_some_and(|next| {
                    let text = next.text(code);
                    (text == "->" || text == ":>") && is_call_option(head, first.text(code))
                });
            if !option_rule {
                *positional += 1;
            }
        };
        for (offset, inner) in tokens.iter().enumerate().take(close).skip(index + 2) {
            match inner.kind {
                TokenKind::Open => depth += 1,
                TokenKind::Close => depth = depth.saturating_sub(1),
                TokenKind::Operator if depth == 0 && inner.text(code) == "," => {
                    finalize(segment_start, offset, &mut positional);
                    segment_start = offset + 1;
                }
                _ => {}
            }
        }
        finalize(segment_start, close, &mut positional);
        if positional < min && caret_inside {
            continue;
        }
        let message = if positional < min {
            if min == max {
                format!(
                    "`{head}` expects {} argument{}, got {positional}",
                    min,
                    if min == 1 { "" } else { "s" }
                )
            } else {
                format!(
                    "`{head}` expects at least {min} argument{}, got {positional}",
                    if min == 1 { "" } else { "s" }
                )
            }
        } else if max != usize::MAX && positional > max {
            if min == max {
                format!(
                    "`{head}` expects {} argument{}, got {positional}",
                    max,
                    if max == 1 { "" } else { "s" }
                )
            } else {
                format!(
                    "`{head}` expects at most {max} argument{}, got {positional}",
                    if max == 1 { "" } else { "s" }
                )
            }
        } else {
            continue;
        };
        out.push((token.start, token.end, message));
    }
    out
}

/// Index of the `]` that closes the `[` at `open`.
fn matching_close(tokens: &[woxi::lsp::analysis::Token], open: usize) -> Option<usize> {
    use woxi::lsp::analysis::TokenKind;
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate().skip(open) {
        match token.kind {
            TokenKind::Open => depth += 1,
            TokenKind::Close => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

fn closing_delimiter(open: &str) -> &'static str {
    match open {
        "(" => ")",
        "[" => "]",
        "{" => "}",
        "<|" => "|>",
        _ => "",
    }
}

fn expects_right_operand(op: &str) -> bool {
    matches!(
        op,
        "+" | "-"
            | "*"
            | "/"
            | "^"
            | "="
            | ":="
            | "=="
            | "==="
            | "!="
            | "=!="
            | "<"
            | ">"
            | "<="
            | ">="
            | "&&"
            | "||"
            | "->"
            | ":>"
            | "/."
            | "//."
            | "/;"
            | "/@"
            | "@@"
            | "@*"
            | "//"
            | "~"
            | "<>"
            | "~~"
            | "+="
            | "-="
            | "*="
            | "/="
            | "^="
            | "|"
            | ":"
            | "|->"
            | "//="
            | "//@"
            | ">>>"
    )
}

/// Turn a Woxi syntax diagnostic into a short message a reader can act on. Woxi's
/// parser message names grammar rules, so use the error location and the token stream
/// for the common structural cases and fall back to "Invalid syntax". The returned
/// range points at the offending token when one is identified.
fn syntax_message(
    code: &str,
    tokens: &[woxi::lsp::analysis::Token],
    raw_range: (usize, usize),
) -> (String, (usize, usize)) {
    use woxi::lsp::analysis::TokenKind;

    let mut stack: Vec<&woxi::lsp::analysis::Token> = Vec::new();
    for token in tokens {
        match token.kind {
            TokenKind::Open => stack.push(token),
            TokenKind::Close => {
                let close = token.text(code);
                let expected_open = match close {
                    ")" => "(",
                    "]" => "[",
                    "}" => "{",
                    "|>" => "<|",
                    _ => "",
                };
                match stack.pop() {
                    Some(open) if open.text(code) == expected_open => {}
                    Some(open) => {
                        let expected = closing_delimiter(open.text(code));
                        return (
                            format!("Expected `{expected}` before `{close}`"),
                            (token.start, token.end),
                        );
                    }
                    None => return (format!("Unmatched `{close}`"), (token.start, token.end)),
                }
            }
            _ => {}
        }
    }
    if let Some(open) = stack.last() {
        let close = closing_delimiter(open.text(code));
        return (format!("Missing closing `{close}`"), (open.start, open.end));
    }

    let start = raw_range.0.min(code.len());
    let first_index = tokens.iter().position(|token| token.end > start);
    if let Some(index) = first_index {
        let token = &tokens[index];
        let text = token.text(code);
        let previous = index.checked_sub(1).and_then(|i| tokens.get(i));
        if text == "[" {
            let missing_name = match previous {
                None => true,
                Some(prev) => matches!(prev.kind, TokenKind::Open | TokenKind::Operator),
            };
            if missing_name {
                return (
                    "Missing function name before `[`".to_string(),
                    (token.start, token.end),
                );
            }
        }
        if token.kind == TokenKind::Operator {
            if let Some(prev) = previous {
                let prev_text = prev.text(code);
                if expects_right_operand(prev_text) {
                    return (
                        format!("Unexpected `{text}` after `{prev_text}`"),
                        (token.start, token.end),
                    );
                }
            }
            return (format!("Unexpected `{text}`"), (token.start, token.end));
        }
        if text == "," || text == ";" {
            return (format!("Unexpected `{text}`"), (token.start, token.end));
        }
        if token.kind == TokenKind::Close {
            if let Some(prev) = previous {
                let prev_text = prev.text(code);
                if expects_right_operand(prev_text) {
                    return (
                        format!("Missing operand after `{prev_text}`"),
                        (token.start, token.end),
                    );
                }
            }
            return (format!("Unexpected `{text}`"), (token.start, token.end));
        }
    } else if let Some(previous) = tokens.last() {
        let prev_text = previous.text(code);
        if expects_right_operand(prev_text) {
            return (
                format!("Missing operand after `{prev_text}`"),
                (previous.start, previous.end),
            );
        }
    }
    ("Invalid syntax".to_string(), raw_range)
}
