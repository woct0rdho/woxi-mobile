//! One picture and one reply: where its range sits in the picture's own user units, and
//! the samples the canvas draws, as the single payload the frontend receives.

use crate::json::{json_array, json_number, json_object, json_str};
use crate::svg::{format_hex, parse_data_plot_frame};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use std::collections::BTreeMap;
use woxi::syntax::{Expr, SeriesFilling};

/// The plot data behind a rendered graphic, when there is any.
pub(crate) fn plot_source(expr: &Expr) -> Option<&woxi::syntax::PlotSource> {
    match expr {
        Expr::Graphics {
            is_3d: false,
            source: Some(source),
            ..
        } => Some(source),
        _ => None,
    }
}

/// Mutable plot data behind a rendered graphic, used by boundary/pole refinement.
pub(crate) fn plot_source_mut(expr: &mut Expr) -> Option<&mut woxi::syntax::PlotSource> {
    match expr {
        Expr::Graphics {
            is_3d: false,
            source: Some(source),
            ..
        } => Some(source),
        _ => None,
    }
}

/// The shape the canvas draws for a marker, and whether it is filled. The glyph set is Woxi's
/// `automatic_marker_shape` (`functions/plot.rs`): filled `●■◆▲▼`, outlined `○□◇△▽`.
/// `PlotMarker::open` alone is not enough: `PlotMarkers -> Automatic` reports `open: false` for
/// every glyph, including the outlined ones. The third value is the glyph's half-extent at Woxi's
/// default size, in the units of its 360-unit reference canvas.
fn marker_shape(marker: &woxi::syntax::PlotMarker) -> Option<(&'static str, bool, f64)> {
    Some(match marker.glyph.as_str() {
        "●" => ("circle", true, 3.49),
        "○" => ("circle", false, 3.41),
        "■" => ("square", true, 3.32),
        "□" => ("square", false, 3.41),
        "◆" => ("diamond", true, 4.41),
        "◇" => ("diamond", false, 4.22),
        "▲" => ("up", true, 4.99),
        "△" => ("up", false, 4.99),
        "▼" => ("down", true, 5.05),
        "▽" => ("down", false, 5.05),
        _ => return None,
    })
}

/// Marker radius as a fraction of the image width. Woxi's `automatic_marker_shape` scales a
/// glyph's outline by `k = 0.35 * (size - 1) / 3.49` for an explicit size, and by 1 for the
/// default. The renderer's reference canvas is 360 units wide (`RESOLUTION_SCALE = 10` on a
/// 36-unit plot area), which is the divisor here. A scatter without a marker keeps Woxi's
/// 2.3 px default dot.
const DEFAULT_DOT_RADIUS: f64 = 2.3 / 360.0;
const MARKER_REFERENCE_WIDTH: f64 = 360.0;

fn marker_radius(marker: Option<&woxi::syntax::PlotMarker>, scatter: bool) -> f64 {
    match marker {
        Some(marker) => {
            let Some((_, _, extent)) = marker_shape(marker) else {
                return 0.0;
            };
            let k = if marker.size > 0.0 {
                0.35 * (marker.size - 1.0) / 3.49
            } else {
                1.0
            };
            (extent * k / MARKER_REFERENCE_WIDTH).max(0.0)
        }
        None if scatter => DEFAULT_DOT_RADIUS,
        None => 0.0,
    }
}

/// Can the canvas layer reproduce these series at all? What a series is, not the values it
/// holds: point labels, mesh-full marks, extra fills, arrowheads, per-series y ranges, and
/// inset-graphic markers. A point's value is not part of it - on a logarithmic axis non-positive
/// points split the curve into contiguous finite runs just like `NaN` gaps.
fn layer_shaped(source: &woxi::syntax::PlotSource) -> bool {
    source.series.iter().enumerate().all(|(index, series)| {
        series.labels.iter().all(|label| label.is_none())
            && series.mesh_full_points.is_empty()
            && series.extra_fills.is_empty()
            && series.color_function.is_none()
            && series.arrowheads.is_none()
            && series.own_y_range.is_none()
            && series.marker.as_ref().is_none_or(|marker| {
                marker.automatic && marker.graphics.is_none() && marker_shape(marker).is_some()
            })
            && match series.filling {
                SeriesFilling::Series(target) => {
                    target != index
                        && !series.is_scatter
                        && source
                            .series
                            .get(target)
                            .is_some_and(|other| !other.is_scatter)
                }
                SeriesFilling::Axis => !source.log_y,
                // A positive value has a drawing-space position on a log axis. A non-positive
                // one has none, and `filling_json` refuses it too.
                SeriesFilling::Value(value) => value.is_finite() && (!source.log_y || value > 0.0),
                _ => true,
            }
    })
}

/// Mirrors Woxi 0.5.0's `is_pole_jump` (`functions/plot.rs`): neighboring samples on
/// opposite sides of `[lo, hi]`, each more than one full range height beyond its edge, indicate
/// an asymptote rather than a steep continuous curve (e.g. `Tan[x]` when `Plot` records huge
/// finite values on either side of `±π/2` instead of `NaN`).
fn is_pole_jump(a: f64, b: f64, (lo, hi): (f64, f64)) -> bool {
    let height = hi - lo;
    height > 0.0 && ((a > hi + height && b < lo - height) || (a < lo - height && b > hi + height))
}

/// Mirrors Woxi 0.5.0's `automatic_exclusions_enabled` (`functions/plot.rs`): true when
/// `Exclusions` is absent, `Automatic`, or a list containing `Automatic`.
pub(super) fn automatic_exclusions_enabled(options: &[Expr]) -> bool {
    let value = options.iter().find_map(|opt| match opt {
        Expr::Rule {
            pattern,
            replacement,
        }
        | Expr::RuleDelayed {
            pattern,
            replacement,
        } if matches!(pattern.as_ref(), Expr::Identifier(n) if n == "Exclusions") => {
            Some(replacement.as_ref())
        }
        _ => None,
    });
    let is_auto = |e: &Expr| matches!(e, Expr::Identifier(s) if s == "Automatic");
    match value {
        None => true,
        Some(Expr::List(items)) => items.iter().any(is_auto),
        Some(v) => is_auto(v),
    }
}

fn pole_range(source: &woxi::syntax::PlotSource) -> Option<(f64, f64)> {
    if source.log_y || !automatic_exclusions_enabled(&source.options) {
        return None;
    }
    let (lo, hi) = source.y_range;
    (lo.is_finite() && hi.is_finite() && hi > lo).then_some((lo, hi))
}

/// Counts contiguous in-domain runs for one series (scatter series always form at most one run).
fn series_run_count(
    series: &woxi::syntax::PlotSeriesData,
    draw: &DrawSpace,
    pole: Option<(f64, f64)>,
) -> usize {
    if series.is_scatter {
        return usize::from(
            series
                .points
                .iter()
                .any(|&(x, y)| draw.point(x, y).is_some()),
        );
    }
    let mut runs = 0;
    let mut prev: Option<f64> = None;
    for &(x, y) in &series.points {
        if let Some((_, dy)) = draw.point(x, y) {
            let split = prev.is_some_and(|py| pole.is_some_and(|r| is_pole_jump(py, dy, r)));
            if prev.is_none() || split {
                runs += 1;
            }
            prev = Some(dy);
        } else {
            prev = None;
        }
    }
    runs
}

/// Can the canvas reproduce these series as they are drawn at this range? Everything it
/// cannot draw stays a still SVG: the shape above, at least one finite in-domain point, and
/// single-run endpoints for any series-to-series fill.
pub(crate) fn layer_drawable(source: &woxi::syntax::PlotSource) -> bool {
    if !layer_shaped(source) {
        return false;
    }
    let draw = DrawSpace::from_source(source);
    let pole = pole_range(source);
    let mut any_point = false;
    let mut run_counts = Vec::with_capacity(source.series.len());
    for series in &source.series {
        let count = series_run_count(series, &draw, pole);
        if count > 0 {
            any_point = true;
        }
        run_counts.push(count);
    }
    if !any_point {
        any_point = source
            .mesh_marks
            .iter()
            .any(|mark| draw.point(mark.pos.0, mark.pos.1).is_some());
    }
    if !any_point {
        return false;
    }
    source
        .series
        .iter()
        .enumerate()
        .all(|(i, series)| match series.filling {
            SeriesFilling::Series(target) => {
                run_counts[i] == 1 && run_counts.get(target).copied() == Some(1)
            }
            _ => true,
        })
}

fn filling_json(
    series: &woxi::syntax::PlotSeriesData,
    source: &woxi::syntax::PlotSource,
    target_segment: Option<usize>,
) -> Option<String> {
    // The fill's reference level. `Axis` is zero. `Value` is the user's value in the drawing
    // space. `Bottom`/`Top` are the render's y low/high. `Series` fills toward another series'
    // emitted run index (`to`). Woxi recomputes `Bottom`/`Top` from the range it draws
    // (`reference_y(y_min, y_max)`), so the payload carries the kind and the client resolves it
    // against the view it is drawing: a frozen value would leave the fill short of the frame edge
    // after a pan.
    let (kind, value, to) = match series.filling {
        SeriesFilling::None => return None,
        SeriesFilling::Series(_) => ("series", None, Some(target_segment?)),
        SeriesFilling::Axis => ("axis", None, None),
        SeriesFilling::Bottom => ("bottom", None, None),
        SeriesFilling::Top => ("top", None, None),
        SeriesFilling::Value(value) => ("value", Some(value), None),
    };
    let value = match value {
        Some(value) if !value.is_finite() => return None,
        Some(value) if source.log_y => {
            if value <= 0.0 {
                return None;
            }
            Some(value.log10())
        }
        other => other,
    };
    let mut fields: Vec<(&str, Option<String>)> = vec![("k", Some(json_str(kind)))];
    if let Some(value) = value {
        fields.push(("v", Some(json_number(value))));
    }
    if let Some(to) = to {
        fields.push(("to", Some(to.to_string())));
    }
    fields.push((
        "c",
        Some(json_str(&format_hex(
            series.fill_color.unwrap_or(series.color),
        ))),
    ));
    // Woxi's filled scatter stems default to 0.3 opacity, a filled curve's area to 0.2.
    let default_opacity = if series.is_scatter { 0.3 } else { 0.2 };
    fields.push((
        "o",
        Some(json_number(series.fill_opacity.unwrap_or(default_opacity))),
    ));
    Some(json_object(&fields))
}

/// Maps between Woxi's data space and the unified drawing space used across the client,
/// scenes, and sample payloads: plain data coordinates on linear axes, and `log10` decades on
/// logarithmic axes.
#[derive(Clone, Copy)]
pub(crate) struct DrawSpace {
    pub(crate) log_x: bool,
    pub(crate) log_y: bool,
}

/// Safe `log10` exponent bound when converting drawing-space views back into Woxi's `f64`
/// data-space `PlotRange` / iterators (`10^±300` stays finite, strictly positive, and well
/// inside `f64`'s `[-307.6, +308.2]` exponent range). Shared with JS via `protocol.json`.
pub(crate) const MAX_LOG_EXPONENT: f64 = 300.0;

/// Fallback decade span when repairing a non-positive low bound emitted by Woxi on a log axis.
const WOXI_LOG_FALLBACK_DECADES: f64 = 12.0;

impl DrawSpace {
    pub(crate) fn new(log_x: bool, log_y: bool) -> Self {
        DrawSpace { log_x, log_y }
    }

    pub(crate) fn from_source(source: &woxi::syntax::PlotSource) -> Self {
        DrawSpace {
            log_x: source.log_x,
            log_y: source.log_y,
        }
    }

    pub(crate) fn x(self, x: f64) -> Option<f64> {
        if self.log_x {
            (x > 0.0 && x.is_finite()).then(|| x.log10())
        } else {
            x.is_finite().then_some(x)
        }
    }

    pub(crate) fn inv_x(self, dx: f64) -> f64 {
        if self.log_x {
            10f64.powf(dx)
        } else {
            dx
        }
    }

    pub(crate) fn y(self, y: f64) -> Option<f64> {
        if self.log_y {
            (y > 0.0 && y.is_finite()).then(|| y.log10())
        } else {
            y.is_finite().then_some(y)
        }
    }

    pub(crate) fn point(self, x: f64, y: f64) -> Option<(f64, f64)> {
        Some((self.x(x)?, self.y(y)?))
    }

    pub(crate) fn from_woxi_axis(range: (f64, f64), logarithmic: bool) -> Option<(f64, f64)> {
        let (lo, hi) = range;
        if !lo.is_finite() || !hi.is_finite() || hi <= lo {
            return None;
        }
        if !logarithmic {
            return Some((lo, hi));
        }
        if hi <= 0.0 {
            return None;
        }
        let d_hi = hi.log10().clamp(-MAX_LOG_EXPONENT, MAX_LOG_EXPONENT);
        let d_lo = if lo > 0.0 {
            lo.log10().clamp(-MAX_LOG_EXPONENT, MAX_LOG_EXPONENT)
        } else {
            (d_hi - WOXI_LOG_FALLBACK_DECADES).max(-MAX_LOG_EXPONENT)
        };
        (d_hi > d_lo).then_some((d_lo, d_hi))
    }

    pub(crate) fn to_drawing_view(
        self,
        view: ((f64, f64), (f64, f64)),
    ) -> Option<((f64, f64), (f64, f64))> {
        Some((
            Self::from_woxi_axis(view.0, self.log_x)?,
            Self::from_woxi_axis(view.1, self.log_y)?,
        ))
    }

    /// Clamps a drawing-space range to what Woxi can render: any finite ordered pair on a
    /// linear axis, and `[-MAX_LOG_EXPONENT, MAX_LOG_EXPONENT]` on a logarithmic axis
    /// (preserving span when a pan pushes past the wall).
    pub(crate) fn clamp_axis(range: (f64, f64), logarithmic: bool) -> Option<(f64, f64)> {
        let (lo, hi) = range;
        if !lo.is_finite() || !hi.is_finite() || hi <= lo {
            return None;
        }
        if !logarithmic {
            return Some((lo, hi));
        }
        let span = (hi - lo).min(2.0 * MAX_LOG_EXPONENT);
        let (c_lo, c_hi) = if hi <= -MAX_LOG_EXPONENT {
            (
                -MAX_LOG_EXPONENT,
                (-MAX_LOG_EXPONENT + span).min(MAX_LOG_EXPONENT),
            )
        } else if lo >= MAX_LOG_EXPONENT {
            (
                (MAX_LOG_EXPONENT - span).max(-MAX_LOG_EXPONENT),
                MAX_LOG_EXPONENT,
            )
        } else {
            (lo.max(-MAX_LOG_EXPONENT), hi.min(MAX_LOG_EXPONENT))
        };
        (c_hi > c_lo).then_some((c_lo, c_hi))
    }

    pub(crate) fn clamp_view(
        self,
        view: ((f64, f64), (f64, f64)),
    ) -> Option<((f64, f64), (f64, f64))> {
        Some((
            Self::clamp_axis(view.0, self.log_x)?,
            Self::clamp_axis(view.1, self.log_y)?,
        ))
    }

    pub(crate) fn to_woxi_axis(range: (f64, f64), logarithmic: bool) -> (f64, f64) {
        if logarithmic {
            (10f64.powf(range.0), 10f64.powf(range.1))
        } else {
            range
        }
    }

    pub(crate) fn to_woxi_view(self, view: ((f64, f64), (f64, f64))) -> ((f64, f64), (f64, f64)) {
        (
            Self::to_woxi_axis(view.0, self.log_x),
            Self::to_woxi_axis(view.1, self.log_y),
        )
    }
}

/// Packs drawing-space `(x, y)` pairs as little-endian IEEE-754 `f64` values (16 bytes/point)
/// and base64-encodes them. Raw `f64` avoids `u16` quantization collapse when off-screen padded
/// points grow huge (`Exp[x]`, `x^10`, `Gamma[x]`, `1/x`) and keeps full precision at deep zoom.
fn encode_points(points: &[(f64, f64)]) -> String {
    let mut raw = Vec::with_capacity(points.len() * 16);
    for &(dx, dy) in points {
        raw.extend_from_slice(&dx.to_le_bytes());
        raw.extend_from_slice(&dy.to_le_bytes());
    }
    BASE64.encode(&raw)
}

fn series_runs(
    series: &woxi::syntax::PlotSeriesData,
    draw: &DrawSpace,
    pole: Option<(f64, f64)>,
) -> Vec<Vec<(f64, f64)>> {
    if series.is_scatter {
        let pts: Vec<(f64, f64)> = series
            .points
            .iter()
            .filter_map(|&(x, y)| draw.point(x, y))
            .collect();
        return if pts.is_empty() {
            Vec::new()
        } else {
            vec![pts]
        };
    }
    let mut runs = Vec::new();
    let mut current: Vec<(f64, f64)> = Vec::new();
    for &(x, y) in &series.points {
        if let Some(pt) = draw.point(x, y) {
            if let Some(&(_, py)) = current.last() {
                if pole.is_some_and(|r| is_pole_jump(py, pt.1, r)) {
                    runs.push(std::mem::take(&mut current));
                }
            }
            current.push(pt);
        } else if !current.is_empty() {
            runs.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        runs.push(current);
    }
    runs
}

fn run_layer_json(
    series: &woxi::syntax::PlotSeriesData,
    points: &[(f64, f64)],
    image: f64,
    source: &woxi::syntax::PlotSource,
    target_segment: Option<usize>,
) -> String {
    let encoded = encode_points(points);
    let opacity = series.opacity.unwrap_or(1.0).clamp(0.0, 1.0);
    let dashing = series.dashing.as_ref().map(|dashing| {
        json_array(dashing.iter().map(|length| {
            // Woxi's encoding: negative is absolute pixels, positive is a fraction of
            // the image width.
            let fraction = if *length < 0.0 {
                -*length / image
            } else {
                *length
            };
            json_number(fraction)
        }))
    });
    let marker = series.marker.as_ref();
    let shape = marker.and_then(marker_shape);
    let radius = marker_radius(marker, series.is_scatter);
    json_object(&[
        ("c", Some(json_str(&format_hex(series.color)))),
        (
            "w",
            Some(json_number(series.thickness.unwrap_or(2.0) / image)),
        ),
        ("o", (opacity < 1.0).then(|| json_number(opacity))),
        ("da", dashing),
        ("f", filling_json(series, source, target_segment)),
        ("sc", series.is_scatter.then(|| "true".to_string())),
        ("m", shape.map(|(kind, _, _)| json_str(kind))),
        (
            "mo",
            shape
                .is_some_and(|(_, filled, _)| !filled)
                .then(|| "true".to_string()),
        ),
        ("mr", (radius > 0.0).then(|| json_number(radius))),
        ("p", Some(json_str(&encoded))),
    ])
}

fn mesh_radius(size: Option<f64>) -> f64 {
    match size {
        Some(value) if value.is_finite() && value > 0.0 => value / 2.0,
        Some(value) if value.is_finite() && value < 0.0 => (-value / 2.0) / MARKER_REFERENCE_WIDTH,
        // Woxi's `MeshMark` default is a 3 pt diameter on the 360-unit reference canvas.
        _ => 1.5 / MARKER_REFERENCE_WIDTH,
    }
}

/// The refusal for a plot whose samples the canvas cannot draw, with the axes this plot draws its
/// logarithms on. They travel even in a refusal: the gesture maths works in decades on those axes
/// whether or not a canvas is drawing, so the client has to know them from the picture.
fn refusal_flags(log_x: bool, log_y: bool) -> String {
    format!("{{\"ok\":false,\"lx\":{log_x},\"ly\":{log_y}}}")
}
/// The series of a rendered plot as the canvas needs them: base64 little-endian `f64` pairs
/// in drawing space, color, width, dashing, opacity, filling, and markers.
///
/// `{"ok":false,"lx":..,"ly":..}` when there is nothing to draw: no plot source at all, a
/// graphic with no series (`RegionPlot`, user `Graphics[...]`), or series the canvas cannot
/// reproduce. The client reads one payload shape either way.
///
/// Points are emitted in the renderer's drawing space - plain data coordinates, or their
/// logarithm on a log axis - so the frontend can draw them without knowing the axis type.
pub(crate) fn plot_layer(graphic: &Expr) -> String {
    let Some(source) = plot_source(graphic) else {
        return refusal_flags(false, false);
    };
    if source.series.is_empty() || !layer_drawable(source) {
        return refusal_flags(source.log_x, source.log_y);
    }
    let draw = DrawSpace::from_source(source);
    let image = f64::from(source.image_size.0.max(1));
    let pole = pole_range(source);
    let all_runs: Vec<Vec<Vec<(f64, f64)>>> = source
        .series
        .iter()
        .map(|entry| series_runs(entry, &draw, pole))
        .collect();
    // Map each original series index to its emitted segment index when it is a single run,
    // so `SeriesFilling::Series(j)` points at the exact entry in `s` even if earlier series split
    // across `NaN` or non-positive log gaps.
    let mut single_run_idx: Vec<Option<usize>> = Vec::with_capacity(all_runs.len());
    let mut cursor = 0usize;
    for runs in &all_runs {
        if runs.len() == 1 {
            single_run_idx.push(Some(cursor));
        } else {
            single_run_idx.push(None);
        }
        cursor += runs.len();
    }
    let mut series: Vec<String> = Vec::with_capacity(cursor);
    for (entry, runs) in source.series.iter().zip(&all_runs) {
        let target_segment = match entry.filling {
            SeriesFilling::Series(target) => single_run_idx.get(target).copied().flatten(),
            _ => None,
        };
        for run in runs {
            series.push(run_layer_json(entry, run, image, source, target_segment));
        }
    }
    if !source.mesh_marks.is_empty() {
        type MeshKey = ((u8, u8, u8), u64, u64);
        let mut groups: BTreeMap<MeshKey, Vec<(f64, f64)>> = BTreeMap::new();
        for mark in &source.mesh_marks {
            let Some(pt) = draw.point(mark.pos.0, mark.pos.1) else {
                continue;
            };
            let radius = mesh_radius(mark.size).to_bits();
            let opacity = mark.opacity.clamp(0.0, 1.0).to_bits();
            groups
                .entry((mark.color, radius, opacity))
                .or_default()
                .push(pt);
        }
        for ((color, radius_bits, opacity_bits), points) in groups {
            let radius = f64::from_bits(radius_bits);
            let opacity = f64::from_bits(opacity_bits);
            let encoded = encode_points(&points);
            series.push(json_object(&[
                ("c", Some(json_str(&format_hex(color)))),
                ("w", Some(json_number(0.0))),
                ("o", (opacity < 1.0).then(|| json_number(opacity))),
                ("sc", Some("true".to_string())),
                ("mr", Some(json_number(radius))),
                ("p", Some(json_str(&encoded))),
            ]));
        }
    }
    json_object(&[
        ("lx", Some(source.log_x.to_string())),
        ("ly", Some(source.log_y.to_string())),
        ("ok", Some("true".to_string())),
        ("s", Some(json_array(series))),
    ])
}

/// Where `view` sits in the picture's own user units, read directly from Woxi 0.5.0's root
/// `data-plot-frame="x0 x1 y0 y1 px0 py0 pw ph"` attribute. In the order of the range (`u[1]`
/// belongs to `y.min`), not sorted: SVG's y axis grows downward, so `y0` maps to `py0 + ph` and
/// `y1` maps to `py0`.
///
/// Using `data-plot-frame` instead of fitting polyline bounding boxes avoids per-frame jitter
/// from marching-squares quantization and works for degenerate contours like `x == 0` whose
/// polyline has zero width.
pub(super) fn picture_rect(
    source: &woxi::syntax::PlotSource,
    svg: &str,
    view: ((f64, f64), (f64, f64)),
) -> Option<[f64; 4]> {
    if source.log_x || source.log_y {
        return None;
    }
    let [x0, x1, y0, y1, px0, py0, pw, ph] = parse_data_plot_frame(svg)?;
    let ax = pw / (x1 - x0);
    let bx = px0 - ax * x0;
    let ay = -ph / (y1 - y0);
    let by = (py0 + ph) - ay * y0;
    if !ax.is_finite() || !ay.is_finite() || ax.abs() < f64::EPSILON {
        return None;
    }
    Some([
        ax * view.0 .0 + bx,
        ay * view.1 .0 + by,
        ax * view.0 .1 + bx,
        ay * view.1 .1 + by,
    ])
}

#[cfg(test)]
mod tests {
    /// The values the client mirrors. `tests/fixtures/protocol.json` is read here and by
    /// `tests/plot-props.test.js`, so the two languages cannot drift apart silently: a constant
    /// changed on one side fails a test on the other. The wire is the contract.
    #[test]
    fn the_protocol_constants_match_the_fixture_the_client_reads() {
        const FIXTURE: &str = include_str!("../../../tests/fixtures/protocol.json");
        let number = |key: &str| {
            crate::json::json_field_number(FIXTURE, key).expect("a number in the fixture")
        };
        assert_eq!(
            number("max_log_exponent"),
            crate::plot::frame::MAX_LOG_EXPONENT
        );
        assert_eq!(number("sample_pad"), crate::plot::sample::SAMPLE_PAD);
        assert_eq!(
            number("max_refine_pad"),
            crate::plot::handle::MAX_REFINE_PAD
        );
        assert_eq!(
            number("two_axis_max_refine_pad"),
            crate::plot::handle::TWO_AXIS_MAX_REFINE_PAD
        );
        assert_eq!(
            number("densify_max_level"),
            f64::from(crate::plot::sample::DENSIFY_MAX_LEVEL)
        );
    }

    #[test]
    fn an_automatic_marker_keeps_its_filled_and_outlined_shapes() {
        use super::{marker_radius, marker_shape};
        use woxi::syntax::PlotMarker;
        let marker = |glyph: &str, size: f64| PlotMarker {
            glyph: glyph.to_string(),
            size,
            color: None,
            open: false,
            automatic: true,
            graphics: None,
        };
        // `PlotMarkers -> Automatic` reports `open: false` for every glyph. The glyph itself says
        // whether the shape is filled (`plot.rs`, `automatic_marker_shape`).
        let (kind, filled, extent) = marker_shape(&marker("○", 0.0)).expect("outline circle");
        assert_eq!(kind, "circle");
        assert!(!filled);
        assert_eq!(extent, 3.41);
        assert!(marker_shape(&marker("●", 0.0)).expect("filled circle").1);
        assert!(!marker_shape(&marker("□", 0.0)).expect("outline square").1);
        // Woxi's explicit size: k = 0.35 * (size - 1) / 3.49, so a size-12 circle's radius is
        // 3.49 * k = 3.85 units on the 360-unit reference canvas.
        let at12 = marker_radius(Some(&marker("●", 12.0)), false);
        assert!((at12 - 3.85 / 360.0).abs() < 1e-12, "{at12}");
        let outline = marker_radius(Some(&marker("○", 0.0)), false);
        assert!((outline - 3.41 / 360.0).abs() < 1e-12, "{outline}");
        assert_eq!(marker_radius(None, false), 0.0);
        assert!((marker_radius(None, true) - 2.3 / 360.0).abs() < 1e-12);
    }

    #[test]
    fn picture_rect_reads_exact_data_plot_frame() {
        let svg =
            r#"<svg viewBox="0 0 3600 3600" data-plot-frame="-3 3 -3 3 200 100 3200 3000"></svg>"#;
        let frame = crate::svg::parse_data_plot_frame(svg).expect("frame");
        assert_eq!(frame, [-3.0, 3.0, -3.0, 3.0, 200.0, 100.0, 3200.0, 3000.0]);
        assert!(crate::svg::parse_data_plot_frame("<svg></svg>").is_none());
    }
}
