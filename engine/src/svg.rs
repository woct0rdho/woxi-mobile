//! Minimal SVG classification, root-attribute parsing, XML unescaping, and theme-ink helpers.

use std::borrow::Cow;

/// Finds a named attribute value inside an SVG opening tag's attribute slice (everything after
/// the tag name and before `>` or `/>`). Matches only on whitespace boundaries (so `x` does not
/// match `dx`), and accepts both `"` and `'` quotes.
pub(crate) fn find_attr<'a>(attrs: &'a str, name: &str) -> Option<&'a str> {
    let bytes = attrs.as_bytes();
    let name_bytes = name.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let key_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'>'
            && bytes[i] != b'/'
        {
            i += 1;
        }
        let key = &bytes[key_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            if key_start == i {
                i += 1;
            }
            continue;
        }
        i += 1; // '='
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let quote = bytes[i];
        if quote != b'"' && quote != b'\'' {
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                i += 1;
            }
            continue;
        }
        i += 1;
        let val_start = i;
        while i < bytes.len() && bytes[i] != quote {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let value = &attrs[val_start..i];
        i += 1;
        if key == name_bytes {
            return Some(value);
        }
    }
    None
}

/// Decodes standard XML entities (`&amp;`, `&lt;`, `&gt;`, `&quot;`, `&apos;`) and numeric
/// character references (`&#NNN;`, `&#xHHH;`). Unknown or malformed references are left verbatim.
pub(crate) fn unescape_xml(text: &str) -> Cow<'_, str> {
    if !text.contains('&') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let Some(semi) = after.find(';') else {
            out.push('&');
            rest = after;
            continue;
        };
        let entity = &after[..semi];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                u32::from_str_radix(&entity[2..], 16)
                    .ok()
                    .and_then(char::from_u32)
            }
            _ if entity.starts_with('#') => {
                entity[1..].parse::<u32>().ok().and_then(char::from_u32)
            }
            _ => None,
        };
        if let Some(ch) = decoded {
            out.push(ch);
            rest = &after[semi + 1..];
        } else {
            out.push('&');
            rest = after;
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// Returns the attribute slice of the root `<svg ...>` opening tag, skipping any leading XML
/// declaration, whitespace, or comment.
pub(crate) fn root_svg_attrs(svg: &str) -> Option<&str> {
    let mut rest = svg;
    loop {
        rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix("<!--") {
            let end = after.find("-->")?;
            rest = &after[end + 3..];
        } else if let Some(after) = rest.strip_prefix("<?") {
            let end = after.find("?>")?;
            rest = &after[end + 2..];
        } else {
            break;
        }
    }
    let after = rest.strip_prefix("<svg")?;
    let next = after.as_bytes().first().copied()?;
    if !next.is_ascii_whitespace() && next != b'>' && next != b'/' {
        return None;
    }
    let end = find_tag_end(after)?;
    Some(after[..end].trim_end_matches('/'))
}

/// Index of the closing `>` of an opening tag, ignoring `>` inside quoted attribute values.
pub(crate) fn find_tag_end(after_lt: &str) -> Option<usize> {
    let bytes = after_lt.as_bytes();
    let mut quote: Option<u8> = None;
    for (i, &b) in bytes.iter().enumerate() {
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some(i),
            None => {}
        }
    }
    None
}

/// Parses Woxi's root `data-plot-frame="x0 x1 y0 y1 px0 py0 pw ph"` attribute, returning the 8
/// finite floats when `x1 > x0`, `y1 > y0`, `pw > 0`, and `ph > 0`.
pub(crate) fn parse_data_plot_frame(svg: &str) -> Option<[f64; 8]> {
    let attrs = root_svg_attrs(svg)?;
    let raw = find_attr(attrs, "data-plot-frame")?;
    let vals: Vec<f64> = raw
        .split_whitespace()
        .map(|s| s.parse::<f64>().ok())
        .collect::<Option<_>>()?;
    if vals.len() != 8 || !vals.iter().all(|v| v.is_finite()) {
        return None;
    }
    let arr: [f64; 8] = vals.try_into().ok()?;
    if !(arr[1] > arr[0] && arr[3] > arr[2] && arr[6] > 0.0 && arr[7] > 0.0) {
        return None;
    }
    Some(arr)
}

/// Formats an RGB triple as uppercase `#RRGGBB`.
pub(crate) fn format_hex((r, g, b): (u8, u8, u8)) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// Whether `svg` declares a root `font-size` (e.g. a `QuestionObject` panel drawn by its
/// own renderer rather than Woxi's box layout).
pub(crate) fn is_drawing_svg(svg: &str) -> bool {
    root_svg_attrs(svg).is_some_and(|attrs| find_attr(attrs, "font-size").is_some())
}

/// Replaces Woxi's default baked-in light/dark ink (`black` / `#e0e0e0`) on non-plot,
/// transparent-background SVGs with `currentColor` so they adapt to theme switches.
/// SVGs carrying an explicit opaque light/dark background `<rect>` are returned untouched.
pub(crate) fn normalize_graphic_ink(svg: &str) -> String {
    if !svg.contains("#e0e0e0") && !svg.contains("#E0E0E0") && !svg.contains("\"black\"") {
        return svg.to_string();
    }
    let has_opaque_bg = svg.contains("<rect")
        && (svg.contains("fill=\"white\"")
            || svg.contains("fill=\"#fff\"")
            || svg.contains("fill=\"#ffffff\"")
            || svg.contains("fill=\"rgb(255,255,255)\"")
            || svg.contains("fill=\"rgb(255, 255, 255)\"")
            || svg.contains("fill=\"#1e1e1e\"")
            || svg.contains("fill=\"#1a1a1a\"")
            || svg.contains("fill=\"rgb(26,26,26)\"")
            || svg.contains("fill=\"rgb(26, 26, 26)\"")
            || svg.contains("fill=\"#14161a\"")
            || svg.contains("fill=\"#242424\""));
    if has_opaque_bg {
        return svg.to_string();
    }
    svg.replace("fill=\"#e0e0e0\"", "fill=\"currentColor\"")
        .replace("stroke=\"#e0e0e0\"", "stroke=\"currentColor\"")
        .replace("color=\"#e0e0e0\"", "color=\"currentColor\"")
        .replace("fill=\"#E0E0E0\"", "fill=\"currentColor\"")
        .replace("stroke=\"#E0E0E0\"", "stroke=\"currentColor\"")
        .replace("color=\"#E0E0E0\"", "color=\"currentColor\"")
        .replace("fill=\"black\"", "fill=\"currentColor\"")
        .replace("stroke=\"black\"", "stroke=\"currentColor\"")
        .replace("color=\"black\"", "color=\"currentColor\"")
}

#[cfg(test)]
mod tests {
    use super::{
        find_attr, format_hex, is_drawing_svg, normalize_graphic_ink, parse_data_plot_frame,
        unescape_xml,
    };

    #[test]
    fn find_attr_respects_word_boundaries_and_quotes() {
        let tag = r#" dx="5" x="12" data-label='a > "b"' y = '3' "#;
        assert_eq!(find_attr(tag, "x"), Some("12"));
        assert_eq!(find_attr(tag, "dx"), Some("5"));
        assert_eq!(find_attr(tag, "data-label"), Some(r#"a > "b""#));
        assert_eq!(find_attr(tag, "y"), Some("3"));
        assert_eq!(find_attr(tag, "label"), None);
    }

    #[test]
    fn unescapes_named_and_numeric_xml_entities() {
        assert_eq!(
            unescape_xml("a &lt; b &amp; c &gt; d &quot;e&quot; &apos;f&apos;"),
            "a < b & c > d \"e\" 'f'"
        );
        assert_eq!(unescape_xml("2&#215;10&#x2074;"), "2×10⁴");
        assert_eq!(unescape_xml("a &unknown; b & c"), "a &unknown; b & c");
        assert_eq!(unescape_xml("plain"), "plain");
    }

    #[test]
    fn parses_data_plot_frame_and_formats_hex() {
        let svg = r#"<svg viewBox="0 0 3600 3600" data-plot-frame="-3 3 -2 4 200.5 70 3200 3100"><rect/></svg>"#;
        assert_eq!(
            parse_data_plot_frame(svg),
            Some([-3.0, 3.0, -2.0, 4.0, 200.5, 70.0, 3200.0, 3100.0])
        );
        assert_eq!(
            parse_data_plot_frame(r#"<svg data-plot-frame="3 3 0 1 0 0 10 10"/>"#),
            None
        );
        assert_eq!(format_hex((0x1a, 0xff, 0x05)), "#1AFF05");
    }

    #[test]
    fn detects_root_font_size_as_drawing() {
        assert!(is_drawing_svg(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" font-size=\"14\"><text>q</text></svg>"
        ));
        assert!(!is_drawing_svg(
            "<svg xmlns=\"http://www.w3.org/2000/svg\"><text font-size=\"14\">x</text></svg>"
        ));
    }

    #[test]
    fn normalizes_transparent_ink_and_keeps_opaque_backgrounds() {
        let transparent =
            "<svg><rect fill=\"none\" stroke=\"#E0E0E0\"/><text fill=\"black\">a</text></svg>";
        let normalized = normalize_graphic_ink(transparent);
        assert!(
            normalized.contains("stroke=\"currentColor\""),
            "{normalized}"
        );
        assert!(normalized.contains("fill=\"currentColor\""), "{normalized}");

        let opaque = "<svg><rect fill=\"#1a1a1a\"/><text fill=\"#e0e0e0\">a</text></svg>";
        assert_eq!(normalize_graphic_ink(opaque), opaque);

        // Woxi 0.5.0 dark-mode 3D SVGs emit `fill="rgb(26,26,26)"` / `fill="rgb(255,255,255)"`.
        let opaque_rgb_dark =
            "<svg><rect fill=\"rgb(26,26,26)\"/><text fill=\"#e0e0e0\">a</text></svg>";
        assert_eq!(normalize_graphic_ink(opaque_rgb_dark), opaque_rgb_dark);
        let opaque_rgb_light =
            "<svg><rect fill=\"rgb(255, 255, 255)\"/><text fill=\"black\">a</text></svg>";
        assert_eq!(normalize_graphic_ink(opaque_rgb_light), opaque_rgb_light);
    }
}
