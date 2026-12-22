// Camera, projection and tick helpers for 3D plots. Pure functions so camera math,
// data-to-box mapping and tick values can be tested in Node without WebGL.
//
// Tick generation and formatting delegate to the Woxi-pinned `plot-ticks.js` module
// shared with 2D plots, eliminating drift between 2D and 3D tick formatting.

import {
  formatTickWithStep,
  linearAutoTicks,
  minorTickDivisions,
  tickStepBelow,
} from "./plot-ticks.js";

export function clamp(value, low, high) {
  return value < low ? low : value > high ? high : value;
}

// 3D axes target up to 5 major intervals (strictly `< 6`, matching Woxi's compact 3D tick density).
const TICKS_MAX_INTERVALS = 6;

function dot(a, b) {
  return a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
}

function cross(a, b) {
  return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
}

function norm(v) {
  const len = Math.hypot(v[0], v[1], v[2]);
  return len > 1e-12 ? [v[0] / len, v[1] / len, v[2] / len] : null;
}

// The camera's screen basis and the direction toward the viewer.
// Supports optional custom `upVec` (`ViewVertical`, matching `woxi/plot3d.rs:53-73`).
export function cameraBasis(azimuth, elevation, upVec) {
  const isDefaultUp =
    !upVec || (Math.abs(upVec[0]) < 1e-9 && Math.abs(upVec[1]) < 1e-9 && upVec[2] > 0);
  if (isDefaultUp) {
    // Woxi levels the camera against the vertical at the poles: the top/bottom
    // view puts x to the right and y up/down, independent of azimuth.
    if (Math.abs(Math.abs(elevation) - Math.PI / 2) < 1e-9) {
      const s = elevation > 0 ? 1 : -1;
      return { right: [1, 0, 0], up: [0, s, 0], toward: [0, 0, s] };
    }
    const sa = Math.sin(azimuth);
    const ca = Math.cos(azimuth);
    const se = Math.sin(elevation);
    const ce = Math.cos(elevation);
    return {
      right: [-sa, ca, 0],
      up: [-ca * se, -sa * se, ce],
      toward: [ce * ca, ce * sa, se],
    };
  }
  const sa = Math.sin(azimuth);
  const ca = Math.cos(azimuth);
  const se = Math.sin(elevation);
  const ce = Math.cos(elevation);
  const toward = [ce * ca, ce * sa, se];
  const v = norm(upVec) || [0, 0, 1];
  const right = norm(cross(v, toward)) || norm(cross([0, 0, 1], toward)) || [1, 0, 0];
  const up = cross(toward, right);
  return { right, up, toward };
}

export const PERSPECTIVE_EPSILON = 1e-6;

// Project a point in the normalized box to clip coordinates.
// `scaleX`/`scaleY` divide the two screen axes.
export function projectPoint(point, camera, scaleX, scaleY) {
  const basis = camera.basis || cameraBasis(camera.az, camera.el, camera.up);
  const shift = camera.centerShift;
  const sx = dot(point, basis.right) - (shift ? shift[0] : 0);
  const sy = dot(point, basis.up) - (shift ? shift[1] : 0);
  const depth = dot(point, basis.toward);
  let factor = 1;
  if (camera.perspective !== false) {
    const gap = camera.dist - depth;
    if (gap > camera.dist * PERSPECTIVE_EPSILON) factor = camera.dist / gap;
  }
  return {
    x: (sx * factor) / scaleX,
    y: (sy * factor) / scaleY,
    depth,
  };
}

// The camera depth window must contain the box's bounding sphere.
const DEPTH_MARGIN = 2.4;
const MIN_NEAR_FRACTION = 1e-4;

// The turntable's elevation limit, in radians (about 86 degrees).
export const MAX_ELEVATION = 1.5;

const ENVELOPE_AZIMUTHS = 24;
const ENVELOPE_ELEVATIONS = 7;

// The eight corners of the normalized box, in the order the box edges index.
export function boxCorners(box) {
  const [x, y, z] = box;
  return [
    [-x, -y, -z],
    [x, -y, -z],
    [-x, y, -z],
    [x, y, -z],
    [-x, -y, z],
    [x, -y, z],
    [-x, y, z],
    [x, y, z],
  ];
}

// The half-extents of the box's projected rectangle at one camera, in projection units.
export function projectedExtent(box, camera) {
  const corners = boxCorners(box);
  let x = 0;
  let y = 0;
  for (const corner of corners) {
    const point = projectPoint(corner, camera, 1, 1);
    x = Math.max(x, Math.abs(point.x));
    y = Math.max(y, Math.abs(point.y));
  }
  return { x, y };
}

// Reachable turntable camera grid.
export function cameraGrid(
  camera,
  azimuthCount = ENVELOPE_AZIMUTHS,
  elevationCount = ENVELOPE_ELEVATIONS
) {
  const { dist, perspective, up } = camera;
  const out = [];
  for (let e = 0; e < elevationCount; e += 1) {
    const el =
      elevationCount > 1 ? -MAX_ELEVATION + (2 * MAX_ELEVATION * e) / (elevationCount - 1) : 0;
    for (let a = 0; a < azimuthCount; a += 1) {
      out.push({ az: (2 * Math.PI * a) / azimuthCount, el, dist, perspective, up });
    }
  }
  return out;
}

// Largest half-extents the box reaches over every reachable turntable orientation.
export function projectedEnvelope(box, camera) {
  if (camera.spherical) {
    const r = Math.hypot(box[0], box[1], box[2]);
    if (camera.perspective !== false && camera.dist > r * 1.05) {
      const s = (r * camera.dist) / Math.sqrt(camera.dist * camera.dist - r * r);
      return { x: s, y: s };
    }
    return { x: r, y: r };
  }
  let x = 0;
  let y = 0;
  for (const view of cameraGrid(camera)) {
    const extent = projectedExtent(box, view);
    x = Math.max(x, extent.x);
    y = Math.max(y, extent.y);
  }
  return { x, y };
}

// Card aspect ratio (width/height) for a box's rotation envelope, capped at Woxi's 1.2 height limit.
export function envelopeAspect(envelope) {
  const ratio = envelope.y > 0 ? envelope.x / envelope.y : 1;
  return Number.isFinite(ratio) && ratio > 0 ? Math.max(ratio, 1 / 1.2) : 1;
}

// Projection scale (`scaleX`, box units per clip unit) fitting `halfX` x `halfY` into `width` x `height`.
export function fitScale(halfX, halfY, width, height, pads) {
  const pad = pads || {};
  const roomX = Math.max(1, width - 2 * Math.max(pad.left || 0, pad.right || 0));
  const roomY = Math.max(1, height - 2 * Math.max(pad.top || 0, pad.bottom || 0));
  return Math.max((halfX * width) / roomX, (halfY * width) / roomY);
}

// Near/far planes containing the box's bounding sphere (keeps depth buffer precision tight).
export function depthRange(distance, box) {
  const radius = Math.hypot(box[0], box[1], box[2]);
  const padding = Math.max(radius * DEPTH_MARGIN, Number.EPSILON);
  const near = Math.max(distance - padding, distance * MIN_NEAR_FRACTION);
  const far = distance + padding;
  return [near, far];
}

// Point on the viewport-parallel plane through the box center under a client coordinate.
export function viewportPlanePoint(x, y, width, height, basis, scaleX, scaleY) {
  const ndcX = width > 0 ? (x / width) * 2 - 1 : 0;
  const ndcY = height > 0 ? 1 - (y / height) * 2 : 0;
  return [
    basis.right[0] * ndcX * scaleX + basis.up[0] * ndcY * scaleY,
    basis.right[1] * ndcX * scaleX + basis.up[1] * ndcY * scaleY,
    basis.right[2] * ndcX * scaleX + basis.up[2] * ndcY * scaleY,
  ];
}

// Single-axis pinch detection on screen, consistent with 2D's `PINCH_AXIS_DEGREES = 15`.
// An axis qualifies only when its projected direction is not close to perpendicular to the
// screen (`sin(30 deg) = 0.5`), the finger line is within `PINCH_AXIS_DEGREES` of it on
// screen, and no other qualifying axis lies within `PINCH_AMBIGUITY_DEGREES` of the finger
// line (preventing accidental single-axis lock when two axes crowd together on screen).
export const PINCH_AXIS_DEGREES = 15;
export const PINCH_AMBIGUITY_DEGREES = 20;
export const MIN_AXIS_SCREEN_LEN = 0.5;
const PINCH_AXIS_COS = Math.cos((PINCH_AXIS_DEGREES * Math.PI) / 180);
const PINCH_AMBIGUITY_COS = Math.cos((PINCH_AMBIGUITY_DEGREES * Math.PI) / 180);

// Returns `0` (x), `1` (y), `2` (z), or `null` (isotropic) for a two-finger pinch line in
// client/local pixel coordinates (`+x` right, `+y` down) under camera `basis`.
export function pinchAxis3D(a, b, basis) {
  if (!a || !b || !basis) return null;
  const dx = b.x - a.x;
  const dy = b.y - a.y;
  const dist = Math.hypot(dx, dy);
  if (!(dist > 1e-6)) return null;
  const px = dx / dist;
  const py = dy / dist;

  let matched = null;
  let nearCount = 0;
  for (let axis = 0; axis < 3; axis += 1) {
    // Screen pixel direction of unit axis vector `e_axis` (`+y` screen is `-basis.up`).
    const ux = basis.right[axis];
    const uy = -basis.up[axis];
    const len = Math.hypot(ux, uy);
    if (len < MIN_AXIS_SCREEN_LEN) continue;
    const cosAngle = Math.abs(px * (ux / len) + py * (uy / len));
    if (cosAngle >= PINCH_AMBIGUITY_COS) {
      nearCount += 1;
      if (cosAngle >= PINCH_AXIS_COS) matched = axis;
    }
  }
  return nearCount === 1 ? matched : null;
}

// Data view whose box coordinates satisfy `b'_k = scale_k * b_k + translate_k` per axis.
// `scale` may be a positive scalar (isotropic) or a 3-element `[sx, sy, sz]` array.
export function transformView(view, box, scale, translate) {
  return view.map(([low, high], axis) => {
    const raw = Array.isArray(scale) ? scale[axis] : scale;
    const safeScale = Number.isFinite(raw) && raw > 0 ? raw : 1;
    const span = high - low;
    const ratio = box[axis] > 0 ? box[axis] : 1;
    const half = span / (2 * safeScale);
    const middle = (low + high) / 2;
    const shift = translate ? translate[axis] || 0 : 0;
    const nextMiddle = middle - (shift * span) / (2 * ratio * safeScale);
    return [nextMiddle - half, nextMiddle + half];
  });
}

// Clamp a transformed view inside `coverage` (used only for non-resamplable scenes).
export function fitView(view, coverage) {
  return view.map(([low, high], axis) => {
    const span = high - low;
    const [coverLow, coverHigh] = coverage[axis] || [low, high];
    const coverSpan = coverHigh - coverLow;
    if (!(span > 0) || !(coverSpan > 0)) return [low, high];
    const width = Math.min(span, coverSpan);
    const middle =
      width >= coverSpan
        ? (coverLow + coverHigh) / 2
        : clamp((low + high) / 2, coverLow + width / 2, coverHigh - width / 2);
    return [middle - width / 2, middle + width / 2];
  });
}

// Smallest zoom-out factor allowed by `bounds` (or `1e-4` when unclamped/resamplable).
// Pass `axis` (0/1/2) for single-axis zoom so other axes' bounds do not block zooming out.
export function zoomFloor(view, bounds, axis = null) {
  if (!bounds) return 1e-4;
  const axes = axis === 0 || axis === 1 || axis === 2 ? [axis] : [0, 1, 2];
  let floor = 1;
  for (let i = 0; i < axes.length; i += 1) {
    const k = axes[i];
    const span = view[k][1] - view[k][0];
    const bound = bounds[k][1] - bounds[k][0];
    if (span > 0 && bound > 0 && span < bound) {
      floor = Math.min(floor, span / bound);
    }
  }
  return floor;
}

// Largest zoom-in factor allowed by absolute minimum spans.
// Pass `axis` (0/1/2) for single-axis zoom so an already-zoomed axis does not block another.
export function zoomCeiling(view, minimums, axis = null) {
  const axes = axis === 0 || axis === 1 || axis === 2 ? [axis] : [0, 1, 2];
  let ceiling = Infinity;
  for (let i = 0; i < axes.length; i += 1) {
    const k = axes[i];
    const span = view[k][1] - view[k][0];
    const minimum = minimums[k];
    if (span > 0 && minimum > 0) ceiling = Math.min(ceiling, span / minimum);
  }
  return Number.isFinite(ceiling) ? Math.max(1, ceiling) : 1;
}

// Uniform zoom about the box-center plane (`factor > 1` zooms in).
export function zoomView(view, box, factor) {
  const scale = Number.isFinite(factor) && factor > 0 ? factor : 1;
  return transformView(view, box, scale, [0, 0, 0]);
}

// Per-axis scale and offset from data space to the fixed box.
export function boxMapping(view, box) {
  const scale = [0, 1, 2].map((axis) => {
    const span = view[axis][1] - view[axis][0];
    return span > 0 ? (2 * box[axis]) / span : 0;
  });
  const offset = [0, 1, 2].map((axis) =>
    scale[axis] > 0 ? -view[axis][0] * scale[axis] - box[axis] : 0
  );
  return { scale, offset };
}

// Data-space point in the fixed normalized box for the current view.
export function dataToBox(point, view, box) {
  const { scale, offset } = boxMapping(view, box);
  return [0, 1, 2].map((axis) => point[axis] * scale[axis] + offset[axis]);
}

// Woxi-pinned 1/2/5 tick helpers delegating directly to `plot-ticks.js`.
export function niceStep(span) {
  if (!(span > 0) || !Number.isFinite(span)) return 0;
  return tickStepBelow(span, TICKS_MAX_INTERVALS);
}

export function tickValues(low, high) {
  return linearAutoTicks(low, high, TICKS_MAX_INTERVALS).majors.map((m) => m.v);
}

export function autoTicks(low, high) {
  return linearAutoTicks(low, high, TICKS_MAX_INTERVALS);
}

export function formatTick(value, step) {
  return formatTickWithStep(value, step);
}

export function minorStep(major) {
  if (!(Math.abs(major) > 0) || !Number.isFinite(major)) return 0;
  return major / minorTickDivisions(major);
}
