use super::svg::{
    apply_label_transform, closed_rect, color_of, is_bold_weight, is_italic_style, is_series,
    length_em, pair_of, parse_label_transform, parse_path_segment, rotation_of, segment,
    text_lines, Affine, Element,
};
use super::types::{Segment, Text};
use super::BACKGROUND_COVER;

/// Woxi's `plot_padding.rs` font metric ratios (`ASCENT_EM - LINE_HEIGHT_EM / 2.0`), used to
/// convert `dominant-baseline="central"` (emitted on framed/explicit y-ticks) to an alphabetic
/// baseline for HTML Canvas `fillText`. Pinned by a test against Woxi 0.5.0.
const CENTRAL_TO_ALPHABETIC_EM: f64 = 1854.0 / 2048.0 - 2288.0 / 4096.0;

/// An embedded math label picture (`PlotLabel`, `AxesLabel`, or `FrameLabel`) extracted from a
/// nested `<svg>` or `<g transform="..."><svg ...></g>`, to be paired with its source expression
/// and rendered with MathML.
pub(super) struct PictureLabelBox {
    pub(super) cx: f64,
    pub(super) cy: f64,
    pub(super) size: f64,
    pub(super) rotation: f64,
    pub(super) color: Option<String>,
}

/// What one SVG's element stream contributes, before the geometry is fitted.
pub(super) struct Picture {
    pub(super) background: Option<String>,
    pub(super) frame: Option<[f64; 4]>,
    pub(super) frame_style: Option<(String, f64)>,
    pub(super) segments: Vec<Segment>,
    pub(super) texts: Vec<Text>,
    pub(super) label_boxes: Vec<PictureLabelBox>,
    pub(super) canvas: Option<[f64; 4]>,
}

enum DefsState<'a> {
    Outside,
    InDefs,
    InClipPath(&'a str),
    AfterClipPath(&'a str),
}

enum GroupKind {
    Clip,
    Transform { mat: Affine, seen_svg: bool },
    Color { color: String, seen_svg: bool },
}

struct PendingLabel {
    depth: usize,
    cx: f64,
    cy: f64,
    scale: f64,
    rotation: f64,
    color: Option<String>,
    max_font_pt: f64,
}

fn parse_view_box(element: &Element<'_>) -> Option<[f64; 4]> {
    let numbers: Vec<f64> = element
        .attr("viewBox")?
        .split(|ch: char| ch == ',' || ch.is_whitespace())
        .filter(|part| !part.is_empty())
        .map(|part| part.trim().parse::<f64>().ok().filter(|v| v.is_finite()))
        .collect::<Option<_>>()?;
    let arr: [f64; 4] = numbers.try_into().ok()?;
    (arr[2] > 0.0 && arr[3] > 0.0).then_some(arr)
}

fn parse_svg_dim(raw: Option<&str>, fallback: f64) -> Option<f64> {
    let Some(raw) = raw.map(str::trim) else {
        return Some(fallback);
    };
    if let Some(stripped) = raw.strip_suffix('%') {
        let _pct = stripped
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.0)?;
        return Some(fallback);
    }
    let stripped = raw
        .strip_suffix("px")
        .or_else(|| raw.strip_suffix("pt"))
        .unwrap_or(raw)
        .trim();
    stripped
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0)
}

/// Reads the SVG element stream into a picture. A single element the scene cannot express refuses
/// the whole picture. `is_chart` allows filled bar `<rect>`s matching `series_colors` (for
/// `Histogram`, whose bars are already carried in `PlotSource::series`).
pub(super) fn parse_picture(
    elements: &[Element<'_>],
    series_colors: &[String],
    is_chart: bool,
) -> Option<Picture> {
    let mut picture = Picture {
        background: None,
        frame: None,
        frame_style: None,
        segments: Vec::new(),
        texts: Vec::new(),
        label_boxes: Vec::new(),
        canvas: None,
    };
    let mut defs = DefsState::Outside;
    let mut clip_id: Option<&str> = None;
    let mut groups: Vec<GroupKind> = Vec::new();
    let mut pending_label: Option<PendingLabel> = None;

    for element in elements {
        // Consume everything inside a nested math-label `<svg>` while extracting its dominant
        // font size and ink color so the MathML overlay matches Woxi's box.
        if let Some(pending) = pending_label.as_mut() {
            if element.name == "svg" {
                if element.is_close {
                    pending.depth -= 1;
                    if pending.depth == 0 {
                        let done = pending_label.take().unwrap();
                        let font_pt = if done.max_font_pt > 0.0 {
                            done.max_font_pt
                        } else {
                            10.0
                        };
                        picture.label_boxes.push(PictureLabelBox {
                            cx: done.cx,
                            cy: done.cy,
                            size: font_pt * done.scale,
                            rotation: done.rotation,
                            color: done.color,
                        });
                    }
                } else if !element.self_closing {
                    pending.depth += 1;
                }
            } else if !element.is_close && element.name == "text" {
                if let Some(fs) = element.number("font-size") {
                    if fs > pending.max_font_pt && fs <= 64.0 {
                        pending.max_font_pt = fs;
                    }
                }
                if pending.color.is_none() {
                    if let Some(color) = element.attr("fill").and_then(color_of) {
                        pending.color = Some(color);
                    }
                }
            }
            continue;
        }

        // Strict `<defs><clipPath id="imageClip_..."><path .../></clipPath></defs>` handler
        // (emitted by `ImagePadding`). Any other `<defs>` (gradients, filters, patterns) rejects.
        match defs {
            DefsState::Outside => {}
            DefsState::InDefs => {
                if !element.is_close && element.name == "clipPath" {
                    let id = element.attr("id")?;
                    if !id.starts_with("imageClip_") {
                        return None;
                    }
                    defs = DefsState::InClipPath(id);
                    continue;
                }
                return None;
            }
            DefsState::InClipPath(id) => {
                if !element.is_close && element.name == "path" {
                    continue;
                }
                if element.is_close && element.name == "clipPath" {
                    defs = DefsState::AfterClipPath(id);
                    continue;
                }
                return None;
            }
            DefsState::AfterClipPath(id) => {
                if element.is_close && element.name == "defs" {
                    clip_id = Some(id);
                    defs = DefsState::Outside;
                    continue;
                }
                return None;
            }
        }

        if element.is_close {
            if element.name == "g" {
                match groups.pop()? {
                    GroupKind::Clip => {}
                    GroupKind::Transform { seen_svg, .. } | GroupKind::Color { seen_svg, .. } => {
                        if !seen_svg {
                            return None;
                        }
                    }
                }
            }
            continue;
        }

        // Inside a `Transform` or `Color` label wrapper, only a single nested `<svg>` is allowed.
        let in_label_group = matches!(
            groups.last(),
            Some(GroupKind::Transform { .. } | GroupKind::Color { .. })
        );
        if in_label_group && element.name != "svg" {
            return None;
        }

        match element.name {
            "svg" => {
                if picture.canvas.is_none() {
                    let view_box = parse_view_box(element)?;
                    let width = parse_svg_dim(element.attr("width"), view_box[2])?;
                    let height = parse_svg_dim(element.attr("height"), view_box[3])?;
                    if !(width > 0.0 && height > 0.0) {
                        return None;
                    }
                    picture.canvas = Some(view_box);
                    continue;
                }
                // Nested `<svg>`: accept only as an embedded math label picture.
                let vb = parse_view_box(element);
                let x = element.number("x").unwrap_or(0.0);
                let y = element.number("y").unwrap_or(0.0);
                let w = parse_svg_dim(element.attr("width"), vb.map_or(0.0, |v| v[2]))?;
                let h = parse_svg_dim(element.attr("height"), vb.map_or(0.0, |v| v[3]))?;
                let (cx, cy, scale, rotation, color) = match groups.last_mut() {
                    Some(GroupKind::Transform { mat, seen_svg }) => {
                        if *seen_svg {
                            return None;
                        }
                        *seen_svg = true;
                        let (cx, cy, scale, rot) =
                            apply_label_transform(*mat, x + w / 2.0, y + h / 2.0)?;
                        (cx, cy, scale, rot, None)
                    }
                    Some(GroupKind::Color { color, seen_svg }) => {
                        if *seen_svg {
                            return None;
                        }
                        *seen_svg = true;
                        let scale = vb.map_or(1.0, |v| h / v[3]);
                        (x + w / 2.0, y + h / 2.0, scale, 0.0, Some(color.clone()))
                    }
                    _ => {
                        if element.number("x").is_none() || element.number("y").is_none() {
                            return None;
                        }
                        let scale = vb.map_or(1.0, |v| h / v[3]);
                        (x + w / 2.0, y + h / 2.0, scale, 0.0, None)
                    }
                };
                if element.self_closing {
                    picture.label_boxes.push(PictureLabelBox {
                        cx,
                        cy,
                        size: 10.0 * scale,
                        rotation,
                        color,
                    });
                } else {
                    pending_label = Some(PendingLabel {
                        depth: 1,
                        cx,
                        cy,
                        scale,
                        rotation,
                        color,
                        max_font_pt: 0.0,
                    });
                }
            }
            "defs" => {
                if element.self_closing || clip_id.is_some() {
                    return None;
                }
                defs = DefsState::InDefs;
            }
            "g" => {
                if element.self_closing {
                    continue;
                }
                if let Some(cp) = element.attr("clip-path") {
                    let expected = clip_id.map(|id| format!("url(#{id})"));
                    if expected.as_deref() == Some(cp.trim()) && element.attrs.len() == 1 {
                        groups.push(GroupKind::Clip);
                        continue;
                    }
                    return None;
                }
                if let Some(transform) = element.attr("transform") {
                    let mat = parse_label_transform(transform)?;
                    groups.push(GroupKind::Transform {
                        mat,
                        seen_svg: false,
                    });
                    continue;
                }
                if let Some(color) = element.attr("color") {
                    if element.attrs.len() == 1 {
                        let color = color_of(color)?;
                        groups.push(GroupKind::Color {
                            color,
                            seen_svg: false,
                        });
                        continue;
                    }
                }
                return None;
            }
            "rect" => {
                let at = [
                    element.number("x")?,
                    element.number("y")?,
                    element.number("width")?,
                    element.number("height")?,
                ];
                if element.invisible() {
                    continue;
                }
                if element.has_visible_fill() {
                    let fill = element.attr("fill")?;
                    let box_of = picture.canvas?;
                    if at[2] >= box_of[2] * BACKGROUND_COVER
                        && at[3] >= box_of[3] * BACKGROUND_COVER
                    {
                        picture.background = Some(color_of(fill)?);
                    } else if is_chart && is_series(element, series_colors) {
                        // Histogram bar drawn by the canvas from `PlotSource::series`.
                    } else {
                        return None;
                    }
                    continue;
                }
                if element.has_visible_stroke() {
                    let color = element.attr("stroke").and_then(color_of)?;
                    if picture.frame.replace(at).is_some() {
                        return None;
                    }
                    picture.frame_style = Some((color, element.stroke_width()));
                    continue;
                }
                return None;
            }
            "line" => {
                let at = [
                    element.number("x1")?,
                    element.number("y1")?,
                    element.number("x2")?,
                    element.number("y2")?,
                ];
                if element.invisible() {
                    continue;
                }
                picture.segments.push(segment(element, at)?);
            }
            "polyline" => {
                if element.invisible() {
                    continue;
                }
                let points = element.attr("points")?;
                let mut tokens = points.split_whitespace();
                let head: Vec<&str> = tokens.by_ref().take(6).collect();
                let more = tokens.next().is_some();
                let series = is_series(element, series_colors);
                match head.len() {
                    2 => {
                        if !series {
                            let first = pair_of(head[0])?;
                            let second = pair_of(head[1])?;
                            picture
                                .segments
                                .push(segment(element, [first.0, first.1, second.0, second.1])?);
                        }
                    }
                    _ => {
                        let small = !more && (head.len() == 5 || head.len() == 6);
                        if series && !small {
                            continue;
                        }
                        let all_tokens: Vec<&str> = if small {
                            head
                        } else {
                            points.split_whitespace().collect()
                        };
                        if let Some(rect) = closed_rect(&all_tokens) {
                            if picture.frame.replace(rect).is_some() {
                                return None;
                            }
                            picture.frame_style = Some((
                                element.attr("stroke").and_then(color_of)?,
                                element.stroke_width(),
                            ));
                        } else if !series {
                            return None;
                        }
                    }
                }
            }
            "path" => {
                if element.invisible() {
                    continue;
                }
                let at = parse_path_segment(element.attr("d")?)?;
                picture.segments.push(segment(element, at)?);
            }
            "text" => {
                if element.invisible() {
                    continue;
                }
                let size = element.number("font-size")?;
                if size <= 0.0 {
                    return None;
                }
                let mut y = element.number("y")?;
                if matches!(
                    element.attr("dominant-baseline").map(str::trim),
                    Some("central" | "middle")
                ) {
                    y += CENTRAL_TO_ALPHABETIC_EM * size;
                }
                if let Some(offset) = element.attr("dy") {
                    if let Some(shift) = length_em(offset, size) {
                        y += shift;
                    }
                }
                let (rotation, cx, cy) = rotation_of(element)?;
                let parent_x = element.number("x")?;
                let anchor = element.attr("text-anchor").unwrap_or("start").to_string();
                let color = element.attr("fill").and_then(color_of)?;
                let italic = is_italic_style(element.attr("font-style"));
                let bold = is_bold_weight(element.attr("font-weight"));
                let opacity = element.opacity();
                for line in text_lines(element.text, parent_x, y, size, italic, bold) {
                    picture.texts.push(Text {
                        text: line.text,
                        runs: line.runs,
                        mathml: None,
                        x: line.x,
                        y: line.y,
                        anchor: anchor.clone(),
                        size,
                        color: color.clone(),
                        italic,
                        bold,
                        opacity,
                        rotation,
                        cx,
                        cy,
                    });
                }
            }
            "polygon" | "circle" | "ellipse" => {
                if !element.invisible() && !is_series(element, series_colors) {
                    return None;
                }
            }
            _ => return None,
        }
    }
    if pending_label.is_some() || !matches!(defs, DefsState::Outside) || !groups.is_empty() {
        return None;
    }
    Some(picture)
}

#[cfg(test)]
mod tests {
    use crate::json::json_escape;
    use crate::plot::scene::svg::{closed_rect, color_of, parse_path_segment};
    use crate::plot::scene::tests::{scene_of, scene_of_axes};

    #[test]
    fn a_raster_and_an_epilog_are_not_scenes() {
        assert!(scene_of("DensityPlot[Sin[x] Cos[y], {x, -3, 3}, {y, -3, 3}]").is_none());
        assert!(scene_of("Plot[Sin[x], {x, -5, 5}, Epilog -> {Red, Disk[{0, 0}, 0.2]}]").is_none());
        assert!(scene_of("Graphics[{Circle[{0, 0}, 1]}]").is_none());
        // With `data-plot-frame`, even a zero-width contour like `x == 0` has an exact data rect.
        assert!(scene_of_axes("ContourPlot[x == 0, {x, -3, 3}, {y, -3, 3}]", true).is_some());
    }

    #[test]
    fn a_joined_two_point_series_is_a_curve_not_a_value_line() {
        let json = scene_of("ListPlot[{{0, 0}, {1, 1}}, Joined -> True]").expect("scene");
        assert!(json.contains("\"frame\":["), "{json}");
        assert!(json.contains("\"lines\":["), "{json}");
    }

    #[test]
    fn a_label_is_escaped_into_one_json_string() {
        assert_eq!(json_escape("a\"b\\c"), "a\\\"b\\\\c");
        assert_eq!(json_escape("a\nb\tc"), "a\\nb\\tc");
        assert_eq!(json_escape("\u{1}"), "\\u0001");
    }

    #[test]
    fn svg_primitives_reject_malformed_inputs() {
        assert_eq!(color_of("black").as_deref(), Some("#000000"));
        assert_eq!(color_of("#abc").as_deref(), Some("#AABBCC"));
        assert_eq!(
            color_of("rgba(10, 20, 30, 0.5)").as_deref(),
            Some("rgba(10,20,30,0.500)")
        );
        assert!(color_of("#GGGGGG").is_none());
        assert!(color_of("rgba(10, 20, 30, 0)").is_none());
        assert!(color_of("none").is_none());
        assert!(parse_path_segment("M 1 2 L 3 4").is_some());
        assert!(parse_path_segment("m 1 2 l 3 4").is_none());
        assert!(parse_path_segment("M 1 2 H 5").is_none());
        // Bowtie touches all four corners but crosses diagonally.
        assert!(closed_rect(&["0,0", "10,10", "10,0", "0,10", "0,0"]).is_none());
        assert_eq!(
            closed_rect(&["0,0", "10,0", "10,5", "0,5", "0,0"]),
            Some([0.0, 0.0, 10.0, 5.0])
        );
    }

    #[test]
    fn a_multi_line_label_keeps_each_line() {
        let json = scene_of("Plot[Sin[x], {x, -5, 5}, PlotLabel -> \"a\\nb\"]").expect("scene");
        assert!(json.contains("\"t\":\"a\""), "{json}");
        assert!(json.contains("\"t\":\"b\""), "{json}");
        let centered = json[json.find("\"texts\":[").expect("texts")..]
            .matches("\"a\":\"middle\"")
            .count();
        assert_eq!(centered, 2, "both lines are centered: {json}");
    }

    #[test]
    fn a_multi_line_y_label_is_rotated_line_by_line() {
        let json =
            scene_of("Plot[Sin[x], {x, -5, 5}, Frame -> True, FrameLabel -> {None, \"a\\nb\"}]")
                .expect("scene");
        assert!(json.contains("\"t\":\"a\""), "{json}");
        assert!(json.contains("\"t\":\"b\""), "{json}");
        assert_eq!(
            json.matches("\"r\":{\"a\":-90").count(),
            2,
            "both lines carry the quarter turn: {json}"
        );
    }
}
