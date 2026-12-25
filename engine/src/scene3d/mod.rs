//! Compact interactive 3D scene extraction for WebGL2.
//!
//! Converts Woxi's symbolic `Graphics3D[...]` AST (either from `Expr::Graphics.structure`
//! or directly from a deferred symbolic `Graphics3D[...]` before Woxi builds a multi-MB SVG)
//! into center-relative `f32` indexed meshes (`snorm8` normals, `u16`/`u32` indices, uniform
//! color compression), deduplicated indexed lines, GPU-instanced analytic primitives
//! (`Sphere`, `Cylinder`, `Cone`, `Cuboid`, `Tube`, `Arrow`, `Point`), exact Woxi 0.5.0
//! camera/lighting/padding/label metadata, and optional resampling handles.

use woxi::syntax::Expr;

use crate::expr_opts::{collect_options, last_statement_expr};
use crate::json::{json_array, json_number, json_object, json_range};

mod color;
mod geometry;
mod handle;
mod options;

pub(crate) use handle::{clear_3d_views, handle_plot3d_request};

use color::{default_theme, theme_json, theme_with_background, SceneLighting, DEFAULT_LINE_COLOR};
use geometry::{pack_geometry, Extract, PackedGeometryJson};
use options::{
    call_of, call_options, card_json, default_box_ratios, head_caps, is_deferred_3d_call,
    is_scattered_list_plot3d, parse_options, source_view, HeadCaps, PaddingSpec, ResampleMode,
    ViewPointSpec,
};

/// Woxi's default `ViewPoint`: `{1.3, -2.4, 2.0}`.
const DEFAULT_VIEW_POINT: [f64; 3] = [1.3, -2.4, 2.0];
const DEFAULT_AZIMUTH: f64 = -1.07;
const DEFAULT_ELEVATION: f64 = 0.63;
/// Woxi's `Camera::for_box` normalizes the box to side 2 before scaling distance by longest ratio.
const BOX_SIDE: f64 = 2.0;
const MIN_RANGE_SPAN: f64 = 1e-12;
const DEGENERATE_RANGE_PAD: f64 = 0.5;

/// Whether `statement` calls a deferred symbolic 3D head (`MoleculePlot3D`, `Graphics3D`,
/// `ListSurfacePlot3D`, `DiscretePlot3D`, `Slice*Plot3D`, `GraphPlot3D`, 1-iter
/// `ParametricPlot3D`, `PolyhedronData[...,"Graphics3D"]`) that stays symbolic when run
/// with a trailing semicolon, letting us skip Woxi's multi-MB CPU SVG renderer completely.
pub(crate) fn is_deferred_3d_statement(statement: &str) -> bool {
    let trimmed = statement.trim();
    if trimmed.is_empty() || trimmed.ends_with(';') {
        return false;
    }
    last_statement_expr(trimmed).is_some_and(|expr| is_deferred_3d_call(&expr))
}

enum Scene3dBuilt {
    Json(String),
    Handle(Option<u64>),
}

/// Extracts an interactive `plot3d` JSON payload from an evaluated expression (`Expr::Graphics`
/// with `is_3d: true` OR a raw symbolic `Graphics3D[...]` from the deferred fast path).
pub(crate) fn scene3d(expr: &Expr, statement: &str) -> Option<String> {
    match scene3d_inner(expr, statement, true, false)? {
        Scene3dBuilt::Json(json) => Some(json),
        Scene3dBuilt::Handle(_) => None,
    }
}

/// Same as [`scene3d`], without registering a resampling handle (used by `Manipulate`, where
/// sliders drive regeneration and handles would leak).
pub(crate) fn scene3d_stateless(expr: &Expr, statement: &str) -> Option<String> {
    match scene3d_inner(expr, statement, false, false)? {
        Scene3dBuilt::Json(json) => Some(json),
        Scene3dBuilt::Handle(_) => None,
    }
}

/// Validates a 3D statement for session replay and registers its resampling handle (if any),
/// skipping geometry packing and scene serialization. Returns `None` when the statement would
/// not produce a 3D scene. `Some(None)` for a non-resamplable 3D scene. `Some(Some(id))` for a
/// resamplable one.
pub(crate) fn scene3d_replay_handle(expr: &Expr, statement: &str) -> Option<Option<u64>> {
    match scene3d_inner(expr, statement, true, true)? {
        Scene3dBuilt::Handle(id) => Some(id),
        Scene3dBuilt::Json(_) => None,
    }
}

fn unwrap_graphics3d(expr: &Expr) -> Option<&[Expr]> {
    match expr {
        Expr::Graphics {
            is_3d: true,
            structure: Some(structure),
            ..
        } => {
            if let Expr::FunctionCall { name, args } = structure.as_ref() {
                if name == "Graphics3D" && !args.is_empty() {
                    return Some(args.as_slice());
                }
            }
            None
        }
        Expr::FunctionCall { name, args } if name == "Graphics3D" && !args.is_empty() => {
            Some(args.as_slice())
        }
        _ => None,
    }
}

fn apply_padding(
    ranges: &mut [(f64, f64); 3],
    explicit_range: Option<[Option<(f64, f64)>; 3]>,
    explicit_pad: Option<[PaddingSpec; 3]>,
    default_pad: f64,
) {
    for axis in 0..3 {
        let axis_explicit = explicit_range.is_some_and(|r| r[axis].is_some());
        let spec = match explicit_pad {
            Some(pads) => pads[axis],
            None if axis_explicit || default_pad <= 0.0 => PaddingSpec::None,
            None => PaddingSpec::Scaled(default_pad),
        };
        let (lo, hi) = ranges[axis];
        let span = hi - lo;
        if !span.is_finite() || span <= 0.0 {
            continue;
        }
        match spec {
            PaddingSpec::None => {}
            PaddingSpec::Scaled(f) => {
                // Woxi's `Scaled[f]` padding leaves `1 - 2f` for the data: `pad = span * f / (1 - 2f)`.
                let denom = (1.0 - 2.0 * f).max(0.02);
                let pad = span * f / denom;
                ranges[axis] = (lo - pad, hi + pad);
            }
            PaddingSpec::Data(d) => {
                ranges[axis] = (lo - d, hi + d);
            }
        }
    }
}

fn default_boundary_color(explicit: Option<[u8; 4]>) -> [u8; 4] {
    explicit.unwrap_or_else(|| {
        if woxi::is_dark_mode() {
            [85, 85, 85, 255]
        } else {
            [
                DEFAULT_LINE_COLOR[0],
                DEFAULT_LINE_COLOR[1],
                DEFAULT_LINE_COLOR[2],
                255,
            ]
        }
    })
}

fn expand_resampled_coverage(
    mode: ResampleMode,
    coverage: &mut [(f64, f64); 3],
    ranges: [(f64, f64); 3],
) {
    let axes = match mode {
        ResampleMode::Domain2D => 2,
        ResampleMode::Domain3D => 3,
        _ => return,
    };
    for k in 0..axes {
        coverage[k] = (
            coverage[k].0.min(ranges[k].0),
            coverage[k].1.max(ranges[k].1),
        );
    }
}

fn repair_degenerate_ranges(head: &str, ranges: &mut [(f64, f64); 3]) {
    for (axis, range) in ranges.iter_mut().enumerate() {
        if range.1 - range.0 < MIN_RANGE_SPAN {
            let c = 0.5 * (range.0 + range.1);
            if matches!(head, "Plot3D" | "ComplexPlot3D") && axis == 2 {
                // Woxi 0.5.0 `plot3d.rs:4072`: flat `Plot3D[c, ...]` pads to `[c - |c|, c + |c|]` (or `[-1, 1]`).
                let half = if c.abs() > MIN_RANGE_SPAN {
                    c.abs()
                } else {
                    1.0
                };
                *range = (c - half, c + half);
            } else {
                *range = (c - DEGENERATE_RANGE_PAD, c + DEGENERATE_RANGE_PAD);
            }
        }
    }
}

fn scene3d_inner(
    expr: &Expr,
    statement: &str,
    allow_handle: bool,
    handle_only: bool,
) -> Option<Scene3dBuilt> {
    let call = call_of(statement)?;
    let (head, source_options) = call_options(&call)?;
    if is_scattered_list_plot3d(&call) {
        return None;
    }
    let g3d_args = unwrap_graphics3d(expr)?;

    let mut scene_options = Vec::new();
    for option in &g3d_args[1..] {
        collect_options(option, &mut scene_options);
    }

    let caps = head_caps(head, Some(&call));
    let parsed = parse_options(head, caps, &source_options, &scene_options)?;

    let collect_boundary = matches!(head, "Plot3D" | "ComplexPlot3D") && !parsed.boundary_off;
    let mut extract = Extract::new(collect_boundary, caps.quad_diagonal_ac);
    if !extract.walk(&g3d_args[0]) || extract.is_empty() {
        return None;
    }

    if collect_boundary {
        extract.add_boundary_lines(default_boundary_color(parsed.boundary_color));
    }

    let mut coverage = extract.bounds()?;
    repair_degenerate_ranges(head, &mut coverage);

    let mut ranges = source_view(head, &call, coverage);
    // Keep domain coverage aligned with the sampled iterator domain so initial views
    // inside the sampled domain (e.g. a sphere of radius 1 inside [-1.5, 1.5]^3) do not
    // look uncovered to the client.
    expand_resampled_coverage(caps.resample_mode, &mut coverage, ranges);
    let parsed_range = parsed.plot_range;
    if let Some(pr) = parsed_range {
        if matches!(head, "Plot3D" | "ComplexPlot3D") {
            // Woxi narrows x/y only when both intersections are non-empty.
            if let (Some((px0, px1)), Some((py0, py1))) = (pr[0], pr[1]) {
                let x = (ranges[0].0.max(px0), ranges[0].1.min(px1));
                let y = (ranges[1].0.max(py0), ranges[1].1.min(py1));
                if x.1 > x.0 && y.1 > y.0 {
                    ranges[0] = x;
                    ranges[1] = y;
                }
            }
            if let Some(z) = pr[2] {
                ranges[2] = z;
            }
        } else {
            for (axis, r) in pr.iter().enumerate() {
                if let Some(r) = r {
                    ranges[axis] = *r;
                }
            }
        }
    }
    repair_degenerate_ranges(head, &mut ranges);
    apply_padding(
        &mut ranges,
        parsed_range,
        parsed.padding,
        caps.default_padding,
    );
    // Include the initial padded view in resampled-axis coverage so the initial view is
    // already considered covered (prevents an unnecessary resample after small gestures).
    expand_resampled_coverage(caps.resample_mode, &mut coverage, ranges);

    let scene_ratios = parsed.box_ratios_scene;
    let explicit_ratios = if caps.honors_box_ratios {
        parsed.box_ratios_source.or(scene_ratios)
    } else {
        None
    };
    let box_ratios = default_box_ratios(
        caps,
        scene_ratios,
        explicit_ratios,
        parsed.box_ratios_automatic,
        ranges,
    );
    if box_ratios.iter().any(|v| !v.is_finite() || *v <= 0.0) {
        return None;
    }

    // Register resampling handle for supported heads (only when not inside Manipulate).
    // Done before geometry packing so session replay can register handles without packing.
    let reg = if allow_handle {
        handle::register_3d(
            head,
            &call,
            caps,
            box_ratios,
            parsed.boundary_off,
            parsed.boundary_color,
        )
    } else {
        None
    };
    if handle_only {
        return Some(Scene3dBuilt::Handle(reg.map(|(id, _)| id)));
    }

    let boxed = parsed.boxed.unwrap_or(caps.default_boxed);
    // Woxi 0.5.0: `Boxed -> False` hides only box edges. Axes stay visible unless explicitly disabled.
    let axes = parsed.axes.unwrap_or([caps.default_axes; 3]);
    let scene_theme = theme_with_background(default_theme(), parsed.background);

    // Camera distance & direction (supports finite perspective ViewPoint, infinite, symbolic, ViewVertical).
    let longest = box_ratios.iter().copied().fold(0.0_f64, f64::max);
    let default_norm = (DEFAULT_VIEW_POINT[0].powi(2)
        + DEFAULT_VIEW_POINT[1].powi(2)
        + DEFAULT_VIEW_POINT[2].powi(2))
    .sqrt();
    let (az, el, vp_norm) = match parsed.view_point {
        Some(ViewPointSpec::Finite(v)) => {
            let norm = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            let az = v[1].atan2(v[0]);
            let el = v[2].atan2(v[0].hypot(v[1]));
            (az, el, norm.max(0.5))
        }
        Some(ViewPointSpec::Infinite { az, el }) => (az, el, default_norm),
        None => (DEFAULT_AZIMUTH, DEFAULT_ELEVATION, default_norm),
    };
    let distance = BOX_SIDE * longest * vp_norm;
    let up_vec = parsed.view_vertical.unwrap_or([0.0, 0.0, 1.0]);
    let center_vec = parsed.view_center.unwrap_or([0.5, 0.5, 0.5]);

    let camera = json_object(&[
        ("az", Some(json_number(az))),
        ("el", Some(json_number(el))),
        ("dist", Some(json_number(distance))),
        ("perspective", Some((!parsed.orthographic).to_string())),
        ("up", Some(json_array(up_vec.into_iter().map(json_number)))),
        ("angle", parsed.view_angle.map(json_number)),
        (
            "center",
            Some(json_array(center_vec.into_iter().map(json_number))),
        ),
        ("spherical", Some(parsed.spherical_region.to_string())),
    ]);

    // Lighting rig: explicit Lighting option > default head rig, plus material Specularity/Glow.
    let mut lighting = parsed.lighting.unwrap_or_else(|| {
        if head == "MoleculePlot3D" || extract.has_only_lines_or_points() {
            SceneLighting::neutral()
        } else if caps.default_lighting_standard {
            SceneLighting::standard()
        } else {
            SceneLighting::plot_surface()
        }
    });
    if let Some((spec_col, spec_exp)) = extract.material_spec {
        if !matches!(
            head,
            "Plot3D"
                | "ComplexPlot3D"
                | "ParametricPlot3D"
                | "SphericalPlot3D"
                | "ContourPlot3D"
                | "RegionPlot3D"
                | "ListPlot3D"
                | "RevolutionPlot3D"
        ) {
            lighting.spec_color = spec_col;
            lighting.spec_exp = spec_exp;
        }
    }
    if let Some(glow) = extract.material_glow {
        lighting.glow = glow;
    }

    let packed = pack_geometry(&extract, ranges, box_ratios);

    // Optional labels (PlotLabel + AxesLabel with MathML support).
    let has_labels = parsed.plot_label.is_some() || parsed.axes_label.iter().any(Option::is_some);
    let labels_json = has_labels.then(|| {
        let axes_arr = json_array(parsed.axes_label.iter().map(|lbl| {
            lbl.as_ref()
                .map_or_else(|| "null".to_string(), |l| l.to_json())
        }));
        json_object(&[
            ("plot", parsed.plot_label.as_ref().map(|l| l.to_json())),
            ("axes", Some(axes_arr)),
        ])
    });

    let handle_id = reg.map(|(id, _)| id.to_string());
    let resample_str = reg.map(|(_, mode)| {
        match mode {
            ResampleMode::Domain2D => "\"domain2d\"",
            ResampleMode::Domain3D => "\"domain3d\"",
            ResampleMode::Densify => "\"densify\"",
            ResampleMode::None => "null",
        }
        .to_string()
    });

    let ranges_json = json_array(ranges.iter().map(|r| json_range(*r)));
    let coverage_json = json_array(coverage.iter().map(|r| json_range(*r)));
    let box_json = json_array(box_ratios.into_iter().map(json_number));
    let axes_json = json_array(axes.into_iter().map(|b| b.to_string()));
    let card_payload = card_json(parsed.card.unwrap_or_default());

    Some(Scene3dBuilt::Json(json_object(&[
        ("camera", Some(camera)),
        ("origin", Some(packed.origin)),
        ("scale", Some(packed.scale)),
        ("ranges", Some(ranges_json)),
        ("coverage", Some(coverage_json)),
        ("box", Some(box_json)),
        ("theme", Some(theme_json(&scene_theme))),
        ("lighting", Some(lighting.to_json())),
        ("axes", Some(axes_json)),
        ("boxed", Some(boxed.to_string())),
        ("faceGrids", parsed.face_grids.then(|| "true".to_string())),
        ("card", Some(card_payload)),
        ("labels", labels_json),
        ("mesh", Some(packed.mesh)),
        ("lines", Some(packed.lines)),
        ("inst", packed.inst),
        ("id", handle_id),
        ("resample", resample_str),
    ])))
}

struct ResampleParams<'a> {
    head: &'a str,
    caps: HeadCaps,
    target_ranges: [(f64, f64); 3],
    box_ratios: [f64; 3],
    boundary_off: bool,
    boundary_color: Option<[u8; 4]>,
}

/// Geometry-only extraction for `plot3d_resample` replies (preserves live camera/box/labels).
fn extract_geometry_for_resample(
    expr: &Expr,
    params: ResampleParams<'_>,
) -> Option<(PackedGeometryJson, [(f64, f64); 3])> {
    let g3d_args = unwrap_graphics3d(expr)?;
    let collect_boundary =
        matches!(params.head, "Plot3D" | "ComplexPlot3D") && !params.boundary_off;
    let mut extract = Extract::new(collect_boundary, params.caps.quad_diagonal_ac);
    if !extract.walk(&g3d_args[0]) {
        return None;
    }
    if extract.is_empty() {
        // Panning ContourPlot3D / RegionPlot3D / domain-limited Plot3D into empty space is valid:
        // return an empty packed scene covering the requested domain so the client updates coverage.
        if matches!(
            params.caps.resample_mode,
            ResampleMode::Domain2D | ResampleMode::Domain3D
        ) {
            let packed = pack_geometry(&extract, params.target_ranges, params.box_ratios);
            return Some((packed, params.target_ranges));
        }
        return None;
    }
    if collect_boundary {
        extract.add_boundary_lines(default_boundary_color(params.boundary_color));
    }
    let mut coverage = extract.bounds()?;
    repair_degenerate_ranges(params.head, &mut coverage);
    // For Plot3D, x/y coverage comes from the sampled iterator bounds. For Contour/Region, all 3.
    match params.caps.resample_mode {
        ResampleMode::Domain2D => {
            coverage[0] = params.target_ranges[0];
            coverage[1] = params.target_ranges[1];
        }
        ResampleMode::Domain3D => {
            coverage = params.target_ranges;
        }
        _ => {}
    }
    let packed = pack_geometry(&extract, params.target_ranges, params.box_ratios);
    Some((packed, coverage))
}

#[cfg(test)]
mod tests;
