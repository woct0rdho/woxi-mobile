//! Converts Woxi expressions (via `expr_to_box_form` / `expr_to_box_form_traditional`)
//! directly into MathML Core markup.
//!
//! - Uses Blink's native OpenType `MATH` layout with bundled `Fira Math` (stretchy
//!   delimiters, fractions, radicals, scripts, under/over limits, matrices, italic
//!   correction) and zero JS math engine.
//! - Preserves exact `StandardForm` semantics (`Sin[x]`, `==`, `→`, `⧴`, `〚〛`, `{...}`).
//! - Single-letter Greek variables and `π` carry `class="wm-up" mathvariant="normal"` so
//!   Blink does not map them to Unicode Mathematical Italic blocks (`U+1D6FC..`), keeping
//!   them upright in `Woxi Greek` (Alegreya Medium + Iosevka LGC Omicron) while single-letter
//!   Latin variables get true sans-serif italics from `Fira Math`.
//! - Theme-neutral by default (`currentColor`), with automatic contrast text when `Style`
//!   sets a bright or dark `Background` without an explicit `FontColor`.
//!
//! Returns `None` for expressions exceeding the token/depth budget, non-box heads
//! (`Graphics`, `Image`, `QuestionObject`, `InputForm`, `FullForm`, ...), or unsupported
//! containers/boxes (`GraphicsBox`, unknown options or `TemplateBox`), so the caller
//! falls back to graphic SVG or plain text.

mod boxes;
mod numbers;
mod style;
#[cfg(test)]
mod tests;
mod tokens;

use std::fmt::Write as _;

use woxi::evaluator::dispatch::complex_and_special::{
    display_form_boxes_in, expr_to_box_form, expr_to_box_form_traditional,
};
use woxi::syntax::Expr;

use self::boxes::{emit_box, mtd_open_tag};
use self::numbers::{format_base_form_digits, strip_number_precision_markers};
use self::style::{
    contrast_color, option_pair, parse_align_spec, parse_color, parse_frame_opts, AlignSpec,
};

const MAX_TOKENS: usize = 20_000;
const MAX_DEPTH: usize = 200;

/// Rendering context inherited down the box tree.
#[derive(Clone, Copy, Default)]
pub(super) struct Ctx {
    pub(super) upright: bool,
    pub(super) traditional: bool,
    pub(super) depth: usize,
}

impl Ctx {
    pub(super) fn nested(self) -> Option<Self> {
        (self.depth < MAX_DEPTH).then_some(Self {
            depth: self.depth + 1,
            ..self
        })
    }

    pub(super) fn upright(self) -> Self {
        Self {
            upright: true,
            ..self
        }
    }
}

/// Converts a top-level formatting container that Woxi 0.5.0 routes through `result.graphics`
/// (`MatrixForm`, `TableForm`, `Grid`, `Row`, `Column`, `Framed`, `Highlighted`, or a list
/// holding them) into MathML in a single AST budget walk, or `None` if it contains a picture,
/// widget, or unsupported option.
pub(crate) fn math_container_to_mathml(expr: &Expr) -> Option<String> {
    if !contains_container_head(expr) {
        return None;
    }
    expr_to_mathml(expr)
}

fn contains_container_head(expr: &Expr) -> bool {
    match expr {
        Expr::FunctionCall { name, args } => match name.as_str() {
            "MatrixForm" | "TableForm" | "Grid" | "Row" | "Column" | "Framed" | "Highlighted" => {
                true
            }
            "TraditionalForm" | "StandardForm" | "FormBox" | "Style" | "StyleForm" | "HoldForm"
                if !args.is_empty() =>
            {
                contains_container_head(&args[0])
            }
            _ => false,
        },
        Expr::List(items) => items.iter().any(contains_container_head),
        _ => false,
    }
}

/// Converts a top-level evaluated expression to a `<math xmlns=...>` element, or `None`
/// when graphic SVG or plain-text fallback should be used instead.
pub(crate) fn expr_to_mathml(expr: &Expr) -> Option<String> {
    if should_skip_top_level(expr) {
        return None;
    }
    let mut budget = MAX_TOKENS;
    if !is_pure_math_within_budget(expr, &mut budget, 0) {
        return None;
    }
    let normalized = if contains_style_form(expr) {
        Some(normalize_style_forms(expr))
    } else {
        None
    };
    let target = normalized.as_ref().unwrap_or(expr);
    let mut inner = String::with_capacity(256);
    emit_expr(target, Ctx::default(), &mut inner)?;
    if inner.is_empty() {
        return None;
    }
    Some(format!(
        "<math xmlns=\"http://www.w3.org/1998/Math/MathML\" display=\"block\">{inner}</math>"
    ))
}

fn should_skip_top_level(expr: &Expr) -> bool {
    match expr {
        Expr::Graphics { .. } | Expr::Image { .. } => true,
        Expr::Identifier(s) => matches!(
            s.as_str(),
            "-Graphics-" | "-Graphics3D-" | "-Image-" | "-Sound-" | "-Audio-"
        ),
        Expr::FunctionCall { name, args } if args.len() == 1 => matches!(
            name.as_str(),
            "FullForm" | "InputForm" | "CForm" | "TeXForm" | "FortranForm" | "MathMLForm"
        ),
        Expr::FunctionCall { name, .. } => is_non_math_head(name),
        _ => false,
    }
}

fn is_non_math_head(name: &str) -> bool {
    matches!(
        name,
        "Graphics"
            | "Graphics3D"
            | "GraphicsBox"
            | "Graphics3DBox"
            | "Image"
            | "Image3D"
            | "Sound"
            | "Audio"
            | "Play"
            | "MusicScore"
            | "QuestionObject"
            | "AssessmentResultObject"
            | "GeoGraphics"
            | "GeoRegionValuePlot"
            | "Legended"
            | "Show"
            | "Manipulate"
            | "Dataset"
            | "SummaryBox"
            | "ProgressIndicator"
            | "Panel"
            | "Pane"
            | "ScrollPane"
            | "GraphicsGrid"
            | "GraphicsRow"
            | "GraphicsColumn"
            | "BarChart"
            | "PieChart"
            | "Histogram"
            | "BoxWhiskerChart"
            | "TimelinePlot"
            | "DateListPlot"
            | "WordCloud"
            | "TreePlot"
            | "Graph"
    )
}

fn is_pure_math_within_budget(expr: &Expr, budget: &mut usize, depth: usize) -> bool {
    if *budget == 0 || depth > MAX_DEPTH {
        return false;
    }
    let d = depth + 1;
    match expr {
        Expr::Graphics { .. } | Expr::Image { .. } => false,
        Expr::List(items) => items
            .iter()
            .all(|e| is_pure_math_within_budget(e, budget, d)),
        Expr::CompoundExpr(items) => items
            .iter()
            .all(|e| is_pure_math_within_budget(e, budget, d)),
        Expr::FunctionCall { name, args } => {
            if is_non_math_head(name) {
                return false;
            }
            *budget = budget.saturating_sub(1);
            args.iter()
                .all(|e| is_pure_math_within_budget(e, budget, d))
        }
        Expr::Association(pairs) => {
            *budget = budget.saturating_sub(pairs.len());
            pairs.iter().all(|(k, v)| {
                is_pure_math_within_budget(k, budget, d) && is_pure_math_within_budget(v, budget, d)
            })
        }
        Expr::BinaryOp { left, right, .. } => {
            *budget = budget.saturating_sub(1);
            is_pure_math_within_budget(left, budget, d)
                && is_pure_math_within_budget(right, budget, d)
        }
        Expr::UnaryOp { operand, .. } => {
            *budget = budget.saturating_sub(1);
            is_pure_math_within_budget(operand, budget, d)
        }
        Expr::Rule {
            pattern,
            replacement,
        }
        | Expr::RuleDelayed {
            pattern,
            replacement,
        } => {
            *budget = budget.saturating_sub(1);
            is_pure_math_within_budget(pattern, budget, d)
                && is_pure_math_within_budget(replacement, budget, d)
        }
        Expr::Comparison { operands, .. } => {
            *budget = budget.saturating_sub(operands.len());
            operands
                .iter()
                .all(|e| is_pure_math_within_budget(e, budget, d))
        }
        Expr::CurriedCall { func, args } => {
            *budget = budget.saturating_sub(1);
            is_pure_math_within_budget(func, budget, d)
                && args
                    .iter()
                    .all(|e| is_pure_math_within_budget(e, budget, d))
        }
        Expr::ReplaceAll { expr, rules } | Expr::ReplaceRepeated { expr, rules } => {
            *budget = budget.saturating_sub(1);
            is_pure_math_within_budget(expr, budget, d)
                && is_pure_math_within_budget(rules, budget, d)
        }
        Expr::Map { func, list } | Expr::Apply { func, list } | Expr::MapApply { func, list } => {
            *budget = budget.saturating_sub(1);
            is_pure_math_within_budget(func, budget, d)
                && is_pure_math_within_budget(list, budget, d)
        }
        Expr::PrefixApply { func, arg } => {
            *budget = budget.saturating_sub(1);
            is_pure_math_within_budget(func, budget, d)
                && is_pure_math_within_budget(arg, budget, d)
        }
        Expr::Postfix { expr, func } => {
            *budget = budget.saturating_sub(1);
            is_pure_math_within_budget(expr, budget, d)
                && is_pure_math_within_budget(func, budget, d)
        }
        Expr::Part { expr, index } => {
            *budget = budget.saturating_sub(1);
            is_pure_math_within_budget(expr, budget, d)
                && is_pure_math_within_budget(index, budget, d)
        }
        Expr::Function { body } => {
            *budget = budget.saturating_sub(1);
            is_pure_math_within_budget(body, budget, d)
        }
        _ => {
            *budget = budget.saturating_sub(1);
            true
        }
    }
}

fn contains_style_form(expr: &Expr) -> bool {
    match expr {
        Expr::FunctionCall { name, args } => {
            name == "StyleForm" || args.iter().any(contains_style_form)
        }
        Expr::List(items) => items.iter().any(contains_style_form),
        Expr::CompoundExpr(items) => items.iter().any(contains_style_form),
        Expr::Association(pairs) => pairs
            .iter()
            .any(|(k, v)| contains_style_form(k) || contains_style_form(v)),
        Expr::BinaryOp { left, right, .. } => {
            contains_style_form(left) || contains_style_form(right)
        }
        Expr::UnaryOp { operand, .. } => contains_style_form(operand),
        Expr::Rule {
            pattern,
            replacement,
        }
        | Expr::RuleDelayed {
            pattern,
            replacement,
        } => contains_style_form(pattern) || contains_style_form(replacement),
        Expr::Comparison { operands, .. } => operands.iter().any(contains_style_form),
        Expr::CurriedCall { func, args } => {
            contains_style_form(func) || args.iter().any(contains_style_form)
        }
        Expr::ReplaceAll { expr, rules } | Expr::ReplaceRepeated { expr, rules } => {
            contains_style_form(expr) || contains_style_form(rules)
        }
        Expr::Map { func, list } | Expr::Apply { func, list } | Expr::MapApply { func, list } => {
            contains_style_form(func) || contains_style_form(list)
        }
        Expr::PrefixApply { func, arg } => contains_style_form(func) || contains_style_form(arg),
        Expr::Postfix { expr, func } => contains_style_form(expr) || contains_style_form(func),
        Expr::Part { expr, index } => contains_style_form(expr) || contains_style_form(index),
        Expr::Function { body } => contains_style_form(body),
        _ => false,
    }
}

/// Rewrites `StyleForm` to `Style` recursively (mirroring Woxi's private
/// `style_forms_as_style`) so nested `StyleForm` expressions such as `1 + StyleForm[x, Red]`
/// are formatted as `StyleBox` by `expr_to_box_form`.
fn normalize_style_forms(expr: &Expr) -> Expr {
    match expr {
        Expr::FunctionCall { name, args } => Expr::FunctionCall {
            name: if name == "StyleForm" {
                "Style".to_string()
            } else {
                name.clone()
            },
            args: args
                .iter()
                .map(normalize_style_forms)
                .collect::<Vec<_>>()
                .into(),
        },
        Expr::List(items) => Expr::List(
            items
                .iter()
                .map(normalize_style_forms)
                .collect::<Vec<_>>()
                .into(),
        ),
        Expr::CompoundExpr(items) => {
            Expr::CompoundExpr(items.iter().map(normalize_style_forms).collect())
        }
        Expr::Association(pairs) => Expr::Association(
            pairs
                .iter()
                .map(|(k, v)| (normalize_style_forms(k), normalize_style_forms(v)))
                .collect(),
        ),
        Expr::BinaryOp { op, left, right } => Expr::BinaryOp {
            op: *op,
            left: Box::new(normalize_style_forms(left)),
            right: Box::new(normalize_style_forms(right)),
        },
        Expr::UnaryOp { op, operand } => Expr::UnaryOp {
            op: *op,
            operand: Box::new(normalize_style_forms(operand)),
        },
        Expr::Rule {
            pattern,
            replacement,
        } => Expr::Rule {
            pattern: Box::new(normalize_style_forms(pattern)),
            replacement: Box::new(normalize_style_forms(replacement)),
        },
        Expr::RuleDelayed {
            pattern,
            replacement,
        } => Expr::RuleDelayed {
            pattern: Box::new(normalize_style_forms(pattern)),
            replacement: Box::new(normalize_style_forms(replacement)),
        },
        Expr::Comparison {
            operands,
            operators,
        } => Expr::Comparison {
            operands: operands.iter().map(normalize_style_forms).collect(),
            operators: operators.clone(),
        },
        Expr::CurriedCall { func, args } => Expr::CurriedCall {
            func: Box::new(normalize_style_forms(func)),
            args: args.iter().map(normalize_style_forms).collect(),
        },
        Expr::ReplaceAll { expr, rules } => Expr::ReplaceAll {
            expr: Box::new(normalize_style_forms(expr)),
            rules: Box::new(normalize_style_forms(rules)),
        },
        Expr::ReplaceRepeated { expr, rules } => Expr::ReplaceRepeated {
            expr: Box::new(normalize_style_forms(expr)),
            rules: Box::new(normalize_style_forms(rules)),
        },
        Expr::Map { func, list } => Expr::Map {
            func: Box::new(normalize_style_forms(func)),
            list: Box::new(normalize_style_forms(list)),
        },
        Expr::Apply { func, list } => Expr::Apply {
            func: Box::new(normalize_style_forms(func)),
            list: Box::new(normalize_style_forms(list)),
        },
        Expr::MapApply { func, list } => Expr::MapApply {
            func: Box::new(normalize_style_forms(func)),
            list: Box::new(normalize_style_forms(list)),
        },
        Expr::PrefixApply { func, arg } => Expr::PrefixApply {
            func: Box::new(normalize_style_forms(func)),
            arg: Box::new(normalize_style_forms(arg)),
        },
        Expr::Postfix { expr, func } => Expr::Postfix {
            expr: Box::new(normalize_style_forms(expr)),
            func: Box::new(normalize_style_forms(func)),
        },
        Expr::Part { expr, index } => Expr::Part {
            expr: Box::new(normalize_style_forms(expr)),
            index: Box::new(normalize_style_forms(index)),
        },
        Expr::Function { body } => Expr::Function {
            body: Box::new(normalize_style_forms(body)),
        },
        other => other.clone(),
    }
}

/// Emits a Wolfram expression, intercepting formatting heads that `expr_to_box_form`
/// does not directly convert (such as `Highlighted`, `Grid` with options, `TableForm`,
/// `Framed` with options, or a `List` mixing them) so they stay inside the MathML pipeline.
fn emit_expr(expr: &Expr, ctx: Ctx, out: &mut String) -> Option<()> {
    let ctx = ctx.nested()?;
    match expr {
        Expr::FunctionCall { name, args }
            if matches!(name.as_str(), "StandardForm" | "TraditionalForm") && args.len() == 1 =>
        {
            let traditional = name == "TraditionalForm";
            return emit_expr(&args[0], Ctx { traditional, ..ctx }, out);
        }
        Expr::FunctionCall { name, args } if name == "RawBoxes" && args.len() == 1 => {
            let boxes = strip_number_precision_markers(&args[0]);
            return emit_box(&boxes, ctx, out);
        }
        Expr::FunctionCall { name, args } if name == "DisplayForm" && args.len() == 1 => {
            let boxes =
                strip_number_precision_markers(&display_form_boxes_in(&args[0], ctx.traditional));
            return emit_box(&boxes, ctx, out);
        }
        Expr::FunctionCall { name, args } if name == "FormBox" && !args.is_empty() => {
            let traditional = args
                .get(1)
                .is_some_and(|a| matches!(a, Expr::Identifier(s) if s == "TraditionalForm"));
            let boxes = strip_number_precision_markers(&args[0]);
            return emit_box(&boxes, Ctx { traditional, ..ctx }, out);
        }
        Expr::FunctionCall { name, args } if name == "Highlighted" && !args.is_empty() => {
            let mut body = String::new();
            emit_expr(&args[0], ctx, &mut body)?;
            let mut style = String::new();
            for opt in &args[1..] {
                let (k, v) = option_pair(opt)?;
                if k == "Background" {
                    let (r, g, b) = parse_color(v)?;
                    let _ = write!(style, "background:rgb({r},{g},{b});");
                    if let Some(fg) = contrast_color(r, g, b) {
                        let _ = write!(style, "color:{fg};");
                    }
                } else {
                    return None;
                }
            }
            out.push_str("<mrow class=\"wm-hl\"");
            if !style.is_empty() {
                let _ = write!(out, " style=\"{style}\"");
            }
            out.push('>');
            out.push_str(&body);
            out.push_str("</mrow>");
            return Some(());
        }
        Expr::FunctionCall { name, args } if name == "Grid" && args.len() > 1 => {
            out.push_str(&emit_grid_expr(args, ctx)?);
            return Some(());
        }
        Expr::FunctionCall { name, args } if name == "TableForm" && !args.is_empty() => {
            out.push_str(&emit_table_form_expr(args, ctx)?);
            return Some(());
        }
        Expr::FunctionCall { name, args } if name == "Row" && (1..=2).contains(&args.len()) => {
            if let Expr::List(items) = &args[0] {
                let sep = args.get(1);
                out.push_str("<mrow>");
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        if let Some(sep_expr) = sep {
                            emit_expr(sep_expr, ctx, out)?;
                        }
                    }
                    emit_expr(item, ctx, out)?;
                }
                out.push_str("</mrow>");
                return Some(());
            }
        }
        Expr::FunctionCall { name, args } if name == "Column" && (1..=2).contains(&args.len()) => {
            if let Expr::List(items) = &args[0] {
                let align = match args.get(1) {
                    Some(opt) => {
                        let v = option_pair(opt)
                            .filter(|(k, _)| *k == "Alignment")
                            .map(|(_, v)| v)
                            .unwrap_or(opt);
                        parse_align_spec(v)?
                    }
                    None => AlignSpec::Uniform("center"),
                };
                out.push_str("<mtable class=\"wm-col\">");
                for item in items.iter() {
                    out.push_str("<mtr>");
                    out.push_str(mtd_open_tag(Some(align.for_col(0))));
                    emit_expr(item, ctx, out)?;
                    out.push_str("</mtd></mtr>");
                }
                out.push_str("</mtable>");
                return Some(());
            }
        }
        Expr::FunctionCall { name, args } if name == "BaseForm" && args.len() == 2 => {
            if let Some(formatted) = emit_base_form(&args[0], &args[1], ctx) {
                out.push_str(&formatted);
                return Some(());
            }
        }
        Expr::FunctionCall { name, args } if name == "Framed" && !args.is_empty() => {
            let style = parse_frame_opts(&args[1..], true)?;
            let mut body = String::new();
            emit_expr(&args[0], ctx, &mut body)?;
            out.push_str("<mrow class=\"wm-frame\"");
            if !style.is_empty() {
                let _ = write!(out, " style=\"{style}\"");
            }
            out.push('>');
            out.push_str(&body);
            out.push_str("</mrow>");
            return Some(());
        }
        Expr::List(items) if items.iter().any(needs_direct_emit) => {
            out.push_str("<mrow><mo stretchy=\"false\" lspace=\"0\" rspace=\"0\">{</mo>");
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str("<mo lspace=\"0\" rspace=\"0.28em\">,</mo>");
                }
                emit_expr(item, ctx, out)?;
            }
            out.push_str("<mo stretchy=\"false\" lspace=\"0\" rspace=\"0\">}</mo></mrow>");
            return Some(());
        }
        _ => {}
    }

    let boxes = if ctx.traditional {
        expr_to_box_form_traditional(expr)
    } else {
        expr_to_box_form(expr)
    };
    let boxes = strip_number_precision_markers(&boxes);
    emit_box(&boxes, ctx, out)
}

fn needs_direct_emit(expr: &Expr) -> bool {
    contains_container_head(expr)
        || match expr {
            Expr::FunctionCall { name, args } if name == "BaseForm" && args.len() == 2 => true,
            Expr::List(items) => items.iter().any(needs_direct_emit),
            _ => false,
        }
}

fn emit_base_form(value: &Expr, base_expr: &Expr, ctx: Ctx) -> Option<String> {
    let ctx = ctx.nested()?;
    let Expr::Integer(base) = base_expr else {
        return None;
    };
    let base = *base;
    if !(2..=36).contains(&base) {
        return None;
    }
    if let Expr::List(items) = value {
        let mut out = String::from("<mrow><mo stretchy=\"false\" lspace=\"0\" rspace=\"0\">{</mo>");
        for (i, item) in items.iter().enumerate() {
            if i > 0 {
                out.push_str("<mo lspace=\"0\" rspace=\"0.28em\">,</mo>");
            }
            out.push_str(&emit_base_form(item, base_expr, ctx)?);
        }
        out.push_str("<mo stretchy=\"false\" lspace=\"0\" rspace=\"0\">}</mo></mrow>");
        return Some(out);
    }
    let (neg, digits) = format_base_form_digits(value, base)?;
    let mut out = String::new();
    if base == 10 {
        if neg {
            let _ = write!(
                out,
                "<mrow><mo form=\"prefix\" lspace=\"0\" rspace=\"0\">\u{2212}</mo><mn>{digits}</mn></mrow>"
            );
        } else {
            let _ = write!(out, "<mn>{digits}</mn>");
        }
    } else if neg {
        let _ = write!(
            out,
            "<mrow><mo form=\"prefix\" lspace=\"0\" rspace=\"0\">\u{2212}</mo><msub><mrow><mn>{digits}</mn></mrow><mrow><mn>{base}</mn></mrow></msub></mrow>"
        );
    } else {
        let _ = write!(
            out,
            "<msub><mrow><mn>{digits}</mn></mrow><mrow><mn>{base}</mn></mrow></msub>"
        );
    }
    Some(out)
}

fn emit_grid_expr(args: &[Expr], ctx: Ctx) -> Option<String> {
    let Expr::List(rows) = &args[0] else {
        return None;
    };
    if rows.is_empty() {
        return Some("<mtable class=\"wm-grid\"></mtable>".to_string());
    }
    let mut frame_all = false;
    let mut frame_outer = false;
    let mut inner_dividers = false;
    let mut align = AlignSpec::Uniform("center");
    let mut style = String::new();
    let mut bg_rgb = None;
    for opt in &args[1..] {
        let (k, v) = option_pair(opt)?;
        match k {
            "Frame" => match v {
                Expr::Identifier(s) if s == "All" => frame_all = true,
                Expr::Identifier(s) if s == "True" => frame_outer = true,
                Expr::Identifier(s) if matches!(s.as_str(), "None" | "False") => {}
                _ => return None,
            },
            "Dividers" => match v {
                Expr::Identifier(s) if s == "All" => frame_all = true,
                Expr::Identifier(s) if matches!(s.as_str(), "Center" | "True") => {
                    inner_dividers = true;
                }
                Expr::Identifier(s) if matches!(s.as_str(), "None" | "False") => {}
                _ => return None,
            },
            "Alignment" => align = parse_align_spec(v)?,
            "Background" => {
                let (r, g, b) = parse_color(v)?;
                let _ = write!(style, "background:rgb({r},{g},{b});");
                bg_rgb = Some((r, g, b));
            }
            "FrameStyle" => {
                let (r, g, b) = parse_color(v)?;
                let _ = write!(style, "--wm-border:rgb({r},{g},{b});");
            }
            _ => return None,
        }
    }
    if let Some((r, g, b)) = bg_rgb {
        if let Some(fg) = contrast_color(r, g, b) {
            let _ = write!(style, "color:{fg};");
        }
    }
    let mut cls = String::from("wm-grid");
    if frame_all {
        cls.push_str(" wm-grid-all");
    } else {
        if frame_outer {
            cls.push_str(" wm-grid-frame");
        }
        if inner_dividers {
            cls.push_str(" wm-grid-dividers");
        }
    }
    let mut out = format!("<mtable class=\"{cls}\"");
    if !style.is_empty() {
        let _ = write!(out, " style=\"{style}\"");
    }
    out.push('>');
    for row in rows.iter() {
        out.push_str("<mtr>");
        match row {
            Expr::List(cells) => {
                for (ci, cell) in cells.iter().enumerate() {
                    out.push_str(mtd_open_tag(Some(align.for_col(ci))));
                    emit_expr(cell, ctx, &mut out)?;
                    out.push_str("</mtd>");
                }
            }
            single => {
                out.push_str(mtd_open_tag(Some(align.for_col(0))));
                emit_expr(single, ctx, &mut out)?;
                out.push_str("</mtd>");
            }
        }
        out.push_str("</mtr>");
    }
    out.push_str("</mtable>");
    Some(out)
}

fn emit_table_form_expr(args: &[Expr], ctx: Ctx) -> Option<String> {
    let Expr::List(rows) = &args[0] else {
        return None;
    };
    let mut row_heads: Option<&[Expr]> = None;
    let mut col_heads: Option<&[Expr]> = None;
    for opt in &args[1..] {
        let (k, v) = option_pair(opt)?;
        if k != "TableHeadings" {
            return None;
        }
        let Expr::List(pair) = v else {
            return None;
        };
        if let Some(Expr::List(rh)) = pair.first() {
            row_heads = Some(rh.as_slice());
        } else if pair
            .first()
            .is_some_and(|e| !matches!(e, Expr::Identifier(s) if s == "None"))
        {
            return None;
        }
        if let Some(Expr::List(ch)) = pair.get(1) {
            col_heads = Some(ch.as_slice());
        } else if pair
            .get(1)
            .is_some_and(|e| !matches!(e, Expr::Identifier(s) if s == "None"))
        {
            return None;
        }
    }
    let mut out = String::from("<mtable class=\"wm-grid wm-table\">");
    if let Some(ch) = col_heads {
        out.push_str("<mtr class=\"wm-th-row\">");
        if row_heads.is_some() {
            out.push_str("<mtd class=\"wm-th-col\"></mtd>");
        }
        for head in ch {
            out.push_str("<mtd>");
            emit_expr(head, ctx, &mut out)?;
            out.push_str("</mtd>");
        }
        out.push_str("</mtr>");
    }
    for (ri, row) in rows.iter().enumerate() {
        out.push_str("<mtr>");
        if let Some(rh) = row_heads {
            out.push_str("<mtd class=\"wm-th-col\">");
            if let Some(label) = rh.get(ri) {
                emit_expr(label, ctx, &mut out)?;
            }
            out.push_str("</mtd>");
        }
        match row {
            Expr::List(cells) => {
                for cell in cells.iter() {
                    out.push_str("<mtd>");
                    emit_expr(cell, ctx, &mut out)?;
                    out.push_str("</mtd>");
                }
            }
            single => {
                out.push_str("<mtd>");
                emit_expr(single, ctx, &mut out)?;
                out.push_str("</mtd>");
            }
        }
        out.push_str("</mtr>");
    }
    out.push_str("</mtable>");
    Some(out)
}
