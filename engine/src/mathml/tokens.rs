//! Leaf token (`<mi>`, `<mn>`, `<mo>`, `<mtext>`, `<mspace>`) and XML escaping helpers.

use std::fmt::Write as _;

use woxi::syntax::{is_glyphless_private_use, substitute_private_use_glyphs};

use super::boxes::is_large_op_str;
use super::numbers::group_digits_str;
use super::style::unquote_str;
use super::Ctx;

pub(super) fn emit_box_string(s: &str, ctx: Ctx, out: &mut String) -> Option<()> {
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        let unescaped = unquote_str(s);
        let norm = normalize_text(&unescaped);
        if norm.is_empty() {
            return Some(());
        }
        if norm.contains('\n') {
            emit_multiline_text(&norm, out);
        } else {
            emit_text_run(&norm, out);
        }
        return Some(());
    }
    let norm = normalize_text(s);
    if norm.is_empty() {
        return Some(());
    }
    if norm.contains('\n') {
        emit_multiline_text(&norm, out);
        return Some(());
    }
    emit_leaf_token(&norm, ctx, out)
}

fn emit_multiline_text(s: &str, out: &mut String) {
    out.push_str("<mtable class=\"wm-lines\">");
    for raw_line in s.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        out.push_str("<mtr><mtd>");
        if line.is_empty() {
            out.push_str("<mspace height=\"0.9em\" depth=\"0.25em\"/>");
        } else {
            emit_text_run(line, out);
        }
        out.push_str("</mtd></mtr>");
    }
    out.push_str("</mtable>");
}

fn emit_text_run(s: &str, out: &mut String) {
    if s.chars().all(|c| c == ' ') {
        let em = s.chars().count() as f64 * 0.632;
        let _ = write!(out, "<mspace width=\"{em:.3}em\"/>");
    } else {
        out.push_str("<mtext>");
        push_xml_escaped(out, s);
        out.push_str("</mtext>");
    }
}

fn normalize_text(s: &str) -> String {
    let s = s.replace('\u{F74D}', "\u{2147}");
    let s = s.replace(['\u{2010}', '\u{2011}'], "-");
    let sub = substitute_private_use_glyphs(&s);
    sub.chars()
        .filter(|&c| {
            !matches!(c, '\u{2060}' | '\u{200B}' | '\u{2061}' | '\u{FEFF}')
                && !is_glyphless_private_use(c)
        })
        .map(|c| match c {
            '\u{2329}' => '\u{27E8}',
            '\u{232A}' => '\u{27E9}',
            other => other,
        })
        .collect()
}

pub(super) fn emit_leaf_token(s: &str, ctx: Ctx, out: &mut String) -> Option<()> {
    if s == " \u{00D7} " {
        out.push_str("<mo lspace=\"0.18em\" rspace=\"0.18em\">\u{00D7}</mo>");
        return Some(());
    }
    if s == "\u{2009}" {
        out.push_str("<mspace width=\"0.16em\"/>");
        return Some(());
    }
    if is_grouped_number_token(s) {
        emit_signed_number(s, out);
        return Some(());
    }
    if s.contains('\u{2009}') {
        out.push_str("<mrow>");
        for (i, part) in s.split('\u{2009}').enumerate() {
            if i > 0 {
                out.push_str("<mspace width=\"0.16em\"/>");
            }
            if !part.is_empty() {
                emit_leaf_token(part, ctx, out)?;
            }
        }
        out.push_str("</mrow>");
        return Some(());
    }
    if let Some(rest) = s.strip_prefix('-').or_else(|| s.strip_prefix('\u{2212}')) {
        if is_number_token(rest) {
            emit_signed_number(&format!("-{}", group_digits_str(rest)), out);
            return Some(());
        }
    }
    if is_number_token(s) {
        emit_number(&group_digits_str(s), out);
        return Some(());
    }
    if s.chars().any(|c| double_struck_ascii(c).is_some()) {
        if s.chars().count() == 1 {
            let ch = double_struck_ascii(s.chars().next().unwrap()).unwrap();
            let _ = write!(out, "<mi class=\"wm-ds\" mathvariant=\"normal\">{ch}</mi>");
            return Some(());
        }
        out.push_str("<mrow>");
        for c in s.chars() {
            if let Some(ch) = double_struck_ascii(c) {
                let _ = write!(out, "<mi class=\"wm-ds\" mathvariant=\"normal\">{ch}</mi>");
            } else {
                let mut buf = [0u8; 4];
                emit_leaf_token(c.encode_utf8(&mut buf), ctx, out)?;
            }
        }
        out.push_str("</mrow>");
        return Some(());
    }
    if let Some(op_ml) = operator_mathml(s) {
        out.push_str(&op_ml);
        return Some(());
    }
    let mut chars = s.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if c.is_ascii_alphabetic() {
            if ctx.upright {
                out.push_str("<mi class=\"wm-up\" mathvariant=\"normal\">");
                out.push(c);
                out.push_str("</mi>");
            } else {
                // Single ASCII letter: leave `math-italic` active so Blink picks Fira Math's
                // true sans-serif italic with OpenType `MATH` italic correction.
                out.push_str("<mi>");
                out.push(c);
                out.push_str("</mi>");
            }
            return Some(());
        }
        if is_greek_char(c) {
            // Keep Greek upright so Blink does not rewrite `α` -> `𝛼` (U+1D6FC), preserving
            // `Woxi Greek` (Alegreya Medium + Iosevka LGC Omicron) disambiguation.
            out.push_str("<mi class=\"wm-up\" mathvariant=\"normal\">");
            push_xml_escaped_char(out, c);
            out.push_str("</mi>");
            return Some(());
        }
    }
    if s.contains(' ') {
        out.push_str("<mtext>");
        push_xml_escaped(out, s);
        out.push_str("</mtext>");
    } else {
        out.push_str("<mi>");
        push_xml_escaped(out, s);
        out.push_str("</mi>");
    }
    Some(())
}

pub(super) fn emit_signed_number(s: &str, out: &mut String) {
    if let Some(rest) = s.strip_prefix('-').or_else(|| s.strip_prefix('\u{2212}')) {
        out.push_str("<mrow><mo form=\"prefix\" lspace=\"0\" rspace=\"0\">\u{2212}</mo>");
        emit_number(rest, out);
        out.push_str("</mrow>");
    } else {
        emit_number(s, out);
    }
}

fn emit_number(s: &str, out: &mut String) {
    if !s.contains('\u{2009}') {
        out.push_str("<mn>");
        push_xml_escaped(out, s);
        out.push_str("</mn>");
        return;
    }
    out.push_str("<mrow>");
    for (i, group) in s.split('\u{2009}').enumerate() {
        if i > 0 {
            out.push_str("<mspace width=\"0.16em\"/>");
        }
        if !group.is_empty() {
            out.push_str("<mn>");
            push_xml_escaped(out, group);
            out.push_str("</mn>");
        }
    }
    out.push_str("</mrow>");
}

fn is_number_token(s: &str) -> bool {
    !s.is_empty()
        && s.bytes().next().is_some_and(|b| b.is_ascii_digit())
        && s.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        && s.bytes().filter(|&b| b == b'.').count() <= 1
}

fn is_grouped_number_token(s: &str) -> bool {
    let rest = s
        .strip_prefix('-')
        .or_else(|| s.strip_prefix('\u{2212}'))
        .unwrap_or(s);
    rest.contains('\u{2009}')
        && rest.chars().next().is_some_and(|c| c.is_ascii_digit())
        && rest
            .chars()
            .all(|c| c.is_ascii_digit() || c == '.' || c == '\u{2009}')
        && rest.bytes().filter(|&b| b == b'.').count() <= 1
}

fn is_greek_char(c: char) -> bool {
    matches!(c, '\u{0370}'..='\u{03FF}' | '\u{1F00}'..='\u{1FFF}')
}

fn double_struck_ascii(c: char) -> Option<char> {
    match c {
        '\u{2145}' => Some('D'),
        '\u{2146}' => Some('d'),
        '\u{2147}' | '\u{F74D}' => Some('e'),
        '\u{2148}' | '\u{F74E}' => Some('i'),
        '\u{2149}' => Some('j'),
        _ => None,
    }
}

fn operator_mathml(s: &str) -> Option<String> {
    if is_large_op_str(s) {
        let movable = if matches!(s, "\u{222B}" | "\u{222C}" | "\u{222D}" | "\u{222E}") {
            "false"
        } else {
            "true"
        };
        return Some(format!(
            "<mo largeop=\"true\" movablelimits=\"{movable}\" lspace=\"0\" rspace=\"0\">{s}</mo>"
        ));
    }
    let (cls, lspace, rspace, stretchy, glyph): (&str, &str, &str, Option<&str>, &str) = match s {
        "," | ";" => ("", "0", "0.28em", None, s),
        ":" | "." => ("", "0", "0", None, s),
        "::" | ".." | "..." => ("wm-mono-op", "0", "0", None, s),
        ";;" => ("wm-mono-op", "0.08em", "0.08em", None, s),
        "{" | "}" => ("", "0", "0", Some("false"), s),
        "(" | ")" | "[" | "]" | "\u{230A}" | "\u{230B}" | "\u{2308}" | "\u{2309}" | "\u{27E8}"
        | "\u{27E9}" => ("", "0", "0", Some("false"), s),
        "\u{301A}" | "\u{301B}" | "\u{27E6}" | "\u{27E7}" => ("wm-fb", "0", "0", Some("false"), s),
        "<|" | "|>" => ("wm-mono-op", "0", "0", Some("false"), s),
        "\u{2032}" | "\u{2033}" | "\u{2034}" | "\u{2032}\u{2032}" | "'" | "''" => {
            ("", "0", "0.04em", None, s)
        }
        "!" | "!!" | "&" | "#" | "##" => ("wm-mono-op", "0", "0", None, s),
        "+" | "\u{00B1}" | "\u{2213}" => ("", "0.22em", "0.22em", None, s),
        "-" | "\u{2212}" => ("", "0.22em", "0.22em", None, "\u{2212}"),
        "\u{00D7}" | "\u{00F7}" | "\u{22C5}" | "\u{2A2F}" | "/" | "*" => {
            ("", "0.18em", "0.18em", None, s)
        }
        "=" | "<" | ">" | "\u{2260}" | "\u{2264}" | "\u{2265}" | "\u{2261}" | "\u{2262}"
        | "\u{2248}" | "\u{221D}" | "\u{21D2}" | "\u{27F9}" | "\u{2208}" | "\u{2209}"
        | "\u{220B}" | "\u{2282}" | "\u{2283}" | "\u{2286}" | "\u{2287}" | "\u{2284}"
        | "\u{2285}" | "\u{2288}" | "\u{2289}" | "\u{223C}" => ("", "0.28em", "0.28em", None, s),
        "==" | "!=" | "<=" | ">=" | "===" | "=!=" | ":=" | "+=" | "-=" | "*=" | "/=" | "^="
        | "^:=" | "/:" | "<>" | "~~" => ("wm-mono-op", "0.28em", "0.28em", None, s),
        "\u{2192}" | "\u{21A6}" | "\u{2190}" | "\u{2194}" | "\u{27F5}" | "\u{27F6}"
        | "\u{27F7}" | "\u{27F8}" | "\u{27FA}" => ("", "0.30em", "0.30em", None, s),
        "\u{29F4}" => ("wm-fb", "0.30em", "0.30em", None, s),
        "->" | ":>" | "|->" => ("wm-mono-op", "0.30em", "0.30em", None, s),
        "&&" | "||" | "/." | "//." | "/;" | "/@" | "//@" | "@@" | "@@@" | "//" | "@" | "~" => {
            ("wm-mono-op", "0.22em", "0.22em", None, s)
        }
        // Unpaired bars (e.g. `Alternatives` `a | b | c` or bare `‖`) must not stretch to
        // sibling fractions. Paired bars go through `emit_delim_open`/`emit_delim_close`.
        "|" => ("wm-mono-op", "0.22em", "0.22em", Some("false"), s),
        "\u{2016}" => ("", "0.22em", "0.22em", Some("false"), s),
        "\u{2227}" | "\u{2228}" | "\u{222A}" | "\u{2229}" | "\u{2295}" | "\u{2297}"
        | "\u{2223}" => ("", "0.22em", "0.22em", None, s),
        "\u{00AC}" | "\u{2200}" | "\u{2203}" | "\u{2207}" | "\u{2202}" => {
            ("", "0", "0.06em", None, s)
        }
        "\u{221E}" | "\u{2205}" => ("", "0", "0", None, s),
        "\u{22EF}" | "\u{2026}" => ("", "0.1em", "0.1em", None, s),
        _ => return None,
    };
    let mut out = String::from("<mo");
    if !cls.is_empty() {
        let _ = write!(out, " class=\"{cls}\"");
    }
    if let Some(st) = stretchy {
        let _ = write!(out, " stretchy=\"{st}\"");
    }
    let _ = write!(out, " lspace=\"{lspace}\" rspace=\"{rspace}\">");
    push_xml_escaped(&mut out, glyph);
    out.push_str("</mo>");
    Some(out)
}

pub(super) fn push_xml_escaped(out: &mut String, s: &str) {
    for c in s.chars() {
        push_xml_escaped_char(out, c);
    }
}

fn push_xml_escaped_char(out: &mut String, c: char) {
    match c {
        '&' => out.push_str("&amp;"),
        '<' => out.push_str("&lt;"),
        '>' => out.push_str("&gt;"),
        '"' => out.push_str("&quot;"),
        _ => out.push(c),
    }
}
