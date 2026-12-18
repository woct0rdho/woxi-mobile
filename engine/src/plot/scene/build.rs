use crate::svg::format_hex;

use super::options::{
    axes_origin, has_automatic_ticks, has_explicit_axes_origin_x, has_partial_frame, label_slots,
    LabelKind,
};
use super::picture::{parse_picture, PictureLabelBox};
use super::svg::{elements, frame_of_segments};
use super::types::{Label, Scene, Segment, Text, Tick};
use super::{
    CANVAS_SLACK, EDGE_TOUCH, FRAME_TOUCH_SLACK, LABEL_ALIGN_EM, LABEL_BAND_EM, TICK_ALIGN_SHARE,
    VALUE_LINE_SHARE,
};
use woxi::syntax::{AxesLayout, PlotSource};

/// The frame edge a tick base sits on. `vertical` is the tick mark's direction: an x-axis tick's
/// mark is vertical, so its base coordinate is a y.
pub(super) fn frame_side_of(
    frame: [f64; 4],
    stroke: f64,
    value: f64,
    vertical: bool,
) -> Option<char> {
    let slack = stroke / 2.0 + FRAME_TOUCH_SLACK;
    let (low, high, low_side, high_side) = if vertical {
        (frame[1], frame[1] + frame[3], 't', 'b')
    } else {
        (frame[0], frame[0] + frame[2], 'l', 'r')
    };
    if (value - low).abs() <= slack {
        Some(low_side)
    } else if (value - high).abs() <= slack {
        Some(high_side)
    } else {
        None
    }
}

fn is_dark_bg(hex: &str) -> bool {
    let Some(body) = hex.strip_prefix('#') else {
        return false;
    };
    if body.len() != 6 {
        return false;
    }
    let r = u8::from_str_radix(&body[0..2], 16).unwrap_or(255) as f64;
    let g = u8::from_str_radix(&body[2..4], 16).unwrap_or(255) as f64;
    let b = u8::from_str_radix(&body[4..6], 16).unwrap_or(255) as f64;
    0.299 * r + 0.587 * g + 0.114 * b < 128.0
}

fn expected_slot_candidates(lbox: &PictureLabelBox, frame: [f64; 4]) -> &'static [LabelKind] {
    let left = frame[0];
    let top = frame[1];
    let right = frame[0] + frame[2];
    let bottom = frame[1] + frame[3];
    if lbox.cx < left {
        &[LabelKind::FrameLeft]
    } else if lbox.cx > right {
        &[LabelKind::AxesX, LabelKind::FrameRight]
    } else if lbox.cy > bottom {
        &[LabelKind::FrameBottom]
    } else if lbox.cy < top {
        &[LabelKind::PlotLabel, LabelKind::AxesY, LabelKind::FrameTop]
    } else {
        &[]
    }
}

/// The scene of one rendered picture, or `None` when the picture has an element the scene cannot
/// express (which makes the plot a still picture).
pub(crate) fn scene(
    svg: &str,
    source: &PlotSource,
    view: ((f64, f64), (f64, f64)),
    two_axis: bool,
) -> Option<Scene> {
    let elements = elements(svg)?;
    let series_colors: Vec<String> = source
        .series
        .iter()
        .flat_map(|series| [series.color, series.fill_color.unwrap_or(series.color)])
        .chain(source.mesh_marks.iter().map(|mark| mark.color))
        .map(format_hex)
        .collect();
    let is_chart = source.axes_layout == AxesLayout::Chart;
    let picture = parse_picture(&elements, &series_colors, is_chart)?;

    let canvas = picture.canvas?;
    let background = picture.background?;
    let dark = is_dark_bg(&background);
    let frame_style = picture.frame_style;
    let framed = frame_style.is_some();
    let partial_frame = !framed && has_partial_frame(source);
    let frame = picture
        .frame
        .or_else(|| frame_of_segments(&picture.segments))?;
    if !(frame[2] > 0.0 && frame[3] > 0.0) {
        return None;
    }
    if frame[0] < canvas[0] - CANVAS_SLACK
        || frame[1] < canvas[1] - CANVAS_SLACK
        || frame[0] + frame[2] > canvas[0] + canvas[2] + CANVAS_SLACK
        || frame[1] + frame[3] > canvas[1] + canvas[3] + CANVAS_SLACK
    {
        return None;
    }
    let segments = picture.segments;
    let mut texts = picture.texts;

    // Pair any embedded math-label SVG boxes with `PlotLabel`/`AxesLabel`/`FrameLabel` and
    // compile them with our MathML renderer. If any box cannot be matched/compiled, refuse the
    // scene so the plot stays a complete still SVG.
    if !picture.label_boxes.is_empty() {
        let mut slots = label_slots(source);
        // Prefer matching `FrameTop`/`AxesY` (closer to frame[1]) before `PlotLabel` (higher up)
        // when multiple boxes sit above the frame.
        let mut boxes = picture.label_boxes;
        boxes.sort_by(|a, b| a.cy.total_cmp(&b.cy));
        let default_color = if dark { "#E0E0E0" } else { "#404040" };
        for lbox in boxes {
            let candidates = expected_slot_candidates(&lbox, frame);
            let slot_idx = candidates
                .iter()
                .find_map(|kind| slots.iter().position(|slot| slot.kind == *kind))?;
            let slot = slots.remove(slot_idx);
            let mathml = crate::mathml::expr_to_mathml(slot.expr)?;
            texts.push(Text {
                text: String::new(),
                runs: Vec::new(),
                mathml: Some(mathml),
                x: lbox.cx,
                y: lbox.cy,
                anchor: "middle".to_string(),
                size: lbox.size,
                color: lbox.color.unwrap_or_else(|| default_color.to_string()),
                italic: false,
                bold: false,
                opacity: 1.0,
                rotation: lbox.rotation,
                cx: lbox.cx,
                cy: lbox.cy,
            });
        }
    }

    let frame_rect = [frame[0], frame[1], frame[0] + frame[2], frame[1] + frame[3]];
    let flipped = [frame_rect[0], frame_rect[3], frame_rect[2], frame_rect[1]];
    let data = if two_axis {
        if source.log_x || source.log_y {
            return None;
        }
        crate::plot::frame::picture_rect(source, svg, view)?
    } else {
        flipped
    };
    if !(view.0 .1 > view.0 .0 && view.1 .1 > view.1 .0) {
        return None;
    }
    let drawing_x = if source.log_x {
        (view.0 .0.log10(), view.0 .1.log10())
    } else {
        view.0
    };
    let drawing_y = if source.log_y {
        (view.1 .0.log10(), view.1 .1.log10())
    } else {
        view.1
    };
    if !(drawing_x.1 > drawing_x.0 && drawing_y.1 > drawing_y.0) {
        return None;
    }
    let ax = (data[2] - data[0]) / (drawing_x.1 - drawing_x.0);
    let bx = data[0] - ax * drawing_x.0;
    let ay = (data[3] - data[1]) / (drawing_y.1 - drawing_y.0);
    let by = data[1] - ay * drawing_y.0;
    if !(ax.is_finite() && ay.is_finite() && ax != 0.0 && ay != 0.0) {
        return None;
    }

    let wide = frame[2];
    let tall = frame[3];
    let mut lines = Vec::new();
    let mut short = Vec::new();
    for segment in segments {
        let across = (segment.x2 - segment.x1).abs();
        let down = (segment.y2 - segment.y1).abs();
        if (segment.horizontal() && across >= wide * VALUE_LINE_SHARE)
            || (segment.vertical() && down >= tall * VALUE_LINE_SHARE)
        {
            lines.push(segment);
        } else {
            short.push(segment);
        }
    }

    for line in &mut lines {
        line.kind = 'g';
    }

    // For partial/per-edge `Frame`, pin outer-edge segments as `'f'` so they do not drift like
    // data-space grid lines or axes.
    if partial_frame {
        for line in &mut lines {
            if line.horizontal() {
                if (line.y1 - frame[1]).abs() <= EDGE_TOUCH {
                    line.kind = 'f';
                    line.value = Some(0.0);
                } else if (line.y1 - (frame[1] + frame[3])).abs() <= EDGE_TOUCH {
                    line.kind = 'f';
                    line.value = Some(1.0);
                }
            } else if line.vertical() {
                if (line.x1 - frame[0]).abs() <= EDGE_TOUCH {
                    line.kind = 'f';
                    line.value = Some(0.0);
                } else if (line.x1 - (frame[0] + frame[2])).abs() <= EDGE_TOUCH {
                    line.kind = 'f';
                    line.value = Some(1.0);
                }
            }
        }
    }

    // A chart's default vertical axis always stands at the left end of the displayed x range in
    // Woxi (`functions/plot.rs:10869`), even across `Show` crops. Pin it as `'f'` so its ticks
    // stay in the left band instead of drifting during a pan and snapping back on lift.
    if is_chart && !framed && !partial_frame && !has_explicit_axes_origin_x(source) {
        for line in &mut lines {
            if line.vertical() && (line.x1 - frame[0]).abs() <= EDGE_TOUCH {
                line.kind = 'f';
                line.value = Some(0.0);
            }
        }
    }

    let frame_stroke = frame_style.as_ref().map_or(0.0, |(_, width)| *width);
    let line_at = |value: f64, vertical: bool, lines: &[Segment]| -> Option<usize> {
        lines.iter().position(|line| {
            line.kind != 'f'
                && if vertical {
                    line.horizontal() && (line.y1 - value).abs() <= EDGE_TOUCH
                } else {
                    line.vertical() && (line.x1 - value).abs() <= EDGE_TOUCH
                }
        })
    };
    let line_crossing =
        |a: f64, b: f64, vertical: bool, lines: &[Segment]| -> Option<(usize, f64)> {
            let (lo, hi) = if a < b { (a, b) } else { (b, a) };
            lines.iter().enumerate().find_map(|(index, line)| {
                if line.kind == 'f' {
                    return None;
                }
                let pos = if vertical && line.horizontal() {
                    line.y1
                } else if !vertical && line.vertical() {
                    line.x1
                } else {
                    return None;
                };
                (pos > lo && pos < hi).then_some((index, pos))
            })
        };
    let frame_crossing = |a: f64, b: f64, vertical: bool| -> Option<(char, f64)> {
        let (lo, hi) = if a < b { (a, b) } else { (b, a) };
        let (edge_lo, edge_hi, side_lo, side_hi) = if vertical {
            (frame[1], frame[1] + frame[3], 't', 'b')
        } else {
            (frame[0], frame[0] + frame[2], 'l', 'r')
        };
        if edge_lo > lo && edge_lo < hi {
            Some((side_lo, edge_lo))
        } else if edge_hi > lo && edge_hi < hi {
            Some((side_hi, edge_hi))
        } else {
            None
        }
    };

    let has_frame_edge = framed || partial_frame;
    let match_endpoint =
        |pt: f64, vertical: bool, lines: &[Segment]| -> Option<(Option<usize>, Option<char>)> {
            if has_frame_edge {
                // Check frame edge BEFORE grid/value lines so a grid line sitting on a frame edge
                // cannot hijack a frame tick into a drifting axis tick.
                if let Some(side) = frame_side_of(frame, frame_stroke, pt, vertical) {
                    return Some((None, Some(side)));
                }
                if let Some(idx) = line_at(pt, vertical, lines) {
                    return Some((Some(idx), None));
                }
            } else {
                if let Some(idx) = line_at(pt, vertical, lines) {
                    return Some((Some(idx), None));
                }
                if let Some(side) = frame_side_of(frame, frame_stroke, pt, vertical) {
                    return Some((None, Some(side)));
                }
            }
            None
        };

    let mut ticks = Vec::new();
    for segment in &short {
        let vertical = segment.vertical();
        let (axis, position, first, second) = if vertical {
            ('x', segment.x1, segment.y1, segment.y2)
        } else {
            ('y', segment.y1, segment.x1, segment.x2)
        };
        let value = if axis == 'x' {
            (position - bx) / ax
        } else {
            (position - by) / ay
        };
        let push_tick =
            |ticks: &mut Vec<Tick>, base: f64, tip: f64, kind: char, side: Option<char>| {
                ticks.push(Tick {
                    axis,
                    value,
                    at: position,
                    base,
                    tip,
                    kind,
                    side,
                    color: segment.color.clone(),
                    width: segment.width,
                    label: None,
                });
            };
        if let Some((hanging, side)) = match_endpoint(first, vertical, &lines) {
            let kind = if let Some(idx) = hanging {
                lines[idx].kind = 'a';
                'a'
            } else {
                'f'
            };
            push_tick(&mut ticks, first, second, kind, side);
        } else if let Some((hanging, side)) = match_endpoint(second, vertical, &lines) {
            let kind = if let Some(idx) = hanging {
                lines[idx].kind = 'a';
                'a'
            } else {
                'f'
            };
            push_tick(&mut ticks, second, first, kind, side);
        } else if let Some((side, cross)) = has_frame_edge
            .then(|| frame_crossing(first, second, vertical))
            .flatten()
        {
            // Straddling tick (`{in, out}` both > 0): emit both halves from the crossing base.
            push_tick(&mut ticks, cross, first, 'f', Some(side));
            push_tick(&mut ticks, cross, second, 'f', Some(side));
        } else if let Some((idx, cross)) = line_crossing(first, second, vertical, &lines) {
            lines[idx].kind = 'a';
            push_tick(&mut ticks, cross, first, 'a', None);
            push_tick(&mut ticks, cross, second, 'a', None);
        } else {
            // A short segment touching/crossing no axis line and no frame is a decoration.
            return None;
        }
    }

    // When `Ticks -> None` on an unframed plot, no ticks hang off the axes. Promote the single
    // horizontal/vertical line on each axis (when unique) to `'a'` so it stays an axis instead of
    // drifting off-screen like a grid line.
    if !framed && !partial_frame {
        let has_h_axis = lines
            .iter()
            .any(|l| (l.kind == 'a' || l.kind == 'f') && l.horizontal());
        if !has_h_axis {
            let h_indices: Vec<usize> = lines
                .iter()
                .enumerate()
                .filter_map(|(i, l)| (l.kind == 'g' && l.horizontal()).then_some(i))
                .collect();
            if h_indices.len() == 1 {
                lines[h_indices[0]].kind = 'a';
            }
        }
        let has_v_axis = lines
            .iter()
            .any(|l| (l.kind == 'a' || l.kind == 'f') && l.vertical());
        if !has_v_axis {
            let v_indices: Vec<usize> = lines
                .iter()
                .enumerate()
                .filter_map(|(i, l)| (l.kind == 'g' && l.vertical()).then_some(i))
                .collect();
            if v_indices.len() == 1 {
                lines[v_indices[0]].kind = 'a';
            }
        }
    }

    let origin = axes_origin(source);
    for line in &mut lines {
        if line.kind != 'a' {
            continue;
        }
        if line.vertical() && !line.horizontal() {
            line.value = Some(if source.log_x { 0.0 } else { origin.0 });
        } else if line.horizontal() && !line.vertical() {
            line.value = Some(if source.log_y { 0.0 } else { origin.1 });
        }
    }

    ticks.sort_by(|a, b| {
        let length = |tick: &Tick| (tick.tip - tick.base).abs();
        length(b).total_cmp(&length(a))
    });
    for tick in &mut ticks {
        let found = texts
            .iter()
            .enumerate()
            .filter(|(_, text)| {
                if text.is_empty() || text.mathml.is_some() || text.rotated() {
                    return false;
                }
                match (tick.axis, text.anchor.as_str()) {
                    ('x', "middle") => {
                        (text.x - tick.at).abs() <= wide * TICK_ALIGN_SHARE
                            && (text.y - tick.base).abs() <= LABEL_BAND_EM * text.size
                    }
                    ('y', "end") | ('y', "start") => {
                        (text.y - tick.at).abs() <= LABEL_ALIGN_EM * text.size
                            && (text.x - tick.base).abs() <= LABEL_BAND_EM * text.size
                    }
                    _ => false,
                }
            })
            .min_by(|(_, a), (_, b)| {
                let distance = |text: &Text| {
                    if tick.axis == 'x' {
                        ((text.x - tick.at).abs(), (text.y - tick.base).abs())
                    } else {
                        ((text.y - tick.at).abs(), (text.x - tick.base).abs())
                    }
                };
                let (da_along, da_across) = distance(a);
                let (db_along, db_across) = distance(b);
                da_along
                    .total_cmp(&db_along)
                    .then_with(|| da_across.total_cmp(&db_across))
            })
            .map(|(index, _)| index);
        if let Some(index) = found {
            let text = texts.swap_remove(index);
            let (origin_x, origin_y) = if tick.axis == 'x' {
                (tick.at, tick.base)
            } else {
                (tick.base, tick.at)
            };
            tick.label = Some(Label {
                text: text.text,
                runs: text.runs,
                dx: text.x - origin_x,
                dy: text.y - origin_y,
                anchor: text.anchor,
                size: text.size,
                color: text.color,
            });
        }
    }
    texts.retain(|text| !text.is_empty());

    let raw_auto = has_automatic_ticks(source, has_frame_edge);
    // Log-axis tick placement uses Woxi's 800-line `Charting`ScaledTicks` port, so only linear
    // automatic axes are synthesized locally in JS. Log axes keep engine ticks + `absorb_ticks`.
    let auto_ticks = [raw_auto[0] && !source.log_x, raw_auto[1] && !source.log_y];
    Some(Scene {
        view_box: canvas,
        frame,
        data,
        background,
        style: frame_style,
        lines,
        ticks,
        texts,
        auto_ticks,
        dark,
        ax,
        bx,
        ay,
        by,
    })
}

#[cfg(test)]
mod tests {
    use crate::plot::scene::tests::scene_obj_at;
    use crate::plot::scene::types::{label_decimals, label_text};

    #[test]
    fn an_absorbed_label_uses_the_views_number_format() {
        let statement = "Plot[Sin[x], {x, -5, 5}]";
        let crop = ((-1.0, 1.0), (-1.1, 1.1));
        let mut view = scene_obj_at(statement, crop).expect("view");
        assert_eq!(label_decimals(&view, 'x'), Some(1));
        assert_eq!(label_text(2.0, 1, false).as_deref(), Some("2.0"));
        let ahead = scene_obj_at(statement, ((-2.0, 2.0), (-1.1, 1.1))).expect("ahead");
        let before = view.ticks.len();
        view.absorb_ticks(&ahead, (false, false));
        let entering = view
            .ticks
            .iter()
            .skip(before)
            .find(|tick| tick.axis == 'x' && (tick.value - 2.0).abs() < 0.01)
            .expect("the entering 2 tick");
        assert!(
            entering.label.is_none(),
            "absorbed label {:?}",
            entering.label.as_ref().map(|label| label.text.as_str())
        );
        assert!(
            (entering.tip - entering.base).abs() > 0.0,
            "the mark travels"
        );

        let mut matching = scene_obj_at(statement, ((-2.0, 2.0), (-1.1, 1.1))).expect("ahead");
        let tick = matching
            .ticks
            .iter_mut()
            .find(|tick| tick.axis == 'x' && (tick.value - 2.0).abs() < 0.01)
            .expect("the ahead 2 tick");
        tick.label.as_mut().expect("a label").text = "2.0".to_string();
        let mut same = scene_obj_at(statement, crop).expect("view");
        let before = same.ticks.len();
        same.absorb_ticks(&matching, (false, false));
        let entering = same
            .ticks
            .iter()
            .skip(before)
            .find(|tick| tick.axis == 'x' && (tick.value - 2.0).abs() < 0.01)
            .expect("the entering 2 tick");
        assert_eq!(
            entering.label.as_ref().map(|label| label.text.as_str()),
            Some("2.0")
        );
    }
}
