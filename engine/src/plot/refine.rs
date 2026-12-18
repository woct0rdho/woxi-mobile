//! Boundary, pole, and cusp refinement for 1D curve plots.
//!
//! Woxi 0.5.0's `adaptive_sample` (`woxi/src/functions/plot.rs`) refines up to
//! `MaxRecursion` halvings (default 6, so `dx >= step / 64`), skips `visible_y` when a y
//! scaling function (`LogPlot`) is active, and only runs `resolve_steep_crossings` on
//! opposite-sign linear poles. On log plots, vertical asymptotes, and vertical-tangent
//! domain boundaries (`LogPlot[Sin[x]]`, `LogPlot[Abs[Sin[x]]]`, `Plot[Log[x]]`,
//! `Plot[1/x]`, `Plot[ArcSin[x]]`), panning or zooming reveals premature truncation where
//! branches disconnect from the frame or axis.
//!
//! The core routine [`refine_curve_points`] operates purely on data-space `(f64, f64)`
//! points and an `FnMut(f64) -> f64` evaluator, with no dependency on `PlotSource`, JSON,
//! or Android plumbing, so it can later be proposed upstream directly inside Woxi's
//! `adaptive_sample`.

use super::frame::{automatic_exclusions_enabled, plot_source_mut, DrawSpace};
use super::sample::{one_axis_curve_bodies, PlotCall};
use woxi::syntax::{Expr, SeriesFilling};

/// Maximum number of boundary/pole/cusp brackets refined per series, keeping highly
/// oscillatory inputs (`LogPlot[Sin[1000 x]]`) bounded.
const MAX_BRACKETS: usize = 24;
/// Hard cap on function evaluations per series across all refinement passes.
const MAX_EVALS: usize = 1000;
/// Maximum bisection steps for a `valid <-> invalid` domain boundary.
const MAX_BISECT_STEPS: usize = 64;
/// Maximum bisection steps for an opposite-sign pole.
const MAX_POLE_STEPS: usize = 48;
/// Maximum golden-section narrowing steps for a same-sign cusp/pole.
const MAX_GOLDEN_STEPS: usize = 64;
const GOLDEN_RATIO: f64 = 0.618_033_988_749_894_9;
/// Refine features inside `view_x` padded by half a view on each side (in drawing space).
const ACTIVE_X_PAD: f64 = 0.5;
/// Push diverging branches this many view heights beyond `view_y` so small pans stay connected.
const TARGET_Y_PAD: f64 = 3.0;
/// On logarithmic y-axes, push downward plunges at least this many decades below `view_y.0`
/// so initial `LogPlot[Sin[x]]` / `LogPlot[x]` views pan deep without disconnecting.
const LOG_Y_EXTRA_DECADES: f64 = 10.0;

#[derive(Clone, Copy)]
pub(crate) struct RefineConfig {
    pub(crate) view_x: (f64, f64),
    pub(crate) view_y: (f64, f64),
    pub(crate) domain_x: Option<(f64, f64)>,
    pub(crate) log_x: bool,
    pub(crate) log_y: bool,
    pub(crate) split_poles: bool,
}

struct Budget<'a, F> {
    eval: &'a mut F,
    remaining: usize,
}

impl<F: FnMut(f64) -> f64> Budget<'_, F> {
    fn sample(&mut self, x: f64) -> Option<f64> {
        if self.remaining == 0 {
            return None;
        }
        self.remaining -= 1;
        Some((self.eval)(x))
    }
}

#[derive(Clone, Copy)]
struct Bounds {
    active_x: (f64, f64),
    view_y: (f64, f64),
    x_span: f64,
    y_span: f64,
    target_lo: f64,
    target_hi: f64,
}

fn in_active_x(dx: f64, bounds: Bounds) -> bool {
    dx >= bounds.active_x.0 && dx <= bounds.active_x.1
}

/// Bisects a `valid <-> invalid` boundary `(x_in, dy_in) <-> x_out` in drawing-x space until
/// the curve exits `[target_lo, target_hi]` in its current direction, converges to a finite
/// vertical-tangent endpoint (`ArcSin[x]`, `Sqrt[1 - x^2]`), or hits floating-point precision.
#[allow(clippy::too_many_arguments)]
fn bisect_boundary<F: FnMut(f64) -> f64>(
    mut x_in: f64,
    mut dx_in: f64,
    mut dy_in: f64,
    mut x_out: f64,
    mut dx_out: f64,
    draw: DrawSpace,
    bounds: Bounds,
    budget: &mut Budget<'_, F>,
    added: &mut Vec<(f64, f64)>,
) {
    for _ in 0..MAX_BISECT_STEPS {
        let scale = dx_in.abs().max(dx_out.abs());
        if (dx_out - dx_in).abs() <= 4.0 * f64::EPSILON * scale {
            break;
        }
        let dx_m = 0.5 * (dx_in + dx_out);
        let xm = draw.inv_x(dx_m);
        if !xm.is_finite() || xm == x_in || xm == x_out {
            break;
        }
        let Some(ym) = budget.sample(xm) else {
            break;
        };
        if let Some(dym) = draw.y(ym) {
            added.push((xm, ym));
            let cleared_lo = dym <= bounds.target_lo && dym <= dy_in;
            let cleared_hi = dym >= bounds.target_hi && dym >= dy_in;
            let converged_finite = (dx_out - dx_in).abs() < 1e-4 * bounds.x_span
                && (dym - dy_in).abs() < 2e-4 * bounds.y_span;
            x_in = xm;
            dx_in = dx_m;
            dy_in = dym;
            if cleared_lo || cleared_hi || converged_finite {
                break;
            }
        } else {
            x_out = xm;
            dx_out = dx_m;
        }
    }
}

/// Bisects a steeply plunging finite endpoint `[x_in, x_end]` (e.g. `LogPlot[Sin[x], {x, 0, 3 Pi}]`
/// where `Sin[3 * f64::PI] ≈ +3.7e-16 > 0`) after confirming the midpoint lies strictly between
/// `dy_in` and `dy_end` (continuous descent, not a step jump like `Floor[x]`).
#[allow(clippy::too_many_arguments)]
fn bisect_steep_endpoint<F: FnMut(f64) -> f64>(
    mut x_in: f64,
    mut dx_in: f64,
    mut dy_in: f64,
    x_end: f64,
    dx_end: f64,
    dy_end: f64,
    draw: DrawSpace,
    bounds: Bounds,
    budget: &mut Budget<'_, F>,
    added: &mut Vec<(f64, f64)>,
) {
    let descending = dy_end < dy_in;
    for _ in 0..MAX_BISECT_STEPS {
        if (descending && dy_in <= bounds.target_lo) || (!descending && dy_in >= bounds.target_hi) {
            break;
        }
        let scale = dx_in.abs().max(dx_end.abs());
        if (dx_end - dx_in).abs() <= 4.0 * f64::EPSILON * scale {
            break;
        }
        let dx_m = 0.5 * (dx_in + dx_end);
        let xm = draw.inv_x(dx_m);
        if !xm.is_finite() || xm == x_in || xm == x_end {
            break;
        }
        let Some(ym) = budget.sample(xm) else {
            break;
        };
        let Some(dym) = draw.y(ym) else {
            bisect_boundary(x_in, dx_in, dy_in, xm, dx_m, draw, bounds, budget, added);
            break;
        };
        added.push((xm, ym));
        let converged = (dx_end - dx_in).abs() < 1e-4 * bounds.x_span
            && (dym - dy_in).abs() < 2e-4 * bounds.y_span;
        x_in = xm;
        dx_in = dx_m;
        dy_in = dym;
        if converged {
            break;
        }
    }
}

/// Refines a confirmed opposite-sign pole between `(xa, dy_a)` and `(xb, dy_b)` until both
/// branches extend past `[target_lo, target_hi]`, inserting a `NaN` separator when `split_poles`.
#[allow(clippy::too_many_arguments)]
fn bisect_pole<F: FnMut(f64) -> f64>(
    mut xa: f64,
    mut dx_a: f64,
    mut dy_a: f64,
    mut xb: f64,
    mut dx_b: f64,
    mut dy_b: f64,
    draw: DrawSpace,
    bounds: Bounds,
    split_poles: bool,
    budget: &mut Budget<'_, F>,
    added: &mut Vec<(f64, f64)>,
) {
    let left_goes_down = dy_a < dy_b;
    for _ in 0..MAX_POLE_STEPS {
        let cleared = if left_goes_down {
            dy_a <= bounds.target_lo && dy_b >= bounds.target_hi
        } else {
            dy_a >= bounds.target_hi && dy_b <= bounds.target_lo
        };
        if cleared {
            break;
        }
        let scale = dx_a.abs().max(dx_b.abs());
        if (dx_b - dx_a).abs() <= 4.0 * f64::EPSILON * scale {
            break;
        }
        let dx_m = 0.5 * (dx_a + dx_b);
        let xm = draw.inv_x(dx_m);
        if !xm.is_finite() || xm == xa || xm == xb {
            break;
        }
        let Some(ym) = budget.sample(xm) else {
            break;
        };
        let Some(dym) = draw.y(ym) else {
            if split_poles {
                added.push((xm, f64::NAN));
            }
            bisect_boundary(xa, dx_a, dy_a, xm, dx_m, draw, bounds, budget, added);
            bisect_boundary(xb, dx_b, dy_b, xm, dx_m, draw, bounds, budget, added);
            return;
        };
        added.push((xm, ym));
        if left_goes_down {
            if dym <= dy_a {
                xa = xm;
                dx_a = dx_m;
                dy_a = dym;
            } else if dym >= dy_b {
                xb = xm;
                dx_b = dx_m;
                dy_b = dym;
            } else {
                break;
            }
        } else if dym >= dy_a {
            xa = xm;
            dx_a = dx_m;
            dy_a = dym;
        } else if dym <= dy_b {
            xb = xm;
            dx_b = dx_m;
            dy_b = dym;
        } else {
            break;
        }
    }
    if split_poles {
        let opposite = (dy_a < bounds.view_y.0 && dy_b > bounds.view_y.1)
            || (dy_a > bounds.view_y.1 && dy_b < bounds.view_y.0);
        if opposite && (dy_b - dy_a).abs() > 2.0 * bounds.y_span {
            let mid_x = draw.inv_x(0.5 * (dx_a + dx_b));
            if mid_x.is_finite() {
                added.push((mid_x, f64::NAN));
            }
        }
    }
}

/// Golden-section narrowing on a sharp same-sign local extremum `[a, b]` (e.g.
/// `LogPlot[Abs[Sin[x]]]`, `Plot[Log[Abs[x]]]`, `Plot[1/x^2]`). Records both sides of the
/// bracket so both descending and ascending flanks stay densely populated, delegates to
/// [`bisect_boundary`] if an evaluation hits an invalid value, and stops cleanly when a smooth
/// bottom (`Log[x^2 + 10^-6]`) flattens out.
#[allow(clippy::too_many_arguments)]
fn refine_cusp<F: FnMut(f64) -> f64>(
    mut a: f64,
    mut xa: f64,
    mut dy_a: f64,
    mut b: f64,
    mut xb: f64,
    mut dy_b: f64,
    seek_min: bool,
    draw: DrawSpace,
    bounds: Bounds,
    split_poles: bool,
    budget: &mut Budget<'_, F>,
    added: &mut Vec<(f64, f64)>,
) {
    let mut c = b - GOLDEN_RATIO * (b - a);
    let mut d = a + GOLDEN_RATIO * (b - a);
    let mut xc = draw.inv_x(c);
    let mut xd = draw.inv_x(d);
    let Some(yc) = budget.sample(xc) else {
        return;
    };
    let Some(mut dy_c) = draw.y(yc) else {
        if split_poles {
            added.push((xc, f64::NAN));
        }
        bisect_boundary(xa, a, dy_a, xc, c, draw, bounds, budget, added);
        bisect_boundary(xb, b, dy_b, xc, c, draw, bounds, budget, added);
        return;
    };
    added.push((xc, yc));

    let Some(yd) = budget.sample(xd) else {
        return;
    };
    let Some(mut dy_d) = draw.y(yd) else {
        if split_poles {
            added.push((xd, f64::NAN));
        }
        bisect_boundary(xc, c, dy_c, xd, d, draw, bounds, budget, added);
        bisect_boundary(xb, b, dy_b, xd, d, draw, bounds, budget, added);
        return;
    };
    added.push((xd, yd));

    let mut best = if seek_min {
        dy_c.min(dy_d)
    } else {
        dy_c.max(dy_d)
    };

    for _ in 0..MAX_GOLDEN_STEPS {
        if (seek_min && best <= bounds.target_lo) || (!seek_min && best >= bounds.target_hi) {
            break;
        }
        let scale = a.abs().max(b.abs());
        if (b - a) <= 4.0 * f64::EPSILON * scale {
            break;
        }
        let go_left = if seek_min { dy_c < dy_d } else { dy_c > dy_d };
        let candidate_dy = if go_left {
            b = d;
            xb = xd;
            dy_b = dy_d;
            d = c;
            xd = xc;
            dy_d = dy_c;
            c = b - GOLDEN_RATIO * (b - a);
            xc = draw.inv_x(c);
            if !xc.is_finite() || xc == xa || xc == xd {
                break;
            }
            let Some(ym) = budget.sample(xc) else {
                break;
            };
            let Some(dym) = draw.y(ym) else {
                if split_poles {
                    added.push((xc, f64::NAN));
                }
                bisect_boundary(xa, a, dy_a, xc, c, draw, bounds, budget, added);
                bisect_boundary(xd, d, dy_d, xc, c, draw, bounds, budget, added);
                break;
            };
            added.push((xc, ym));
            dy_c = dym;
            dym
        } else {
            a = c;
            xa = xc;
            dy_a = dy_c;
            c = d;
            xc = xd;
            dy_c = dy_d;
            d = a + GOLDEN_RATIO * (b - a);
            xd = draw.inv_x(d);
            if !xd.is_finite() || xd == xc || xd == xb {
                break;
            }
            let Some(ym) = budget.sample(xd) else {
                break;
            };
            let Some(dym) = draw.y(ym) else {
                if split_poles {
                    added.push((xd, f64::NAN));
                }
                bisect_boundary(xc, c, dy_c, xd, d, draw, bounds, budget, added);
                bisect_boundary(xb, b, dy_b, xd, d, draw, bounds, budget, added);
                break;
            };
            added.push((xd, ym));
            dy_d = dym;
            dym
        };

        if (seek_min && candidate_dy < best) || (!seek_min && candidate_dy > best) {
            best = candidate_dy;
        }
        // Only declare convergence once BOTH ends of the shrinking bracket `[a, b]` flatten
        // within 0.1% of `best`: a lucky interior sample close to a cusp still leaves `a`/`b`
        // far above/below `best` until the bracket actually closes around it.
        let bracket_drop = (dy_a - best).abs().max((dy_b - best).abs());
        if bracket_drop < 1e-3 * bounds.y_span {
            break;
        }
    }
}

fn merge_sorted(points: &mut Vec<(f64, f64)>, added: &mut Vec<(f64, f64)>) {
    if added.is_empty() {
        return;
    }
    points.append(added);
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    points.dedup_by(|a, b| a.0 == b.0 && (a.1 == b.1 || (a.1.is_nan() && b.1.is_nan())));
}

/// Core upstream-portable refinement pass on one 1D curve series.
///
/// Refines:
/// - Domain endpoints (`[domain_x.0, first.0]`, `[last.0, domain_x.1]`) when Woxi's
///   endpoint inset leaves a plunge short of `view_y`.
/// - Interior `valid <-> invalid` boundaries (`LogPlot[Sin[x]]`, `Plot[Log[x]]`,
///   `Plot[ArcSin[x]]`, `Plot[Sqrt[1 - x^2]]`).
/// - Opposite-sign linear poles (`Plot[1/x]`, `Plot[Tan[x]]`, `Plot[Gamma[x]]`).
/// - Deep same-sign cusps/poles without `NaN` (`LogPlot[Abs[Sin[x]]]`,
///   `Plot[Log[Abs[x]]]`, `Plot[1/x^2]`).
/// - Visible-bend smoothing on newly refined chords inside `view_y` so steep hyperbolas and
///   log flanks remain sub-pixel smooth rather than polygonal.
///
/// Returns the number of points inserted.
pub(crate) fn refine_curve_points(
    points: &mut Vec<(f64, f64)>,
    cfg: RefineConfig,
    eval: &mut impl FnMut(f64) -> f64,
) -> usize {
    if points.len() < 2 {
        return 0;
    }
    let draw = DrawSpace {
        log_x: cfg.log_x,
        log_y: cfg.log_y,
    };
    let (Some(vx0), Some(vx1)) = (draw.x(cfg.view_x.0), draw.x(cfg.view_x.1)) else {
        return 0;
    };
    let (Some(vy0), Some(vy1)) = (draw.y(cfg.view_y.0), draw.y(cfg.view_y.1)) else {
        return 0;
    };
    let (vx0, vx1) = if vx0 <= vx1 { (vx0, vx1) } else { (vx1, vx0) };
    let (vy0, vy1) = if vy0 <= vy1 { (vy0, vy1) } else { (vy1, vy0) };
    let x_span = vx1 - vx0;
    let y_span = vy1 - vy0;
    if !x_span.is_finite() || !y_span.is_finite() || x_span <= 0.0 || y_span <= 0.0 {
        return 0;
    }
    let target_lo = if cfg.log_y {
        (vy0 - TARGET_Y_PAD * y_span).min(vy0 - LOG_Y_EXTRA_DECADES)
    } else {
        vy0 - TARGET_Y_PAD * y_span
    };
    let target_hi = vy1 + TARGET_Y_PAD * y_span;
    let bounds = Bounds {
        active_x: (vx0 - ACTIVE_X_PAD * x_span, vx1 + ACTIVE_X_PAD * x_span),
        view_y: (vy0, vy1),
        x_span,
        y_span,
        target_lo,
        target_hi,
    };

    let before_len = points.len();
    let mut added: Vec<(f64, f64)> = Vec::new();
    let mut brackets_used = 0usize;
    let mut budget = Budget {
        eval,
        remaining: MAX_EVALS,
    };

    // Domain-endpoint plunges hidden behind Woxi's `1e-6 * step` endpoint inset.
    if let Some((dom_lo, dom_hi)) = cfg.domain_x {
        let mut check_end = |sample_pt: (f64, f64), dom_end: f64| {
            if brackets_used >= MAX_BRACKETS {
                return;
            }
            let (Some((dx_in, dy_in)), Some(dx_end)) =
                (draw.point(sample_pt.0, sample_pt.1), draw.x(dom_end))
            else {
                return;
            };
            if !in_active_x(dx_in, bounds) {
                return;
            }
            let Some(y_end) = budget.sample(dom_end) else {
                return;
            };
            if let Some(dy_end) = draw.y(y_end) {
                if (dy_end - dy_in).abs() <= 1.5 * bounds.y_span {
                    return;
                }
                // Confirm continuous descent (not a step function jump such as `Floor[x]`).
                let dx_mid = 0.5 * (dx_in + dx_end);
                let x_mid = draw.inv_x(dx_mid);
                let Some(y_mid) = budget.sample(x_mid) else {
                    return;
                };
                if let Some(dy_mid) = draw.y(y_mid) {
                    let lo = dy_in.min(dy_end);
                    let hi = dy_in.max(dy_end);
                    if dy_mid > lo + 1e-6 * bounds.y_span && dy_mid < hi - 1e-6 * bounds.y_span {
                        brackets_used += 1;
                        added.push((x_mid, y_mid));
                        bisect_steep_endpoint(
                            x_mid,
                            dx_mid,
                            dy_mid,
                            dom_end,
                            dx_end,
                            dy_end,
                            draw,
                            bounds,
                            &mut budget,
                            &mut added,
                        );
                    }
                } else {
                    brackets_used += 1;
                    bisect_boundary(
                        sample_pt.0,
                        dx_in,
                        dy_in,
                        x_mid,
                        dx_mid,
                        draw,
                        bounds,
                        &mut budget,
                        &mut added,
                    );
                }
            } else {
                brackets_used += 1;
                bisect_boundary(
                    sample_pt.0,
                    dx_in,
                    dy_in,
                    dom_end,
                    dx_end,
                    draw,
                    bounds,
                    &mut budget,
                    &mut added,
                );
            }
        };
        if let Some(&first) = points.first() {
            if dom_lo < first.0 {
                check_end(first, dom_lo);
            }
        }
        if let Some(&last) = points.last() {
            if last.0 < dom_hi {
                check_end(last, dom_hi);
            }
        }
    }

    // Interior `valid <-> invalid` boundaries.
    for i in 0..points.len() - 1 {
        if brackets_used >= MAX_BRACKETS || budget.remaining == 0 {
            break;
        }
        let (x0, y0) = points[i];
        let (x1, y1) = points[i + 1];
        let p0 = draw.point(x0, y0);
        let p1 = draw.point(x1, y1);
        match (p0, p1) {
            (Some((dx_in, dy_in)), None) => {
                let Some(dx_out) = draw.x(x1) else {
                    continue;
                };
                if !in_active_x(dx_in, bounds) {
                    continue;
                }
                brackets_used += 1;
                bisect_boundary(
                    x0,
                    dx_in,
                    dy_in,
                    x1,
                    dx_out,
                    draw,
                    bounds,
                    &mut budget,
                    &mut added,
                );
            }
            (None, Some((dx_in, dy_in))) => {
                let Some(dx_out) = draw.x(x0) else {
                    continue;
                };
                if !in_active_x(dx_in, bounds) {
                    continue;
                }
                brackets_used += 1;
                bisect_boundary(
                    x1,
                    dx_in,
                    dy_in,
                    x0,
                    dx_out,
                    draw,
                    bounds,
                    &mut budget,
                    &mut added,
                );
            }
            _ => {}
        }
    }

    // Opposite-sign poles on linear y-axes.
    if !cfg.log_y && cfg.split_poles {
        for i in 0..points.len() - 1 {
            if brackets_used >= MAX_BRACKETS || budget.remaining == 0 {
                break;
            }
            let (x0, y0) = points[i];
            let (x1, y1) = points[i + 1];
            let (Some((dx0, dy0)), Some((dx1, dy1))) = (draw.point(x0, y0), draw.point(x1, y1))
            else {
                continue;
            };
            if !in_active_x(dx0, bounds) && !in_active_x(dx1, bounds) {
                continue;
            }
            if (dx1 - dx0) >= 0.15 * bounds.x_span || (dy1 - dy0).abs() <= 0.5 * bounds.y_span {
                continue;
            }
            let already_cleared = (dy0 <= bounds.target_lo && dy1 >= bounds.target_hi)
                || (dy0 >= bounds.target_hi && dy1 <= bounds.target_lo);
            if already_cleared {
                continue;
            }
            let dx_m = 0.5 * (dx0 + dx1);
            let xm = draw.inv_x(dx_m);
            if !xm.is_finite() || xm == x0 || xm == x1 {
                continue;
            }
            let Some(ym) = budget.sample(xm) else {
                break;
            };
            let Some(dym) = draw.y(ym) else {
                brackets_used += 1;
                added.push((xm, f64::NAN));
                bisect_boundary(
                    x0,
                    dx0,
                    dy0,
                    xm,
                    dx_m,
                    draw,
                    bounds,
                    &mut budget,
                    &mut added,
                );
                bisect_boundary(
                    x1,
                    dx1,
                    dy1,
                    xm,
                    dx_m,
                    draw,
                    bounds,
                    &mut budget,
                    &mut added,
                );
                continue;
            };
            let lo = dy0.min(dy1);
            let hi = dy0.max(dy1);
            // A pole sends the midpoint outside `[min(y0, y1), max(y0, y1)]`. A steep continuous
            // curve (`1000 x`) keeps it inside.
            if dym < lo || dym > hi {
                brackets_used += 1;
                added.push((xm, ym));
                let tighten_left = (dy0 < dy1 && dym < dy0) || (dy0 > dy1 && dym > dy0);
                if tighten_left {
                    bisect_pole(
                        xm,
                        dx_m,
                        dym,
                        x1,
                        dx1,
                        dy1,
                        draw,
                        bounds,
                        cfg.split_poles,
                        &mut budget,
                        &mut added,
                    );
                } else {
                    bisect_pole(
                        x0,
                        dx0,
                        dy0,
                        xm,
                        dx_m,
                        dym,
                        draw,
                        bounds,
                        cfg.split_poles,
                        &mut budget,
                        &mut added,
                    );
                }
            }
        }
    }

    // Deep same-sign cusps / poles without `NaN` (`LogPlot[Abs[Sin[x]]]`,
    // `Plot[Log[Abs[x]]]`, `Plot[1/x^2]`).
    let mut i = 1usize;
    while i + 1 < points.len() {
        if brackets_used >= MAX_BRACKETS || budget.remaining == 0 {
            break;
        }
        let Some((dx_c, dy_c)) = draw.point(points[i].0, points[i].1) else {
            i += 1;
            continue;
        };
        let mut r = i;
        while r + 1 < points.len() - 1 {
            if let Some((_, next_dy)) = draw.point(points[r + 1].0, points[r + 1].1) {
                if next_dy == dy_c {
                    r += 1;
                    continue;
                }
            }
            break;
        }
        let left_idx = i - 1;
        let right_idx = r + 1;
        i = r + 1;
        let (Some((dx_l, dy_l)), Some((dx_r, dy_r))) = (
            draw.point(points[left_idx].0, points[left_idx].1),
            draw.point(points[right_idx].0, points[right_idx].1),
        ) else {
            continue;
        };
        if !in_active_x(dx_c, bounds) || (dx_r - dx_l) >= 0.15 * bounds.x_span {
            continue;
        }
        let is_min = dy_l > dy_c && dy_r > dy_c;
        let is_max = dy_l < dy_c && dy_r < dy_c;
        if !is_min && !is_max {
            continue;
        }
        let drop = (dy_l - dy_c).abs().min((dy_r - dy_c).abs());
        if drop <= 0.05 * bounds.y_span {
            continue;
        }
        if (is_min && dy_c <= bounds.target_lo) || (is_max && dy_c >= bounds.target_hi) {
            continue;
        }
        brackets_used += 1;
        refine_cusp(
            dx_l,
            points[left_idx].0,
            dy_l,
            dx_r,
            points[right_idx].0,
            dy_r,
            is_min,
            draw,
            bounds,
            cfg.split_poles,
            &mut budget,
            &mut added,
        );
    }

    merge_sorted(points, &mut added);

    // Smooth steep visible chords overlapping `view_y` (e.g. a hyperbola flank
    // jumping from y=20 to y=1000, or `Log[x]` between Woxi's inset endpoint and its first
    // interior grid sample) so curves inside the viewport remain sub-pixel smooth.
    for _ in 0..6 {
        if budget.remaining == 0 {
            break;
        }
        for pair in points.windows(2) {
            if budget.remaining == 0 {
                break;
            }
            let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
            let (Some((dx0, dy0)), Some((dx1, dy1))) = (draw.point(x0, y0), draw.point(x1, y1))
            else {
                continue;
            };
            if !in_active_x(dx0, bounds) && !in_active_x(dx1, bounds) {
                continue;
            }
            if (dy0 > bounds.view_y.1 && dy1 > bounds.view_y.1)
                || (dy0 < bounds.view_y.0 && dy1 < bounds.view_y.0)
            {
                continue;
            }
            let step_y = (dy1 - dy0).abs();
            if step_y <= 0.10 * bounds.y_span || (dx1 - dx0) <= 1e-12 * bounds.x_span {
                continue;
            }
            let dx_m = 0.5 * (dx0 + dx1);
            let xm = draw.inv_x(dx_m);
            if !xm.is_finite() || xm == x0 || xm == x1 {
                continue;
            }
            let Some(ym) = budget.sample(xm) else {
                break;
            };
            let Some(dym) = draw.y(ym) else {
                continue;
            };
            let lo = dy0.min(dy1);
            let hi = dy0.max(dy1);
            // Require `dym` strictly between `dy0` and `dy1` (rejects step jumps like
            // `Floor[x]` with `Exclusions -> None` and opposite-sign poles) with visible bend.
            if dym > lo + 1e-9 * step_y
                && dym < hi - 1e-9 * step_y
                && (dym - 0.5 * (dy0 + dy1)).abs() > 0.002 * bounds.y_span
            {
                added.push((xm, ym));
            }
        }
        if added.is_empty() {
            break;
        }
        merge_sorted(points, &mut added);
    }

    points.len().saturating_sub(before_len)
}

fn direct_real(expr: &Expr) -> Option<f64> {
    match expr {
        Expr::Real(v) if v.is_finite() => Some(*v),
        Expr::Integer(n) => Some(*n as f64),
        Expr::BigFloat(s, _) => s.parse::<f64>().ok().filter(|v| v.is_finite()),
        Expr::FunctionCall { name, args } if name == "Complex" && args.len() == 2 => {
            let re = direct_real(&args[0])?;
            let im = direct_real(&args[1])?;
            (im.abs() <= 1e-12 * re.abs().max(1.0)).then_some(re)
        }
        _ => None,
    }
}

fn obviously_non_real(expr: &Expr) -> bool {
    match expr {
        Expr::Identifier(s) => matches!(
            s.as_str(),
            "Indeterminate" | "ComplexInfinity" | "Infinity" | "Null" | "None" | "True" | "False"
        ),
        Expr::FunctionCall { name, .. } => matches!(
            name.as_str(),
            "DirectedInfinity" | "Missing" | "ConditionalExpression"
        ),
        _ => false,
    }
}

fn expr_to_real(expr: &Expr) -> Option<f64> {
    if let Some(v) = direct_real(expr) {
        return Some(v);
    }
    if obviously_non_real(expr) {
        return None;
    }
    let numeric = Expr::FunctionCall {
        name: "N".to_string(),
        args: vec![expr.clone()].into(),
    };
    let evaluated = woxi::evaluator::evaluate_expr_to_expr(&numeric).ok()?;
    direct_real(&evaluated)
}

fn contains_identifier(expr: &Expr, target: &str) -> bool {
    if let Expr::Identifier(name) = expr {
        if name == target {
            return true;
        }
    }
    let mut found = false;
    super::expr::for_each_child(expr, &mut |child| {
        if !found && contains_identifier(child, target) {
            found = true;
        }
    });
    found
}

fn eval_body_at(body: &Expr, var: &str, x: f64) -> f64 {
    let substituted = woxi::syntax::substitute_variable(body, var, &Expr::Real(x));
    let Ok(result) = woxi::evaluator::evaluate_expr_to_expr(&substituted) else {
        return f64::NAN;
    };
    if let Some(v) = expr_to_real(&result) {
        return v;
    }
    // Support a body that resolved to an expression still mentioning `var` (e.g. a bound symbol).
    if !contains_identifier(&result, var) {
        return f64::NAN;
    }
    let resubstituted = woxi::syntax::substitute_variable(&result, var, &Expr::Real(x));
    woxi::evaluator::evaluate_expr_to_expr(&resubstituted)
        .ok()
        .and_then(|v| expr_to_real(&v))
        .unwrap_or(f64::NAN)
}

/// Checks up to 3 existing finite points of `series` against `eval(x)` so we never splice
/// mismatched values when an option (`ScalingFunctions`, stochastic body, wrapper reordering)
/// alters how Woxi mapped the series.
fn series_matches_evaluator(points: &[(f64, f64)], eval: &mut impl FnMut(f64) -> f64) -> bool {
    let finite: Vec<(f64, f64)> = points
        .iter()
        .copied()
        .filter(|(x, y)| x.is_finite() && y.is_finite())
        .collect();
    if finite.is_empty() {
        return false;
    }
    let indices = [0, finite.len() / 2, finite.len() - 1];
    let mut prev = usize::MAX;
    for idx in indices {
        if idx == prev {
            continue;
        }
        prev = idx;
        let (x, y) = finite[idx];
        let got = eval(x);
        if !got.is_finite() || (got - y).abs() > 1e-4 * (1.0 + y.abs()) {
            return false;
        }
    }
    true
}

fn eval_domain_bounds((lo_expr, hi_expr): (&Expr, &Expr)) -> Option<(f64, f64)> {
    let lo_eval = woxi::evaluator::evaluate_expr_to_expr(lo_expr).ok()?;
    let hi_eval = woxi::evaluator::evaluate_expr_to_expr(hi_expr).ok()?;
    let lo = expr_to_real(&lo_eval)?;
    let hi = expr_to_real(&hi_eval)?;
    if lo <= hi {
        Some((lo, hi))
    } else {
        Some((hi, lo))
    }
}

/// Refines a registered or resampled 1D curve graphic in place using its unevaluated [`PlotCall`].
/// `sampled_domain_x` overrides the call's original iterator bounds after a padded resample.
pub(crate) fn refine_graphic(
    graphic: &mut Expr,
    call: Option<&PlotCall>,
    view: ((f64, f64), (f64, f64)),
    sampled_domain_x: Option<(f64, f64)>,
) {
    let Some(call) = call else {
        return;
    };
    let Some(curve) = one_axis_curve_bodies(call) else {
        return;
    };
    let Some(source) = plot_source_mut(graphic) else {
        return;
    };
    if source.series.len() != curve.bodies.len() {
        return;
    }
    let auto_exclusions = automatic_exclusions_enabled(&source.options);
    let log_x = source.log_x;
    let log_y = source.log_y;
    let domain_x = sampled_domain_x
        .or_else(|| eval_domain_bounds(curve.domain))
        .or(source.data_x_range)
        .or(Some(source.x_range));

    // Series participating in a series-to-series fill must stay single-run for `layer_drawable`,
    // so never inject `NaN` pole separators into them.
    let mut in_series_fill = vec![false; source.series.len()];
    for (idx, series) in source.series.iter().enumerate() {
        if let SeriesFilling::Series(target) = series.filling {
            in_series_fill[idx] = true;
            if let Some(flag) = in_series_fill.get_mut(target) {
                *flag = true;
            }
        }
    }

    for ((idx, series), body) in source.series.iter_mut().enumerate().zip(&curve.bodies) {
        if series.is_scatter {
            continue;
        }
        let mut eval = |x: f64| eval_body_at(body, curve.var, x);
        if !series_matches_evaluator(&series.points, &mut eval) {
            continue;
        }
        let cfg = RefineConfig {
            view_x: view.0,
            view_y: view.1,
            domain_x,
            log_x,
            log_y,
            split_poles: auto_exclusions && !in_series_fill[idx],
        };
        refine_curve_points(&mut series.points, cfg, &mut eval);
    }
}

#[cfg(test)]
mod tests {
    use super::refine_graphic;
    use crate::plot::frame::plot_source;
    use crate::plot::sample::{capture_statement, PlotCall};
    use woxi::syntax::Expr;

    fn eval_and_refine(code: &str, view: Option<((f64, f64), (f64, f64))>) -> Expr {
        let capture = capture_statement(code);
        let call = capture.held.map(|held| PlotCall {
            expr: held.expr,
            sites: held.sites,
            densify: false,
        });
        let parsed = woxi::syntax::string_to_expr(code).expect("valid expr");
        let mut graphic = woxi::evaluator::evaluate_expr_to_expr(&parsed).expect("evaluated plot");
        let effective_view = view.unwrap_or_else(|| {
            let source = plot_source(&graphic).expect("plot source");
            (source.x_range, source.y_range)
        });
        refine_graphic(&mut graphic, call.as_ref(), effective_view, None);
        graphic
    }

    #[test]
    fn log_plot_sin_reaches_deep_below_initial_axis_on_every_branch() {
        let graphic = eval_and_refine("LogPlot[Sin[x], {x, 0, 4 Pi}]", None);
        let source = plot_source(&graphic).expect("source");
        let pts = &source.series[0].points;
        let min_near = |target: f64, lo: f64, hi: f64| -> f64 {
            pts.iter()
                .filter(|&&(x, y)| x >= lo && x <= hi && y.is_finite() && y > 0.0)
                .map(|&(_, y)| y)
                .fold(f64::INFINITY, f64::min)
                + 0.0 * target
        };
        let pi = std::f64::consts::PI;
        assert!(
            min_near(0.0, 0.0, 0.05) < 1e-10,
            "left end x=0+ should plunge deep"
        );
        assert!(
            min_near(pi, pi - 0.05, pi) < 1e-10,
            "x=Pi- should plunge deep"
        );
        assert!(
            min_near(2.0 * pi, 2.0 * pi, 2.0 * pi + 0.05) < 1e-10,
            "x=2Pi+ should plunge deep"
        );
        assert!(
            min_near(3.0 * pi, 3.0 * pi - 0.05, 3.0 * pi) < 1e-10,
            "x=3Pi- should plunge deep"
        );
    }

    #[test]
    fn log_plot_x_and_plot_log_x_plunge_past_panned_view() {
        let g1 = eval_and_refine("LogPlot[x, {x, 0, 5}]", None);
        let min_y1 = plot_source(&g1).unwrap().series[0]
            .points
            .iter()
            .filter(|&&(_, y)| y.is_finite() && y > 0.0)
            .map(|&(_, y)| y)
            .fold(f64::INFINITY, f64::min);
        assert!(min_y1 < 1e-10, "LogPlot[x] min_y = {min_y1}");

        let g2 = eval_and_refine(
            "Plot[Log[x], {x, 0, 5}]",
            Some(((0.0, 5.0), (-22.0, -18.0))),
        );
        let min_y2 = plot_source(&g2).unwrap().series[0]
            .points
            .iter()
            .filter(|&&(_, y)| y.is_finite())
            .map(|&(_, y)| y)
            .fold(f64::INFINITY, f64::min);
        assert!(min_y2 < -28.0, "Plot[Log[x]] min_y = {min_y2}");
    }

    #[test]
    fn same_sign_cusps_without_nan_plunge_deep() {
        let g1 = eval_and_refine("LogPlot[Abs[Sin[x]], {x, 0, 4 Pi}]", None);
        let pts = &plot_source(&g1).unwrap().series[0].points;
        let pi = std::f64::consts::PI;
        for k in [1.0, 2.0, 3.0] {
            let center = k * pi;
            let min_y = pts
                .iter()
                .filter(|&&(x, y)| (x - center).abs() < 0.05 && y.is_finite() && y > 0.0)
                .map(|&(_, y)| y)
                .fold(f64::INFINITY, f64::min);
            assert!(min_y < 1e-9, "Abs[Sin[x]] cusp at {k} Pi reached {min_y}");
        }

        let g2 = eval_and_refine(
            "Plot[Log[Abs[x - 0.1234]], {x, -2, 2}]",
            Some(((-2.0, 2.0), (-15.0, -10.0))),
        );
        let min_y2 = plot_source(&g2).unwrap().series[0]
            .points
            .iter()
            .filter(|&&(_, y)| y.is_finite())
            .map(|&(_, y)| y)
            .fold(f64::INFINITY, f64::min);
        assert!(min_y2 < -22.0, "Log[Abs[x - 0.1234]] min_y = {min_y2}");
    }

    #[test]
    fn vertical_tangent_endpoints_close_subpixel() {
        let g1 = eval_and_refine(
            "Plot[ArcSin[x], {x, -2, 2}]",
            Some(((0.7, 1.2), (1.0, 1.7))),
        );
        let max_y = plot_source(&g1).unwrap().series[0]
            .points
            .iter()
            .filter(|&&(_, y)| y.is_finite())
            .map(|&(_, y)| y)
            .fold(f64::NEG_INFINITY, f64::max);
        assert!(
            max_y > std::f64::consts::FRAC_PI_2 - 0.002,
            "ArcSin[x] max_y = {max_y}"
        );

        let g2 = eval_and_refine("Plot[Sqrt[1 - x^2], {x, -2, 2}]", None);
        let min_y = plot_source(&g2).unwrap().series[0]
            .points
            .iter()
            .filter(|&&(_, y)| y.is_finite())
            .map(|&(_, y)| y)
            .fold(f64::INFINITY, f64::min);
        assert!(min_y < 0.005, "Sqrt[1 - x^2] min_y = {min_y}");
    }

    #[test]
    fn opposite_sign_poles_extend_past_tall_view_and_stay_split() {
        let g = eval_and_refine(
            "Plot[1/(x - 0.12345), {x, -2, 2}]",
            Some(((-2.0, 2.0), (500.0, 1000.0))),
        );
        let pts = &plot_source(&g).unwrap().series[0].points;
        let max_y = pts
            .iter()
            .filter(|&&(_, y)| y.is_finite())
            .map(|&(_, y)| y)
            .fold(f64::NEG_INFINITY, f64::max);
        let min_y = pts
            .iter()
            .filter(|&&(_, y)| y.is_finite())
            .map(|&(_, y)| y)
            .fold(f64::INFINITY, f64::min);
        assert!(max_y > 2000.0, "pole max_y = {max_y}");
        assert!(min_y < -800.0, "pole min_y = {min_y}");
        assert!(
            pts.iter().any(|&(_, y)| y.is_nan()),
            "confirmed pole should insert a NaN separator"
        );
    }

    #[test]
    fn smooth_curves_and_step_functions_are_not_distorted() {
        let parsed = woxi::syntax::string_to_expr("Plot[Sin[x], {x, -5, 5}]").unwrap();
        let before = woxi::evaluator::evaluate_expr_to_expr(&parsed).unwrap();
        let before_n = plot_source(&before).unwrap().series[0].points.len();
        let after = eval_and_refine("Plot[Sin[x], {x, -5, 5}]", None);
        let after_n = plot_source(&after).unwrap().series[0].points.len();
        assert_eq!(after_n, before_n, "smooth Sin[x] should add no points");

        let floor_g = eval_and_refine("Plot[Floor[x], {x, -3, 3}]", None);
        let floor_pts = &plot_source(&floor_g).unwrap().series[0].points;
        assert!(floor_pts.iter().any(|&(_, y)| y.is_nan()));

        // Smooth sharp dip converges cleanly to its finite minimum without adding NaN.
        let dip = eval_and_refine(
            "Plot[Log[x^2 + 10^-6], {x, -2, 2}]",
            Some(((-0.5, 0.5), (-15.0, -5.0))),
        );
        let dip_pts = &plot_source(&dip).unwrap().series[0].points;
        let min_dip = dip_pts
            .iter()
            .filter(|&&(_, y)| y.is_finite())
            .map(|&(_, y)| y)
            .fold(f64::INFINITY, f64::min);
        assert!(
            (min_dip - (1e-6_f64).ln()).abs() < 0.05,
            "smooth dip min = {min_dip}"
        );
        assert!(
            !dip_pts.iter().any(|&(_, y)| y.is_nan()),
            "smooth dip should stay continuous"
        );
    }

    #[test]
    fn handles_finite_steep_endpoints_same_sign_poles_loglog_and_high_frequency() {
        // `Sin[3 * f64::PI] ≈ +3.67e-16 > 0` is finite at the right domain end.
        let g3 = eval_and_refine("LogPlot[Sin[x], {x, 0, 3 Pi}]", None);
        let pi = std::f64::consts::PI;
        let min_right = plot_source(&g3).unwrap().series[0]
            .points
            .iter()
            .filter(|&&(x, y)| x > 3.0 * pi - 0.05 && y.is_finite() && y > 0.0)
            .map(|&(_, y)| y)
            .fold(f64::INFINITY, f64::min);
        assert!(
            min_right < 1e-10,
            "LogPlot[Sin[x], {{x, 0, 3 Pi}}] right min = {min_right}"
        );

        // Same-sign pole (`1/x^2`) panned up to tall y range.
        let g_sq = eval_and_refine(
            "Plot[1/(x - 0.1234)^2, {x, -2, 2}]",
            Some(((-2.0, 2.0), (500.0, 1000.0))),
        );
        let max_sq = plot_source(&g_sq).unwrap().series[0]
            .points
            .iter()
            .filter(|&&(_, y)| y.is_finite())
            .map(|&(_, y)| y)
            .fold(f64::NEG_INFINITY, f64::max);
        assert!(max_sq > 2000.0, "1/(x-0.1234)^2 max_y = {max_sq}");

        // `Tan[x]` panned to tall y range extends past top and keeps poles split.
        let g_tan = eval_and_refine(
            "Plot[Tan[x], {x, -5, 5}]",
            Some(((-5.0, 5.0), (500.0, 1000.0))),
        );
        let tan_pts = &plot_source(&g_tan).unwrap().series[0].points;
        let max_tan = tan_pts
            .iter()
            .filter(|&&(_, y)| y.is_finite())
            .map(|&(_, y)| y)
            .fold(f64::NEG_INFINITY, f64::max);
        assert!(max_tan > 2000.0, "Tan[x] max_y = {max_tan}");

        // `LogLogPlot[Sin[x], {x, 0.01, 10}]` refines boundaries in geometric x space.
        let g_ll = eval_and_refine("LogLogPlot[Sin[x], {x, 0.01, 10}]", None);
        let min_ll = plot_source(&g_ll).unwrap().series[0]
            .points
            .iter()
            .filter(|&&(x, y)| (x - pi).abs() < 0.05 && y.is_finite() && y > 0.0)
            .map(|&(_, y)| y)
            .fold(f64::INFINITY, f64::min);
        assert!(min_ll < 1e-9, "LogLogPlot[Sin[x]] min near Pi = {min_ll}");

        // Pathological high-frequency oscillation stays capped by `MAX_BRACKETS` / `MAX_EVALS`.
        let g_osc = eval_and_refine("LogPlot[Sin[100 x], {x, 0, 4 Pi}]", None);
        let osc_n = plot_source(&g_osc).unwrap().series[0].points.len();
        assert!(
            osc_n < 4000,
            "high-frequency oscillation should stay bounded, got {osc_n}"
        );
    }
}
