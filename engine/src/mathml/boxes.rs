//! Box-tree (`RowBox`, `FractionBox`, `GridBox`, `TemplateBox`, ...) emission to MathML Core.

use std::fmt::Write as _;

use woxi::syntax::Expr;

use super::numbers::{drop_trailing_frac_zeros, group_digits_str, round_significant};
use super::style::{
    emit_style_box, expr_to_f64, option_pair, parse_align_spec, parse_frame_opts,
    unquote_box_string, AlignSpec,
};
use super::tokens::{emit_box_string, emit_leaf_token, emit_signed_number, push_xml_escaped};
use super::Ctx;

pub(super) fn emit_box(expr: &Expr, ctx: Ctx, out: &mut String) -> Option<()> {
    let ctx = ctx.nested()?;
    match expr {
        Expr::String(s) => emit_box_string(s, ctx, out),
        Expr::Identifier(s) => emit_leaf_token(s, ctx, out),
        Expr::Integer(n) => {
            emit_signed_number(&group_digits_str(&n.to_string()), out);
            Some(())
        }
        Expr::BigInteger(n) => {
            emit_signed_number(&group_digits_str(&n.to_string()), out);
            Some(())
        }
        Expr::Real(r) => {
            if !r.is_finite() {
                return None;
            }
            let raw = r.abs().to_string();
            let formatted = drop_trailing_frac_zeros(&round_significant(&raw, 6));
            if r.is_sign_negative() {
                emit_signed_number(&format!("-{formatted}"), out);
            } else {
                emit_signed_number(&formatted, out);
            }
            Some(())
        }
        Expr::List(items) => emit_row_items(items, ctx, out),
        Expr::FunctionCall { name, args } => match name.as_str() {
            "RowBox" if args.len() == 1 => match &args[0] {
                Expr::List(items) => emit_row_items(items, ctx, out),
                other => emit_box(other, ctx, out),
            },
            "FractionBox" if args.len() >= 2 => emit_pair("mfrac", &args[0], &args[1], ctx, out),
            "SuperscriptBox" if args.len() == 2 => emit_pair("msup", &args[0], &args[1], ctx, out),
            "SubscriptBox" if args.len() == 2 => emit_pair("msub", &args[0], &args[1], ctx, out),
            "SubsuperscriptBox" if args.len() == 3 => {
                emit_triple("msubsup", &args[0], &args[1], &args[2], ctx, out)
            }
            "SqrtBox" if args.len() == 1 => emit_unary("msqrt", &args[0], ctx, out),
            "RadicalBox" if args.len() == 2 => emit_pair("mroot", &args[0], &args[1], ctx, out),
            "OverscriptBox" if args.len() >= 2 => emit_overscript(&args[0], &args[1], ctx, out),
            "UnderscriptBox" if args.len() >= 2 => emit_underscript(&args[0], &args[1], ctx, out),
            "UnderoverscriptBox" if args.len() >= 3 => {
                emit_triple("munderover", &args[0], &args[1], &args[2], ctx, out)
            }
            "FrameBox" if !args.is_empty() => emit_frame_box(args, ctx, out),
            "StyleBox" | "Style" | "StyleForm" if !args.is_empty() => {
                emit_style_box(args, ctx, out)
            }
            "GridBox" if !args.is_empty() => emit_grid_box(args, ctx, out),
            "TagBox" if args.len() >= 2 => emit_box(&args[0], ctx, out),
            "FormBox" if !args.is_empty() => {
                let traditional = args
                    .get(1)
                    .is_some_and(|a| matches!(a, Expr::Identifier(s) if s == "TraditionalForm"));
                emit_box(&args[0], Ctx { traditional, ..ctx }, out)
            }
            "InterpretationBox" if args.len() >= 2 => emit_box(&args[0], ctx, out),
            "TemplateBox" if args.len() >= 2 => emit_template_box(args, ctx, out),
            "Row" if args.len() == 1 => emit_box(&args[0], ctx, out),
            "GraphicsBox" | "Graphics3DBox" => None,
            _ => None,
        },
        _ => None,
    }
}

fn emit_unary(tag: &str, a: &Expr, ctx: Ctx, out: &mut String) -> Option<()> {
    let mut inner = String::new();
    emit_box(a, ctx, &mut inner)?;
    let _ = write!(out, "<{tag}><mrow>{inner}</mrow></{tag}>");
    Some(())
}

fn emit_pair(tag: &str, a: &Expr, b: &Expr, ctx: Ctx, out: &mut String) -> Option<()> {
    let mut first = String::new();
    let mut second = String::new();
    emit_box(a, ctx, &mut first)?;
    emit_box(b, ctx, &mut second)?;
    let _ = write!(
        out,
        "<{tag}><mrow>{first}</mrow><mrow>{second}</mrow></{tag}>"
    );
    Some(())
}

fn emit_triple(tag: &str, a: &Expr, b: &Expr, c: &Expr, ctx: Ctx, out: &mut String) -> Option<()> {
    let mut first = String::new();
    let mut second = String::new();
    let mut third = String::new();
    emit_box(a, ctx, &mut first)?;
    emit_box(b, ctx, &mut second)?;
    emit_box(c, ctx, &mut third)?;
    let _ = write!(
        out,
        "<{tag}><mrow>{first}</mrow><mrow>{second}</mrow><mrow>{third}</mrow></{tag}>"
    );
    Some(())
}

fn emit_template_box(args: &[Expr], ctx: Ctx, out: &mut String) -> Option<()> {
    let Expr::String(tag) = &args[1] else {
        return None;
    };
    let items = template_items(&args[0])?;
    match tag.as_str() {
        "RowDefault" => {
            out.push_str("<mrow>");
            for item in items {
                emit_box(item, ctx, out)?;
            }
            out.push_str("</mrow>");
            Some(())
        }
        "Spacer1" | "Spacer2" => {
            let w = items.first().and_then(expr_to_f64).unwrap_or(0.0).max(0.0);
            let h = items.get(1).and_then(expr_to_f64);
            match h {
                Some(h) if h > 0.0 => {
                    let _ = write!(out, "<mspace width=\"{w:.1}px\" height=\"{h:.1}px\"/>");
                }
                _ => {
                    let _ = write!(out, "<mspace width=\"{w:.1}px\"/>");
                }
            }
            Some(())
        }
        "HyperlinkURL" if !items.is_empty() => {
            let mut label = String::new();
            emit_box(&items[0], ctx.upright(), &mut label)?;
            let href = items.get(1).and_then(unquote_box_string).filter(|url| {
                (url.starts_with("https://") || url.starts_with("http://"))
                    && !url.chars().any(char::is_whitespace)
            });
            out.push_str("<mrow class=\"wm-link\"");
            if let Some(url) = href {
                out.push_str(" href=\"");
                push_xml_escaped(out, &url);
                out.push('"');
            }
            out.push('>');
            out.push_str(&label);
            out.push_str("</mrow>");
            Some(())
        }
        "Superscript" if items.len() == 2 => emit_pair("msup", &items[0], &items[1], ctx, out),
        "Subscript" if items.len() == 2 => emit_pair("msub", &items[0], &items[1], ctx, out),
        "Subsuperscript" if items.len() == 3 => {
            emit_triple("msubsup", &items[0], &items[1], &items[2], ctx, out)
        }
        "Mod" if items.len() == 2 => {
            let mut a = String::new();
            let mut b = String::new();
            emit_box(&items[0], ctx, &mut a)?;
            emit_box(&items[1], ctx, &mut b)?;
            let _ = write!(
                out,
                "<mrow>{a}<mo class=\"wm-mono-op\" lspace=\"0.28em\" rspace=\"0.28em\">mod</mo>{b}</mrow>"
            );
            Some(())
        }
        "Entity" if !items.is_empty() => {
            let mut label = String::new();
            emit_box(&items[0], ctx.upright(), &mut label)?;
            let _ = write!(out, "<mrow class=\"wm-entity\">{label}</mrow>");
            Some(())
        }
        _ => None,
    }
}

fn template_items(expr: &Expr) -> Option<&[Expr]> {
    match expr {
        Expr::List(items) => Some(items.as_slice()),
        Expr::FunctionCall { name, args } if name == "List" => Some(args.as_slice()),
        _ => None,
    }
}

fn emit_overscript(base_e: &Expr, over_e: &Expr, ctx: Ctx, out: &mut String) -> Option<()> {
    let mut base = String::new();
    emit_box(base_e, ctx, &mut base)?;
    if let Expr::String(s) = over_e {
        // Fira Math ships no horizontal stretch assembly for macron/overline (U+00AF/U+203E),
        // so draw OverBar with a CSS top border that spans the full base width.
        if matches!(
            s.as_str(),
            "_" | "-" | "\u{203E}" | "\u{00AF}" | "\u{0304}" | "\u{0305}"
        ) {
            let _ = write!(out, "<mrow class=\"wm-overbar\">{base}</mrow>");
            return Some(());
        }
        // `(glyph, stretchy, mono_fallback)` - Fira Math lacks spacing U+02C6/U+02DC/U+02D9,
        // so route those through Atkinson Mono (`.wm-mono-op`) instead of a system font.
        let accent = match s.as_str() {
            "^" | "\u{02C6}" | "\u{0302}" => Some(("\u{02C6}", false, true)),
            "~" | "\u{02DC}" | "\u{0303}" => Some(("\u{02DC}", false, true)),
            "." | "\u{02D9}" => Some(("\u{02D9}", false, true)),
            ".." | "\u{00A8}" => Some(("\u{00A8}", false, false)),
            "\u{2192}" | "\u{F522}" | "\u{F525}" => Some(("\u{2192}", false, false)),
            "\u{21C0}" | "\u{F52D}" => Some(("\u{21C0}", false, false)),
            "\u{23DE}" | "\u{FE37}" => Some(("\u{23DE}", true, false)),
            "\u{23DC}" | "\u{FE35}" => Some(("\u{23DC}", true, false)),
            "\u{23B4}" => Some(("\u{23B4}", true, false)),
            _ => None,
        };
        if let Some((ch, stretchy, mono)) = accent {
            let cls = if mono { " class=\"wm-mono-op\"" } else { "" };
            let st = if stretchy { "true" } else { "false" };
            let _ = write!(
                out,
                "<mover accent=\"true\"><mrow>{base}</mrow><mo{cls} stretchy=\"{st}\">{ch}</mo></mover>"
            );
            return Some(());
        }
    }
    let mut over = String::new();
    emit_box(over_e, ctx, &mut over)?;
    let _ = write!(out, "<mover><mrow>{base}</mrow><mrow>{over}</mrow></mover>");
    Some(())
}

fn emit_underscript(base_e: &Expr, under_e: &Expr, ctx: Ctx, out: &mut String) -> Option<()> {
    let mut base = String::new();
    if matches!(base_e, Expr::String(s) if s == "lim") {
        base.push_str(
            "<mo class=\"wm-mono-op\" movablelimits=\"true\" lspace=\"0\" rspace=\"0\">lim</mo>",
        );
    } else {
        emit_box(base_e, ctx, &mut base)?;
    }
    if let Expr::String(s) = under_e {
        if matches!(s.as_str(), "_" | "-" | "\u{203E}" | "\u{00AF}" | "\u{0332}") {
            let _ = write!(out, "<mrow class=\"wm-underbar\">{base}</mrow>");
            return Some(());
        }
        let under_delim = match s.as_str() {
            "\u{23DF}" | "\u{FE38}" => Some("\u{23DF}"),
            "\u{23DD}" | "\u{FE36}" => Some("\u{23DD}"),
            "\u{23B5}" => Some("\u{23B5}"),
            _ => None,
        };
        if let Some(ch) = under_delim {
            let _ = write!(
                out,
                "<munder accentunder=\"true\"><mrow>{base}</mrow><mo stretchy=\"true\">{ch}</mo></munder>"
            );
            return Some(());
        }
    }
    let mut under = String::new();
    emit_box(under_e, ctx, &mut under)?;
    let _ = write!(
        out,
        "<munder><mrow>{base}</mrow><mrow>{under}</mrow></munder>"
    );
    Some(())
}

fn emit_frame_box(args: &[Expr], ctx: Ctx, out: &mut String) -> Option<()> {
    let mut body = String::new();
    emit_box(&args[0], ctx, &mut body)?;
    let style = parse_frame_opts(&args[1..], false)?;
    out.push_str("<mrow class=\"wm-frame\"");
    if !style.is_empty() {
        let _ = write!(out, " style=\"{style}\"");
    }
    out.push('>');
    out.push_str(&body);
    out.push_str("</mrow>");
    Some(())
}

fn emit_grid_box(args: &[Expr], ctx: Ctx, out: &mut String) -> Option<()> {
    let Expr::List(rows) = &args[0] else {
        return None;
    };
    // Piecewise: GridBox[{{"\u{F361}", inner_grid}}, ...]
    if let [Expr::List(only)] = rows.as_slice() {
        if let [Expr::String(marker), inner] = only.as_slice() {
            if marker == "\u{F361}" {
                let mut inner_ml = String::new();
                emit_grid_box_class(inner, "wm-piecewise", ctx, &mut inner_ml)?;
                let _ = write!(
                    out,
                    "<mrow><mo stretchy=\"true\" lspace=\"0\" rspace=\"0.2em\">{{</mo>{inner_ml}</mrow>"
                );
                return Some(());
            }
        }
    }
    emit_grid_box_class_with_opts(rows, &args[1..], "wm-grid", ctx, out)
}

fn emit_grid_box_class(expr: &Expr, cls: &str, ctx: Ctx, out: &mut String) -> Option<()> {
    match expr {
        Expr::FunctionCall { name, args } if name == "GridBox" && !args.is_empty() => {
            let Expr::List(rows) = &args[0] else {
                return None;
            };
            emit_grid_box_class_with_opts(rows, &args[1..], cls, ctx, out)
        }
        Expr::FunctionCall { name, args } if name == "TagBox" && !args.is_empty() => {
            emit_grid_box_class(&args[0], cls, ctx, out)
        }
        other => emit_box(other, ctx, out),
    }
}

fn emit_grid_box_class_with_opts(
    rows: &[Expr],
    opts: &[Expr],
    base_cls: &str,
    ctx: Ctx,
    out: &mut String,
) -> Option<()> {
    let mut align: Option<AlignSpec> = None;
    let mut framed = false;
    let mut all_dividers = false;
    for opt in opts {
        if let Some((k, v)) = option_pair(opt) {
            match k {
                "ColumnAlignments" => align = parse_align_spec(v),
                "GridFrame" => {
                    if matches!(v, Expr::Identifier(s) if s == "True") {
                        framed = true;
                    }
                }
                "GridBoxDividers" => {
                    if matches!(v, Expr::Identifier(s) if s == "All") {
                        all_dividers = true;
                    }
                }
                _ => {}
            }
        }
    }
    let mut cls = base_cls.to_string();
    if all_dividers {
        cls.push_str(" wm-grid-all");
    } else if framed {
        cls.push_str(" wm-grid-frame");
    }
    let _ = write!(out, "<mtable class=\"{cls}\">");
    for row in rows {
        out.push_str("<mtr>");
        let cells: &[Expr] = match row {
            Expr::List(items) => items.as_slice(),
            single => std::slice::from_ref(single),
        };
        for (ci, cell) in cells.iter().enumerate() {
            let cell_align = align.as_ref().map(|spec| spec.for_col(ci));
            out.push_str(mtd_open_tag(cell_align));
            emit_box(cell, ctx, out)?;
            out.push_str("</mtd>");
        }
        out.push_str("</mtr>");
    }
    out.push_str("</mtable>");
    Some(())
}

/// Returns the opening `<mtd>` tag for a horizontal alignment.
///
/// Blink's MathML Core layout centers `<mtd>` children via its UA `-internal-center` rule.
/// Setting plain `text-align: center` or `right` overrides it to left because MathML
/// children are block-level math boxes. Omitting the attribute for center preserves UA
/// centering, while `.wm-al` / `.wm-ar` apply both standard and `-webkit-` alignment in CSS.
pub(super) fn mtd_open_tag(align: Option<&str>) -> &'static str {
    match align {
        Some("left") => "<mtd class=\"wm-al\">",
        Some("right") => "<mtd class=\"wm-ar\">",
        _ => "<mtd>",
    }
}

/// Groups balanced stretchy delimiters (`()`, `[]`, `⌊⌋`, `⌈⌉`, `⟨⟩`, `||`, `‖‖`) into
/// nested `<mrow>`s so Blink stretches each pair only to the height of its own enclosed
/// expression rather than the entire surrounding row.
///
/// Symmetric bars (`|` and `‖`) are paired context-sensitively: an opening bar follows a
/// prefix position (`!prev_was_value`), while a closing bar follows a value when a matching
/// bar sits on top of the stack. Infix `|` (`a | b | c`, `Alternatives`) stays unpaired.
fn emit_row_items(items: &[Expr], ctx: Ctx, out: &mut String) -> Option<()> {
    if items.is_empty() {
        return Some(());
    }
    if items
        .iter()
        .any(|it| matches!(it, Expr::String(s) if s.contains('\n')))
    {
        return emit_multiline_row(items, ctx, out);
    }
    let pairs = collect_delim_pairs(items, true)
        .or_else(|| collect_delim_pairs(items, false))
        .unwrap_or_default();

    out.push_str("<mrow>");
    emit_row_slice(items, 0, items.len(), &pairs, ctx, out)?;
    out.push_str("</mrow>");
    Some(())
}

fn collect_delim_pairs(items: &[Expr], include_bars: bool) -> Option<Vec<(usize, usize)>> {
    let mut stack: Vec<(usize, char)> = Vec::new();
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    let mut prev_was_value = false;
    for (i, item) in items.iter().enumerate() {
        if let Some(ch) = stretchy_bracket_char(item) {
            if matches!(ch, '(' | '[' | '\u{230A}' | '\u{2308}' | '\u{27E8}') {
                stack.push((i, ch));
                prev_was_value = false;
            } else {
                let (o, open) = stack.pop()?;
                if !delim_matches(open, ch) || i <= o + 1 {
                    return None;
                }
                pairs.push((o, i));
                prev_was_value = true;
            }
            continue;
        }
        if include_bars {
            if let Some(bar) = bar_delim_kind(item) {
                match bar {
                    BarDelim::Open(ch) => {
                        stack.push((i, ch));
                        prev_was_value = false;
                    }
                    BarDelim::Close(ch) => {
                        let (o, open) = stack.pop()?;
                        if open != ch || i <= o + 1 {
                            return None;
                        }
                        pairs.push((o, i));
                        prev_was_value = true;
                    }
                    BarDelim::Either(ch) => {
                        if !prev_was_value {
                            stack.push((i, ch));
                        } else if stack
                            .last()
                            .is_some_and(|&(o, open)| open == ch && i > o + 1)
                        {
                            let (o, _) = stack.pop().unwrap();
                            pairs.push((o, i));
                        } else {
                            // Infix bar (e.g. `Alternatives` `a | b | c`).
                            prev_was_value = false;
                        }
                    }
                }
                continue;
            }
        }
        prev_was_value = !is_prefix_context_token(item);
    }
    stack.is_empty().then_some(pairs)
}

fn emit_row_slice(
    items: &[Expr],
    start: usize,
    end: usize,
    pairs: &[(usize, usize)],
    ctx: Ctx,
    out: &mut String,
) -> Option<()> {
    let mut i = start;
    let mut prev_was_value = false;
    while i < end {
        if let Some(&(_, close)) = pairs.iter().find(|&&(o, c)| o == i && c < end) {
            out.push_str("<mrow>");
            emit_delim_open(&items[i], out);
            emit_row_slice(items, i + 1, close, pairs, ctx, out)?;
            emit_delim_close(&items[close], out);
            out.push_str("</mrow>");
            prev_was_value = true;
            i = close + 1;
            continue;
        }
        let item = &items[i];
        // Product space token `" "` emitted by StandardForm `Times`.
        if matches!(item, Expr::String(s) if s == " ") {
            if prev_was_value && i + 1 < end {
                out.push_str("<mspace width=\"0.16em\"/>");
            }
            i += 1;
            continue;
        }
        // Unary prefix `+`/`-` when not preceded by a value.
        if !prev_was_value {
            if let Expr::String(s) = item {
                if s == "-" || s == "+" || s == "\u{00B1}" || s == "\u{2213}" {
                    let glyph = if s == "-" { "\u{2212}" } else { s.as_str() };
                    let _ = write!(
                        out,
                        "<mo form=\"prefix\" lspace=\"0\" rspace=\"0\">{glyph}</mo>"
                    );
                    i += 1;
                    continue;
                }
            }
        }
        emit_box(item, ctx, out)?;
        // Add a modest breathing gap after a large operator or `lim` followed by an operand.
        if is_large_op_box(item) && i + 1 < end && !is_separator_or_closer(&items[i + 1]) {
            out.push_str("<mspace width=\"0.14em\"/>");
        }
        prev_was_value = !is_prefix_context_token(item);
        i += 1;
    }
    Some(())
}

fn emit_multiline_row(items: &[Expr], ctx: Ctx, out: &mut String) -> Option<()> {
    let mut lines: Vec<Vec<Expr>> = vec![Vec::new()];
    for item in items {
        if let Expr::String(s) = item {
            if s.contains('\n') {
                let quoted = s.len() >= 2 && s.starts_with('"') && s.ends_with('"');
                let decoded = if quoted {
                    unquote_box_string(item).unwrap_or_else(|| s[1..s.len() - 1].to_string())
                } else {
                    s.clone()
                };
                for (li, part) in decoded.split('\n').enumerate() {
                    let part = part.strip_suffix('\r').unwrap_or(part);
                    if li > 0 {
                        lines.push(Vec::new());
                    }
                    if !part.is_empty() {
                        let tok = if quoted {
                            let escaped = part.replace('\\', "\\\\").replace('"', "\\\"");
                            format!("\"{escaped}\"")
                        } else {
                            part.to_string()
                        };
                        lines.last_mut().unwrap().push(Expr::String(tok));
                    }
                }
                continue;
            }
        }
        lines.last_mut().unwrap().push(item.clone());
    }
    out.push_str("<mtable class=\"wm-lines\">");
    for line in &lines {
        out.push_str("<mtr><mtd>");
        if line.is_empty() {
            out.push_str("<mspace height=\"0.9em\" depth=\"0.25em\"/>");
        } else {
            emit_row_items(line, ctx, out)?;
        }
        out.push_str("</mtd></mtr>");
    }
    out.push_str("</mtable>");
    Some(())
}

fn stretchy_bracket_char(expr: &Expr) -> Option<char> {
    let Expr::String(s) = expr else {
        return None;
    };
    let mut chars = s.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    match c {
        '(' | ')' | '[' | ']' | '\u{230A}' | '\u{230B}' | '\u{2308}' | '\u{2309}' | '\u{27E8}'
        | '\u{27E9}' => Some(c),
        '\u{2329}' => Some('\u{27E8}'),
        '\u{232A}' => Some('\u{27E9}'),
        _ => None,
    }
}

enum BarDelim {
    Open(char),
    Close(char),
    Either(char),
}

fn bar_delim_kind(expr: &Expr) -> Option<BarDelim> {
    let Expr::String(s) = expr else {
        return None;
    };
    match s.as_str() {
        "\u{F603}" => Some(BarDelim::Open('|')),
        "\u{F604}" => Some(BarDelim::Close('|')),
        "\u{F605}" => Some(BarDelim::Open('\u{2016}')),
        "\u{F606}" => Some(BarDelim::Close('\u{2016}')),
        "|" => Some(BarDelim::Either('|')),
        "\u{2016}" => Some(BarDelim::Either('\u{2016}')),
        _ => None,
    }
}

fn bar_delim(expr: &Expr) -> Option<char> {
    match bar_delim_kind(expr)? {
        BarDelim::Open(c) | BarDelim::Close(c) | BarDelim::Either(c) => Some(c),
    }
}

fn delim_matches(open: char, close: char) -> bool {
    matches!(
        (open, close),
        ('(', ')')
            | ('[', ']')
            | ('\u{230A}', '\u{230B}')
            | ('\u{2308}', '\u{2309}')
            | ('\u{27E8}', '\u{27E9}')
    )
}

fn emit_delim_open(expr: &Expr, out: &mut String) {
    let ch = stretchy_bracket_char(expr)
        .or_else(|| bar_delim(expr))
        .unwrap_or('(');
    let _ = write!(
        out,
        "<mo form=\"prefix\" stretchy=\"true\" symmetric=\"true\" lspace=\"0\" rspace=\"0.04em\">{ch}</mo>"
    );
}

fn emit_delim_close(expr: &Expr, out: &mut String) {
    let ch = stretchy_bracket_char(expr)
        .or_else(|| bar_delim(expr))
        .unwrap_or(')');
    let _ = write!(
        out,
        "<mo form=\"postfix\" stretchy=\"true\" symmetric=\"true\" lspace=\"0.04em\" rspace=\"0\">{ch}</mo>"
    );
}

fn is_large_op_box(expr: &Expr) -> bool {
    match expr {
        Expr::String(s) => is_large_op_str(s),
        Expr::FunctionCall { name, args }
            if matches!(
                name.as_str(),
                "UnderscriptBox" | "UnderoverscriptBox" | "SubsuperscriptBox" | "SubscriptBox"
            ) && !args.is_empty() =>
        {
            matches!(&args[0], Expr::String(s) if is_large_op_str(s) || s == "lim")
        }
        _ => false,
    }
}

pub(super) fn is_large_op_str(s: &str) -> bool {
    matches!(
        s,
        "\u{2211}"
            | "\u{220F}"
            | "\u{2210}"
            | "\u{22C3}"
            | "\u{22C2}"
            | "\u{2A01}"
            | "\u{2A02}"
            | "\u{2A00}"
            | "\u{222B}"
            | "\u{222C}"
            | "\u{222D}"
            | "\u{222E}"
    )
}

fn is_separator_or_closer(expr: &Expr) -> bool {
    let Expr::String(s) = expr else {
        return false;
    };
    matches!(
        s.as_str(),
        "," | ";"
            | ")"
            | "]"
            | "}"
            | "\u{301B}"
            | "\u{27E7}"
            | "\u{230B}"
            | "\u{2309}"
            | "\u{27E9}"
            | "|"
            | "\u{2016}"
            | "+"
            | "-"
            | "="
            | "=="
            | "!="
            | "<"
            | ">"
            | "<="
            | ">="
    )
}

fn is_prefix_context_token(expr: &Expr) -> bool {
    let Expr::String(s) = expr else {
        return false;
    };
    let clean = s.trim();
    matches!(
        clean,
        "" | "("
            | "["
            | "{"
            | "\u{301A}"
            | "\u{27E6}"
            | "<|"
            | ","
            | ";"
            | ";;"
            | "+"
            | "-"
            | "\u{00B1}"
            | "\u{2213}"
            | "="
            | "=="
            | "!="
            | "<"
            | ">"
            | "<="
            | ">="
            | "\u{2260}"
            | "\u{2264}"
            | "\u{2265}"
            | "\u{2261}"
            | "\u{2262}"
            | "==="
            | "=!="
            | ":="
            | "+="
            | "-="
            | "*="
            | "/="
            | "^="
            | "->"
            | ":>"
            | "\u{2192}"
            | "\u{29F4}"
            | "\u{F522}"
            | "\u{F51F}"
            | "\u{21A6}"
            | "&&"
            | "||"
            | "|"
            | "\u{2227}"
            | "\u{2228}"
            | "\u{00D7}"
            | "/."
            | "//."
            | "/:"
            | "/;"
            | "^:="
            | "/@"
            | "@@"
            | "@@@"
            | "\u{2060}"
    )
}
