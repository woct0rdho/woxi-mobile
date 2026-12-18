use crate::svg::{find_attr, find_tag_end, format_hex, unescape_xml};

use super::types::{is_plain_runs, Segment, TextRun};
use super::AXIS_ALIGNED_SLACK;

/// A parsed SVG opening or closing tag with attributes and (for `<text>`) raw inner markup.
pub(super) struct Element<'a> {
    pub(super) name: &'a str,
    pub(super) attrs: Vec<(&'a str, &'a str)>,
    pub(super) text: &'a str,
    pub(super) is_close: bool,
    pub(super) self_closing: bool,
}

impl<'a> Element<'a> {
    pub(super) fn attr(&self, name: &str) -> Option<&'a str> {
        self.attrs
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| *value)
    }

    pub(super) fn number(&self, name: &str) -> Option<f64> {
        self.attr(name)?
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
    }

    pub(super) fn opacity(&self) -> f64 {
        self.number("opacity").unwrap_or(1.0).clamp(0.0, 1.0)
    }

    pub(super) fn stroke_width(&self) -> f64 {
        self.number("stroke-width").unwrap_or(1.0)
    }

    pub(super) fn has_visible_fill(&self) -> bool {
        let Some(fill) = self.attr("fill").map(str::trim) else {
            return false;
        };
        if fill.eq_ignore_ascii_case("none") || fill.eq_ignore_ascii_case("transparent") {
            return false;
        }
        if self.number("fill-opacity").unwrap_or(1.0) <= 0.0 {
            return false;
        }
        color_of(fill).is_some()
    }

    pub(super) fn has_visible_stroke(&self) -> bool {
        let Some(stroke) = self.attr("stroke").map(str::trim) else {
            return false;
        };
        if stroke.eq_ignore_ascii_case("none") || stroke.eq_ignore_ascii_case("transparent") {
            return false;
        }
        if self.stroke_width() <= 0.0 || self.number("stroke-opacity").unwrap_or(1.0) <= 0.0 {
            return false;
        }
        color_of(stroke).is_some()
    }

    /// Ink that draws nothing: hidden, zero opacity, or neither visible fill nor visible stroke.
    pub(super) fn invisible(&self) -> bool {
        if self.opacity() <= 0.0 {
            return true;
        }
        if matches!(self.attr("visibility"), Some("hidden" | "collapse"))
            || self.attr("display") == Some("none")
        {
            return true;
        }
        !self.has_visible_fill() && !self.has_visible_stroke()
    }
}

fn is_container_tag(name: &str) -> bool {
    matches!(name, "svg" | "g" | "defs" | "clipPath")
}

fn parse_attrs(tail: &str) -> Option<Vec<(&str, &str)>> {
    let bytes = tail.as_bytes();
    let mut attrs = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let key_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
        {
            i += 1;
        }
        if i == key_start {
            return None;
        }
        let key = &tail[key_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            return None;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        let quote = bytes[i];
        if quote != b'"' && quote != b'\'' {
            return None;
        }
        i += 1;
        let val_start = i;
        while i < bytes.len() && bytes[i] != quote {
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        attrs.push((key, &tail[val_start..i]));
        i += 1;
    }
    Some(attrs)
}

pub(super) fn elements(svg: &str) -> Option<Vec<Element<'_>>> {
    let mut out = Vec::new();
    let mut rest = svg;
    while let Some(start) = rest.find('<') {
        let after = &rest[start + 1..];
        if let Some(comment) = after.strip_prefix("!--") {
            let end = comment.find("-->")?;
            rest = &comment[end + 3..];
            continue;
        }
        if let Some(cdata) = after.strip_prefix("![CDATA[") {
            let end = cdata.find("]]>")?;
            rest = &cdata[end + 3..];
            continue;
        }
        let end = find_tag_end(after)?;
        let tag = &after[..end];
        rest = &after[end + 1..];
        if tag.starts_with('?') || tag.starts_with('!') {
            continue;
        }
        if let Some(closed) = tag.strip_prefix('/') {
            let name = closed.trim();
            if is_container_tag(name) {
                out.push(Element {
                    name,
                    attrs: Vec::new(),
                    text: "",
                    is_close: true,
                    self_closing: false,
                });
            }
            continue;
        }
        let trimmed = tag.trim_end();
        let self_closing = trimmed.ends_with('/');
        let body = if self_closing {
            trimmed[..trimmed.len() - 1].trim_end()
        } else {
            trimmed
        };
        let mut parts = body.splitn(2, char::is_whitespace);
        let name = parts.next().unwrap_or("");
        if name.is_empty() {
            return None;
        }
        if name == "title" {
            // Tooltip `<title>...</title>` metadata (e.g. Histogram bars) draws no ink.
            if !self_closing {
                let close = rest.find("</title>")?;
                rest = &rest[close + "</title>".len()..];
            }
            continue;
        }
        let attrs = parse_attrs(parts.next().unwrap_or(""))?;
        let text = if self_closing || name != "text" {
            ""
        } else {
            let close = rest.find("</text>")?;
            let inner = &rest[..close];
            rest = &rest[close + "</text>".len()..];
            inner
        };
        out.push(Element {
            name,
            attrs,
            text,
            is_close: false,
            self_closing,
        });
    }
    Some(out)
}

fn parse_channel(token: &str) -> Option<u8> {
    let token = token.trim();
    if let Some(pct) = token.strip_suffix('%') {
        let v = pct.trim().parse::<f64>().ok()?;
        if !v.is_finite() {
            return None;
        }
        Some((v * 2.55).round().clamp(0.0, 255.0) as u8)
    } else if let Ok(v) = token.parse::<u8>() {
        Some(v)
    } else {
        let v = token.parse::<f64>().ok()?;
        if !v.is_finite() {
            return None;
        }
        Some(v.round().clamp(0.0, 255.0) as u8)
    }
}

/// `#RGB`, `#RRGGBB`, common named colors, `rgb(r,g,b)` or `rgba(r,g,b,a)` normalized to
/// uppercase `#RRGGBB` (or `rgba(r,g,b,a)` when partially transparent).
pub(super) fn color_of(text: &str) -> Option<String> {
    let value = text.trim();
    if let Some(hex) = value.strip_prefix('#') {
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        return match hex.len() {
            3 => {
                let mut out = String::with_capacity(7);
                out.push('#');
                for ch in hex.chars() {
                    let up = ch.to_ascii_uppercase();
                    out.push(up);
                    out.push(up);
                }
                Some(out)
            }
            6 => Some(format!("#{}", hex.to_ascii_uppercase())),
            _ => None,
        };
    }
    if value.eq_ignore_ascii_case("none")
        || value.eq_ignore_ascii_case("transparent")
        || value.eq_ignore_ascii_case("currentcolor")
    {
        return None;
    }
    let named = if value.eq_ignore_ascii_case("black") {
        Some("#000000")
    } else if value.eq_ignore_ascii_case("white") {
        Some("#FFFFFF")
    } else if value.eq_ignore_ascii_case("red") {
        Some("#FF0000")
    } else if value.eq_ignore_ascii_case("green") {
        Some("#008000")
    } else if value.eq_ignore_ascii_case("blue") {
        Some("#0000FF")
    } else if value.eq_ignore_ascii_case("gray") || value.eq_ignore_ascii_case("grey") {
        Some("#808080")
    } else {
        None
    };
    if let Some(hex) = named {
        return Some(hex.to_string());
    }
    if let Some(inner) = value.strip_prefix("rgb(").and_then(|s| s.strip_suffix(')')) {
        let parts: Vec<u8> = inner.split(',').map(parse_channel).collect::<Option<_>>()?;
        return (parts.len() == 3).then(|| format_hex((parts[0], parts[1], parts[2])));
    }
    if let Some(inner) = value
        .strip_prefix("rgba(")
        .and_then(|s| s.strip_suffix(')'))
    {
        let raw: Vec<&str> = inner.split(',').collect();
        if raw.len() != 4 {
            return None;
        }
        let r = parse_channel(raw[0])?;
        let g = parse_channel(raw[1])?;
        let b = parse_channel(raw[2])?;
        let a = raw[3].trim().parse::<f64>().ok()?;
        if !a.is_finite() || a <= 0.0 {
            return None;
        }
        if a >= 0.999 {
            return Some(format_hex((r, g, b)));
        }
        return Some(format!("rgba({r},{g},{b},{:.3})", a.clamp(0.0, 1.0)));
    }
    None
}

/// A dash pattern in the picture's user units.
pub(super) fn dash_of(element: &Element) -> Option<Vec<f64>> {
    let raw = element.attr("stroke-dasharray")?.trim();
    if raw.is_empty() || raw.eq_ignore_ascii_case("none") {
        return None;
    }
    let dashes: Vec<f64> = raw
        .split(|ch: char| ch == ',' || ch.is_whitespace())
        .filter(|part| !part.is_empty())
        .map(|part| {
            part.trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v >= 0.0)
        })
        .collect::<Option<_>>()?;
    (!dashes.is_empty()).then_some(dashes)
}

/// A length in the text's own units: bare user units, `px`, `em`, or `ex` (half an em).
pub(super) fn length_em(value: &str, size: f64) -> Option<f64> {
    let value = value.trim();
    let (factor, rest) = if let Some(rest) = value.strip_suffix("em") {
        (size, rest)
    } else if let Some(rest) = value.strip_suffix("ex") {
        (size * 0.5, rest)
    } else if let Some(rest) = value.strip_suffix("px") {
        (1.0, rest)
    } else {
        (1.0, value)
    };
    rest.trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .map(|number| number * factor)
        .filter(|v| v.is_finite())
}

pub(super) fn is_bold_weight(value: Option<&str>) -> bool {
    match value.map(str::trim) {
        Some(v) if v.eq_ignore_ascii_case("bold") || v.eq_ignore_ascii_case("bolder") => true,
        Some(v) => v.parse::<f64>().is_ok_and(|n| n.is_finite() && n >= 600.0),
        None => false,
    }
}

pub(super) fn is_italic_style(value: Option<&str>) -> bool {
    matches!(
        value.map(str::trim),
        Some(v) if v.eq_ignore_ascii_case("italic") || v.eq_ignore_ascii_case("oblique")
    )
}

#[derive(Clone)]
struct SpanStyle {
    shift: char,
    scale: f64,
    italic: bool,
    bold: bool,
    color: Option<String>,
}

pub(super) struct ParsedLine {
    pub(super) text: String,
    pub(super) runs: Vec<TextRun>,
    pub(super) x: f64,
    pub(super) y: f64,
}

fn push_text_chunk(runs: &mut Vec<TextRun>, raw: &str, style: &SpanStyle, pending_dx: &mut f64) {
    if raw.is_empty() {
        return;
    }
    let decoded = unescape_xml(raw);
    if decoded.is_empty() {
        return;
    }
    let dx = std::mem::take(pending_dx);
    if dx == 0.0 {
        if let Some(last) = runs.last_mut() {
            if last.shift == style.shift
                && (last.scale - style.scale).abs() < 1e-6
                && last.italic == style.italic
                && last.bold == style.bold
                && last.color == style.color
            {
                last.text.push_str(&decoded);
                return;
            }
        }
    }
    runs.push(TextRun {
        text: decoded.into_owned(),
        shift: style.shift,
        scale: style.scale,
        italic: style.italic,
        bold: style.bold,
        color: style.color.clone(),
        dx,
    });
}

fn finalize_line(
    runs: Vec<TextRun>,
    x: f64,
    y: f64,
    parent_italic: bool,
    parent_bold: bool,
    out: &mut Vec<ParsedLine>,
) {
    let mut runs = runs;
    // Trim leading whitespace on the line while preserving whitespace between inline runs.
    while let Some(first) = runs.first_mut() {
        let trimmed = first.text.trim_start();
        if trimmed.is_empty() {
            runs.remove(0);
        } else {
            if trimmed.len() != first.text.len() {
                first.text = trimmed.to_string();
            }
            break;
        }
    }
    while let Some(last) = runs.last_mut() {
        let trimmed = last.text.trim_end();
        if trimmed.is_empty() {
            runs.pop();
        } else {
            if trimmed.len() != last.text.len() {
                last.text = trimmed.to_string();
            }
            break;
        }
    }
    if runs.is_empty() {
        return;
    }
    let plain: String = runs.iter().map(|r| r.text.as_str()).collect();
    let keep_runs = if is_plain_runs(&runs, parent_italic, parent_bold) {
        Vec::new()
    } else {
        runs
    };
    out.push(ParsedLine {
        text: plain,
        runs: keep_runs,
        x,
        y,
    });
}

/// Parses the inner markup of a `<text>` element into lines of inline styled runs, handling
/// nested `<tspan>` elements, XML entities, `baseline-shift`, relative `font-size`, and line
/// breaks via `x` / `dy`. Plain single-style lines leave `runs` empty so wire JSON stays compact.
pub(super) fn text_lines(
    inner: &str,
    x: f64,
    parent_y: f64,
    size: f64,
    parent_italic: bool,
    parent_bold: bool,
) -> Vec<ParsedLine> {
    let mut lines = Vec::new();
    let mut current: Vec<TextRun> = Vec::new();
    let mut line_x = x;
    let mut baseline = parent_y;
    let mut pending_dx = 0.0;
    let mut stack = vec![SpanStyle {
        shift: 'n',
        scale: 1.0,
        italic: parent_italic,
        bold: parent_bold,
        color: None,
    }];
    let mut cursor = 0usize;
    while cursor < inner.len() {
        let Some(rel_lt) = inner[cursor..].find('<') else {
            push_text_chunk(
                &mut current,
                &inner[cursor..],
                stack.last().unwrap(),
                &mut pending_dx,
            );
            break;
        };
        let lt = cursor + rel_lt;
        if lt > cursor {
            push_text_chunk(
                &mut current,
                &inner[cursor..lt],
                stack.last().unwrap(),
                &mut pending_dx,
            );
        }
        let after = &inner[lt + 1..];
        if let Some(comment) = after.strip_prefix("!--") {
            if let Some(end) = comment.find("-->") {
                cursor = lt + 1 + 3 + end + 3;
                continue;
            }
            break;
        }
        let Some(tag_end) = find_tag_end(after) else {
            break;
        };
        let tag = after[..tag_end].trim();
        cursor = lt + 1 + tag_end + 1;
        if let Some(closed) = tag.strip_prefix('/') {
            if closed.trim() == "tspan" && stack.len() > 1 {
                stack.pop();
            }
            continue;
        }
        let self_closing = tag.ends_with('/');
        let body = if self_closing {
            tag[..tag.len() - 1].trim_end()
        } else {
            tag
        };
        let mut parts = body.splitn(2, char::is_whitespace);
        let name = parts.next().unwrap_or("");
        if name != "tspan" {
            continue;
        }
        let attrs = parts.next().unwrap_or("");
        let mut next_style = stack.last().unwrap().clone();
        let has_baseline_shift = if let Some(bs) = find_attr(attrs, "baseline-shift") {
            match bs.trim() {
                "super" => {
                    next_style.shift = 'u';
                    true
                }
                "sub" => {
                    next_style.shift = 'd';
                    true
                }
                "baseline" => {
                    next_style.shift = 'n';
                    true
                }
                _ => false,
            }
        } else {
            false
        };
        if let Some(fs) = find_attr(attrs, "font-size").map(str::trim) {
            if let Some(pct) = fs.strip_suffix('%') {
                if let Ok(v) = pct.trim().parse::<f64>() {
                    if v.is_finite() && v > 0.0 {
                        next_style.scale = (next_style.scale * v / 100.0).clamp(0.1, 5.0);
                    }
                }
            } else if let Some(em) = fs.strip_suffix("em") {
                if let Ok(v) = em.trim().parse::<f64>() {
                    if v.is_finite() && v > 0.0 {
                        next_style.scale = (next_style.scale * v).clamp(0.1, 5.0);
                    }
                }
            } else if let Some(px) = fs.strip_suffix("px").or(Some(fs)) {
                if let Ok(v) = px.trim().parse::<f64>() {
                    if v.is_finite() && v > 0.0 && size > 0.0 {
                        next_style.scale = (v / size).clamp(0.1, 5.0);
                    }
                }
            }
        }
        if let Some(st) = find_attr(attrs, "font-style") {
            next_style.italic = is_italic_style(Some(st));
        }
        if let Some(wt) = find_attr(attrs, "font-weight") {
            next_style.bold = is_bold_weight(Some(wt));
        }
        if let Some(fill) = find_attr(attrs, "fill") {
            if let Some(color) = color_of(fill) {
                next_style.color = Some(color);
            }
        }

        let span_x = find_attr(attrs, "x")
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite());
        let span_dy = find_attr(attrs, "dy").and_then(|v| length_em(v, size * next_style.scale));
        let span_dx = find_attr(attrs, "dx").and_then(|v| length_em(v, size * next_style.scale));

        let starts_line = span_x.is_some()
            || (span_dy.is_some_and(|dy| dy.abs() >= size * 0.4)
                && !has_baseline_shift
                && next_style.shift == 'n');
        if starts_line {
            finalize_line(
                std::mem::take(&mut current),
                line_x,
                baseline,
                parent_italic,
                parent_bold,
                &mut lines,
            );
            if let Some(nx) = span_x {
                line_x = nx;
            }
            if let Some(dy) = span_dy {
                baseline += dy;
            }
            pending_dx = 0.0;
        } else if let Some(dy) = span_dy {
            if !has_baseline_shift && dy.abs() >= size * 0.1 {
                next_style.shift = if dy < 0.0 { 'u' } else { 'd' };
            }
        }
        if let Some(dx) = span_dx {
            pending_dx += dx;
        }
        if !self_closing {
            stack.push(next_style);
        }
    }
    finalize_line(
        current,
        line_x,
        baseline,
        parent_italic,
        parent_bold,
        &mut lines,
    );
    lines
}

pub(super) fn is_series(element: &Element, colors: &[String]) -> bool {
    ["stroke", "fill"].iter().any(|name| {
        element
            .attr(name)
            .and_then(color_of)
            .is_some_and(|color| colors.contains(&color))
    })
}

/// The rotation a text asks for: `rotate(angle, cx, cy)` in the picture's y-down space.
pub(super) fn rotation_of(element: &Element) -> Option<(f64, f64, f64)> {
    let Some(transform) = element.attr("transform") else {
        return Some((0.0, 0.0, 0.0));
    };
    let inner = transform
        .trim()
        .strip_prefix("rotate(")?
        .strip_suffix(')')?;
    let numbers: Vec<f64> = inner
        .split(|ch: char| ch == ',' || ch.is_whitespace())
        .filter(|part| !part.is_empty())
        .map(|part| part.parse::<f64>().ok().filter(|v| v.is_finite()))
        .collect::<Option<Vec<f64>>>()?;
    match numbers.as_slice() {
        [angle] => Some((*angle, 0.0, 0.0)),
        [angle, cx, cy] => Some((*angle, *cx, *cy)),
        _ => None,
    }
}

/// 2D affine matrix `[a, b, c, d, e, f]` mapping `(x, y)` to `(a*x + c*y + e, b*x + d*y + f)`.
pub(super) type Affine = [f64; 6];

fn mul_affine(m1: Affine, m2: Affine) -> Affine {
    [
        m1[0] * m2[0] + m1[2] * m2[1],
        m1[1] * m2[0] + m1[3] * m2[1],
        m1[0] * m2[2] + m1[2] * m2[3],
        m1[1] * m2[2] + m1[3] * m2[3],
        m1[0] * m2[4] + m1[2] * m2[5] + m1[4],
        m1[1] * m2[4] + m1[3] * m2[5] + m1[5],
    ]
}

/// Parses a chain of `translate`, `rotate`, and `scale` transforms emitted by Woxi for embedded
/// math label pictures. Rejects `matrix`, `skewX`, `skewY`, or non-uniform/negative scales.
pub(super) fn parse_label_transform(transform: &str) -> Option<Affine> {
    let mut mat: Affine = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut rest = transform.trim();
    if rest.is_empty() {
        return None;
    }
    while !rest.is_empty() {
        let open = rest.find('(')?;
        let close = rest[open + 1..].find(')')? + open + 1;
        let op = rest[..open].trim();
        let nums: Vec<f64> = rest[open + 1..close]
            .split(|ch: char| ch == ',' || ch.is_whitespace())
            .filter(|s| !s.is_empty())
            .map(|s| s.parse::<f64>().ok().filter(|v| v.is_finite()))
            .collect::<Option<_>>()?;
        let step = match (op, nums.as_slice()) {
            ("translate", [tx]) => [1.0, 0.0, 0.0, 1.0, *tx, 0.0],
            ("translate", [tx, ty]) => [1.0, 0.0, 0.0, 1.0, *tx, *ty],
            ("scale", [s]) if *s > 0.0 => [*s, 0.0, 0.0, *s, 0.0, 0.0],
            ("scale", [sx, sy]) if *sx > 0.0 && (*sx - *sy).abs() <= 1e-4 * sx.max(1.0) => {
                [*sx, 0.0, 0.0, *sy, 0.0, 0.0]
            }
            ("rotate", [deg]) => {
                let rad = deg.to_radians();
                let (s, c) = rad.sin_cos();
                [c, s, -s, c, 0.0, 0.0]
            }
            ("rotate", [deg, cx, cy]) => {
                let rad = deg.to_radians();
                let (s, c) = rad.sin_cos();
                let to = [1.0, 0.0, 0.0, 1.0, *cx, *cy];
                let rot = [c, s, -s, c, 0.0, 0.0];
                let back = [1.0, 0.0, 0.0, 1.0, -*cx, -*cy];
                mul_affine(mul_affine(to, rot), back)
            }
            _ => return None,
        };
        mat = mul_affine(mat, step);
        rest = rest[close + 1..].trim_start();
    }
    Some(mat)
}

/// Applies `mat` to `(x, y)` and extracts `(tx, ty, uniform_scale, rotation_deg)`.
pub(super) fn apply_label_transform(mat: Affine, x: f64, y: f64) -> Option<(f64, f64, f64, f64)> {
    let tx = mat[0] * x + mat[2] * y + mat[4];
    let ty = mat[1] * x + mat[3] * y + mat[5];
    let sx = mat[0].hypot(mat[1]);
    let sy = mat[2].hypot(mat[3]);
    if !(tx.is_finite() && ty.is_finite() && sx > 0.0 && (sx - sy).abs() <= 1e-3 * sx.max(1.0)) {
        return None;
    }
    let deg = mat[1].atan2(mat[0]).to_degrees();
    let deg = if deg.abs() < 1e-4 { 0.0 } else { deg };
    Some((tx, ty, sx, deg))
}

/// One `x,y` token of a polyline.
pub(super) fn pair_of(token: &str) -> Option<(f64, f64)> {
    let (x, y) = token.split_once(',')?;
    let x = x.trim().parse::<f64>().ok().filter(|v| v.is_finite())?;
    let y = y.trim().parse::<f64>().ok().filter(|v| v.is_finite())?;
    Some((x, y))
}

/// Strictly parses `M x1 y1 L x2 y2` (absolute move + line only. Rejects relative `m`/`l` and
/// every other path command).
pub(super) fn parse_path_segment(d: &str) -> Option<[f64; 4]> {
    let rest = d.trim();
    let after_m = rest.strip_prefix('M')?;
    let l_pos = after_m.find('L')?;
    let first = &after_m[..l_pos];
    let second = &after_m[l_pos + 1..];
    let parse_two = |slice: &str| -> Option<(f64, f64)> {
        let nums: Vec<f64> = slice
            .split(|ch: char| ch == ',' || ch.is_whitespace())
            .filter(|s| !s.is_empty())
            .map(|s| s.parse::<f64>().ok().filter(|v| v.is_finite()))
            .collect::<Option<_>>()?;
        (nums.len() == 2).then(|| (nums[0], nums[1]))
    };
    let (x1, y1) = parse_two(first)?;
    let (x2, y2) = parse_two(second)?;
    Some([x1, y1, x2, y2])
}

/// A closed axis-aligned outline, as a framed plot draws its frame: every token must parse, every
/// consecutive edge must be axis-aligned (rejecting bowties/diagonals), every point must lie on
/// the bounding rectangle's perimeter, and all four corners must be visited.
pub(super) fn closed_rect(tokens: &[&str]) -> Option<[f64; 4]> {
    if tokens.len() < 5 {
        return None;
    }
    let points: Vec<(f64, f64)> = tokens
        .iter()
        .map(|token| pair_of(token))
        .collect::<Option<_>>()?;
    let first = points.first()?;
    let last = points.last()?;
    if (first.0 - last.0).abs() > AXIS_ALIGNED_SLACK
        || (first.1 - last.1).abs() > AXIS_ALIGNED_SLACK
    {
        return None;
    }
    for pair in points.windows(2) {
        let dx = (pair[1].0 - pair[0].0).abs();
        let dy = (pair[1].1 - pair[0].1).abs();
        if dx > AXIS_ALIGNED_SLACK && dy > AXIS_ALIGNED_SLACK {
            return None;
        }
    }
    let left = points.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
    let right = points.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
    let top = points.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
    let bottom = points.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
    if !(right > left && bottom > top) {
        return None;
    }
    let on_edge = |p: &(f64, f64)| {
        (p.0 - left).abs() <= AXIS_ALIGNED_SLACK
            || (p.0 - right).abs() <= AXIS_ALIGNED_SLACK
            || (p.1 - top).abs() <= AXIS_ALIGNED_SLACK
            || (p.1 - bottom).abs() <= AXIS_ALIGNED_SLACK
    };
    if !points.iter().all(on_edge) {
        return None;
    }
    let corner = |cx: f64, cy: f64| {
        points.iter().any(|p| {
            (p.0 - cx).abs() <= AXIS_ALIGNED_SLACK && (p.1 - cy).abs() <= AXIS_ALIGNED_SLACK
        })
    };
    (corner(left, top) && corner(right, top) && corner(left, bottom) && corner(right, bottom))
        .then_some([left, top, right - left, bottom - top])
}

/// The frame of an unframed picture: the extents of its longest horizontal and vertical segments.
pub(super) fn frame_of_segments(segments: &[Segment]) -> Option<[f64; 4]> {
    let mut horizontal: Option<(f64, f64, f64)> = None;
    let mut vertical: Option<(f64, f64, f64)> = None;
    for segment in segments {
        if segment.horizontal() {
            let length = (segment.x2 - segment.x1).abs();
            let low = segment.x1.min(segment.x2);
            let high = segment.x1.max(segment.x2);
            if horizontal.is_none_or(|(best, _, _)| length > best) {
                horizontal = Some((length, low, high));
            }
        } else if segment.vertical() {
            let length = (segment.y2 - segment.y1).abs();
            let low = segment.y1.min(segment.y2);
            let high = segment.y1.max(segment.y2);
            if vertical.is_none_or(|(best, _, _)| length > best) {
                vertical = Some((length, low, high));
            }
        }
    }
    let (_, left, right) = horizontal?;
    let (_, top, bottom) = vertical?;
    (right > left && bottom > top).then_some([left, top, right - left, bottom - top])
}

pub(super) fn segment(element: &Element, at: [f64; 4]) -> Option<Segment> {
    if (at[1] - at[3]).abs() > AXIS_ALIGNED_SLACK && (at[0] - at[2]).abs() > AXIS_ALIGNED_SLACK {
        return None;
    }
    Some(Segment {
        x1: at[0],
        y1: at[1],
        x2: at[2],
        y2: at[3],
        width: element.stroke_width(),
        color: element.attr("stroke").and_then(color_of)?,
        dashes: dash_of(element),
        kind: 'g',
        value: None,
    })
}
