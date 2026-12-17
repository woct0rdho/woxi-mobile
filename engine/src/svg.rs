//! Minimal SVG classification and theme-ink helpers for non-math graphics
//! (`QuestionObject` panels and formatting containers that fall back to SVG).

/// Whether `svg` declares a root `font-size` (e.g. a `QuestionObject` panel drawn by its
/// own renderer rather than Woxi's box layout).
pub(crate) fn is_drawing_svg(svg: &str) -> bool {
    let trimmed = svg.trim_start();
    let Some(rest) = trimmed.strip_prefix("<svg") else {
        return false;
    };
    let Some(end) = rest.find('>') else {
        return false;
    };
    let tag = &rest[..end];
    tag.contains(" font-size=") || tag.contains("\tfont-size=") || tag.contains("\nfont-size=")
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
            || svg.contains("fill=\"#1e1e1e\"")
            || svg.contains("fill=\"#1a1a1a\"")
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
    use super::{is_drawing_svg, normalize_graphic_ink};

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
    }
}
