//! Woxi 0.5.0 aligned option parsing, head capabilities, and camera/card/label specs for 3D scenes.
//!
//! Uses only pure side-effect-free evaluation (`crate::expr_opts::eval_real`), never invoking
//! Woxi's live evaluator after the user's statement has already run.

use woxi::syntax::{BinaryOperator, Expr};

use super::color::{parse_color_rgba, vec3_const, SceneLighting};
use crate::expr_opts::{
    collect_options, eval_real, is_automatic, is_empty_opt, last_statement_expr, option_pair,
    unwrap_assignment,
};
use crate::json::{json_number, json_object, json_str};

pub(super) type AxisRange = Option<(f64, f64)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ResampleMode {
    None,
    Domain2D,
    Domain3D,
    Densify,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct HeadCaps {
    pub default_padding: f64,
    pub default_axes: bool,
    pub default_boxed: bool,
    pub default_box: DefaultBox,
    pub honors_box_ratios: bool,
    pub honors_view_point: bool,
    pub honors_view_projection: bool,
    pub honors_background: bool,
    pub quad_diagonal_ac: bool,
    pub plot_range_kind: PlotRangeKind,
    pub first_option_wins: bool,
    pub resample_mode: ResampleMode,
    pub default_lighting_standard: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DefaultBox {
    Flat,       // [1, 1, 0.4]
    Cube,       // [1, 1, 1]
    Automatic,  // data proportions
    Revolution, // [1, 1, 1 / (2 GoldenRatio)]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PlotRangeKind {
    None,           // ContourPlot3D, RegionPlot3D (standalone renderers ignore PlotRange)
    Plot3D,         // x/y intersected with iterators + z
    ZOnly,          // ListPlot3D / SmoothHistogram3D
    FullAndScalar,  // ParametricPlot3D
    Graphics3DFull, // SphericalPlot3D, Graphics3D, Show, etc. (full, z-only, scalar, partial All)
}

pub(super) const SCENE_HEADS: &[&str] = &[
    "Plot3D",
    "ComplexPlot3D",
    "ListPlot3D",
    "SmoothHistogram3D",
    "ParametricPlot3D",
    "ContourPlot3D",
    "ListContourPlot3D",
    "RegionPlot3D",
    "SphericalPlot3D",
    "RevolutionPlot3D",
    "ListPointPlot3D",
    "VectorPlot3D",
    "StreamPlot3D",
    "ListSurfacePlot3D",
    "SliceContourPlot3D",
    "SliceDensityPlot3D",
    "DiscretePlot3D",
    "BubbleChart3D",
    "Histogram3D",
    "GraphPlot3D",
    "Graph3D",
    "MoleculePlot3D",
    "Graphics3D",
    "Show",
    "MeshRegion",
    "BoundaryMeshRegion",
    "PolyhedronData",
    "ExampleData",
];

fn is_scene_head(name: &str) -> bool {
    SCENE_HEADS.contains(&name)
}

/// Heads whose evaluation in Woxi 0.5.0 stays symbolic `Graphics3D[...]` until top-level display.
/// Running them with a trailing `;` skips Woxi's 5 MB CPU painter's algorithm SVG pass completely.
pub(super) fn is_deferred_3d_call(expr: &Expr) -> bool {
    let Expr::FunctionCall { name, args } = unwrap_assignment(expr) else {
        return false;
    };
    match name.as_str() {
        "MoleculePlot3D" | "Graphics3D" | "ListSurfacePlot3D" | "DiscretePlot3D"
        | "SliceDensityPlot3D" | "SliceContourPlot3D" | "GraphPlot3D" => true,
        "ParametricPlot3D" => is_parametric_curve_args(args),
        "PolyhedronData" | "ExampleData" => {
            matches!(args.last(), Some(Expr::String(s)) if s == "Graphics3D")
        }
        _ => false,
    }
}

pub(super) fn is_parametric_curve_args(args: &[Expr]) -> bool {
    // ParametricPlot3D[expr, {u, u0, u1}, opts...] has 1 iterator (args[1] is list, args[2] not iterator list)
    let has_first = matches!(args.get(1), Some(Expr::List(l)) if l.len() == 3);
    let has_second = matches!(args.get(2), Some(Expr::List(l)) if l.len() == 3);
    has_first && !has_second
}

pub(super) fn head_caps(head: &str, call: Option<&Expr>) -> HeadCaps {
    let is_param_curve = head == "ParametricPlot3D"
        && call.is_some_and(|c| {
            matches!(unwrap_assignment(c), Expr::FunctionCall { args, .. } if is_parametric_curve_args(args))
        });

    match head {
        "Plot3D" | "ComplexPlot3D" => HeadCaps {
            default_padding: 0.02,
            default_axes: true,
            default_boxed: true,
            default_box: DefaultBox::Flat,
            honors_box_ratios: true,
            honors_view_point: true,
            honors_view_projection: true,
            honors_background: true,
            quad_diagonal_ac: false,
            plot_range_kind: PlotRangeKind::Plot3D,
            first_option_wins: false,
            resample_mode: ResampleMode::Domain2D,
            default_lighting_standard: false,
        },
        "ListPlot3D" | "SmoothHistogram3D" => HeadCaps {
            default_padding: 0.02,
            default_axes: true,
            default_boxed: true,
            default_box: DefaultBox::Flat,
            honors_box_ratios: false,
            honors_view_point: false,
            honors_view_projection: false,
            honors_background: false,
            quad_diagonal_ac: true,
            plot_range_kind: PlotRangeKind::ZOnly,
            first_option_wins: false,
            resample_mode: ResampleMode::None,
            default_lighting_standard: false,
        },
        "ParametricPlot3D" if is_param_curve => HeadCaps {
            default_padding: 0.02,
            default_axes: true,
            default_boxed: true,
            default_box: DefaultBox::Automatic,
            honors_box_ratios: true,
            honors_view_point: true,
            honors_view_projection: true,
            honors_background: true,
            quad_diagonal_ac: false,
            plot_range_kind: PlotRangeKind::Graphics3DFull,
            first_option_wins: true,
            resample_mode: ResampleMode::None,
            default_lighting_standard: true,
        },
        "ParametricPlot3D" => HeadCaps {
            default_padding: 0.05,
            default_axes: true,
            default_boxed: true,
            default_box: DefaultBox::Automatic,
            honors_box_ratios: true,
            honors_view_point: true,
            honors_view_projection: false,
            honors_background: false,
            quad_diagonal_ac: false,
            plot_range_kind: PlotRangeKind::FullAndScalar,
            first_option_wins: true,
            resample_mode: ResampleMode::Densify,
            default_lighting_standard: false,
        },
        "ContourPlot3D" | "ListContourPlot3D" => HeadCaps {
            default_padding: 0.02,
            default_axes: true,
            default_boxed: true,
            default_box: DefaultBox::Cube,
            honors_box_ratios: false,
            honors_view_point: false,
            honors_view_projection: false,
            honors_background: true,
            quad_diagonal_ac: false,
            plot_range_kind: PlotRangeKind::None,
            first_option_wins: false,
            resample_mode: if head == "ContourPlot3D" {
                ResampleMode::Domain3D
            } else {
                ResampleMode::None
            },
            default_lighting_standard: false,
        },
        "RegionPlot3D" => HeadCaps {
            default_padding: 0.02,
            default_axes: true,
            default_boxed: true,
            default_box: DefaultBox::Flat, // signed-field path carries BoxRatios -> {1,1,1} in structure!
            honors_box_ratios: false,
            honors_view_point: false,
            honors_view_projection: false,
            honors_background: false,
            quad_diagonal_ac: false,
            plot_range_kind: PlotRangeKind::None,
            first_option_wins: false,
            resample_mode: ResampleMode::Domain3D,
            default_lighting_standard: false,
        },
        "SphericalPlot3D" => HeadCaps {
            default_padding: 0.0, // Woxi 0.5.0 emits PlotRangePadding -> Scaled[0.0]
            default_axes: true,
            default_boxed: true,
            default_box: DefaultBox::Automatic,
            honors_box_ratios: true,
            honors_view_point: true,
            honors_view_projection: true,
            honors_background: true,
            quad_diagonal_ac: false,
            plot_range_kind: PlotRangeKind::Graphics3DFull,
            first_option_wins: true,
            resample_mode: ResampleMode::Densify,
            default_lighting_standard: false,
        },
        "RevolutionPlot3D" => HeadCaps {
            default_padding: 0.05,
            default_axes: true,
            default_boxed: true,
            default_box: DefaultBox::Revolution,
            honors_box_ratios: true,
            honors_view_point: true,
            honors_view_projection: false,
            honors_background: false,
            quad_diagonal_ac: false,
            plot_range_kind: PlotRangeKind::Graphics3DFull,
            first_option_wins: false,
            resample_mode: ResampleMode::None,
            default_lighting_standard: false,
        },
        "ListPointPlot3D" => HeadCaps {
            default_padding: 0.02,
            default_axes: true,
            default_boxed: true,
            default_box: DefaultBox::Flat,
            honors_box_ratios: false,
            honors_view_point: false,
            honors_view_projection: false,
            honors_background: false,
            quad_diagonal_ac: false,
            plot_range_kind: PlotRangeKind::None,
            first_option_wins: false,
            resample_mode: ResampleMode::None,
            default_lighting_standard: true,
        },
        "MoleculePlot3D" => HeadCaps {
            default_padding: 0.02,
            default_axes: false,
            default_boxed: false,
            default_box: DefaultBox::Automatic,
            honors_box_ratios: false,
            honors_view_point: false,
            honors_view_projection: false,
            honors_background: false,
            quad_diagonal_ac: false,
            plot_range_kind: PlotRangeKind::None,
            first_option_wins: true,
            resample_mode: ResampleMode::None,
            default_lighting_standard: false, // MoleculePlot3D sets Lighting -> "Neutral"
        },
        "VectorPlot3D" | "StreamPlot3D" | "SliceContourPlot3D" | "SliceDensityPlot3D"
        | "BubbleChart3D" | "Histogram3D" => HeadCaps {
            default_padding: 0.02,
            default_axes: true,
            default_boxed: true,
            default_box: DefaultBox::Cube,
            honors_box_ratios: true,
            honors_view_point: true,
            honors_view_projection: true,
            honors_background: true,
            quad_diagonal_ac: false,
            plot_range_kind: PlotRangeKind::Graphics3DFull,
            first_option_wins: true,
            resample_mode: ResampleMode::None,
            default_lighting_standard: true,
        },
        "DiscretePlot3D" => HeadCaps {
            default_padding: 0.02,
            default_axes: true,
            default_boxed: true,
            default_box: DefaultBox::Flat,
            honors_box_ratios: true,
            honors_view_point: true,
            honors_view_projection: true,
            honors_background: true,
            quad_diagonal_ac: false,
            plot_range_kind: PlotRangeKind::Graphics3DFull,
            first_option_wins: true,
            resample_mode: ResampleMode::None,
            default_lighting_standard: true,
        },
        // Graphics3D, Show, ListSurfacePlot3D, GraphPlot3D, Graph3D, MeshRegion, PolyhedronData, ExampleData
        _ => HeadCaps {
            default_padding: 0.02,
            default_axes: matches!(head, "ListSurfacePlot3D"),
            default_boxed: !matches!(
                head,
                "GraphPlot3D" | "Graph3D" | "PolyhedronData" | "ExampleData"
            ),
            default_box: DefaultBox::Automatic,
            honors_box_ratios: true,
            honors_view_point: true,
            honors_view_projection: true,
            honors_background: true,
            quad_diagonal_ac: false,
            plot_range_kind: PlotRangeKind::Graphics3DFull,
            first_option_wins: true,
            resample_mode: ResampleMode::None,
            default_lighting_standard: true,
        },
    }
}

#[derive(Clone, Debug)]
pub(super) struct LabelText {
    pub text: String,
    pub mathml: Option<String>,
}

impl LabelText {
    pub(super) fn from_expr(expr: &Expr) -> Option<Self> {
        if is_empty_opt(expr) || is_automatic(expr) {
            return None;
        }
        match expr {
            Expr::String(s) if !s.trim().is_empty() => Some(Self {
                text: s.clone(),
                mathml: None,
            }),
            Expr::String(_) => None,
            other => {
                let text = woxi::syntax::expr_to_string(other);
                let mathml = crate::mathml::expr_to_mathml(other);
                Some(Self { text, mathml })
            }
        }
    }

    pub(super) fn to_json(&self) -> String {
        json_object(&[
            ("t", Some(json_str(&self.text))),
            ("ml", self.mathml.as_deref().map(json_str)),
        ])
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum ViewPointSpec {
    Finite([f64; 3]),
    Infinite { az: f64, el: f64 },
}

#[derive(Clone, Copy, Debug)]
pub(super) enum PaddingSpec {
    None,
    Scaled(f64),
    Data(f64),
}

pub(super) struct ParsedOptions {
    pub plot_range: Option<[AxisRange; 3]>,
    pub padding: Option<[PaddingSpec; 3]>,
    pub card: Option<Card>,
    pub box_ratios_scene: Option<[f64; 3]>,
    pub box_ratios_source: Option<[f64; 3]>,
    pub box_ratios_automatic: bool,
    pub boxed: Option<bool>,
    pub axes: Option<[bool; 3]>,
    pub view_point: Option<ViewPointSpec>,
    pub view_vertical: Option<[f64; 3]>,
    pub orthographic: bool,
    pub view_angle: Option<f64>,
    pub view_center: Option<[f64; 3]>,
    pub spherical_region: bool,
    pub background: Option<[u8; 3]>,
    pub lighting: Option<SceneLighting>,
    pub plot_label: Option<LabelText>,
    pub axes_label: [Option<LabelText>; 3],
    pub boundary_off: bool,
    pub boundary_color: Option<[u8; 4]>,
    pub face_grids: bool,
}

#[derive(Default)]
struct OptAccum {
    plot_range_seen: bool,
    plot_range: Option<[AxisRange; 3]>,
    padding_seen: bool,
    padding: Option<[PaddingSpec; 3]>,
    card_seen: bool,
    card: Option<Card>,
    box_ratios_seen: bool,
    box_ratios: Option<[f64; 3]>,
    box_ratios_automatic: bool,
    boxed_seen: bool,
    boxed: Option<bool>,
    axes_seen: bool,
    axes: Option<[bool; 3]>,
    view_point_seen: bool,
    view_point: Option<ViewPointSpec>,
    view_vertical_seen: bool,
    view_vertical: Option<[f64; 3]>,
    view_projection_seen: bool,
    orthographic: bool,
    view_angle_seen: bool,
    view_angle: Option<f64>,
    view_center_seen: bool,
    view_center: Option<[f64; 3]>,
    spherical_seen: bool,
    spherical_region: bool,
    bg_seen: bool,
    background: Option<[u8; 3]>,
    lighting_seen: bool,
    lighting: Option<SceneLighting>,
    plot_label_seen: bool,
    plot_label: Option<LabelText>,
    axes_label_seen: bool,
    axes_label: [Option<LabelText>; 3],
    boundary_seen: bool,
    boundary_off: bool,
    boundary_color: Option<[u8; 4]>,
    face_grids_seen: bool,
    face_grids: bool,
}

fn should_write(seen: bool, first_wins: bool) -> bool {
    !(first_wins && seen)
}

pub(super) fn parse_options(
    head: &str,
    caps: HeadCaps,
    source: &[&Expr],
    scene: &[&Expr],
) -> Option<ParsedOptions> {
    let mut src = OptAccum::default();
    for option in source {
        parse_source_option(head, caps, option, &mut src)?;
    }
    let mut scn = OptAccum::default();
    for option in scene {
        parse_scene_option(head, caps, option, &mut scn)?;
    }

    let plot_range = if scn.plot_range_seen {
        scn.plot_range
    } else {
        src.plot_range
    };
    let padding = if scn.padding_seen {
        scn.padding
    } else {
        src.padding
    };
    let card = if src.card_seen { src.card } else { scn.card };
    let box_ratios_automatic = if scn.box_ratios_seen {
        scn.box_ratios_automatic
    } else {
        src.box_ratios_automatic
    };
    let boxed = if scn.boxed_seen { scn.boxed } else { src.boxed };
    let axes = if scn.axes_seen { scn.axes } else { src.axes };
    let view_point = if src.view_point_seen {
        src.view_point
    } else {
        scn.view_point
    };
    let view_vertical = if src.view_vertical_seen {
        src.view_vertical
    } else {
        scn.view_vertical
    };
    let ortho_flag = if src.view_projection_seen {
        src.orthographic
    } else {
        scn.orthographic
    };
    let orthographic = ortho_flag || matches!(view_point, Some(ViewPointSpec::Infinite { .. }));
    let view_angle = if src.view_angle_seen {
        src.view_angle
    } else {
        scn.view_angle
    };
    let view_center = if src.view_center_seen {
        src.view_center
    } else {
        scn.view_center
    };
    let spherical_region = if src.spherical_seen {
        src.spherical_region
    } else {
        scn.spherical_region
    };
    let background = if src.bg_seen {
        src.background
    } else {
        scn.background
    };
    let lighting = if src.lighting_seen {
        src.lighting
    } else {
        scn.lighting
    };
    let plot_label = if src.plot_label_seen {
        src.plot_label
    } else {
        scn.plot_label
    };
    let axes_label = if src.axes_label_seen {
        src.axes_label
    } else {
        scn.axes_label
    };
    let boundary_off = if src.boundary_seen {
        src.boundary_off
    } else {
        scn.boundary_off
    };
    let boundary_color = if src.boundary_seen {
        src.boundary_color
    } else {
        scn.boundary_color
    };
    let face_grids = if src.face_grids_seen {
        src.face_grids
    } else {
        scn.face_grids
    };

    Some(ParsedOptions {
        plot_range,
        padding,
        card,
        box_ratios_scene: scn.box_ratios,
        box_ratios_source: src.box_ratios,
        box_ratios_automatic,
        boxed,
        axes,
        view_point,
        view_vertical,
        orthographic,
        view_angle,
        view_center,
        spherical_region,
        background,
        lighting,
        plot_label,
        axes_label,
        boundary_off,
        boundary_color,
        face_grids,
    })
}

fn range_noop(value: &Expr) -> bool {
    matches!(value, Expr::Identifier(name) if matches!(name.as_str(), "All" | "Automatic" | "Full"))
}

fn parse_box_ratios_value(value: &Expr) -> Option<[f64; 3]> {
    if let Some(s) = eval_real(value) {
        return (s > 0.0).then_some([s, s, s]);
    }
    let v = vec3_const(value)?;
    (v[0] > 0.0 && v[1] > 0.0 && v[2] > 0.0).then_some(v)
}

fn parse_axes_value(value: &Expr) -> Option<[bool; 3]> {
    match value {
        Expr::Identifier(s) if s == "True" => Some([true, true, true]),
        Expr::Identifier(s) if s == "False" || s == "None" => Some([false, false, false]),
        Expr::List(items) if items.len() == 3 => {
            let mut out = [false; 3];
            for (slot, item) in out.iter_mut().zip(items.iter()) {
                *slot = match item {
                    Expr::Identifier(s) if s == "True" => true,
                    Expr::Identifier(s) if s == "False" || s == "None" => false,
                    _ => return None,
                };
            }
            Some(out)
        }
        _ => None,
    }
}

fn parse_axes_label_value(value: &Expr) -> Option<[Option<LabelText>; 3]> {
    if is_empty_opt(value) {
        return Some([None, None, None]);
    }
    if is_automatic(value) {
        // Automatic on Plot3D labels with iterator names. Allow structure to carry them or fall back.
        return None;
    }
    match value {
        Expr::List(items) if items.len() == 3 => Some([
            LabelText::from_expr(&items[0]),
            LabelText::from_expr(&items[1]),
            LabelText::from_expr(&items[2]),
        ]),
        // Single label goes on z-axis in WL 3D plots.
        other => Some([None, None, LabelText::from_expr(other)]),
    }
}

fn parse_padding_one(value: &Expr) -> Option<PaddingSpec> {
    match value {
        Expr::Identifier(s) if s == "None" => Some(PaddingSpec::None),
        Expr::Identifier(s) if s == "Automatic" => None,
        Expr::FunctionCall { name, args } if name == "Scaled" && args.len() == 1 => {
            let f = eval_real(&args[0])?;
            (0.0..0.49).contains(&f).then_some(PaddingSpec::Scaled(f))
        }
        other => {
            let v = eval_real(other)?;
            (v >= 0.0).then_some(if v == 0.0 {
                PaddingSpec::None
            } else {
                PaddingSpec::Data(v)
            })
        }
    }
}

fn parse_padding(value: &Expr) -> Option<[PaddingSpec; 3]> {
    if let Some(one) = parse_padding_one(value) {
        return Some([one; 3]);
    }
    if let Expr::List(items) = value {
        if items.len() == 3 {
            return Some([
                parse_padding_one(&items[0])?,
                parse_padding_one(&items[1])?,
                parse_padding_one(&items[2])?,
            ]);
        }
    }
    None
}

fn mesh_supported(value: &Expr, source: bool, head: &str) -> bool {
    match value {
        Expr::Identifier(name) => matches!(name.as_str(), "None" | "False" | "Automatic"),
        Expr::Integer(n) if *n < 0 => true,
        Expr::Integer(_) if !source || matches!(head, "ParametricPlot3D" | "ContourPlot3D") => true,
        _ => false,
    }
}

fn style_color_only(expr: &Expr) -> Option<Option<[u8; 4]>> {
    if is_empty_opt(expr) || is_automatic(expr) {
        return Some(None);
    }
    if let Some((rgb, a)) = parse_color_rgba(expr) {
        return Some(Some([
            rgb[0],
            rgb[1],
            rgb[2],
            (a.unwrap_or(1.0) * 255.0).round() as u8,
        ]));
    }
    match expr {
        Expr::FunctionCall { name, args } if name == "Opacity" && !args.is_empty() => {
            let alpha = (eval_real(&args[0])?.clamp(0.0, 1.0) * 255.0).round() as u8;
            let rgb = args
                .get(1)
                .and_then(|c| parse_color_rgba(c).map(|(rgb, _)| rgb))
                .unwrap_or([0, 0, 0]);
            Some(Some([rgb[0], rgb[1], rgb[2], alpha]))
        }
        Expr::FunctionCall { name, args } if name == "Directive" => {
            let mut color = [0u8, 0, 0];
            let mut alpha = 255u8;
            for arg in args {
                if let Some((rgb, a)) = parse_color_rgba(arg) {
                    color = rgb;
                    if let Some(a) = a {
                        alpha = (a * 255.0).round() as u8;
                    }
                } else if let Expr::FunctionCall { name, args: oa } = arg {
                    match name.as_str() {
                        "Opacity" if !oa.is_empty() => {
                            alpha = (eval_real(&oa[0])?.clamp(0.0, 1.0) * 255.0).round() as u8;
                            if let Some(c) = oa.get(1) {
                                color = parse_color_rgba(c)?.0;
                            }
                        }
                        "AbsoluteThickness" | "Thickness" => {}
                        _ => return None,
                    }
                } else if matches!(arg, Expr::Identifier(s) if s == "Thin" || s == "Thick") {
                } else {
                    return None;
                }
            }
            Some(Some([color[0], color[1], color[2], alpha]))
        }
        _ => None,
    }
}

fn parse_source_option(
    head: &str,
    caps: HeadCaps,
    option: &Expr,
    out: &mut OptAccum,
) -> Option<()> {
    if matches!(option, Expr::RuleDelayed { .. }) {
        return None;
    }
    let (name, replacement) = option_pair(option)?;
    let fw = caps.first_option_wins;
    if is_automatic(replacement) {
        if !automatic_allowed(name) {
            return None;
        }
        match name {
            "PlotRange" if should_write(out.plot_range_seen, fw) => {
                out.plot_range_seen = true;
                out.plot_range = None;
            }
            "PlotRangePadding" if should_write(out.padding_seen, fw) => {
                out.padding_seen = true;
                out.padding = None;
            }
            "BoxRatios" if should_write(out.box_ratios_seen, fw) => {
                out.box_ratios_seen = true;
                out.box_ratios = None;
                out.box_ratios_automatic = true;
            }
            "ImageSize" if should_write(out.card_seen, fw) => {
                out.card_seen = true;
                out.card = Some(Card::default());
            }
            "BoundaryStyle" if should_write(out.boundary_seen, fw) => {
                out.boundary_seen = true;
                out.boundary_off = false;
                out.boundary_color = None;
            }
            "ViewPoint" if should_write(out.view_point_seen, fw) => {
                out.view_point_seen = true;
                out.view_point = None;
            }
            "ViewVertical" if should_write(out.view_vertical_seen, fw) => {
                out.view_vertical_seen = true;
                out.view_vertical = None;
            }
            "ViewProjection" if should_write(out.view_projection_seen, fw) => {
                out.view_projection_seen = true;
                out.orthographic = false;
            }
            "ViewAngle" if should_write(out.view_angle_seen, fw) => {
                out.view_angle_seen = true;
                out.view_angle = None;
            }
            "ViewCenter" if should_write(out.view_center_seen, fw) => {
                out.view_center_seen = true;
                out.view_center = None;
            }
            "SphericalRegion" if should_write(out.spherical_seen, fw) => {
                out.spherical_seen = true;
                out.spherical_region = false;
            }
            "Background" if should_write(out.bg_seen, fw) => {
                out.bg_seen = true;
                out.background = None;
            }
            "Lighting" if should_write(out.lighting_seen, fw) => {
                out.lighting_seen = true;
                out.lighting = None;
            }
            "FaceGrids" if should_write(out.face_grids_seen, fw) => {
                out.face_grids_seen = true;
                out.face_grids = false;
            }
            _ => {}
        }
        return Some(());
    }

    match name {
        "PlotStyle" => {
            if head == "ContourPlot3D" || !style_supported(replacement) {
                return None;
            }
        }
        "PlotRange" => {
            if range_noop(replacement) {
                if should_write(out.plot_range_seen, fw) {
                    out.plot_range_seen = true;
                    out.plot_range = None;
                }
            } else {
                let parsed = plot_range_value(caps.plot_range_kind, replacement)?;
                if should_write(out.plot_range_seen, fw) {
                    out.plot_range_seen = true;
                    out.plot_range = Some(parsed);
                }
            }
        }
        "PlotRangePadding" => {
            let parsed = parse_padding(replacement)?;
            if should_write(out.padding_seen, fw) {
                out.padding_seen = true;
                out.padding = Some(parsed);
            }
        }
        "PlotPoints"
        | "MaxRecursion"
        | "DataRange"
        | "RevolutionAxis"
        | "VectorPoints"
        | "VectorScale"
        | "VectorColorFunction"
        | "StreamPoints"
        | "ExtentSize"
        | "Exclusions" => {}
        "MeshShading" => {
            if !no_op(replacement) {
                return None;
            }
        }
        "Boxed" => {
            if head == "ListPlot3D" {
                return None;
            }
            let val = match replacement {
                Expr::Identifier(v) if v == "True" => true,
                Expr::Identifier(v) if v == "False" || v == "None" => false,
                _ => return None,
            };
            if should_write(out.boxed_seen, fw) {
                out.boxed_seen = true;
                out.boxed = Some(val);
            }
        }
        "Axes" => {
            let val = parse_axes_value(replacement)?;
            if should_write(out.axes_seen, fw) {
                out.axes_seen = true;
                out.axes = Some(val);
            }
        }
        "Mesh" => {
            if !mesh_supported(replacement, true, head) {
                return None;
            }
        }
        "MeshStyle" => {
            // Color/opacity/empty mesh styles are baked into the structure's Line directives.
            // Dashing/unusual forms stay static.
            style_color_only(replacement)?;
        }
        "BoundaryStyle" => {
            let off = matches!(replacement, Expr::Identifier(v) if v == "None");
            let col = if off {
                None
            } else {
                style_color_only(replacement)?
            };
            if should_write(out.boundary_seen, fw) {
                out.boundary_seen = true;
                out.boundary_off = off;
                out.boundary_color = col;
            }
        }
        "ColorFunction" | "ColorFunctionScaling" => {
            if !no_op(replacement)
                && !matches!(
                    head,
                    "Plot3D"
                        | "ComplexPlot3D"
                        | "ParametricPlot3D"
                        | "SphericalPlot3D"
                        | "ListPlot3D"
                        | "SmoothHistogram3D"
                        | "ContourPlot3D"
                        | "ListContourPlot3D"
                        | "RegionPlot3D"
                        | "RevolutionPlot3D"
                        | "ListSurfacePlot3D"
                        | "SliceContourPlot3D"
                        | "SliceDensityPlot3D"
                )
            {
                return None;
            }
        }
        "Contours" => {
            if !matches!(
                head,
                "ContourPlot3D" | "ListContourPlot3D" | "SliceContourPlot3D"
            ) {
                return None;
            }
        }
        "ContourStyle" => {
            if !matches!(head, "ContourPlot3D" | "ListContourPlot3D")
                || !style_supported(replacement)
            {
                return None;
            }
        }
        "BoxRatios" => {
            if !caps.honors_box_ratios {
                return None;
            }
            let ratios = parse_box_ratios_value(replacement)?;
            if should_write(out.box_ratios_seen, fw) {
                out.box_ratios_seen = true;
                out.box_ratios_automatic = false;
                out.box_ratios = Some(ratios);
            }
        }
        "ImageSize" => {
            let card = card_value(replacement)?;
            if should_write(out.card_seen, fw) {
                out.card_seen = true;
                out.card = Some(card);
            }
        }
        "ViewPoint" => {
            if !caps.honors_view_point {
                return None;
            }
            let spec = parse_view_point(replacement)?;
            if should_write(out.view_point_seen, fw) {
                out.view_point_seen = true;
                out.view_point = Some(spec);
            }
        }
        "ViewVertical" => {
            if !caps.honors_view_projection {
                return None;
            }
            let v = vec3_const(replacement)?;
            if (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]) <= 1e-18 {
                return None;
            }
            if should_write(out.view_vertical_seen, fw) {
                out.view_vertical_seen = true;
                out.view_vertical = Some(v);
            }
        }
        "ViewProjection" => {
            if !caps.honors_view_projection {
                return None;
            }
            let ortho = match replacement {
                Expr::String(v) if v == "Orthographic" => true,
                Expr::String(v) if v == "Perspective" => false,
                _ => return None,
            };
            if should_write(out.view_projection_seen, fw) {
                out.view_projection_seen = true;
                out.orthographic = ortho;
            }
        }
        "ViewAngle" => {
            let angle = parse_view_angle(replacement)?;
            if should_write(out.view_angle_seen, fw) {
                out.view_angle_seen = true;
                out.view_angle = angle;
            }
        }
        "ViewCenter" => {
            if !caps.honors_view_projection {
                return None;
            }
            let c = vec3_const(replacement)?;
            if should_write(out.view_center_seen, fw) {
                out.view_center_seen = true;
                out.view_center = Some(c);
            }
        }
        "SphericalRegion" => {
            let s = match replacement {
                Expr::Identifier(v) if v == "True" => true,
                Expr::Identifier(v) if v == "False" => false,
                _ => return None,
            };
            if should_write(out.spherical_seen, fw) {
                out.spherical_seen = true;
                out.spherical_region = s;
            }
        }
        "Background" => {
            if !caps.honors_background {
                return None;
            }
            if matches!(replacement, Expr::Identifier(s) if s == "None") {
                return None;
            }
            let (rgb, a) = parse_color_rgba(replacement)?;
            if a.is_some_and(|v| v < 0.999) {
                return None;
            }
            if should_write(out.bg_seen, fw) {
                out.bg_seen = true;
                out.background = Some(rgb);
            }
        }
        "Lighting" => {
            let parsed = SceneLighting::parse_option(replacement)?;
            if should_write(out.lighting_seen, fw) {
                out.lighting_seen = true;
                out.lighting = parsed;
            }
        }
        "PlotLabel" => {
            if is_empty_opt(replacement) {
                if should_write(out.plot_label_seen, fw) {
                    out.plot_label_seen = true;
                    out.plot_label = None;
                }
            } else {
                let lbl = LabelText::from_expr(replacement)?;
                if should_write(out.plot_label_seen, fw) {
                    out.plot_label_seen = true;
                    out.plot_label = Some(lbl);
                }
            }
        }
        "AxesLabel" => {
            let labels = parse_axes_label_value(replacement)?;
            if should_write(out.axes_label_seen, fw) {
                out.axes_label_seen = true;
                out.axes_label = labels;
            }
        }
        "FaceGrids" => {
            let fg = match replacement {
                Expr::Identifier(s) if s == "All" => true,
                Expr::Identifier(s) if s == "None" || s == "False" => false,
                _ => return None,
            };
            if should_write(out.face_grids_seen, fw) {
                out.face_grids_seen = true;
                out.face_grids = fg;
            }
        }
        "Filling" => {
            // Woxi 0.5.0 emits Plot3D filling walls as Polygons inside structure.
            if !is_empty_opt(replacement)
                && !matches!(head, "Plot3D" | "ComplexPlot3D" | "DiscretePlot3D")
            {
                return None;
            }
        }
        "FillingStyle" => {
            if !style_supported(replacement) {
                return None;
            }
        }
        "ClippingStyle" => {
            if !is_empty_opt(replacement) {
                return None;
            }
        }
        "PlotLegends" | "PlotLabels" | "Epilog" | "Prolog" => {
            if !is_empty_opt(replacement) {
                return None;
            }
        }
        "Ticks" => {
            if !matches!(replacement, Expr::Identifier(s) if s == "Automatic" || s == "True") {
                return None;
            }
        }
        "VectorStyle" => {
            if !style_supported(replacement) {
                return None;
            }
        }
        _ => return None,
    }
    Some(())
}

fn parse_scene_option(head: &str, caps: HeadCaps, option: &Expr, out: &mut OptAccum) -> Option<()> {
    let Some((name, replacement)) = option_pair(option) else {
        return Some(());
    };
    let fw = caps.first_option_wins;
    match name {
        "PlotRange" => {
            if should_write(out.plot_range_seen, fw) {
                out.plot_range_seen = true;
                if range_noop(replacement) {
                    out.plot_range = None;
                } else {
                    out.plot_range = plot_range_value(caps.plot_range_kind, replacement)
                        .or_else(|| plot_range_value(PlotRangeKind::Graphics3DFull, replacement));
                }
            }
        }
        "PlotRangePadding" => {
            if should_write(out.padding_seen, fw) {
                out.padding_seen = true;
                out.padding = parse_padding(replacement);
            }
        }
        "BoxRatios" => {
            if should_write(out.box_ratios_seen, fw) {
                out.box_ratios_seen = true;
                out.box_ratios_automatic = is_automatic(replacement);
                out.box_ratios = parse_box_ratios_value(replacement);
            }
        }
        "Boxed" => {
            if should_write(out.boxed_seen, fw) {
                out.boxed_seen = true;
                out.boxed = match replacement {
                    Expr::Identifier(v) if v == "True" => Some(true),
                    Expr::Identifier(v) if v == "False" || v == "None" => Some(false),
                    _ => return None, // e.g., Boxed -> {Left, Bottom, Back} falls back
                };
            }
        }
        "Axes" => {
            if should_write(out.axes_seen, fw) {
                out.axes_seen = true;
                out.axes = parse_axes_value(replacement);
            }
        }
        "ViewPoint" => {
            if should_write(out.view_point_seen, fw) {
                out.view_point_seen = true;
                out.view_point = parse_view_point(replacement);
            }
        }
        "ViewVertical" => {
            if should_write(out.view_vertical_seen, fw) {
                out.view_vertical_seen = true;
                out.view_vertical = vec3_const(replacement);
            }
        }
        "ViewProjection" => {
            if should_write(out.view_projection_seen, fw) {
                out.view_projection_seen = true;
                out.orthographic = matches!(replacement, Expr::String(v) if v == "Orthographic");
            }
        }
        "ViewAngle" => {
            if should_write(out.view_angle_seen, fw) {
                out.view_angle_seen = true;
                out.view_angle = parse_view_angle(replacement).flatten();
            }
        }
        "ViewCenter" => {
            if should_write(out.view_center_seen, fw) {
                out.view_center_seen = true;
                out.view_center = vec3_const(replacement);
            }
        }
        "SphericalRegion" => {
            if should_write(out.spherical_seen, fw) {
                out.spherical_seen = true;
                out.spherical_region = matches!(replacement, Expr::Identifier(v) if v == "True");
            }
        }
        "Background" => {
            if should_write(out.bg_seen, fw) && !is_automatic(replacement) {
                if let Some((rgb, a)) = parse_color_rgba(replacement) {
                    if a.is_none_or(|v| v >= 0.999) {
                        out.bg_seen = true;
                        out.background = Some(rgb);
                    }
                }
            }
        }
        "Lighting" => {
            if should_write(out.lighting_seen, fw) {
                out.lighting_seen = true;
                out.lighting = SceneLighting::parse_option(replacement)?;
            }
        }
        "PlotLabel" => {
            if should_write(out.plot_label_seen, fw) && !is_empty_opt(replacement) {
                out.plot_label_seen = true;
                out.plot_label = LabelText::from_expr(replacement);
            }
        }
        "AxesLabel" => {
            if should_write(out.axes_label_seen, fw) {
                if let Some(labels) = parse_axes_label_value(replacement) {
                    out.axes_label_seen = true;
                    out.axes_label = labels;
                }
            }
        }
        "ImageSize" => {
            if should_write(out.card_seen, fw) {
                out.card_seen = true;
                out.card = card_value(replacement);
            }
        }
        "FaceGrids" => {
            if should_write(out.face_grids_seen, fw) {
                out.face_grids_seen = true;
                out.face_grids = matches!(replacement, Expr::Identifier(s) if s == "All");
            }
        }
        "BoundaryStyle" => {
            if should_write(out.boundary_seen, fw) {
                out.boundary_seen = true;
                out.boundary_off = matches!(replacement, Expr::Identifier(v) if v == "None");
                out.boundary_color = if out.boundary_off {
                    None
                } else {
                    style_color_only(replacement).flatten()
                };
            }
        }
        "Epilog" | "Prolog" | "ViewVector" | "AxesEdge" | "AxesOrigin" | "Ticks"
        | "AspectRatio" => {
            let all_auto = is_automatic(replacement)
                || matches!(replacement, Expr::List(items) if !items.is_empty() && items.iter().all(is_automatic));
            if !is_empty_opt(replacement) && !all_auto {
                // Graphics3D options that change layout/overlay we don't model yet stay static.
                if !(name == "Ticks" && matches!(replacement, Expr::Identifier(s) if s == "True"))
                    && !(name == "AspectRatio" && head == "Graphics3D" && is_automatic(replacement))
                {
                    return None;
                }
            }
        }
        _ => {}
    }
    Some(())
}

fn infinity_sign(expr: &Expr) -> Option<f64> {
    match expr {
        Expr::Identifier(name) if name == "Infinity" => Some(1.0),
        Expr::UnaryOp {
            op: woxi::syntax::UnaryOperator::Minus,
            operand,
        } => infinity_sign(operand).map(|sign| -sign),
        Expr::FunctionCall { name, args } if name == "DirectedInfinity" => {
            Some(match args.first() {
                Some(Expr::Integer(value)) if *value < 0 => -1.0,
                _ => 1.0,
            })
        }
        _ => None,
    }
}

fn symbolic_view_component(name: &str) -> Option<[f64; 3]> {
    Some(match name {
        "Above" | "Top" => [0.0, 0.0, 1.0],
        "Below" | "Bottom" => [0.0, 0.0, -1.0],
        "Front" => [0.0, -1.0, 0.0],
        "Back" => [0.0, 1.0, 0.0],
        "Left" => [-1.0, 0.0, 0.0],
        "Right" => [1.0, 0.0, 0.0],
        _ => return None,
    })
}

fn parse_view_point(value: &Expr) -> Option<ViewPointSpec> {
    // Symbolic directions: Above, Front, {Left, Top}, etc. (matching woxi/plot3d.rs:11996).
    if let Expr::Identifier(name) = value {
        let dir = symbolic_view_component(name)?;
        return Some(ViewPointSpec::Finite([
            dir[0] * 3.0,
            dir[1] * 3.0,
            dir[2] * 3.0,
        ]));
    }
    let Expr::List(items) = value else {
        return None;
    };
    if !items.is_empty()
        && items
            .iter()
            .all(|it| matches!(it, Expr::Identifier(n) if symbolic_view_component(n).is_some()))
    {
        let mut dir = [0.0; 3];
        for item in items {
            if let Expr::Identifier(n) = item {
                let c = symbolic_view_component(n)?;
                dir[0] += c[0];
                dir[1] += c[1];
                dir[2] += c[2];
            }
        }
        let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
        if len > 1e-12 {
            let s = 3.0 / len;
            return Some(ViewPointSpec::Finite([dir[0] * s, dir[1] * s, dir[2] * s]));
        }
        return None;
    }
    if items.len() != 3 {
        return None;
    }
    let mut inf_dir = [0.0; 3];
    let mut any_inf = false;
    let mut finite = [0.0; 3];
    for (axis, item) in items.iter().enumerate() {
        if let Some(sign) = infinity_sign(item) {
            inf_dir[axis] = sign;
            any_inf = true;
        } else {
            finite[axis] = eval_real(item)?;
        }
    }
    if any_inf {
        let az = inf_dir[1].atan2(inf_dir[0]);
        let el = inf_dir[2].atan2(inf_dir[0].hypot(inf_dir[1]));
        Some(ViewPointSpec::Infinite { az, el })
    } else {
        let norm2 = finite[0] * finite[0] + finite[1] * finite[1] + finite[2] * finite[2];
        (norm2 > 1e-18).then_some(ViewPointSpec::Finite(finite))
    }
}

fn parse_view_angle(value: &Expr) -> Option<Option<f64>> {
    if matches!(value, Expr::Identifier(s) if s == "All" || s == "Automatic") {
        return Some(None);
    }
    let rad = eval_real(value)?;
    (rad > 1e-4 && rad < std::f64::consts::PI - 1e-4).then_some(Some(rad))
}

fn pair_ordered(value: &Expr) -> Option<(f64, f64)> {
    let Expr::List(items) = value else {
        return None;
    };
    if items.len() != 2 {
        return None;
    }
    let a = eval_real(&items[0])?;
    let b = eval_real(&items[1])?;
    if !a.is_finite() || !b.is_finite() || (a - b).abs() == 0.0 {
        return None;
    }
    Some(if a < b { (a, b) } else { (b, a) })
}

fn axis_ranges_partial(value: &Expr) -> Option<[AxisRange; 3]> {
    let Expr::List(items) = value else {
        return None;
    };
    if items.len() != 3 {
        return None;
    }
    let mut out = [None; 3];
    for (slot, item) in out.iter_mut().zip(items.iter()) {
        if range_noop(item) {
            *slot = None;
        } else {
            *slot = Some(pair_ordered(item)?);
        }
    }
    Some(out)
}

pub(super) fn plot_range_value(kind: PlotRangeKind, value: &Expr) -> Option<[AxisRange; 3]> {
    match kind {
        PlotRangeKind::None => None,
        PlotRangeKind::Plot3D => {
            if let Some(ranges) = axis_ranges_partial(value) {
                return Some(ranges);
            }
            if let Some(z) = pair_ordered(value) {
                return Some([None, None, Some(z)]);
            }
            None
        }
        PlotRangeKind::ZOnly => {
            if let Some(ranges) = axis_ranges_partial(value) {
                if ranges[0].is_none() && ranges[1].is_none() {
                    return Some(ranges);
                }
                return None;
            }
            pair_ordered(value).map(|z| [None, None, Some(z)])
        }
        PlotRangeKind::FullAndScalar => {
            if let Some(ranges) = axis_ranges_partial(value) {
                return Some(ranges);
            }
            let r = eval_real(value)?;
            (r > 0.0).then_some([Some((-r, r)); 3])
        }
        PlotRangeKind::Graphics3DFull => {
            if let Some(ranges) = axis_ranges_partial(value) {
                return Some(ranges);
            }
            if let Some(z) = pair_ordered(value) {
                return Some([None, None, Some(z)]);
            }
            let r = eval_real(value)?;
            (r > 0.0).then_some([Some((-r, r)); 3])
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Card {
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub full: bool,
}

const DEFAULT_CARD_SIDE: f64 = 360.0;
const CARD_TINY: f64 = 100.0;
const CARD_SMALL: f64 = 180.0;
const CARD_LARGE: f64 = 576.0;

fn positive(value: &Expr) -> Option<f64> {
    let v = eval_real(value)?;
    (v.is_finite() && v > 0.0).then_some(v)
}

fn card_dimension(value: &Expr) -> Option<Option<f64>> {
    match value {
        Expr::Identifier(name) if name == "Automatic" => Some(None),
        Expr::FunctionCall { name, args } if name == "UpTo" && args.len() == 1 => {
            card_dimension(&args[0])
        }
        other => Some(Some(positive(other)?)),
    }
}

fn card_range(value: &Expr) -> Option<(f64, f64)> {
    let Expr::List(items) = value else {
        return None;
    };
    if items.len() != 2 {
        return None;
    }
    let low = eval_real(&items[0])?;
    let high = eval_real(&items[1])?;
    (low > 0.0 && high >= low).then_some((low, high))
}

/// Pure side-effect-free `ImageSize` parser (also evaluates `scalar * {w, h}` without calling live eval).
pub(super) fn card_value(value: &Expr) -> Option<Card> {
    // Handle `2 {300, 200}` or `{300, 200} * 2` purely without live evaluation.
    if let Expr::BinaryOp {
        op: BinaryOperator::Times,
        left,
        right,
    } = value
    {
        if let (Some(scale), Some(card)) = (positive(left), card_value(right)) {
            return Some(scale_card(card, scale));
        }
        if let (Some(card), Some(scale)) = (card_value(left), positive(right)) {
            return Some(scale_card(card, scale));
        }
    }
    if let Expr::FunctionCall { name, args } = value {
        if name == "Times" && args.len() == 2 {
            if let (Some(scale), Some(card)) = (positive(&args[0]), card_value(&args[1])) {
                return Some(scale_card(card, scale));
            }
            if let (Some(card), Some(scale)) = (card_value(&args[0]), positive(&args[1])) {
                return Some(scale_card(card, scale));
            }
        }
    }

    match value {
        Expr::Identifier(name) if name == "Automatic" => Some(Card::default()),
        Expr::Identifier(name) if name == "Full" => Some(Card {
            full: true,
            ..Card::default()
        }),
        Expr::Identifier(name) if name == "Tiny" => Some(Card {
            width: Some(CARD_TINY),
            ..Card::default()
        }),
        Expr::Identifier(name) if name == "Small" => Some(Card {
            width: Some(CARD_SMALL),
            ..Card::default()
        }),
        Expr::Identifier(name) if name == "Medium" => Some(Card {
            width: Some(DEFAULT_CARD_SIDE),
            ..Card::default()
        }),
        Expr::Identifier(name) if name == "Large" => Some(Card {
            width: Some(CARD_LARGE),
            ..Card::default()
        }),
        Expr::FunctionCall { name, args } if name == "UpTo" && args.len() == 1 => {
            card_value(&args[0])
        }
        Expr::List(items) if items.len() == 1 => match items.first()? {
            Expr::Identifier(name) if name == "Automatic" => None,
            item => card_value(item),
        },
        Expr::List(items)
            if items.len() == 2
                && items
                    .iter()
                    .all(|item| matches!(item, Expr::List(range) if range.len() == 2)) =>
        {
            let width_range = card_range(&items[0])?;
            let height_range = card_range(&items[1])?;
            let mut width = DEFAULT_CARD_SIDE.clamp(width_range.0, width_range.1);
            let height = width.clamp(height_range.0, height_range.1);
            if (height - width).abs() > 0.5 {
                width = height.clamp(width_range.0, width_range.1);
            }
            Some(Card {
                width: Some(width.round()),
                height: Some(height.round()),
                full: false,
            })
        }
        Expr::List(items) if items.len() == 2 => {
            let width = card_dimension(&items[0])?;
            let height = card_dimension(&items[1])?;
            match (width, height) {
                (None, None) => Some(Card {
                    width: Some(DEFAULT_CARD_SIDE),
                    height: Some(DEFAULT_CARD_SIDE),
                    full: false,
                }),
                (None, Some(height)) => Some(Card {
                    width: Some(height),
                    height: Some(height),
                    full: false,
                }),
                (Some(width), None) => Some(Card {
                    width: Some(width),
                    height: Some(width),
                    full: false,
                }),
                (Some(width), Some(height)) => Some(Card {
                    width: Some(width),
                    height: Some(height),
                    full: false,
                }),
            }
        }
        other => Some(Card {
            width: Some(positive(other)?),
            ..Card::default()
        }),
    }
}

fn scale_card(card: Card, factor: f64) -> Card {
    Card {
        width: card.width.map(|w| w * factor),
        height: card.height.map(|h| h * factor),
        full: card.full,
    }
}

pub(super) fn card_json(card: Card) -> String {
    let width = card
        .width
        .map(json_number)
        .unwrap_or_else(|| "null".to_string());
    let height = card
        .height
        .map(json_number)
        .unwrap_or_else(|| "null".to_string());
    format!(
        "{{\"width\":{width},\"height\":{height},\"full\":{}}}",
        card.full
    )
}

pub(super) fn call_of(statement: &str) -> Option<Expr> {
    last_statement_expr(statement)
}

pub(super) fn call_options(call: &Expr) -> Option<(&str, Vec<&Expr>)> {
    let Expr::FunctionCall { name, args } = unwrap_assignment(call) else {
        return None;
    };
    let head = name.as_str();
    if !is_scene_head(head) {
        return None;
    }
    let mut options = Vec::new();
    for option in &args[1..] {
        collect_options(option, &mut options);
    }
    Some((head, options))
}

fn call_iterator(call: &Expr, index: usize) -> Option<(f64, f64)> {
    let Expr::FunctionCall { args, .. } = unwrap_assignment(call) else {
        return None;
    };
    let Expr::List(items) = args.get(index)? else {
        return None;
    };
    if items.len() != 3 {
        return None;
    }
    let low = eval_real(&items[1])?;
    let high = eval_real(&items[2])?;
    (low.is_finite() && high.is_finite() && high > low).then_some((low, high))
}

/// Checks if a `ListPlot3D` call passed scattered `{x,y,z}` triples rather than a 2D height grid
/// (in Woxi 0.5.0, scattered `ListPlot3D` renders Delaunay in SVG while storing a resampled grid in `structure`).
pub(super) fn is_scattered_list_plot3d(call: &Expr) -> bool {
    let Expr::FunctionCall { name, args } = unwrap_assignment(call) else {
        return false;
    };
    if name != "ListPlot3D" {
        return false;
    }
    let Some(Expr::List(rows)) = args.first() else {
        return false;
    };
    // Direct list of {x,y,z} triples (not a Table[...] expression): detect 3-column non-rectangular or 3-element numeric rows with > 3 rows?
    // Actually a 4x3 height matrix has 4 rows of 3 numbers too, so only check when Woxi would treat it as scattered:
    // In Woxi `list_plot3d_ast`, a matrix of 3-element lists with >3 rows is treated as scattered {x,y,z} points!
    rows.len() > 3
        && rows.iter().all(|row| match row {
            Expr::List(cols) => cols.len() == 3 && cols.iter().all(|c| eval_real(c).is_some()),
            _ => false,
        })
}

pub(super) fn source_view(head: &str, call: &Expr, coverage: [(f64, f64); 3]) -> [(f64, f64); 3] {
    let iterator = |index| call_iterator(call, index);
    match head {
        "Plot3D" | "ComplexPlot3D" => [
            iterator(1).unwrap_or(coverage[0]),
            iterator(2).unwrap_or(coverage[1]),
            coverage[2],
        ],
        "ContourPlot3D" | "RegionPlot3D" | "VectorPlot3D" | "StreamPlot3D" => [
            iterator(1).unwrap_or(coverage[0]),
            iterator(2).unwrap_or(coverage[1]),
            iterator(3).unwrap_or(coverage[2]),
        ],
        _ => coverage,
    }
}

const BOX_SPAN_FLOOR: f64 = 1e-12;

fn spans(values: [(f64, f64); 3]) -> [f64; 3] {
    [
        (values[0].1 - values[0].0).max(BOX_SPAN_FLOOR),
        (values[1].1 - values[1].0).max(BOX_SPAN_FLOOR),
        (values[2].1 - values[2].0).max(BOX_SPAN_FLOOR),
    ]
}

fn data_box_ratios(values: [(f64, f64); 3]) -> [f64; 3] {
    let spans = spans(values);
    let longest = spans.iter().copied().fold(0.0_f64, f64::max);
    if !longest.is_finite() || longest <= 0.0 {
        [1.0, 1.0, 0.4]
    } else {
        [spans[0] / longest, spans[1] / longest, spans[2] / longest]
    }
}

pub(super) fn default_box_ratios(
    caps: HeadCaps,
    scene_ratios: Option<[f64; 3]>,
    explicit: Option<[f64; 3]>,
    automatic: bool,
    ranges: [(f64, f64); 3],
) -> [f64; 3] {
    if let Some(ratios) = explicit {
        return ratios;
    }
    if automatic && caps.honors_box_ratios {
        return data_box_ratios(ranges);
    }
    if let Some(ratios) = scene_ratios {
        return ratios;
    }
    match caps.default_box {
        DefaultBox::Flat => [1.0, 1.0, 0.4],
        DefaultBox::Cube => [1.0, 1.0, 1.0],
        DefaultBox::Automatic => data_box_ratios(ranges),
        DefaultBox::Revolution => [1.0, 1.0, 1.0 / (1.0 + 5.0_f64.sqrt())],
    }
}

fn style_supported(expr: &Expr) -> bool {
    if parse_color_rgba(expr).is_some() {
        return true;
    }
    match expr {
        Expr::Identifier(name) => matches!(name.as_str(), "Automatic" | "None" | "Thick" | "Thin"),
        Expr::FunctionCall { name, args } => match name.as_str() {
            "Opacity" => {
                !args.is_empty()
                    && eval_real(&args[0]).is_some()
                    && args.get(1).is_none_or(|c| parse_color_rgba(c).is_some())
            }
            "Specularity" => !args.is_empty(),
            "Glow" => args.len() == 1 && parse_color_rgba(&args[0]).is_some(),
            "Directive" | "Style" => args.iter().all(style_supported),
            "PointSize" | "AbsolutePointSize" | "AbsoluteThickness" | "Thickness" | "Tube" => true,
            "FaceForm" => args.iter().all(style_supported),
            "EdgeForm" => {
                args.is_empty()
                    || (args.len() == 1
                        && (is_empty_opt(&args[0])
                            || eval_real(&args[0]) == Some(0.0)
                            || style_color_only(&args[0]).is_some()))
            }
            _ => false,
        },
        Expr::List(items) => items.iter().all(style_supported),
        Expr::Rule { .. } | Expr::RuleDelayed { .. } => {
            matches!(option_pair(expr), Some(("Lighting", v)) if SceneLighting::parse_option(v).is_some())
        }
        _ => false,
    }
}

fn no_op(expr: &Expr) -> bool {
    match expr {
        Expr::Identifier(name) => matches!(name.as_str(), "None" | "Automatic"),
        Expr::List(items) => items.is_empty(),
        _ => false,
    }
}

fn automatic_allowed(name: &str) -> bool {
    matches!(
        name,
        "Axes"
            | "AxesEdge"
            | "AxesOrigin"
            | "Background"
            | "BoundaryStyle"
            | "BoxRatios"
            | "Boxed"
            | "ClippingStyle"
            | "ColorFunction"
            | "ColorFunctionScaling"
            | "Contours"
            | "ContourStyle"
            | "DataRange"
            | "Epilog"
            | "Exclusions"
            | "ExtentSize"
            | "FaceGrids"
            | "FaceGridsStyle"
            | "Filling"
            | "FillingStyle"
            | "ImageSize"
            | "Lighting"
            | "MaxRecursion"
            | "Mesh"
            | "MeshShading"
            | "MeshStyle"
            | "PlotPoints"
            | "PlotRange"
            | "PlotRangePadding"
            | "PlotStyle"
            | "PlotTheme"
            | "Prolog"
            | "RevolutionAxis"
            | "SphericalRegion"
            | "StreamPoints"
            | "TextureCoordinateFunction"
            | "Ticks"
            | "VectorColorFunction"
            | "VectorPoints"
            | "VectorScale"
            | "VectorStyle"
            | "ViewAngle"
            | "ViewCenter"
            | "ViewPoint"
            | "ViewProjection"
            | "ViewVector"
            | "ViewVertical"
    )
}
