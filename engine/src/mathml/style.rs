//! Style, color, frame, alignment, and option parsing helpers for MathML emission.

use std::fmt::Write as _;

use woxi::syntax::{string_to_expr, Expr};

use super::boxes::emit_box;
use super::Ctx;

pub(super) enum AlignSpec {
    Uniform(&'static str),
    PerColumn(Vec<&'static str>),
}

impl AlignSpec {
    pub(super) fn for_col(&self, index: usize) -> &'static str {
        match self {
            Self::Uniform(a) => a,
            Self::PerColumn(cols) => cols
                .get(index)
                .or_else(|| cols.last())
                .copied()
                .unwrap_or("center"),
        }
    }
}

fn parse_align_atom(expr: &Expr) -> Option<&'static str> {
    let Expr::Identifier(s) = expr else {
        return None;
    };
    match s.as_str() {
        "Left" => Some("left"),
        "Right" => Some("right"),
        "Center" | "Automatic" => Some("center"),
        _ => None,
    }
}

pub(super) fn parse_align_spec(expr: &Expr) -> Option<AlignSpec> {
    if let Some(a) = parse_align_atom(expr) {
        return Some(AlignSpec::Uniform(a));
    }
    let Expr::List(items) = expr else {
        return None;
    };
    if items.is_empty() {
        return Some(AlignSpec::Uniform("center"));
    }
    // `{horiz, vert}` vs `{{col1, col2, ...}}` vs `{col1, col2, ...}`.
    if let Some(Expr::List(cols)) = items.first() {
        let parsed: Option<Vec<_>> = cols.iter().map(parse_align_atom).collect();
        return parsed.map(AlignSpec::PerColumn);
    }
    if items.len() == 2
        && matches!(
            &items[1],
            Expr::Identifier(v) if matches!(v.as_str(), "Top" | "Bottom" | "Baseline" | "Automatic")
        )
    {
        return parse_align_atom(&items[0]).map(AlignSpec::Uniform);
    }
    let parsed: Option<Vec<_>> = items.iter().map(parse_align_atom).collect();
    parsed.map(AlignSpec::PerColumn)
}

/// Parses `Framed` / `FrameBox` options into an inline CSS style string.
/// When `strict` is true, unrecognized options return `None` so callers can fall back to SVG.
pub(super) fn parse_frame_opts(opts: &[Expr], strict: bool) -> Option<String> {
    let mut style = String::new();
    let mut bg_rgb = None;
    for opt in opts {
        let Some((k, v)) = option_pair(opt) else {
            if strict {
                return None;
            }
            continue;
        };
        match k {
            "FrameStyle" => {
                if let Some((r, g, b)) = parse_color(v) {
                    let _ = write!(style, "border-color:rgb({r},{g},{b});");
                } else if strict {
                    return None;
                }
            }
            "Background" => {
                if let Some((r, g, b)) = parse_color(v) {
                    let _ = write!(style, "background:rgb({r},{g},{b});");
                    bg_rgb = Some((r, g, b));
                } else if strict {
                    return None;
                }
            }
            "RoundingRadius" => {
                if let Some(rad) = expr_to_f64(v).filter(|r| *r >= 0.0 && *r <= 64.0) {
                    let _ = write!(style, "border-radius:{rad:.1}px;");
                } else if strict {
                    return None;
                }
            }
            "FrameMargins" => {
                if let Some(m) = expr_to_f64(v).filter(|m| *m >= 0.0 && *m <= 64.0) {
                    let _ = write!(style, "padding:{m:.1}px;");
                } else if let Expr::List(pair) = v {
                    if pair.len() == 2 {
                        let h = expr_to_f64(&pair[0]).filter(|m| *m >= 0.0 && *m <= 64.0);
                        let vt = expr_to_f64(&pair[1]).filter(|m| *m >= 0.0 && *m <= 64.0);
                        if let (Some(h), Some(vt)) = (h, vt) {
                            let _ = write!(style, "padding:{vt:.1}px {h:.1}px;");
                            continue;
                        }
                    }
                    if strict {
                        return None;
                    }
                } else if strict {
                    return None;
                }
            }
            _ if strict => return None,
            _ => {}
        }
    }
    if let Some((r, g, b)) = bg_rgb {
        if let Some(fg) = contrast_color(r, g, b) {
            let _ = write!(style, "color:{fg};");
        }
    }
    Some(style)
}

pub(super) fn emit_style_box(args: &[Expr], mut ctx: Ctx, out: &mut String) -> Option<()> {
    let mut style = String::new();
    let mut has_font_color = false;
    let mut bg_rgb: Option<(u8, u8, u8)> = None;
    let mut show_contents = true;
    for opt in flatten_directives(&args[1..]) {
        if let Some((k, v)) = option_pair(opt) {
            match k {
                "FontSize" => {
                    if let Some(sz) = parse_font_size(v) {
                        let _ = write!(style, "font-size:{sz};");
                    }
                }
                "FontWeight" => {
                    if matches!(v, Expr::Identifier(w) | Expr::String(w) if w == "Bold") {
                        style.push_str("font-weight:700;");
                    } else if matches!(v, Expr::Identifier(w) | Expr::String(w) if w == "Plain") {
                        style.push_str("font-weight:400;");
                    }
                }
                "FontSlant" => {
                    if matches!(v, Expr::Identifier(s) | Expr::String(s) if s == "Italic" || s == "Oblique")
                    {
                        style.push_str("font-style:italic;");
                    } else if matches!(v, Expr::Identifier(s) | Expr::String(s) if s == "Plain") {
                        ctx = ctx.upright();
                        style.push_str("font-style:normal;");
                    }
                }
                "SingleLetterItalics" => {
                    if matches!(v, Expr::Identifier(b) if b == "False") {
                        ctx = ctx.upright();
                    }
                }
                "FontColor" => {
                    if let Some((r, g, b)) = parse_color(v) {
                        let _ = write!(style, "color:rgb({r},{g},{b});");
                        has_font_color = true;
                    }
                }
                "Background" => {
                    if let Some((r, g, b)) = parse_color(v) {
                        let _ = write!(
                            style,
                            "background:rgb({r},{g},{b});padding:1px 4px;border-radius:3px;"
                        );
                        bg_rgb = Some((r, g, b));
                    }
                }
                "FontFamily" => {
                    if let Expr::String(ff) = v {
                        let mapped = map_font_family(&unquote_str(ff));
                        let _ = write!(style, "--wm-ff:{mapped};font-family:{mapped};");
                    }
                }
                "ShowContents" => {
                    if matches!(v, Expr::Identifier(b) if b == "False") {
                        show_contents = false;
                    }
                }
                "Opacity" => {
                    if let Some(a) = expr_to_f64(v) {
                        let _ = write!(style, "opacity:{:.3};", a.clamp(0.0, 1.0));
                    }
                }
                _ => {}
            }
            continue;
        }
        match opt {
            Expr::Identifier(s) if s == "Bold" => style.push_str("font-weight:700;"),
            Expr::Identifier(s) if s == "Italic" => style.push_str("font-style:italic;"),
            Expr::Identifier(s) if s == "Plain" => {
                ctx = ctx.upright();
                style.push_str("font-style:normal;font-weight:400;");
            }
            Expr::Identifier(s) if s == "Underlined" => {
                style.push_str("text-decoration:underline;");
            }
            Expr::FunctionCall { name, args: oa } if name == "Opacity" && !oa.is_empty() => {
                if let Some(a) = expr_to_f64(&oa[0]) {
                    let _ = write!(style, "opacity:{:.3};", a.clamp(0.0, 1.0));
                }
            }
            other => {
                if let Some(sz) = parse_font_size(other) {
                    let _ = write!(style, "font-size:{sz};");
                } else if let Some((r, g, b)) = parse_color(other) {
                    let _ = write!(style, "color:rgb({r},{g},{b});");
                    has_font_color = true;
                }
            }
        }
    }
    if !has_font_color {
        if let Some((r, g, b)) = bg_rgb {
            if let Some(fg) = contrast_color(r, g, b) {
                let _ = write!(style, "color:{fg};");
            }
        }
    }
    if !show_contents {
        style.push_str("visibility:hidden;");
    }
    let mut body = String::new();
    emit_box(&args[0], ctx, &mut body)?;
    if style.is_empty() {
        out.push_str(&body);
    } else {
        let _ = write!(out, "<mrow style=\"{style}\">{body}</mrow>");
    }
    Some(())
}

fn flatten_directives(args: &[Expr]) -> Vec<&Expr> {
    let mut out = Vec::new();
    for arg in args {
        match arg {
            Expr::List(items) => out.extend(flatten_directives(items)),
            Expr::FunctionCall { name, args: inner } if name == "Directive" => {
                out.extend(flatten_directives(inner));
            }
            other => out.push(other),
        }
    }
    out
}

fn map_font_family(ff: &str) -> &'static str {
    let lower = ff.trim().to_ascii_lowercase();
    if lower.contains("times") || lower == "serif" || lower.contains("georgia") {
        "'Times New Roman', serif"
    } else if lower.contains("mono") || lower.contains("courier") {
        "var(--woxi-mono)"
    } else {
        "var(--woxi-ui)"
    }
}

pub(super) fn unquote_str(s: &str) -> String {
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        match string_to_expr(s) {
            Ok(Expr::String(ref inner)) => inner.clone(),
            _ => s[1..s.len() - 1].to_string(),
        }
    } else {
        s.to_string()
    }
}

pub(super) fn unquote_box_string(expr: &Expr) -> Option<String> {
    let Expr::String(s) = expr else {
        return None;
    };
    Some(unquote_str(s))
}

pub(super) fn option_pair(expr: &Expr) -> Option<(&str, &Expr)> {
    match expr {
        Expr::Rule {
            pattern,
            replacement,
        } => match pattern.as_ref() {
            Expr::Identifier(k) => Some((k.as_str(), replacement.as_ref())),
            _ => None,
        },
        Expr::FunctionCall { name, args } if name == "Rule" && args.len() == 2 => match &args[0] {
            Expr::Identifier(k) => Some((k.as_str(), &args[1])),
            _ => None,
        },
        _ => None,
    }
}

pub(super) fn expr_to_f64(expr: &Expr) -> Option<f64> {
    match expr {
        Expr::Integer(n) => Some(*n as f64),
        Expr::Real(r) if r.is_finite() => Some(*r),
        Expr::FunctionCall { name, args } if name == "Rational" && args.len() == 2 => {
            let a = expr_to_f64(&args[0])?;
            let b = expr_to_f64(&args[1])?;
            (b != 0.0).then_some(a / b)
        }
        _ => None,
    }
}

fn parse_font_size(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Integer(_) | Expr::Real(_) => {
            let sz = expr_to_f64(expr)?;
            (sz > 0.0 && sz <= 200.0).then(|| format!("{sz:.1}px"))
        }
        Expr::Identifier(name) => Some(
            match name.as_str() {
                "Tiny" => "0.65em",
                "Small" => "0.82em",
                "Medium" => "1em",
                "Large" => "1.35em",
                "Larger" => "1.15em",
                "Smaller" => "0.85em",
                "Subsubsection" | "Subsection" => "1.2em",
                "Section" => "1.45em",
                "Title" => "2em",
                _ => return None,
            }
            .to_string(),
        ),
        _ => None,
    }
}

pub(super) fn parse_color(expr: &Expr) -> Option<(u8, u8, u8)> {
    let ch = |e: &Expr| -> Option<u8> {
        let v = expr_to_f64(e)?;
        Some((v.clamp(0.0, 1.0) * 255.0).round() as u8)
    };
    match expr {
        Expr::Identifier(name) => Some(match name.as_str() {
            "Black" => (0, 0, 0),
            "White" => (255, 255, 255),
            "Red" => (229, 57, 53),
            "Green" => (46, 160, 67),
            "Blue" => (66, 133, 244),
            "Yellow" => (255, 235, 59),
            "Orange" => (255, 145, 0),
            "Purple" => (156, 39, 176),
            "Magenta" => (233, 30, 99),
            "Cyan" => (0, 188, 212),
            "Brown" => (153, 102, 51),
            "Pink" => (255, 128, 171),
            "Gray" => (128, 128, 128),
            "LightGray" => (204, 204, 204),
            "LightRed" => (255, 205, 210),
            "LightGreen" => (200, 230, 201),
            "LightBlue" => (187, 222, 251),
            "LightYellow" => (255, 249, 196),
            "LightOrange" => (255, 224, 178),
            "Darker" => (64, 64, 64),
            _ => return None,
        }),
        Expr::FunctionCall { name, args } if name == "RGBColor" && args.len() >= 3 => {
            Some((ch(&args[0])?, ch(&args[1])?, ch(&args[2])?))
        }
        Expr::FunctionCall { name, args } if name == "RGBColor" && args.len() == 1 => {
            let Expr::List(items) = &args[0] else {
                return None;
            };
            if items.len() >= 3 {
                Some((ch(&items[0])?, ch(&items[1])?, ch(&items[2])?))
            } else {
                None
            }
        }
        Expr::FunctionCall { name, args } if name == "GrayLevel" && !args.is_empty() => {
            let g = ch(&args[0])?;
            Some((g, g, g))
        }
        Expr::FunctionCall { name, args } if name == "Hue" && !args.is_empty() => {
            let h = expr_to_f64(&args[0])?.rem_euclid(1.0) * 6.0;
            let s = args
                .get(1)
                .and_then(expr_to_f64)
                .unwrap_or(1.0)
                .clamp(0.0, 1.0);
            let v = args
                .get(2)
                .and_then(expr_to_f64)
                .unwrap_or(1.0)
                .clamp(0.0, 1.0);
            let c = v * s;
            let x = c * (1.0 - (h % 2.0 - 1.0).abs());
            let m = v - c;
            let (r, g, b) = match h as u32 {
                0 => (c, x, 0.0),
                1 => (x, c, 0.0),
                2 => (0.0, c, x),
                3 => (0.0, x, c),
                4 => (x, 0.0, c),
                _ => (c, 0.0, x),
            };
            Some((
                ((r + m) * 255.0).round() as u8,
                ((g + m) * 255.0).round() as u8,
                ((b + m) * 255.0).round() as u8,
            ))
        }
        _ => None,
    }
}

/// Returns a legible foreground color when a user sets an explicit bright or dark background
/// without choosing a `FontColor` (e.g. `Style[2 x, Background -> Yellow]` in dark mode).
pub(super) fn contrast_color(r: u8, g: u8, b: u8) -> Option<&'static str> {
    let lum = 0.299 * r as f64 + 0.587 * g as f64 + 0.114 * b as f64;
    if lum > 170.0 {
        Some("#1b1b1b")
    } else if lum < 90.0 {
        Some("#f0f0f0")
    } else {
        None
    }
}
