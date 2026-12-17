//! Completeness: whether an entry is unfinished, invalid, or ready to run.

use crate::json::json_field_text;

/// Structural token reported by [`walk_structure`].
#[derive(Copy, Clone, Eq, PartialEq)]
pub(crate) enum Delimiter {
    Open,
    Close,
    Comma,
}

/// Walks `<|`, `|>`, `()[]{}`, and `,` in `code`, skipping string literals and nested
/// `(* comments *)`. Passes `(kind, byte_index, depth_after)` to `visit`. Returning `true`
/// stops early. Returns `(depth, unclosed_string_or_comment)`.
pub(crate) fn walk_structure(
    code: &str,
    mut visit: impl FnMut(Delimiter, usize, i32) -> bool,
) -> (i32, bool) {
    let mut depth: i32 = 0;
    let mut chars = code.char_indices().peekable();
    let mut in_string = false;
    let mut comment_depth = 0usize;
    let peek_char =
        |iter: &mut std::iter::Peekable<std::str::CharIndices<'_>>| iter.peek().map(|&(_, ch)| ch);
    while let Some((index, ch)) = chars.next() {
        if comment_depth > 0 {
            if ch == '(' && peek_char(&mut chars) == Some('*') {
                chars.next();
                comment_depth += 1;
            } else if ch == '*' && peek_char(&mut chars) == Some(')') {
                chars.next();
                comment_depth -= 1;
            }
            continue;
        }
        if in_string {
            match ch {
                '\\' => {
                    chars.next();
                }
                '"' => in_string = false,
                _ => {}
            }
            continue;
        }
        let kind = match ch {
            '"' => {
                in_string = true;
                continue;
            }
            '(' if peek_char(&mut chars) == Some('*') => {
                chars.next();
                comment_depth = 1;
                continue;
            }
            '<' if peek_char(&mut chars) == Some('|') => {
                chars.next();
                depth += 1;
                Delimiter::Open
            }
            '(' | '[' | '{' => {
                depth += 1;
                Delimiter::Open
            }
            '|' if peek_char(&mut chars) == Some('>') => {
                chars.next();
                depth -= 1;
                Delimiter::Close
            }
            ')' | ']' | '}' => {
                depth -= 1;
                Delimiter::Close
            }
            ',' => Delimiter::Comma,
            _ => continue,
        };
        if visit(kind, index, depth) {
            break;
        }
    }
    (depth, in_string || comment_depth > 0)
}

/// Bracket and association depth, ignoring string literals and `(* comments *)`. A
/// positive result means the input stops inside an opening bracket, association or
/// unterminated string, which is what "not finished yet" looks like while typing.
pub(crate) fn bracket_depth(code: &str) -> i32 {
    let (depth, unclosed) = walk_structure(code, |_, _, depth| depth < 0);
    if unclosed {
        depth.max(1)
    } else {
        depth
    }
}

/// Whether the input stops on an operator (`1 + `), which the parser reports as an
/// error but the user is still writing.
pub(crate) fn ends_with_operator(code: &str) -> bool {
    let trimmed = code.trim_end();
    if trimmed.is_empty() {
        return false;
    }
    // `|>` ends an association. Its final `>` is not a comparison operator.
    if trimmed.ends_with("|>") {
        return false;
    }
    const TAILS: [&str; 15] = [
        "->", ":=", "/;", "/@", "//", "/.", ";;", "==", "<=", ">=", "!=", "&&", "||", "=.", "<>",
    ];
    if TAILS.iter().any(|tail| trimmed.ends_with(tail)) {
        return true;
    }
    matches!(
        trimmed.chars().last(),
        Some('+' | '-' | '*' | '/' | '^' | ',' | '=' | '|' | '@' | '~' | '<' | '>' | ':')
    )
}

/// Whether an operator or comma is followed only by closing delimiters (`Frame -> ]`,
/// `1 + )`, `f[x, ]`). Auto-closed brackets place the caret before a closer the user did
/// not type, so a half-written expression routinely ends in `]` or `}`. The parser would
/// call that a syntax error, but the user is still writing it. A trailing comma before
/// the closer is stripped too, so an empty argument (`f[x, ]`, Woxi's options slot) stays
/// complete while `Frame -> , ]` is still unfinished.
fn ends_with_operator_before_closers(code: &str) -> bool {
    let mut rest = code.trim_end();
    let mut stripped = false;
    loop {
        if let Some(prefix) = rest.strip_suffix("|>") {
            rest = prefix.trim_end();
            stripped = true;
            continue;
        }
        match rest.chars().next_back() {
            Some(']' | ')' | '}' | ',') => {
                rest = rest[..rest.len() - 1].trim_end();
                stripped = true;
            }
            _ => break,
        }
    }
    stripped && ends_with_operator(rest)
}

pub(crate) fn is_complete_status(code: &str) -> &'static str {
    if code.trim().is_empty() {
        return "complete";
    }
    let depth = bracket_depth(code);
    if depth > 0
        || ends_with_operator(code)
        || (depth == 0 && ends_with_operator_before_closers(code))
    {
        "incomplete"
    } else if depth < 0 || woxi::parse(code).is_err() {
        "invalid"
    } else {
        "complete"
    }
}

pub(crate) fn is_complete_content(json: &str) -> String {
    let code = json_field_text(json, "code").unwrap_or_default();
    let status = is_complete_status(&code);
    format!("{{\"status\":\"{status}\"}}")
}
