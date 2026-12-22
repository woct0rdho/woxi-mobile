//! Registry and async resampling protocol (`plot3d_resample`, `plot3d_release`) for interactive 3D plots.

use std::cell::RefCell;
use std::collections::VecDeque;

use serde_json::Value;
use woxi::syntax::Expr;

use super::options::{head_caps, HeadCaps, ResampleMode};
use super::{extract_geometry_for_resample, ResampleParams};
use crate::expr_opts::{option_pair, unwrap_assignment};
use crate::json::{
    field_handle, field_number, json_array, json_object, json_range, reply_error, reply_ok,
};
use crate::plot::expr::for_each_child;

const MAX_HANDLES: usize = 32;

#[derive(Clone)]
pub(super) struct Registered3D {
    id: u64,
    head: String,
    call: Expr,
    box_ratios: [f64; 3],
    boundary_off: bool,
    boundary_color: Option<[u8; 4]>,
    mode: ResampleMode,
}

#[derive(Default)]
struct Registry {
    next_id: u64,
    entries: VecDeque<Registered3D>,
}

thread_local! {
    static REGISTRY: RefCell<Registry> = RefCell::new(Registry::default());
}

pub(crate) fn clear_3d_views() {
    REGISTRY.with(|r| r.borrow_mut().entries.clear());
}

fn is_resample_safe(expr: &Expr) -> bool {
    let mut safe = true;
    fn check(e: &Expr, safe: &mut bool) {
        if !*safe {
            return;
        }
        if let Expr::FunctionCall { name, .. } = e {
            if matches!(
                name.as_str(),
                "Set"
                    | "SetDelayed"
                    | "UpSet"
                    | "UpSetDelayed"
                    | "TagSet"
                    | "TagSetDelayed"
                    | "Unset"
                    | "Clear"
                    | "ClearAll"
                    | "Increment"
                    | "Decrement"
                    | "PreIncrement"
                    | "PreDecrement"
                    | "AddTo"
                    | "SubtractFrom"
                    | "TimesBy"
                    | "DivideBy"
                    | "AppendTo"
                    | "PrependTo"
                    | "Print"
                    | "Echo"
                    | "RandomReal"
                    | "RandomInteger"
                    | "RandomComplex"
                    | "RandomChoice"
                    | "RandomSample"
                    | "SeedRandom"
                    | "Import"
                    | "Export"
            ) {
                *safe = false;
                return;
            }
        }
        for_each_child(e, &mut |child| check(child, safe));
    }
    check(expr, &mut safe);
    safe
}

pub(super) fn register_3d(
    head: &str,
    call: &Expr,
    caps: HeadCaps,
    box_ratios: [f64; 3],
    boundary_off: bool,
    boundary_color: Option<[u8; 4]>,
) -> Option<(u64, ResampleMode)> {
    let mode = caps.resample_mode;
    if mode == ResampleMode::None {
        return None;
    }
    let body = unwrap_assignment(call);
    if !is_resample_safe(body) {
        return None;
    }
    // Verify the expected iterators exist as `{sym, lo, hi}` before claiming resamplability.
    let Expr::FunctionCall { args, .. } = body else {
        return None;
    };
    let required_iters = match mode {
        ResampleMode::Domain2D => 2,
        ResampleMode::Domain3D => 3,
        ResampleMode::Densify => 2,
        ResampleMode::None => return None,
    };
    for i in 1..=required_iters {
        let Some(Expr::List(it)) = args.get(i) else {
            return None;
        };
        if it.len() != 3 || !matches!(it.first(), Some(Expr::Identifier(_))) {
            return None;
        }
    }

    let id = REGISTRY.with(|reg| {
        let mut reg = reg.borrow_mut();
        reg.next_id += 1;
        let id = reg.next_id;
        if reg.entries.len() >= MAX_HANDLES {
            reg.entries.pop_front();
        }
        reg.entries.push_back(Registered3D {
            id,
            head: head.to_string(),
            call: body.clone(),
            box_ratios,
            boundary_off,
            boundary_color,
            mode,
        });
        id
    });
    Some((id, mode))
}

fn lookup(id: u64) -> Option<Registered3D> {
    REGISTRY.with(|reg| {
        let mut reg = reg.borrow_mut();
        let pos = reg.entries.iter().position(|e| e.id == id)?;
        let item = reg.entries.remove(pos)?;
        reg.entries.push_back(item.clone());
        Some(item)
    })
}

fn release(id: u64) {
    REGISTRY.with(|reg| {
        let mut reg = reg.borrow_mut();
        if let Some(pos) = reg.entries.iter().position(|e| e.id == id) {
            reg.entries.remove(pos);
        }
    });
}

fn opt_rule(name: &str, value: Expr) -> Expr {
    Expr::Rule {
        pattern: Box::new(Expr::Identifier(name.to_string())),
        replacement: Box::new(value),
    }
}

fn replace_iter(iter: &Expr, lo: f64, hi: f64) -> Expr {
    if let Expr::List(items) = iter {
        if items.len() == 3 {
            return Expr::List(vec![items[0].clone(), Expr::Real(lo), Expr::Real(hi)].into());
        }
    }
    iter.clone()
}

fn rewrite_call(
    entry: &Registered3D,
    ranges: [(f64, f64); 3],
    points: Option<usize>,
) -> Option<Expr> {
    let Expr::FunctionCall { name, args } = &entry.call else {
        return None;
    };
    let mut new_args: Vec<Expr> = Vec::with_capacity(args.len() + 3);
    let drop_opt = |expr: &Expr, names: &[&str]| -> bool {
        option_pair(expr).is_some_and(|(k, _)| names.contains(&k))
    };

    match entry.mode {
        ResampleMode::Domain2D => {
            if args.len() < 3 {
                return None;
            }
            new_args.push(args[0].clone());
            new_args.push(replace_iter(&args[1], ranges[0].0, ranges[0].1));
            new_args.push(replace_iter(&args[2], ranges[1].0, ranges[1].1));
            for arg in &args[3..] {
                if !drop_opt(arg, &["PlotRange", "PlotRangePadding"]) {
                    new_args.push(arg.clone());
                }
            }
            // Keep Z unclipped by Woxi (`All`) so fragment clipping respects the user's live Z view.
            let pr = Expr::List(
                vec![
                    Expr::List(vec![Expr::Real(ranges[0].0), Expr::Real(ranges[0].1)].into()),
                    Expr::List(vec![Expr::Real(ranges[1].0), Expr::Real(ranges[1].1)].into()),
                    Expr::Identifier("All".to_string()),
                ]
                .into(),
            );
            new_args.push(opt_rule("PlotRange", pr));
            new_args.push(opt_rule(
                "PlotRangePadding",
                Expr::Identifier("None".to_string()),
            ));
        }
        ResampleMode::Domain3D => {
            if args.len() < 4 {
                return None;
            }
            new_args.push(args[0].clone());
            new_args.push(replace_iter(&args[1], ranges[0].0, ranges[0].1));
            new_args.push(replace_iter(&args[2], ranges[1].0, ranges[1].1));
            new_args.push(replace_iter(&args[3], ranges[2].0, ranges[2].1));
            let drop_pp = points.is_some();
            for arg in &args[4..] {
                if drop_opt(arg, &["PlotRangePadding"])
                    || (drop_pp && drop_opt(arg, &["PlotPoints"]))
                {
                    continue;
                }
                new_args.push(arg.clone());
            }
            if let Some(pp) = points {
                let clamped = pp.clamp(12, 40) as i128;
                new_args.push(opt_rule("PlotPoints", Expr::Integer(clamped)));
            }
            new_args.push(opt_rule(
                "PlotRangePadding",
                Expr::Identifier("None".to_string()),
            ));
        }
        ResampleMode::Densify => {
            if args.len() < 3 {
                return None;
            }
            for arg in args.iter() {
                if !drop_opt(arg, &["PlotPoints"]) {
                    new_args.push(arg.clone());
                }
            }
            let pp = points.unwrap_or(80).clamp(30, 100) as i128;
            new_args.push(opt_rule("PlotPoints", Expr::Integer(pp)));
        }
        ResampleMode::None => return None,
    }

    Some(Expr::FunctionCall {
        name: name.clone(),
        args: new_args.into(),
    })
}

fn parse_ranges3(request: &Value) -> Option<[(f64, f64); 3]> {
    let content = request.get("content").unwrap_or(request);
    let arr = content.get("ranges")?.as_array()?;
    if arr.len() != 3 {
        return None;
    }
    let mut out = [(0.0, 0.0); 3];
    for (k, item) in arr.iter().enumerate() {
        let pair = item.as_array()?;
        if pair.len() != 2 {
            return None;
        }
        let lo = pair[0].as_f64()?;
        let hi = pair[1].as_f64()?;
        if !lo.is_finite() || !hi.is_finite() || hi <= lo {
            return None;
        }
        out[k] = (lo, hi);
    }
    Some(out)
}

/// Handles `plot3d_resample` and `plot3d_release` on the shared plot-interaction channel.
pub(crate) fn handle_plot3d_request(msg_type: &str, request: &Value) -> Option<String> {
    match msg_type {
        "plot3d_release" => {
            if let Some(id) = field_handle(request) {
                release(id);
            }
            Some(reply_ok(msg_type, "{}"))
        }
        "plot3d_resample" => {
            let Some(id) = field_handle(request) else {
                return Some(reply_error(msg_type, "BadRequest", "handle is required"));
            };
            let Some(entry) = lookup(id) else {
                return Some(reply_error(
                    msg_type,
                    "ExpiredHandle",
                    "3D plot handle expired",
                ));
            };
            let Some(ranges) = parse_ranges3(request) else {
                return Some(reply_error(
                    msg_type,
                    "BadRequest",
                    "valid 3-axis ranges are required",
                ));
            };
            let points = field_number(request, "points")
                .filter(|v| v.is_finite() && *v > 0.0)
                .map(|v| v.round() as usize);

            let Some(rewritten) = rewrite_call(&entry, ranges, points) else {
                return Some(reply_error(msg_type, "Unsupported", "cannot rewrite call"));
            };
            let Ok(evaluated) = woxi::evaluator::evaluate_expr_to_expr(&rewritten) else {
                return Some(reply_error(msg_type, "EvalFailed", "3D resample failed"));
            };
            let caps = head_caps(&entry.head, Some(&rewritten));
            let Some((packed, coverage)) = extract_geometry_for_resample(
                &evaluated,
                ResampleParams {
                    head: &entry.head,
                    caps,
                    target_ranges: ranges,
                    box_ratios: entry.box_ratios,
                    boundary_off: entry.boundary_off,
                    boundary_color: entry.boundary_color,
                },
            ) else {
                return Some(reply_error(
                    msg_type,
                    "EmptyScene",
                    "3D resample produced no extractable geometry",
                ));
            };
            let coverage_json = json_array(coverage.iter().map(|r| json_range(*r)));
            let body = json_object(&[
                ("id", Some(id.to_string())),
                ("origin", Some(packed.origin)),
                ("scale", Some(packed.scale)),
                ("coverage", Some(coverage_json)),
                ("mesh", Some(packed.mesh)),
                ("lines", Some(packed.lines)),
                ("inst", packed.inst),
            ]);
            Some(reply_ok(msg_type, &body))
        }
        _ => None,
    }
}
