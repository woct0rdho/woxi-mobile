//! The statement a gesture re-runs: its plot calls, the iterator arguments that describe
//! the axes, and the option rules that bind them to a range. Nothing here evaluates user
//! code: a captured statement is a pure parse, and only the heads in `PLOT_KINDS` have
//! their iterators rewritten.

use woxi::syntax::Expr;

/// Where a plot samples its data, inside the parsed statement.
#[derive(Clone)]
pub(crate) struct PlotCall {
    pub(super) expr: Expr,
    pub(super) sites: Vec<Site>,
    /// The call samples a fixed parameter domain (`ParametricPlot`, `PolarPlot`),
    /// so its bounds must never be rewritten. It can still be redrawn with more
    /// points when the view is zoomed in.
    pub(super) densify: bool,
}

/// One iterator argument of a sampling call, and which axis it drives.
#[derive(Clone, PartialEq)]
pub(crate) struct Site {
    /// Argument indices from the root of [`PlotCall::expr`].
    path: Vec<usize>,
    /// 0 = x, 1 = y (ignored when `complex` is true, since one iterator drives both axes).
    axis: u8,
    /// True for `ComplexContourPlot` `{z, x0 + I y0, x1 + I y1}`.
    complex: bool,
}

/// Heads whose iterators describe the graphic's own axes, and which iterator
/// arguments they are. This is deliberately a table rather than an inference from
/// numbers: a parameter's range can look exactly like an axis range
/// (`ParametricPlot[{Cos[t], Sin[t]}, {t, 0, Pi/2}]`), and a contour's x and y
/// ranges are often identical, which no amount of comparing arithmetic can
/// resolve. Anything not listed here is never re-sampled - those plots still pan
/// and zoom from cached data, they just do not ask for new samples.
///
/// Only heads whose pictures can become a scene belong here. `DensityPlot`,
/// `RegionPlot`, `VectorPlot`, `StreamPlot` and `StreamDensityPlot` are refused by
/// `scene()` (a raster, a filled region, arrows), so listing them would only make
/// `resample_safe` accept a re-run of a plot that can never pan.
///
/// `x` and `y` are argument indices of the iterator (`{var, min, max}`), with
/// options following them.
pub(crate) struct PlotKind {
    head: &'static str,
    x: usize,
    y: Option<usize>,
    complex: bool,
}

pub(crate) const PLOT_KINDS: &[PlotKind] = &[
    PlotKind {
        head: "Plot",
        x: 1,
        y: None,
        complex: false,
    },
    PlotKind {
        head: "LogPlot",
        x: 1,
        y: None,
        complex: false,
    },
    PlotKind {
        head: "LogLinearPlot",
        x: 1,
        y: None,
        complex: false,
    },
    PlotKind {
        head: "LogLogPlot",
        x: 1,
        y: None,
        complex: false,
    },
    PlotKind {
        head: "ReImPlot",
        x: 1,
        y: None,
        complex: false,
    },
    PlotKind {
        head: "ContourPlot",
        x: 1,
        y: Some(2),
        complex: false,
    },
    PlotKind {
        head: "ComplexContourPlot",
        x: 1,
        y: None,
        complex: true,
    },
];

/// Extra room sampled around the visible range, so a small pan stays inside the data
/// instead of asking for another re-sample. Half a view on each side is the engine's default
/// (a re-sample that names no pad) and the gesture frame's tick margin. The client's coverage
/// re-samples ask for a larger `pad` (see `render_refine`), so one re-sample spans several views
/// and the curve stays ahead of a quick pan. A two-axis plot pays for the margin by area, so its
/// pad is capped lower.
pub(crate) const SAMPLE_PAD: f64 = 0.5;

/// The sampling range around a drawing-space view with independent low/high padding (in view
/// widths on linear axes, or in decades on log axes since views arrive in drawing space).
pub(crate) fn padded_range_asym(range: (f64, f64), pad: [f64; 2]) -> (f64, f64) {
    let (low, high) = if range.0 <= range.1 {
        range
    } else {
        (range.1, range.0)
    };
    let pad_lo = if pad[0].is_finite() {
        pad[0].max(0.0)
    } else {
        0.0
    };
    let pad_hi = if pad[1].is_finite() {
        pad[1].max(0.0)
    } else {
        0.0
    };
    let span = (high - low).abs();
    let out_lo = low - span * pad_lo;
    let out_hi = high + span * pad_hi;
    (
        if out_lo.is_finite() { out_lo } else { low },
        if out_hi.is_finite() { out_hi } else { high },
    )
}

/// The sampling range around a drawing-space view: `pad` views beyond it on each side.
pub(crate) fn padded_range(range: (f64, f64), pad: f64) -> (f64, f64) {
    padded_range_asym(range, [pad, pad])
}

/// Does an iterator argument look like `{var, min, max}`? Woxi's plotting heads accept only
/// 3-element iterators. Bounds are not evaluated so side effects like `++n` cannot run.
pub(crate) fn looks_like_iterator(expr: &Expr) -> bool {
    match expr {
        Expr::List(items) => items.len() == 3 && matches!(items[0], Expr::Identifier(_)),
        _ => false,
    }
}

/// Heads that sample a fixed parameter domain. Their bounds are never rewritten -
/// that would change the curve - but they can be redrawn with more points.
pub(crate) const DENSIFY_HEADS: &[&str] = &["ParametricPlot", "PolarPlot"];

/// The most points-densification steps the client may ask for. The client's
/// `DENSIFY_MAX_LEVEL` is the same value, pinned by `tests/fixtures/protocol.json`.
pub(crate) const DENSIFY_MAX_LEVEL: u32 = 3;

/// Sampling density for a densified re-render. Woxi 0.5.0 removed the 2000 `PlotPoints` cap
/// on `ParametricPlot`/`PolarPlot` and adaptively refines up to `max(500, n) * 64` points, so
/// these steps stay conservative.
pub(crate) fn densify_points(level: u32) -> usize {
    match level.min(DENSIFY_MAX_LEVEL) {
        0 | 1 => 800,
        2 => 1200,
        _ => 1600,
    }
}

/// Heads whose arguments are graphics data rather than work. A `Show[Plot[...], Graphics[...]]`
/// re-renders the `Graphics` from the primitives it holds, so re-running it cannot do
/// anything that was not already drawn. A `Show` with anything else (a `Module`, a `Table`,
/// a user function) is not re-run. Missing a head here only costs the gesture its re-samples,
/// which is the safe way to be wrong.
const PURE_HEADS: &[&str] = &[
    "Graphics",
    "Graphics3D",
    "GraphicsComplex",
    "Style",
    "Directive",
    "Tooltip",
    "Annotation",
    "Legended",
    "Point",
    "Line",
    "Polygon",
    "Circle",
    "Disk",
    "Rectangle",
    "Text",
    "Inset",
    "RGBColor",
    "GrayLevel",
    "Hue",
    "CMYKColor",
    "Opacity",
    "Thickness",
    "AbsoluteThickness",
    "Dashing",
    "PointSize",
    "AbsolutePointSize",
];

/// Whether re-running this expression only redraws what it already holds: graphics data, an
/// option rule, a literal, a symbol. An argument of a `Show` that is one of these can be
/// left to re-render.
fn pure_graphics(expr: &Expr) -> bool {
    match expr {
        Expr::List(items) => items.iter().all(pure_graphics),
        Expr::FunctionCall { name, args } => {
            PURE_HEADS.contains(&name.as_str())
                && args
                    .iter()
                    .all(|arg| resample_safe(arg) || pure_graphics(arg))
        }
        Expr::Rule {
            pattern,
            replacement,
        }
        | Expr::RuleDelayed {
            pattern,
            replacement,
        } => pure_graphics(pattern) && pure_graphics(replacement),
        Expr::UnaryOp { operand, .. } => pure_graphics(operand),
        Expr::BinaryOp { left, right, .. } => pure_graphics(left) && pure_graphics(right),
        Expr::Integer(_)
        | Expr::BigInteger(_)
        | Expr::Real(_)
        | Expr::BigFloat(_, _)
        | Expr::String(_)
        | Expr::Identifier(_) => true,
        _ => false,
    }
}

/// Heads with observable side effects that must never be re-executed silently on a pan or zoom.
const IMPURE_HEADS: &[&str] = &[
    "Print",
    "Echo",
    "Sow",
    "Throw",
    "Increment",
    "PreIncrement",
    "Decrement",
    "PreDecrement",
    "AddTo",
    "SubtractFrom",
    "Set",
    "SetDelayed",
    "AppendTo",
    "PrependTo",
    "EvaluationMonitor",
    "StepMonitor",
];

fn contains_impure(expr: &Expr) -> bool {
    if let Expr::FunctionCall { name, .. } = expr {
        if IMPURE_HEADS.contains(&name.as_str()) {
            return true;
        }
    }
    let mut found = false;
    super::expr::for_each_child(expr, &mut |child| {
        if !found && contains_impure(child) {
            found = true;
        }
    });
    found
}

/// Can this expression be evaluated again without running anything except the
/// plot? A `Show` only re-renders what it is given, and a top-level `Set`/`SetDelayed` to a
/// plain symbol has its right-hand side unwrapped at capture time so the variable is never
/// overwritten during a gesture. Everything else - or any plot subtree containing an impure
/// head - keeps its cached data and is never re-sampled.
pub(crate) fn resample_safe(expr: &Expr) -> bool {
    match expr {
        Expr::FunctionCall { name, args } => {
            if PLOT_KINDS.iter().any(|kind| kind.head == name.as_str())
                || DENSIFY_HEADS.contains(&name.as_str())
            {
                return !args.iter().any(contains_impure);
            }
            match name.as_str() {
                // Every argument has to be either a plot to re-sample or graphics data to
                // draw again: `Show[Plot[...], Module[...]]` would run the module on every
                // gesture, which is exactly what this refuses.
                "Show" => args
                    .iter()
                    .all(|arg| resample_safe(arg) || (pure_graphics(arg) && !contains_impure(arg))),
                "Set" | "SetDelayed" => {
                    matches!(args.first(), Some(Expr::Identifier(_)))
                        && args.get(1).is_some_and(resample_safe)
                }
                _ => false,
            }
        }
        Expr::List(items) => !items.is_empty() && items.iter().all(resample_safe),
        _ => false,
    }
}

/// The head of a top-level call that samples a fixed parameter domain.
pub(crate) fn densify_head(expr: &Expr) -> Option<&'static str> {
    match expr {
        Expr::FunctionCall { name, .. } => DENSIFY_HEADS
            .iter()
            .find(|head| **head == name.as_str())
            .copied(),
        _ => None,
    }
}

/// The iterator arguments of every listed plot call in the statement, by position.
/// No bound is evaluated and no head outside [`PLOT_KINDS`] is considered.
pub(crate) fn collect_plot_sites(expr: &Expr, path: &mut Vec<usize>, out: &mut Vec<Site>) {
    match expr {
        Expr::FunctionCall { name, args } => {
            if let Some(kind) = PLOT_KINDS.iter().find(|kind| kind.head == name.as_str()) {
                let take = |index: usize,
                            axis: u8,
                            complex: bool,
                            path: &mut Vec<usize>,
                            out: &mut Vec<Site>| {
                    if args.get(index).is_some_and(looks_like_iterator) {
                        path.push(index);
                        out.push(Site {
                            path: path.clone(),
                            axis,
                            complex,
                        });
                        path.pop();
                    }
                };
                take(kind.x, 0, kind.complex, path, out);
                if let Some(y) = kind.y {
                    take(y, 1, false, path, out);
                }
            }
            for (index, arg) in args.iter().enumerate() {
                path.push(index);
                collect_plot_sites(arg, path, out);
                path.pop();
            }
        }
        Expr::List(items) => {
            for (index, item) in items.iter().enumerate() {
                path.push(index);
                collect_plot_sites(item, path, out);
                path.pop();
            }
        }
        Expr::CompoundExpr(items) => {
            for (index, item) in items.iter().enumerate() {
                path.push(index);
                collect_plot_sites(item, path, out);
                path.pop();
            }
        }
        _ => {}
    }
}

fn complex_expr(re: f64, im: f64) -> Expr {
    Expr::FunctionCall {
        name: "Plus".to_string(),
        args: vec![
            Expr::Real(re),
            Expr::FunctionCall {
                name: "Times".to_string(),
                args: vec![Expr::Real(im), Expr::Identifier("I".to_string())].into(),
            },
        ]
        .into(),
    }
}

pub(crate) fn iterator_with_bounds(expr: &Expr, bounds: (f64, f64)) -> Expr {
    match expr {
        Expr::List(items) if items.len() == 3 => {
            Expr::List(vec![items[0].clone(), Expr::Real(bounds.0), Expr::Real(bounds.1)].into())
        }
        other => other.clone(),
    }
}

fn iterator_with_complex_bounds(expr: &Expr, x: (f64, f64), y: (f64, f64)) -> Expr {
    match expr {
        Expr::List(items) if items.len() == 3 => Expr::List(
            vec![
                items[0].clone(),
                complex_expr(x.0, y.0),
                complex_expr(x.1, y.1),
            ]
            .into(),
        ),
        other => other.clone(),
    }
}

fn option_rule(name: &str, value: Expr) -> Expr {
    Expr::Rule {
        pattern: Box::new(Expr::Identifier(name.to_string())),
        replacement: Box::new(value),
    }
}

/// Rebuilds a plot call with one option set. Woxi takes the first of two options with the
/// same name, so a value the user already wrote is replaced rather than appended to -
/// otherwise it would win over the one the engine needs.
fn with_option(call: &Expr, name: &str, value: Expr) -> Expr {
    match call {
        Expr::FunctionCall {
            name: function,
            args,
        } => {
            let mut rebuilt: Vec<Expr> = Vec::with_capacity(args.len() + 1);
            let mut replaced = false;
            for arg in args.iter() {
                let is_option = matches!(
                    arg,
                    Expr::Rule { pattern, .. } | Expr::RuleDelayed { pattern, .. }
                        if matches!(&**pattern, Expr::Identifier(option) if option == name)
                );
                if is_option {
                    rebuilt.push(option_rule(name, value.clone()));
                    replaced = true;
                } else {
                    rebuilt.push(arg.clone());
                }
            }
            if !replaced {
                rebuilt.push(option_rule(name, value));
            }
            Expr::FunctionCall {
                name: function.clone(),
                args: rebuilt.into(),
            }
        }
        other => other.clone(),
    }
}

/// Whether a head is a 1D curve sampler whose `PlotPoints` should scale up when a single
/// re-sample covers many viewport widths (otherwise the wider interval looks coarse).
fn is_one_axis_curve_head(name: &str) -> bool {
    matches!(
        name,
        "Plot" | "LogPlot" | "LogLinearPlot" | "LogLogPlot" | "ReImPlot"
    )
}

/// Default `MaxRecursion` passed on 1D curve re-samples when the user did not specify one.
/// Woxi 0.5.0 defaults to `MaxRecursion -> 6` and clamps to `15` (`functions/plot.rs`)
/// while capping total points at `initial_samples << max_depth.min(6)`, so raising this to 15
/// lets smooth curves stay cheap while refining steep flanks and boundaries much deeper.
pub(crate) const DEFAULT_RESAMPLE_MAX_RECURSION: usize = 15;

fn option_value<'a>(args: &'a [Expr], name: &str) -> Option<&'a Expr> {
    args.iter().find_map(|arg| match arg {
        Expr::Rule {
            pattern,
            replacement,
        }
        | Expr::RuleDelayed {
            pattern,
            replacement,
        } if matches!(pattern.as_ref(), Expr::Identifier(option) if option == name) => {
            Some(replacement.as_ref())
        }
        _ => None,
    })
}

fn existing_max_recursion(args: &[Expr]) -> Option<usize> {
    match option_value(args, "MaxRecursion")? {
        Expr::Integer(n) if *n >= 0 => usize::try_from(*n).ok(),
        Expr::Real(n) if n.is_finite() && *n >= 0.0 => Some(*n as usize),
        Expr::Identifier(s) if s == "Infinity" => Some(DEFAULT_RESAMPLE_MAX_RECURSION),
        _ => None,
    }
}

fn existing_plot_points(args: &[Expr]) -> Option<usize> {
    match option_value(args, "PlotPoints")? {
        Expr::Integer(n) if *n > 0 => usize::try_from(*n).ok(),
        Expr::Real(n) if n.is_finite() && *n > 0.0 => Some(*n as usize),
        _ => None,
    }
}

/// Sampling parameters passed to [`rewrite_sampling`], already converted into Woxi's data space.
#[derive(Clone, Copy)]
pub(crate) struct RewriteSpec {
    pub(crate) view: ((f64, f64), (f64, f64)),
    pub(crate) sampled: ((f64, f64), (f64, f64)),
    pub(crate) min_points: Option<usize>,
}

/// Rebuilds the statement with every sampling site bound to `spec.sampled` and `PlotRange` set
/// to `spec.view`. Also updates any enclosing `Show`'s `PlotRange`, raises `PlotPoints` when
/// `min_points` is given, and sets `MaxRecursion -> 15` on 1D curves without overriding an
/// explicit user setting.
pub(crate) fn rewrite_sampling(
    expr: &Expr,
    sites: &[Site],
    path: &mut Vec<usize>,
    spec: RewriteSpec,
) -> Expr {
    let RewriteSpec {
        view,
        sampled,
        min_points,
    } = spec;
    let owns_site = sites
        .iter()
        .any(|site| site.path.len() == path.len() + 1 && site.path[..path.len()] == path[..]);
    let contains_site = sites
        .iter()
        .any(|site| site.path.len() > path.len() && site.path[..path.len()] == path[..]);
    match expr {
        Expr::FunctionCall { name, args } => {
            let mut rebuilt: Vec<Expr> = Vec::with_capacity(args.len());
            for (index, arg) in args.iter().enumerate() {
                path.push(index);
                match sites.iter().find(|site| site.path == *path) {
                    Some(site) if site.complex => {
                        rebuilt.push(iterator_with_complex_bounds(arg, sampled.0, sampled.1));
                    }
                    Some(site) => {
                        let range = if site.axis == 0 { sampled.0 } else { sampled.1 };
                        rebuilt.push(iterator_with_bounds(arg, range));
                    }
                    None => rebuilt.push(rewrite_sampling(arg, sites, path, spec)),
                }
                path.pop();
            }
            let mut call = Expr::FunctionCall {
                name: name.clone(),
                args: rebuilt.into(),
            };
            if owns_site || (name == "Show" && contains_site) {
                call = with_option(&call, "PlotRange", range_expr(view.0, view.1));
            }
            if owns_site && is_one_axis_curve_head(name) {
                if let Some(target) = min_points {
                    let current = existing_plot_points(args).unwrap_or(0);
                    if target > current {
                        call = with_plot_points(&call, target);
                    }
                }
                if existing_max_recursion(args).is_none() {
                    call = with_max_recursion(&call, DEFAULT_RESAMPLE_MAX_RECURSION);
                }
            }
            call
        }
        Expr::List(items) => {
            let mut rebuilt = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                path.push(index);
                rebuilt.push(rewrite_sampling(item, sites, path, spec));
                path.pop();
            }
            Expr::List(rebuilt.into())
        }
        Expr::CompoundExpr(items) => {
            let mut rebuilt = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                path.push(index);
                rebuilt.push(rewrite_sampling(item, sites, path, spec));
                path.pop();
            }
            Expr::CompoundExpr(rebuilt)
        }
        other => other.clone(),
    }
}

/// Heads whose points are in data space (emitting a `PlotSource` in Woxi 0.5.0) but whose axis
/// iterators are never rewritten: a fixed parameter domain (`ParametricPlot`, `PolarPlot`) or a
/// list/statistical/control plot. `ListStepPlot` emits no `PlotSource`, and `DateListPlot` keeps
/// its date-axis formatter in a private thread-local so a `Show` crop loses date labels. Both
/// stay still pictures.
const DATA_ONLY_HEADS: &[&str] = &[
    "ParametricPlot",
    "PolarPlot",
    "ListPlot",
    "ListLinePlot",
    "ListLogPlot",
    "ListLogLinearPlot",
    "ListLogLogPlot",
    "ListPolarPlot",
    "ComplexListPlot",
    "DiscretePlot",
    "Histogram",
    "SmoothHistogram",
    "ListFitPlot",
    "NicholsPlot",
    "NyquistPlot",
    "BodePlot",
    "QuantilePlot",
    "ProbabilityPlot",
    "ProbabilityScalePlot",
];

/// Whether a head samples one axis, from the one table of plot heads plus the fixed-domain and
/// literal-list heads.
fn data_head(name: &str) -> bool {
    PLOT_KINDS
        .iter()
        .any(|kind| kind.head == name && kind.y.is_none() && !kind.complex)
        || DATA_ONLY_HEADS.contains(&name)
}

/// What a statement says about a plot's samples, from the heads it mentions.
///
/// This decides whether a view is a `Show` crop or a fresh evaluation, and whether there is a y
/// coverage to check (see `Samples` in `handle.rs`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Sampling {
    /// A head that samples one axis (`Plot`, `ListPlot`, a parametric curve): data space.
    Data,
    /// A head that samples two axes (`ContourPlot`, `ComplexContourPlot`): re-evaluated at the
    /// requested range instead of cropped via `Show`.
    TwoAxis,
    /// No plot head at all: a variable holding a plot, or a statement the engine does not
    /// read as one. Nothing can be said about its points.
    Unknown,
}

impl Sampling {
    /// The heads an expression mentions, anywhere: a plot inside a `Module` or a `Show` is
    /// still the plot whose points are in question.
    pub(crate) fn of(expr: &Expr) -> Sampling {
        let mut sampling = Sampling::Unknown;
        mention(expr, &mut |name| {
            if PLOT_KINDS
                .iter()
                .any(|kind| kind.head == name && (kind.y.is_some() || kind.complex))
            {
                sampling = Sampling::TwoAxis;
                return true;
            }
            if sampling == Sampling::Unknown && data_head(name) {
                sampling = Sampling::Data;
            }
            false
        });
        sampling
    }
}

/// Calls `hit` on every head in `expr`, stopping at the first one it accepts.
fn mention<F: FnMut(&str) -> bool>(expr: &Expr, hit: &mut F) -> bool {
    if let Expr::FunctionCall { name, .. } = expr {
        if hit(name) {
            return true;
        }
    }
    let mut found = false;
    super::expr::for_each_child(expr, &mut |child| {
        if !found && mention(child, hit) {
            found = true;
        }
    });
    found
}

/// The plot call of a statement, kept unevaluated so a gesture can re-run it to
/// sample the visible range. The capture is a pure parse: nothing is evaluated, so
/// the interpreter's `%`/`Out[]` history is untouched. Only the last statement of a
/// cell is captured, and only when re-running it cannot run anything else.
pub(crate) struct Held {
    pub(crate) expr: Expr,
    pub(crate) sites: Vec<Site>,
}

/// What a cell's last statement offers a gesture: the call to re-run, when it can be re-run,
/// and whether its samples cover one axis or two.
pub(crate) struct Capture {
    pub(crate) held: Option<Held>,
    pub(crate) sampling: Sampling,
}

/// Unwraps a top-level `p = plot` or `p := plot` (only when `p` is a plain symbol) so panning
/// never re-executes the assignment and overwrites `p`.
fn unwrap_assignment(expr: &Expr) -> &Expr {
    match expr {
        Expr::FunctionCall { name, args }
            if (name == "Set" || name == "SetDelayed")
                && matches!(args.first(), Some(Expr::Identifier(_))) =>
        {
            args.get(1).unwrap_or(expr)
        }
        _ => expr,
    }
}

/// Captures the last statement of a cell (see [`Capture`]). The parse is pure: nothing is
/// evaluated, so the interpreter's `%`/`Out[]` history is untouched.
pub(crate) fn capture_statement(statement: &str) -> Capture {
    let unknown = Capture {
        held: None,
        sampling: Sampling::Unknown,
    };
    let Some(last) = woxi::split_into_statements(statement)
        .into_iter()
        .rev()
        .find(|part| !part.trim().is_empty())
    else {
        return unknown;
    };
    let Ok(expr) = woxi::syntax::string_to_expr(last.trim()) else {
        return unknown;
    };
    let sampling = Sampling::of(&expr);
    if !resample_safe(&expr) {
        return Capture {
            held: None,
            sampling,
        };
    }
    let body = unwrap_assignment(&expr).clone();
    let mut sites = Vec::new();
    let mut path = Vec::new();
    collect_plot_sites(&body, &mut path, &mut sites);
    let held = if sites.is_empty() && densify_head(&body).is_none() {
        None
    } else {
        Some(Held { expr: body, sites })
    };
    Capture { held, sampling }
}

fn range_expr(x: (f64, f64), y: (f64, f64)) -> Expr {
    let axis =
        |range: (f64, f64)| Expr::List(vec![Expr::Real(range.0), Expr::Real(range.1)].into());
    Expr::List(vec![axis(x), axis(y)].into())
}

pub(super) fn plot_range_rule(view: ((f64, f64), (f64, f64))) -> Expr {
    option_rule("PlotRange", range_expr(view.0, view.1))
}

/// Woxi 0.5.0's `Show` keeps a plot's `PlotRangePadding` when it crops a picture, which
/// puts the frame `PlotRangePadding` outside the requested range (2% in x and 5% in y for
/// `Plot`). The client maps the range it asked for onto the frame, so a crop has to draw
/// the requested range itself: `PlotRangePadding -> None` makes the frame the view again.
pub(super) fn no_padding_rule() -> Expr {
    option_rule("PlotRangePadding", Expr::Identifier("None".to_string()))
}

/// The frame's height over width, which a `Show` re-render has to be told: without it, `Show`
/// lays the graphic out at its own default shape, and a square picture comes back 1.6:1.
/// The value is measured from the picture being cropped (see `PlotView::aspect`), so it
/// carries whatever `AspectRatio` the user wrote.
pub(crate) fn aspect_rule(aspect: f64) -> Expr {
    option_rule("AspectRatio", Expr::Real(aspect))
}

/// Replaces (or adds) the sampling density of a call.
pub(crate) fn with_plot_points(call: &Expr, points: usize) -> Expr {
    with_option(call, "PlotPoints", Expr::Integer(points as i128))
}

/// Replaces (or adds) `MaxRecursion` on a call.
pub(crate) fn with_max_recursion(call: &Expr, depth: usize) -> Expr {
    with_option(call, "MaxRecursion", Expr::Integer(depth as i128))
}

fn peel_curve_wrapper(mut expr: &Expr) -> &Expr {
    loop {
        match expr {
            Expr::FunctionCall { name, args }
                if !args.is_empty()
                    && matches!(
                        name.as_str(),
                        "Evaluate"
                            | "Style"
                            | "Tooltip"
                            | "Labeled"
                            | "Callout"
                            | "Legended"
                            | "Annotation"
                    ) =>
            {
                expr = &args[0];
            }
            _ => return expr,
        }
    }
}

pub(crate) struct OneAxisCurveCall<'a> {
    pub(crate) var: &'a str,
    pub(crate) domain: (&'a Expr, &'a Expr),
    pub(crate) bodies: Vec<Expr>,
}

/// Extracts `(var_name, domain_exprs, curve_bodies)` when `call` has a single 1D real-valued
/// curve plot site (`Plot`, `LogPlot`, `LogLinearPlot`, `LogLogPlot`). Used by [`super::refine`]
/// to evaluate `f(x)` cleanly at domain boundaries, poles, and sharp cusps without mutating
/// global state.
pub(crate) fn one_axis_curve_bodies(call: &PlotCall) -> Option<OneAxisCurveCall<'_>> {
    if call.sites.len() != 1 {
        return None;
    }
    let site = &call.sites[0];
    if site.complex || site.axis != 0 || site.path.is_empty() {
        return None;
    }
    let mut node = &call.expr;
    for &index in &site.path[..site.path.len() - 1] {
        node = match node {
            Expr::FunctionCall { args, .. } => args.get(index)?,
            Expr::List(items) => items.get(index)?,
            Expr::CompoundExpr(items) => items.get(index)?,
            _ => return None,
        };
    }
    let Expr::FunctionCall { name, args } = node else {
        return None;
    };
    if !matches!(
        name.as_str(),
        "Plot" | "LogPlot" | "LogLinearPlot" | "LogLogPlot"
    ) {
        return None;
    }
    let iterator_idx = *site.path.last()?;
    let (var, domain) = match args.get(iterator_idx)? {
        Expr::List(items) if items.len() == 3 => match &items[0] {
            Expr::Identifier(var) => (var.as_str(), (&items[1], &items[2])),
            _ => return None,
        },
        _ => return None,
    };
    let peeled = peel_curve_wrapper(args.first()?);
    let bodies = match peeled {
        Expr::List(items) if !items.is_empty() => items
            .iter()
            .map(|item| peel_curve_wrapper(item).clone())
            .collect(),
        other => vec![other.clone()],
    };
    Some(OneAxisCurveCall {
        var,
        domain,
        bodies,
    })
}
