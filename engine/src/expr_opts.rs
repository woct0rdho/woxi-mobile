//! Shared pure AST helpers for 2D (`plot`) and 3D (`scene3d`) option/expression parsing.
//!
//! All evaluation here is side-effect-free (no calls into Woxi's live evaluator), so
//! inspecting options or iterators after evaluation can never mutate user state or `%`.

use woxi::syntax::{BinaryOperator, Expr, UnaryOperator};

/// Unwraps a `Rule` or `RuleDelayed` whose left-hand side is an identifier or string.
pub(crate) fn option_pair(expr: &Expr) -> Option<(&str, &Expr)> {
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

/// Flattens nested `{Rule[...], ...}` option lists into `out` in source order.
pub(crate) fn collect_options<'a>(expr: &'a Expr, out: &mut Vec<&'a Expr>) {
    match expr {
        Expr::Rule { .. } | Expr::RuleDelayed { .. } => out.push(expr),
        Expr::List(items) => {
            for item in items {
                collect_options(item, out);
            }
        }
        _ => {}
    }
}

/// Pure side-effect-free real evaluation of constant numeric expressions (integers, reals,
/// big floats, `Pi`, `E`, `GoldenRatio`, `Degree`, unary +/-, `+ - * / ^`, `Rational`, `Sqrt`).
pub(crate) fn eval_real(expr: &Expr) -> Option<f64> {
    let value = match expr {
        Expr::Integer(n) => *n as f64,
        Expr::Real(n) => *n,
        Expr::BigFloat(digits, _) => digits.parse::<f64>().ok()?,
        Expr::Identifier(name) => match name.as_str() {
            "Pi" => std::f64::consts::PI,
            "E" => std::f64::consts::E,
            "GoldenRatio" => (1.0 + 5.0_f64.sqrt()) / 2.0,
            "Degree" => std::f64::consts::PI / 180.0,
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
            "Sqrt" if args.len() == 1 => eval_real(&args[0])?.sqrt(),
            "Sin" if args.len() == 1 => eval_real(&args[0])?.sin(),
            "Cos" if args.len() == 1 => eval_real(&args[0])?.cos(),
            "Tan" if args.len() == 1 => eval_real(&args[0])?.tan(),
            "Abs" if args.len() == 1 => eval_real(&args[0])?.abs(),
            "N" if args.len() == 1 => eval_real(&args[0])?,
            _ => return None,
        },
        _ => return None,
    };
    value.is_finite().then_some(value)
}

pub(crate) fn is_empty_opt(expr: &Expr) -> bool {
    match expr {
        Expr::Identifier(name) => name == "None" || name == "False",
        Expr::List(items) => items.is_empty(),
        _ => false,
    }
}

pub(crate) fn is_automatic(expr: &Expr) -> bool {
    matches!(expr, Expr::Identifier(name) if name == "Automatic")
}

pub(crate) fn is_true(expr: &Expr) -> bool {
    matches!(expr, Expr::Identifier(name) if name == "True")
}

/// Unwraps top-level `p = expr` or `p := expr` (when `p` is a plain symbol) so re-running
/// or inspecting the plot call never sees `Set` as the head or overwrites `p`.
pub(crate) fn unwrap_assignment(mut expr: &Expr) -> &Expr {
    while let Expr::FunctionCall { name, args } = expr {
        if (name == "Set" || name == "SetDelayed")
            && matches!(args.first(), Some(Expr::Identifier(_)))
        {
            if let Some(rhs) = args.get(1) {
                expr = rhs;
                continue;
            }
        }
        break;
    }
    expr
}

/// Parses the last non-empty statement of `source` into an `Expr` without evaluating.
pub(crate) fn last_statement_expr(source: &str) -> Option<Expr> {
    let last = woxi::split_into_statements(source)
        .into_iter()
        .rev()
        .find(|part| !part.trim().is_empty())?;
    woxi::syntax::string_to_expr(last.trim()).ok()
}
