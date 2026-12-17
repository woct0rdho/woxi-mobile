//! Warning normalization and stdout deduplication.
//!
//! Woxi formats some messages in `wolframscript`'s 2D ASCII-art layout (padded stacked
//! fractions like `1 / - / 0` and raised exponents like `0^-3`), which breaks when wrapped
//! inside a narrow phone card. It also mirrors a handful of messages (such as `Part::partw`)
//! to both `stdout` and `warnings`. This module strips those duplicates from `stdout` and
//! collapses simple 2D fraction/power warnings into inline 1D form with typed spans:
//! - `"g"`: message tag (`Power::infy:`)
//! - `"t"`: prose text
//! - `"c"`: inline Wolfram expression (`1/0`, `0^-3`)
//! - `"p"`: preformatted fallback block for complex multi-line 2D messages

/// A warning ready for both `.ipynb` (`text`, clean plain text) and W1 notebook rendering
/// (`spans`, prose separated from monospace tag and inline expression).
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct FormattedWarning {
    pub(crate) text: String,
    pub(crate) spans: Vec<(&'static str, String)>,
}

/// Removes messages that Woxi duplicated into `stdout` via `emit_message_to_stdout`,
/// along with the single stray blank line that sometimes precedes them, while keeping
/// genuine `Print[...]` output intact.
pub(crate) fn dedupe_stdout(stdout: &str, warnings: &[String]) -> String {
    if stdout.trim().is_empty() || warnings.is_empty() {
        return stdout.trim_end().to_string();
    }
    let warning_blocks: Vec<Vec<&str>> = warnings
        .iter()
        .map(|w| w.trim_end_matches('\n').lines().collect::<Vec<_>>())
        .filter(|lines| !lines.is_empty())
        .collect();
    let lines: Vec<&str> = stdout.trim_end_matches('\n').lines().collect();
    let mut kept: Vec<&str> = Vec::with_capacity(lines.len());
    let mut i = 0;
    while i < lines.len() {
        let mut matched_len = 0;
        for block in &warning_blocks {
            if i + block.len() <= lines.len() && &lines[i..i + block.len()] == block.as_slice() {
                matched_len = block.len();
                break;
            }
        }
        if matched_len > 0 {
            if kept.last().is_some_and(|line| line.trim().is_empty()) {
                kept.pop();
            }
            i += matched_len;
        } else {
            kept.push(lines[i]);
            i += 1;
        }
    }
    kept.join("\n").trim_end().to_string()
}

/// Formats one raw Woxi warning string into clean plain text and W1 display spans.
pub(crate) fn format_warning(raw: &str) -> FormattedWarning {
    let trimmed = raw.trim_end_matches('\n');
    if let Some(collapsed) = collapse_fraction_2d(trimmed) {
        return collapsed;
    }
    if let Some(collapsed) = collapse_power_2d(trimmed) {
        return collapsed;
    }
    if is_indented_multiline_2d(trimmed) {
        return FormattedWarning {
            text: trimmed.to_string(),
            spans: vec![("p", trimmed.to_string())],
        };
    }
    let mut spans = Vec::new();
    push_tagged_prose(&mut spans, trimmed);
    FormattedWarning {
        text: trimmed.to_string(),
        spans,
    }
}

/// Collapses Woxi's 3-line `format_infy_fraction_2d` layout:
/// ```text
///                                  1
/// Power::infy: Infinite expression - encountered.
///                                  0
/// ```
fn collapse_fraction_2d(raw: &str) -> Option<FormattedWarning> {
    let lines: Vec<&str> = raw.lines().collect();
    if lines.len() != 3 {
        return None;
    }
    let (num_pad, num) = split_leading_spaces(lines[0]);
    let (den_pad, den) = split_leading_spaces(lines[2]);
    let num = num.trim_end();
    let den = den.trim_end();
    if num.is_empty() || den.is_empty() {
        return None;
    }
    let width = num.chars().count().max(den.chars().count());
    let dashes = "-".repeat(width);
    let mid = lines[1];
    // Find a dash run matching the fraction bar at the column aligning num and den.
    let expected_num_offset = (width - num.chars().count()) / 2;
    let expected_den_offset = (width - den.chars().count()) / 2;
    let col = num_pad.checked_sub(expected_num_offset)?;
    if den_pad != col + expected_den_offset || col == 0 {
        return None;
    }
    let byte_start = char_to_byte(mid, col)?;
    let byte_end = char_to_byte(mid, col + width)?;
    if mid[byte_start..byte_end] != dashes {
        return None;
    }
    let prefix = &mid[..byte_start];
    let suffix = &mid[byte_end..];
    if !prefix.ends_with(' ') || (!suffix.is_empty() && !suffix.starts_with(' ')) {
        return None;
    }
    let expr = format!("{}/{}", wrap_atom(num), wrap_atom(den));
    Some(build_inline_warning(prefix, &expr, suffix))
}

/// Collapses Woxi's 2-line `format_power_infy_2d` layout:
/// ```text
///                                   -3
/// Power::infy: Infinite expression 0   encountered.
/// ```
fn collapse_power_2d(raw: &str) -> Option<FormattedWarning> {
    let lines: Vec<&str> = raw.lines().collect();
    if lines.len() != 2 {
        return None;
    }
    let (exp_pad, exp) = split_leading_spaces(lines[0]);
    let exp = exp.trim_end();
    if exp.is_empty() || exp_pad < 2 {
        return None;
    }
    let exp_len = exp.chars().count();
    let base_line = lines[1];
    let gap_start = char_to_byte(base_line, exp_pad)?;
    let gap_end = char_to_byte(base_line, exp_pad + exp_len)?;
    if !base_line[gap_start..gap_end].chars().all(|c| c == ' ') {
        return None;
    }
    let before = &base_line[..gap_start];
    let after = &base_line[gap_end..];
    let base_start = before.rfind(' ')? + 1;
    let base = &before[base_start..];
    if base.is_empty() || after.trim().is_empty() {
        return None;
    }
    let prefix = &before[..base_start];
    let suffix = format!(" {}", after.trim_start());
    let expr = format!("{}^{}", wrap_atom(base), wrap_exp(exp));
    Some(build_inline_warning(prefix, &expr, &suffix))
}

fn build_inline_warning(prefix: &str, expr: &str, suffix: &str) -> FormattedWarning {
    let text = format!("{prefix}{expr}{suffix}");
    let mut spans = Vec::new();
    push_tagged_prose(&mut spans, prefix);
    spans.push(("c", expr.to_string()));
    if !suffix.is_empty() {
        spans.push(("t", suffix.to_string()));
    }
    FormattedWarning { text, spans }
}

fn push_tagged_prose(spans: &mut Vec<(&'static str, String)>, text: &str) {
    if let Some((tag, rest)) = split_message_tag(text) {
        spans.push(("g", tag.to_string()));
        if !rest.is_empty() {
            spans.push(("t", rest.to_string()));
        }
    } else if !text.is_empty() {
        spans.push(("t", text.to_string()));
    }
}

/// Splits a leading `Symbol::tag:` prefix from a Wolfram message.
fn split_message_tag(text: &str) -> Option<(&str, &str)> {
    let sep = text.find("::")?;
    let head = &text[..sep];
    if head.is_empty()
        || !head
            .chars()
            .all(|c| c.is_alphanumeric() || c == '$' || c == '`')
    {
        return None;
    }
    let after = &text[sep + 2..];
    let colon = after.find(':')?;
    let tag = &after[..colon];
    if tag.is_empty()
        || !tag
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
    {
        return None;
    }
    let end = sep + 2 + colon + 1;
    Some((&text[..end], &text[end..]))
}

fn is_indented_multiline_2d(raw: &str) -> bool {
    let mut lines = raw.lines();
    let Some(first) = lines.next() else {
        return false;
    };
    let rest: Vec<&str> = lines.collect();
    if rest.is_empty() {
        return false;
    }
    first.starts_with("  ") || rest.iter().any(|line| line.starts_with("  "))
}

fn split_leading_spaces(line: &str) -> (usize, &str) {
    let count = line.bytes().take_while(|&b| b == b' ').count();
    (count, &line[count..])
}

fn char_to_byte(s: &str, char_index: usize) -> Option<usize> {
    if char_index == s.chars().count() {
        return Some(s.len());
    }
    s.char_indices().nth(char_index).map(|(b, _)| b)
}

fn wrap_atom(s: &str) -> String {
    if s.chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '$'))
    {
        s.to_string()
    } else {
        format!("({s})")
    }
}

fn wrap_exp(s: &str) -> String {
    let body = s.strip_prefix('-').unwrap_or(s);
    if !body.is_empty()
        && body
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_'))
    {
        s.to_string()
    } else {
        format!("({s})")
    }
}

#[cfg(test)]
mod tests {
    use super::{dedupe_stdout, format_warning};

    #[test]
    fn collapses_one_over_zero_fraction_warning() {
        let raw = "                                 1\n\
                   Power::infy: Infinite expression - encountered.\n\
                   \x20                                0";
        let formatted = format_warning(raw);
        assert_eq!(
            formatted.text,
            "Power::infy: Infinite expression 1/0 encountered."
        );
        assert_eq!(
            formatted.spans,
            vec![
                ("g", "Power::infy:".to_string()),
                ("t", " Infinite expression ".to_string()),
                ("c", "1/0".to_string()),
                ("t", " encountered.".to_string()),
            ]
        );
    }

    #[test]
    fn collapses_multi_char_fraction_and_wraps_compound_parts() {
        // `Divide::infy: Infinite expression ` is 34 chars. `0.` is centered in 5 -> offset 1 -> 35.
        let raw = format!(
            "{}1 + x\nDivide::infy: Infinite expression ----- encountered.\n{}0.",
            " ".repeat(34),
            " ".repeat(35)
        );
        let formatted = format_warning(&raw);
        assert_eq!(
            formatted.text,
            "Divide::infy: Infinite expression (1 + x)/0. encountered."
        );
    }

    #[test]
    fn collapses_negative_power_warning() {
        let raw = "                                  -3\n\
                   Power::infy: Infinite expression 0   encountered.";
        let formatted = format_warning(raw);
        assert_eq!(
            formatted.text,
            "Power::infy: Infinite expression 0^-3 encountered."
        );
        assert_eq!(
            formatted.spans,
            vec![
                ("g", "Power::infy:".to_string()),
                ("t", " Infinite expression ".to_string()),
                ("c", "0^-3".to_string()),
                ("t", " encountered.".to_string()),
            ]
        );
    }

    #[test]
    fn splits_single_line_message_tag() {
        let formatted = format_warning("Part::partw: Part 5 of {1, 2} does not exist.");
        assert_eq!(
            formatted.spans,
            vec![
                ("g", "Part::partw:".to_string()),
                ("t", " Part 5 of {1, 2} does not exist.".to_string()),
            ]
        );
    }

    #[test]
    fn preserves_complex_indented_multiline_warning_as_pre() {
        let raw = "                     2\nRoot::deg: -2 + #1   is bad.";
        let formatted = format_warning(raw);
        assert_eq!(formatted.spans, vec![("p", raw.to_string())]);
    }

    #[test]
    fn dedupes_mirrored_warnings_from_stdout() {
        let warnings = vec!["Part::partw: Part 5 of {1, 2} does not exist.".to_string()];
        assert_eq!(
            dedupe_stdout(
                "\nPart::partw: Part 5 of {1, 2} does not exist.\n",
                &warnings
            ),
            ""
        );
        assert_eq!(
            dedupe_stdout(
                "hello\n\nPart::partw: Part 5 of {1, 2} does not exist.\nworld\n",
                &warnings
            ),
            "hello\nworld"
        );
    }
}
