use woxi::syntax::{AxesLayout, BinaryOperator, Expr, PlotSource, UnaryOperator};

pub(super) fn option_pair(expr: &Expr) -> Option<(&str, &Expr)> {
    let (pattern, replacement) = match expr {
        Expr::Rule {
            pattern,
            replacement,
        }
        | Expr::RuleDelayed {
            pattern,
            replacement,
        } => (pattern.as_ref(), replacement.as_ref()),
        _ => return None,
    };
    let name = match pattern {
        Expr::Identifier(name) | Expr::String(name) => name.as_str(),
        _ => return None,
    };
    Some((name, replacement))
}

fn eval_real(expr: &Expr) -> Option<f64> {
    let value = match expr {
        Expr::Integer(n) => *n as f64,
        Expr::Real(n) => *n,
        Expr::BigFloat(digits, _) => digits.parse::<f64>().ok()?,
        Expr::Identifier(name) => match name.as_str() {
            "Pi" => std::f64::consts::PI,
            "E" => std::f64::consts::E,
            "GoldenRatio" => (1.0 + 5.0_f64.sqrt()) / 2.0,
            _ => return None,
        },
        Expr::UnaryOp {
            op: UnaryOperator::Minus,
            operand,
        } => -eval_real(operand)?,
        Expr::BinaryOp { op, left, right } => {
            let l = eval_real(left)?;
            let r = eval_real(right)?;
            match op {
                BinaryOperator::Plus => l + r,
                BinaryOperator::Minus => l - r,
                BinaryOperator::Times => l * r,
                BinaryOperator::Divide => l / r,
                BinaryOperator::Power => l.powf(r),
                _ => return None,
            }
        }
        Expr::FunctionCall { name, args } => match name.as_str() {
            "Rational" if args.len() == 2 => eval_real(&args[0])? / eval_real(&args[1])?,
            "Plus" => {
                let mut sum = 0.0;
                for arg in args.iter() {
                    sum += eval_real(arg)?;
                }
                sum
            }
            "Times" => {
                let mut prod = 1.0;
                for arg in args.iter() {
                    prod *= eval_real(arg)?;
                }
                prod
            }
            "Power" if args.len() == 2 => eval_real(&args[0])?.powf(eval_real(&args[1])?),
            _ => return None,
        },
        _ => return None,
    };
    value.is_finite().then_some(value)
}

/// The `AxesOrigin` of a plot: `{x, y}` from the call's options, `{0, 0}` by default (or
/// `{source.x_range.0, 0}` for `AxesLayout::Chart` such as `Histogram`).
pub(super) fn axes_origin(source: &PlotSource) -> (f64, f64) {
    let default_x = if source.axes_layout == AxesLayout::Chart {
        source.x_range.0
    } else {
        0.0
    };
    for option in &source.options {
        let Some((name, replacement)) = option_pair(option) else {
            continue;
        };
        if name != "AxesOrigin" {
            continue;
        }
        if let Expr::List(items) = replacement {
            let x = items.first().and_then(eval_real).unwrap_or(default_x);
            let y = items.get(1).and_then(eval_real).unwrap_or(0.0);
            return (x, y);
        }
    }
    (default_x, 0.0)
}

/// Whether the user pinned the x coordinate of `AxesOrigin` explicitly.
pub(super) fn has_explicit_axes_origin_x(source: &PlotSource) -> bool {
    source.options.iter().any(|option| {
        matches!(
            option_pair(option),
            Some(("AxesOrigin", Expr::List(items)))
                if items.first().and_then(eval_real).is_some()
        )
    })
}

fn is_empty_opt(expr: &Expr) -> bool {
    match expr {
        Expr::Identifier(name) => name == "None" || name == "False",
        Expr::List(items) => items.is_empty(),
        _ => false,
    }
}

fn is_automatic(expr: &Expr) -> bool {
    matches!(expr, Expr::Identifier(name) if name == "Automatic")
}

fn is_true(expr: &Expr) -> bool {
    matches!(expr, Expr::Identifier(name) if name == "True")
}

fn is_allowed_scaling_atom(expr: &Expr) -> bool {
    match expr {
        Expr::Identifier(name) => {
            matches!(
                name.as_str(),
                "None" | "Automatic" | "Linear" | "Identity" | "Log"
            )
        }
        Expr::String(name) => matches!(name.as_str(), "Log" | "Log10" | "Linear" | "Identity"),
        _ => false,
    }
}

fn unsupported_scaling(expr: &Expr) -> bool {
    match expr {
        Expr::List(items) => {
            if items.is_empty() || items.len() > 2 {
                return true;
            }
            items.iter().any(|item| !is_allowed_scaling_atom(item))
        }
        other => !is_allowed_scaling_atom(other),
    }
}

fn contains_infinity(expr: &Expr) -> bool {
    match expr {
        Expr::Identifier(name) => name == "Infinity",
        Expr::FunctionCall { name, .. } if name == "DirectedInfinity" => true,
        _ => {
            let mut found = false;
            crate::plot::expr::for_each_child(expr, &mut |child| {
                if !found && contains_infinity(child) {
                    found = true;
                }
            });
            found
        }
    }
}

fn unsupported_plot_theme(expr: &Expr) -> bool {
    match expr {
        Expr::String(name) => matches!(name.as_str(), "Marketing" | "Business"),
        Expr::List(items) => items.iter().any(unsupported_plot_theme),
        _ => false,
    }
}

/// Options that add shapes the scene does not model, or that draw the curve differently from the
/// samples: a plot with one of them stays a still picture.
pub(crate) fn unmodeled_options(source: &PlotSource) -> bool {
    if !source.legends.is_empty() {
        return true;
    }
    source.options.iter().any(|option| {
        let Some((name, replacement)) = option_pair(option) else {
            return false;
        };
        match name {
            "PlotTheme" => unsupported_plot_theme(replacement),
            "Prolog"
            | "Epilog"
            | "PlotLabels"
            | "PlotLegends"
            | "RegionFunction"
            | "ExclusionsStyle"
            | "MultiaxisArrangement"
            | "PlotLayout"
            | "PlotHighlighting"
            | "Callout"
            | "ClippingStyle" => !is_empty_opt(replacement) && !is_automatic(replacement),
            // `Exclusions` itself only breaks the curve with `NaN` gaps, which `frame.rs` splits.
            "Exclusions" => false,
            "Mesh" => {
                !is_empty_opt(replacement)
                    && !is_automatic(replacement)
                    && source.mesh_marks.is_empty()
                    && !source.mesh_baked
            }
            "MeshFunctions" | "MeshShading" | "MeshStyle" | "ColorFunction" => {
                !is_empty_opt(replacement) && !is_automatic(replacement)
            }
            "ScalingFunctions" => unsupported_scaling(replacement),
            "PlotRange" => contains_infinity(replacement),
            "PlotRangeClipping" => {
                matches!(replacement, Expr::Identifier(value) if value == "False")
            }
            _ => false,
        }
    })
}

fn tick_spec_is_auto(expr: &Expr) -> Option<bool> {
    match expr {
        Expr::Identifier(name) => match name.as_str() {
            "Automatic" | "True" | "All" => Some(true),
            "None" | "False" => Some(false),
            _ => Some(false),
        },
        _ => None, // Custom list or function
    }
}

fn frame_tick_pair_auto(expr: &Expr) -> bool {
    match expr {
        Expr::List(items) if items.len() == 2 => {
            let a = tick_spec_is_auto(&items[0]);
            let b = tick_spec_is_auto(&items[1]);
            // Both edges must be either Automatic/All/True or None/False, with at least one auto.
            matches!((a, b), (Some(true), Some(_)) | (Some(_), Some(true)))
        }
        other => tick_spec_is_auto(other) == Some(true),
    }
}

/// Whether each axis (`[x, y]`) uses Woxi's automatic ticks, so the client can compute ticks
/// locally at 60 fps during pan/zoom.
pub(super) fn has_automatic_ticks(source: &PlotSource, framed: bool) -> [bool; 2] {
    let key = if framed { "FrameTicks" } else { "Ticks" };
    for option in &source.options {
        let Some((name, replacement)) = option_pair(option) else {
            continue;
        };
        if name != key {
            continue;
        }
        return match replacement {
            Expr::Identifier(id) => {
                let auto = matches!(id.as_str(), "Automatic" | "True" | "All");
                [auto, auto]
            }
            Expr::List(items) if items.len() == 2 => {
                if framed
                    && (matches!(items[0], Expr::List(_)) || matches!(items[1], Expr::List(_)))
                {
                    // WL `FrameTicks -> {{left, right}, {bottom, top}}`
                    let y_auto = frame_tick_pair_auto(&items[0]);
                    let x_auto = frame_tick_pair_auto(&items[1]);
                    [x_auto, y_auto]
                } else {
                    [
                        tick_spec_is_auto(&items[0]) == Some(true),
                        tick_spec_is_auto(&items[1]) == Some(true),
                    ]
                }
            }
            _ => [false, false],
        };
    }
    [true, true]
}

/// Whether the plot specifies a partial `Frame` (some edges on, some off), which Woxi draws as
/// separate outer segments rather than a closed 4-sided outline.
pub(super) fn has_partial_frame(source: &PlotSource) -> bool {
    for option in &source.options {
        let Some((name, replacement)) = option_pair(option) else {
            continue;
        };
        if name != "Frame" {
            continue;
        }
        if let Expr::List(items) = replacement {
            let mut any_true = false;
            let mut any_false = false;
            for item in items.iter() {
                match item {
                    Expr::List(pair) => {
                        for sub in pair.iter() {
                            any_true |= is_true(sub);
                            any_false |= !is_true(sub);
                        }
                    }
                    other => {
                        any_true |= is_true(other);
                        any_false |= !is_true(other);
                    }
                }
            }
            return any_true && any_false;
        }
        return false;
    }
    false
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LabelKind {
    PlotLabel,
    AxesX,
    AxesY,
    FrameBottom,
    FrameLeft,
    FrameTop,
    FrameRight,
}

pub(super) struct LabelSlot<'a> {
    pub(super) kind: LabelKind,
    pub(super) expr: &'a Expr,
}

fn push_if_expr<'a>(out: &mut Vec<LabelSlot<'a>>, kind: LabelKind, expr: &'a Expr) {
    if is_empty_opt(expr) || matches!(expr, Expr::String(_)) {
        return;
    }
    out.push(LabelSlot { kind, expr });
}

/// Non-string expressions supplied to `PlotLabel`, `AxesLabel`, and `FrameLabel`, used to pair
/// embedded nested `<svg>` math pictures with our native MathML renderer.
pub(super) fn label_slots(source: &PlotSource) -> Vec<LabelSlot<'_>> {
    let mut out = Vec::new();
    let mut seen_plot = false;
    let mut seen_axes = false;
    let mut seen_frame = false;
    for option in &source.options {
        let Some((name, replacement)) = option_pair(option) else {
            continue;
        };
        match name {
            "PlotLabel" if !seen_plot => {
                seen_plot = true;
                push_if_expr(&mut out, LabelKind::PlotLabel, replacement);
            }
            "AxesLabel" if !seen_axes => {
                seen_axes = true;
                if let Expr::List(items) = replacement {
                    if items.len() == 2 {
                        push_if_expr(&mut out, LabelKind::AxesX, &items[0]);
                        push_if_expr(&mut out, LabelKind::AxesY, &items[1]);
                    }
                } else {
                    push_if_expr(&mut out, LabelKind::AxesY, replacement);
                }
            }
            "FrameLabel" if !seen_frame => {
                seen_frame = true;
                if let Expr::List(items) = replacement {
                    if items.len() == 2 {
                        if let (Expr::List(lr), Expr::List(bt)) = (&items[0], &items[1]) {
                            if lr.len() == 2 && bt.len() == 2 {
                                push_if_expr(&mut out, LabelKind::FrameLeft, &lr[0]);
                                push_if_expr(&mut out, LabelKind::FrameRight, &lr[1]);
                                push_if_expr(&mut out, LabelKind::FrameBottom, &bt[0]);
                                push_if_expr(&mut out, LabelKind::FrameTop, &bt[1]);
                                continue;
                            }
                        }
                        push_if_expr(&mut out, LabelKind::FrameBottom, &items[0]);
                        push_if_expr(&mut out, LabelKind::FrameLeft, &items[1]);
                    }
                } else {
                    push_if_expr(&mut out, LabelKind::FrameBottom, replacement);
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::unmodeled_options;

    #[test]
    fn a_plot_with_an_option_that_adds_shapes_is_not_interactive() {
        let source_of = |statement: &str| {
            let graphic = woxi::interpret_with_stdout(statement)
                .map(|result| result.result)
                .ok()
                .and_then(|_| woxi::get_last_output())?;
            let woxi::syntax::Expr::Graphics { source, .. } = &graphic else {
                return None;
            };
            source.clone()
        };
        for statement in [
            "Plot[Sin[x], {x, -5, 5}, Epilog -> {Red, Disk[{0, 0}, 0.2]}]",
            "Plot[Sin[x], {x, -5, 5}, Prolog -> {Red, Line[{{-5, 0}, {5, 0}}]}]",
            "Plot[Sin[x], {x, -5, 5}, Mesh -> {5}]",
            "Plot[Sin[x], {x, -5, 5}, MeshStyle -> Red]",
            "Plot[1/x, {x, -2, 2}, ExclusionsStyle -> Red]",
            "Plot[Sin[x], {x, -5, 5}, PlotRangeClipping -> False]",
            "Plot[Sin[x], {x, -5, 5}, ColorFunction -> Hue]",
            "Plot[Sin[x], {x, -5, 5}, ScalingFunctions -> \"Reverse\"]",
            "Plot[Sin[x], {x, 0.5, 5}, ScalingFunctions -> \"Reciprocal\"]",
            "Plot[Sin[x], {x, -5, 5}, PlotRange -> {{-Infinity, Infinity}, {-1, 1}}]",
        ] {
            let Some(source) = source_of(statement) else {
                continue;
            };
            assert!(unmodeled_options(&source), "{statement}");
        }
        // A call that spells out a default (or `Exclusions`, handled by NaN gap splitting) still pans.
        for statement in [
            "Plot[Sin[x], {x, -5, 5}]",
            "Plot[Sin[x], {x, -5, 5}, Mesh -> None]",
            "Plot[Sin[x], {x, -5, 5}, MeshStyle -> None]",
            "Plot[Sin[x], {x, -5, 5}, Epilog -> None]",
            "Plot[Sin[x], {x, -5, 5}, Exclusions -> Automatic]",
            "Plot[1/x, {x, -2, 2}, Exclusions -> {0}]",
            "Plot[Sin[x], {x, -5, 5}, PlotRangeClipping -> True]",
            "Plot[Sin[x], {x, -5, 5}, PlotRangeClipping -> Automatic]",
            "Plot[Exp[x], {x, -2, 2}, ScalingFunctions -> {None, \"Log\"}]",
        ] {
            let source = source_of(statement).expect(statement);
            assert!(!unmodeled_options(&source), "{statement}");
        }
    }
}
