// The pure gesture maths and the sample-margin rules: finger pixels to a drawing-space range,
// two fingers to a pan and a zoom (on one axis or both), a coverage judgment and the margin a
// re-sample asks for. Every view and coverage range arrives in drawing space (plain data units on
// linear axes, `log10` decades on logarithmic axes), so all gesture arithmetic is linear. The
// controller (`plot-interact.js`) owns the DOM, the queue and the engine messages.

const PINCH_MIN = 0.2; // the most one pinch step may scale by (5x)
// A two-finger gesture whose initial finger line is within this many degrees of an axis scales
// that axis only. Anything further from an axis scales both axes uniformly. The line is the one
// through the two fingers when the second finger lands, and the mode stays latched until both
// lift.
const PINCH_AXIS_DEGREES = 15;
const PINCH_AXIS_TAN = Math.tan((PINCH_AXIS_DEGREES * Math.PI) / 180);
// Safe `log10` exponent bound when the engine converts drawing-space views back into Woxi's `f64`
// data space (`MAX_LOG_EXPONENT` in engine/src/plot/frame.rs, pinned via `protocol.json`).
const MAX_LOG_EXPONENT = 300;
// A re-sample re-runs the plot call, which is heavier than a crop, so it is one of the framed
// requests. A view this much narrower than the samples is worth one.
const ZOOM_IN = 0.25;
// Refill a view that is about to run out of data, not one that already has. The trigger is the
// remaining margin as a share of the view (see `coverageShort`).
const REFINE_NEAR = 0.3;
// A pan or pinch sample margin, in views. The first interaction is allowed a larger lag (the
// plot is drawn with only the initial samples), then every re-sample keeps at least this much
// data past the view. A faster finger gets a larger margin from `refinePad`.
const MIN_REFINE_PAD = 1.0;
const FIRST_REFINE_PAD = 2.5;
const MAX_REFINE_PAD = 4.0;
// The engine caps a two-axis re-sample lower (`TWO_AXIS_MAX_REFINE_PAD` in
// engine/src/plot/handle.rs): its margin costs area, not a strip. The client keeps the same cap
// so the margin it asks for is the margin it gets.
const TWO_AXIS_REFINE_PAD = 1.0;
// A re-sample asked for because a zoom-in or vertical plunge needs sharper detail: keep it tight
// so the points go where the eye is, without shrinking the margin past `REFINE_NEAR`.
const RESOLUTION_REFINE_PAD = 0.5;
// The margin covers the distance the finger travels during a round trip, plus a fixed cushion
// for the answer that is already on its way when the finger stops.
const REFINE_LATENCY_CUSHION_MS = 150;
const REFINE_LEAD_EXTRA = 0.5;
// The margin is rounded to this fraction of a view: finer steps are below what a finger can tell.
const REFINE_PAD_QUANTUM = 0.25;
// Weight of the previous estimate in the finger-speed EMA. A new move contributes 1 - this.
const SPEED_EMA = 0.6;
// A plot with a fixed parameter domain (parametric, polar) gains detail by being drawn with more
// points, not by sampling a different range. Only a few times. The engine clamps the level too.
const DENSIFY_MAX_LEVEL = 3;

function spanOf(range) {
  return range && range[1] > range[0] ? range[1] - range[0] : 0;
}

function coverageShort(view, data, near) {
  if (view[0] < data[0] || view[1] > data[1]) return true;
  const span = spanOf(view);
  const dataSpan = spanOf(data);
  if (!(span > 0) || !(dataSpan > 0)) return false;
  const margin = Math.min(view[0] - data[0], data[1] - view[1]);
  return margin < span * near;
}

// A view this much narrower than the view at the last re-sample is worth a denser one. The
// basis is the view span, not the samples' (padded) range: a large coverage pad would otherwise
// look like a zoom-in and shrink the very margin it just added.
function tooCoarse(viewSpan, basisSpan) {
  return basisSpan > 0 && viewSpan < basisSpan * ZOOM_IN;
}

function sameAxisRange(a, b) {
  if (!a || !b) return false;
  const scale = Math.max(1, Math.abs(a[0]), Math.abs(a[1]), Math.abs(b[0]), Math.abs(b[1]));
  const eps = 1e-9 * scale;
  return Math.abs(a[0] - b[0]) <= eps && Math.abs(a[1] - b[1]) <= eps;
}

// Whether a 1D resampleable plot panned far enough vertically that a plunging branch, cusp, pole,
// or visibly wide coarse vertical chord inside the visible x range needs fresh y-targeted
// refinement. Stays false when panning bounded curves (like `Sin[x]`) into empty space, or while
// existing refined branches already reach past the new viewport's vertical margin.
function needsVerticalDetail(view, prepared, samples, sampledY) {
  if (!view || !view.x || !view.y || !samples || !samples.s || samples.dy) return false;
  if (!prepared || !prepared.series || !prepared.series.length || !sampledY) return false;
  const curX = view.x;
  const curY = view.y;
  const xSpan = spanOf(curX);
  const sSpan = spanOf(sampledY);
  const cSpan = spanOf(curY);
  if (!(xSpan > 0) || !(sSpan > 0) || !(cSpan > 0)) return false;
  const pannedBelow = curY[0] < sampledY[0] - 0.5 * sSpan;
  const pannedAbove = curY[1] > sampledY[1] + 0.5 * sSpan;
  if (!pannedBelow && !pannedAbove) return false;

  const xPad = 0.05 * xSpan;
  const xLo = curX[0] - xPad;
  const xHi = curX[1] + xPad;
  for (let i = 0; i < prepared.series.length; i += 1) {
    const s = prepared.series[i];
    if (s.scatter || !s.points || s.points.length < 2) continue;
    const pts = s.points;
    let minY = Infinity;
    let maxY = -Infinity;
    let count = 0;
    for (let j = 0; j < pts.length; j += 2) {
      const px = pts[j];
      const py = pts[j + 1];
      if (px >= xLo && px <= xHi) {
        if (py < minY) minY = py;
        if (py > maxY) maxY = py;
        count += 1;
      }
      if (j + 2 < pts.length) {
        const nx = pts[j + 2];
        const ny = pts[j + 3];
        if (
          Math.max(px, nx) >= xLo &&
          Math.min(px, nx) <= xHi &&
          Math.abs(nx - px) > 0.01 * xSpan
        ) {
          const segLo = Math.min(py, ny);
          const segHi = Math.max(py, ny);
          const visLo = Math.max(segLo, curY[0]);
          const visHi = Math.min(segHi, curY[1]);
          if (visHi - visLo > 0.35 * cSpan) return true;
        }
      }
    }
    if (!count) continue;
    if (pannedBelow && minY < sampledY[0] && minY > curY[0] - 0.5 * cSpan) return true;
    if (pannedAbove && maxY > sampledY[1] && maxY < curY[1] + 0.5 * cSpan) return true;
  }
  return false;
}

// Why this view needs samples, if it does: `coverage` (outside the samples, or about to run out),
// `resolution` (a zoom-in on either axis since the last re-sample), `vertical` (a 1D vertical pan
// exposing a plunging branch, cusp, pole, or coarse chord), or null. `basis` is the view span
// each axis had at the last re-sample. When absent, the current view is the basis (no resolution
// request). `options.initialX` suppresses spurious horizontal coverage refines caused solely by
// Woxi's initial `PlotRangePadding` when x has not moved yet.
function refineKind(view, samples, basis, options) {
  if (!view || !view.x || !samples || !samples.s || !samples.d) return null;
  const xLocked = !!(options && options.initialX && sameAxisRange(view.x, options.initialX));
  if (!xLocked && coverageShort(view.x, samples.d, REFINE_NEAR)) return "coverage";
  if (samples.dy && view.y && coverageShort(view.y, samples.dy, REFINE_NEAR)) return "coverage";
  const b = basis || { x: spanOf(view.x), y: spanOf(view.y) };
  if (tooCoarse(spanOf(view.x), b.x)) return "resolution";
  if (view.y && tooCoarse(spanOf(view.y), b.y)) return "resolution";
  if (
    options &&
    options.prepared &&
    options.sampledY &&
    needsVerticalDetail(view, options.prepared, samples, options.sampledY)
  ) {
    return "vertical";
  }
  return null;
}

// The sample margin to ask for: the first coverage re-sample gets a large one (the plot was
// drawn with only the initial samples, and the user is told the first pan may lag). Afterward
// the margin covers the distance the finger travels during a round trip, with a floor and a cap.
function refinePad(kind, covered, speed, latencyMs, twoAxis) {
  if (kind === "resolution" || kind === "vertical") return RESOLUTION_REFINE_PAD;
  const lead = (Math.max(0, speed) * (Math.max(0, latencyMs) + REFINE_LATENCY_CUSHION_MS)) / 1000;
  let pad = Math.min(MAX_REFINE_PAD, Math.max(MIN_REFINE_PAD, lead + REFINE_LEAD_EXTRA));
  if (!covered) pad = Math.max(pad, FIRST_REFINE_PAD);
  if (twoAxis) pad = Math.min(pad, TWO_AXIS_REFINE_PAD);
  return Math.round(pad / REFINE_PAD_QUANTUM) * REFINE_PAD_QUANTUM;
}

// The drawing-space span of each axis of a view, for the resolution basis.
function viewBasis(view) {
  if (!view || !view.x || !view.y) return null;
  return { x: spanOf(view.x), y: spanOf(view.y) };
}

// How much of a view a pointer move crossed, as a share of the view's span. Takes the larger of
// the two endpoint shifts so a zoom/pinch that anchors one endpoint still reports speed.
function movedShare(from, to) {
  if (!from || !to) return 0;
  const span = spanOf(from);
  if (!(span > 0)) return 0;
  return Math.max(Math.abs(to[0] - from[0]), Math.abs(to[1] - from[1])) / span;
}

// Splits a symmetric pad asymmetrically toward the pan direction (`< 0` favors lower bound,
// `> 0` favors upper bound, `0` stays symmetric), keeping each side within the engine's cap.
function directionalPad(pad, direction, twoAxis) {
  const cap = twoAxis ? TWO_AXIS_REFINE_PAD : MAX_REFINE_PAD;
  const base = Math.max(0, Math.min(cap, Number.isFinite(pad) ? pad : 0));
  if (!direction || !(base > 0)) return [base, base];
  const total = base * 2;
  const lead = Math.min(cap, total * 0.75);
  const trail = Math.min(cap, Math.max(0.25, total - lead));
  const quantize = function (v) {
    return Math.min(cap, Math.round(v / REFINE_PAD_QUANTUM) * REFINE_PAD_QUANTUM);
  };
  return direction < 0 ? [quantize(lead), quantize(trail)] : [quantize(trail), quantize(lead)];
}

// A fixed-domain plot can be redrawn with more points. Scales the threshold by `ZOOM_IN ** (level + 1)`
// so a single 4x zoom requests level 1 instead of firing levels 1, 2, 3 back-to-back, and checks
// both axes when a baseline y span is available.
function needsDensify(view, samples, level, basis) {
  if (!view || !view.x || !samples || !samples.dn || !samples.d) return false;
  if (level >= DENSIFY_MAX_LEVEL) return false;
  const spanX = spanOf(view.x);
  const domainX = spanOf(samples.d);
  if (!(spanX > 0) || !(domainX > 0)) return false;
  let ratio = spanX / domainX;
  if (basis && basis.y > 0 && view.y && view.y[1] > view.y[0]) {
    const ratioY = (view.y[1] - view.y[0]) / basis.y;
    if (ratioY < ratio) ratio = ratioY;
  }
  return ratio < Math.pow(ZOOM_IN, (level || 0) + 1);
}

// Keeps a drawing-space axis valid and, on logarithmic axes, within `[-MAX_LOG_EXPONENT,
// MAX_LOG_EXPONENT]` so the engine's `10^v` conversion for Woxi never underflows or overflows.
function clampAxis(low, high, logarithmic, fallback) {
  if (!Number.isFinite(low) || !Number.isFinite(high) || !(high > low)) {
    return [fallback[0], fallback[1]];
  }
  if (!logarithmic) return [low, high];
  if (low < -MAX_LOG_EXPONENT || high > MAX_LOG_EXPONENT) {
    const span = Math.min(high - low, 2 * MAX_LOG_EXPONENT);
    if (high <= -MAX_LOG_EXPONENT) return [-MAX_LOG_EXPONENT, -MAX_LOG_EXPONENT + span];
    if (low >= MAX_LOG_EXPONENT) return [MAX_LOG_EXPONENT - span, MAX_LOG_EXPONENT];
    const cLow = Math.max(-MAX_LOG_EXPONENT, low);
    const cHigh = Math.min(MAX_LOG_EXPONENT, high);
    return cHigh > cLow ? [cLow, cHigh] : [fallback[0], fallback[1]];
  }
  return [low, high];
}

// Dragging moves the picture with the finger: right shows lower x, down shows higher y.
function panViewFrom(view, dx, dy, mapping, log) {
  if (!view || !mapping || !(mapping.a > 0) || !(mapping.d < 0)) return null;
  const shiftX = dx / mapping.a;
  const shiftY = -dy / mapping.d;
  return {
    id: view.id,
    x: clampAxis(view.x[0] - shiftX, view.x[1] - shiftX, !!(log && log.x), view.x),
    y: clampAxis(view.y[0] + shiftY, view.y[1] + shiftY, !!(log && log.y), view.y),
  };
}

// Which axes a two-finger spread constrains, from the line through the fingers when the pinch
// starts. Within `PINCH_AXIS_DEGREES` of horizontal it is an x pinch, within the same angle of
// vertical a y pinch, and every other orientation (including a coincident pair) is a uniform
// pinch. The mode is latched by the controller. This function only reads the start line.
function pinchMode(a, b) {
  if (!a || !b) return "uniform";
  const dx = Math.abs(b.x - a.x);
  const dy = Math.abs(b.y - a.y);
  if (!(dx > 0) && !(dy > 0)) return "uniform";
  if (dy <= dx * PINCH_AXIS_TAN) return "x";
  if (dx <= dy * PINCH_AXIS_TAN) return "y";
  return "uniform";
}

// Scales each drawing-space range about its own fixed anchor, given in fractions of the axis:
// each endpoint moves toward or away from the anchor, so the data point under the finger stays
// under the finger. Different factors are how an axis pinch is drawn.
function zoomAxesViewFrom(view, sx, sy, fx, fy, log) {
  if (!view || !(sx > 0) || !(sy > 0)) return null;
  sx = Math.max(sx, PINCH_MIN);
  sy = Math.max(sy, PINCH_MIN);
  const ax = view.x[0] + fx * (view.x[1] - view.x[0]);
  const ay = view.y[1] - fy * (view.y[1] - view.y[0]);
  return {
    id: view.id,
    x: clampAxis(ax + (view.x[0] - ax) / sx, ax + (view.x[1] - ax) / sx, !!(log && log.x), view.x),
    y: clampAxis(ay + (view.y[0] - ay) / sy, ay + (view.y[1] - ay) / sy, !!(log && log.y), view.y),
  };
}

function zoomViewFrom(view, factor, fx, fy, log) {
  return zoomAxesViewFrom(view, factor, factor, fx, fy, log);
}

// Where a screen point sits on each axis, in fractions from the left and from the top.
function fractionOf(view, mapping, x, y) {
  const ux = (x - mapping.b) / mapping.a;
  const uy = (y - mapping.f) / mapping.d;
  return {
    fx: (ux - view.x[0]) / (view.x[1] - view.x[0]),
    fy: 1 - (uy - view.y[0]) / (view.y[1] - view.y[0]),
  };
}

// The pinch's anchor: the midpoint of two fingers as a fraction of the view. The pointer
// coordinates are the page's. The mapping's are the container's own, so the container's corner
// is taken off first.
function pinchAnchor(view, mapping, a, b, rect) {
  return fractionOf(view, mapping, (a.x + b.x) / 2 - rect.left, (a.y + b.y) / 2 - rect.top);
}

export {
  DENSIFY_MAX_LEVEL,
  directionalPad,
  fractionOf,
  MAX_LOG_EXPONENT,
  MAX_REFINE_PAD,
  movedShare,
  needsDensify,
  needsVerticalDetail,
  panViewFrom,
  PINCH_AXIS_DEGREES,
  pinchAnchor,
  pinchMode,
  REFINE_NEAR,
  refineKind,
  refinePad,
  SPEED_EMA,
  TWO_AXIS_REFINE_PAD,
  viewBasis,
  ZOOM_IN,
  zoomAxesViewFrom,
  zoomViewFrom,
};
