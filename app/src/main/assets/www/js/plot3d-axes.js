// The 3D box, smooth view-dependent axis edges, face grids, ticks and axis labels.
//
// Design:
// - Z-axis is always pinned to the leftmost silhouette vertical edge (`minIndex`), so
//   adjacent vertical edge handoffs occur on the same silhouette side instead of
//   teleporting left <-> right 8 times per revolution.
// - X/Y edges and top/bottom face selection (`el < 0` viewing from underneath) use
//   depth hysteresis (`EDGE_HYSTERESIS`), eliminating micro-wiggle flicker near 0/90 deg.
// - Tick values/formatting come from Woxi-pinned `plot-ticks.js` (shared with 2D).
// - `labelPads` measures worst-case label width once (including a zoomed specimen like
//   `"-0.025"` and any `AxesLabel`), preventing zoomed labels from clipping off the card.

import { PLOT_FONT } from "./plot-metrics.js";
import { autoTicks, boxCorners, projectPoint } from "./plot3d-maths.js";

const TICK_MARK = 4;
const MINOR_TICK_MARK = 2.5;
const TICK_LABEL_OFFSET = 10;
const TICK_LABEL_SIDE_OFFSET = TICK_LABEL_OFFSET * 0.6;
const TICK_FONT_SIZE = 10;
const AXIS_LABEL_FONT_SIZE = 11;
const AXIS_LABEL_GAP = 14;
const LABEL_GAP = 1.5;
const LABEL_MIN_ALONG = TICK_FONT_SIZE * 1.5;
const LABEL_CLIP_MARGIN_X = 40;
const LABEL_CLIP_MARGIN_Y = 20;
// Normalized box-depth hysteresis deadband (~5 deg) preventing axis-edge flicker.
const EDGE_HYSTERESIS = 0.08;
const ZOOM_LABEL_SPECIMEN = "-0.025";

const BOX_EDGES = [
  [0, 1],
  [0, 2],
  [1, 3],
  [2, 3],
  [4, 5],
  [4, 6],
  [5, 7],
  [6, 7],
  [0, 4],
  [1, 5],
  [2, 6],
  [3, 7],
];

function cssColor(value, alpha) {
  return "rgba(" + value[0] + "," + value[1] + "," + value[2] + "," + alpha + ")";
}

function overlaps(a, b) {
  return a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top;
}

export function normalizeAxesFlags(axes) {
  if (Array.isArray(axes) && axes.length === 3) {
    return [Boolean(axes[0]), Boolean(axes[1]), Boolean(axes[2])];
  }
  const flag = Boolean(axes);
  return [flag, flag, flag];
}

function thinLabels(axis, project) {
  const kept = axis.ticks.filter((tick) => tick.text);
  for (let i = 1; i < kept.length; i += 1) {
    const a = project(kept[i - 1].at);
    const b = project(kept[i].at);
    if (Math.hypot(b.x - a.x, b.y - a.y) < LABEL_MIN_ALONG) {
      kept.splice(i === kept.length - 1 ? i - 1 : i, 1);
      i = Math.max(0, i - 2);
    }
  }
  return new Set(kept);
}

function pushSegment(out, a, b) {
  out.push(a[0], a[1], a[2], b[0], b[1], b[2]);
}

function axisPoint(origin, end, low, high, value) {
  if (!(high > low)) return origin;
  const t = (value - low) / (high - low);
  return [
    origin[0] + (end[0] - origin[0]) * t,
    origin[1] + (end[1] - origin[1]) * t,
    origin[2] + (end[2] - origin[2]) * t,
  ];
}

function ticksOn(origin, end, low, high, cached) {
  const ticks = [];
  const generated = cached || autoTicks(low, high);
  if (!generated || !(generated.step > 0)) return ticks;
  for (let i = 0; i < generated.majors.length; i += 1) {
    const m = generated.majors[i];
    ticks.push({
      at: axisPoint(origin, end, low, high, m.v),
      major: true,
      text: m.t,
    });
  }
  for (let i = 0; i < generated.minors.length; i += 1) {
    ticks.push({
      at: axisPoint(origin, end, low, high, generated.minors[i]),
      major: false,
      text: "",
    });
  }
  return ticks;
}

// Fixed 12 box edges + optional FaceGrids lines on the 3 back faces (away from camera)
// in normalized box coordinates.
export function buildBoxPositions(scene, view, edgeState = null, tickCache = null) {
  const positions = [];
  const corners = boxCorners(scene.box);
  if (scene.boxed) {
    for (const [a, b] of BOX_EDGES) pushSegment(positions, corners[a], corners[b]);
  }
  if (scene.faceGrids && view) {
    const [bx, by, bz] = scene.box;
    const nearX = edgeState?.nearX ?? 1;
    const nearY = edgeState?.nearY ?? -1;
    const zFace = edgeState?.zFace ?? -1;
    // Back faces: opposite to the camera-facing X/Y sides, and `zFace` (bottom from above, top from below).
    const backX = -nearX * bx;
    const backY = -nearY * by;
    const backZ = zFace * bz;
    const tX = (tickCache?.[0] || autoTicks(view[0][0], view[0][1])).majors;
    const tY = (tickCache?.[1] || autoTicks(view[1][0], view[1][1])).majors;
    const tZ = (tickCache?.[2] || autoTicks(view[2][0], view[2][1])).majors;
    const mapAxis = (v, lo, hi, half) => ((v - lo) / (hi - lo)) * 2 * half - half;
    for (const m of tX) {
      const x = mapAxis(m.v, view[0][0], view[0][1], bx);
      if (Math.abs(x) >= bx - 1e-6) continue;
      pushSegment(positions, [x, -by, backZ], [x, by, backZ]);
      pushSegment(positions, [x, backY, -bz], [x, backY, bz]);
    }
    for (const m of tY) {
      const y = mapAxis(m.v, view[1][0], view[1][1], by);
      if (Math.abs(y) >= by - 1e-6) continue;
      pushSegment(positions, [-bx, y, backZ], [bx, y, backZ]);
      pushSegment(positions, [backX, y, -bz], [backX, y, bz]);
    }
    for (const m of tZ) {
      const z = mapAxis(m.v, view[2][0], view[2][1], bz);
      if (Math.abs(z) >= bz - 1e-6) continue;
      pushSegment(positions, [-bx, backY, z], [bx, backY, z]);
      pushSegment(positions, [backX, -by, z], [backX, by, z]);
    }
  }
  return new Float32Array(positions);
}

// Selects smooth view-dependent edge state with angular hysteresis.
function selectAxisEdges(box, camera, prevState) {
  const corners = boxCorners(box);
  const project = (point) => projectPoint(point, camera, 1, 1);

  // Horizontal axes sit on bottom face (`-1`) when viewing from above, or top face (`+1`)
  // when viewing from underneath (`el < 0`), with hysteresis to prevent flickering across el = 0.
  let zFace = prevState?.zFace ?? -1;
  const topDepth = project([0, 0, box[2]]).depth;
  const botDepth = project([0, 0, -box[2]]).depth;
  const zScale = Math.max(box[2], 1e-6);
  if (zFace === -1 && botDepth - topDepth > EDGE_HYSTERESIS * zScale) zFace = 1;
  else if (zFace === 1 && topDepth - botDepth > EDGE_HYSTERESIS * zScale) zFace = -1;

  // X sits on the nearer y-face, Y sits on the nearer x-face, with hysteresis deadband.
  const zCoord = zFace * box[2];
  const dPosY = project([0, box[1], zCoord]).depth;
  const dNegY = project([0, -box[1], zCoord]).depth;
  let nearY = prevState?.nearY ?? (dPosY > dNegY ? 1 : -1);
  const yScale = Math.max(box[1], 1e-6);
  if (nearY === 1 && dNegY - dPosY > EDGE_HYSTERESIS * yScale) nearY = -1;
  else if (nearY === -1 && dPosY - dNegY > EDGE_HYSTERESIS * yScale) nearY = 1;

  const dPosX = project([box[0], 0, zCoord]).depth;
  const dNegX = project([-box[0], 0, zCoord]).depth;
  let nearX = prevState?.nearX ?? (dPosX > dNegX ? 1 : -1);
  const xScale = Math.max(box[0], 1e-6);
  if (nearX === 1 && dNegX - dPosX > EDGE_HYSTERESIS * xScale) nearX = -1;
  else if (nearX === -1 && dPosX - dNegX > EDGE_HYSTERESIS * xScale) nearX = 1;

  // Z-axis is always pinned to the leftmost vertical silhouette edge (`minIndex`):
  // when two adjacent vertical edges pass on the left silhouette, they project onto nearly
  // the same screen X line, eliminating cross-screen left<->right teleports.
  let minX = Infinity;
  let zIndex = 0;
  for (let idx = 0; idx < 4; idx += 1) {
    const x = project(corners[idx]).x;
    if (x < minX) {
      minX = x;
      zIndex = idx;
    }
  }

  return {
    nearX,
    nearY,
    zFace,
    zIndex,
    key: `${nearX},${nearY},${zFace},${zIndex}`,
  };
}

// Box edges and camera-dependent axis edges/ticks for the current view and camera.
export function buildAxes(scene, view, camera, theme, prevState, tickCache, skipBox = false) {
  const axisColor = theme.axis;
  const labelColor = theme.label;
  const flags = normalizeAxesFlags(scene.axes);
  const anyAxes = flags[0] || flags[1] || flags[2];
  const axisPositions = [];
  const axes = [];
  const edgeState =
    anyAxes || scene.faceGrids ? selectAxisEdges(scene.box, camera, prevState) : prevState || null;
  const positions = skipBox ? null : buildBoxPositions(scene, view, edgeState, tickCache);

  if (anyAxes) {
    const { nearX, nearY, zFace, zIndex } = edgeState;
    const corners = boxCorners(scene.box);
    const [bx, by, bz] = scene.box;
    const zPlane = zFace * bz;
    const zCorner = corners[zIndex];

    const definitions = [
      { axis: 0, origin: [-bx, nearY * by, zPlane], end: [bx, nearY * by, zPlane] },
      { axis: 1, origin: [nearX * bx, -by, zPlane], end: [nearX * bx, by, zPlane] },
      { axis: 2, origin: [zCorner[0], zCorner[1], -bz], end: [zCorner[0], zCorner[1], bz] },
    ];
    const axisLabels = scene.labels?.axes || [null, null, null];

    for (const def of definitions) {
      if (!flags[def.axis]) continue;
      pushSegment(axisPositions, def.origin, def.end);
      const [low, high] = view[def.axis];
      const cached = tickCache?.[def.axis] || autoTicks(low, high);
      if (!(cached.step > 0) || !Number.isFinite(cached.step)) continue;
      axes.push({
        ...def,
        step: cached.step,
        label: axisLabels[def.axis] || null,
        ticks: ticksOn(def.origin, def.end, low, high, cached),
      });
    }
  }

  return {
    positions,
    axisPositions: new Float32Array(axisPositions),
    axes,
    axisColor,
    labelColor,
    edgeState,
  };
}

function axisFrames(axes, camera, scaleX, scaleY, width, height) {
  const project = (point) => {
    const p = projectPoint(point, camera, scaleX, scaleY);
    return { x: (p.x * 0.5 + 0.5) * width, y: (1 - (p.y * 0.5 + 0.5)) * height };
  };
  const center = project([0, 0, 0]);
  const frames = [];
  for (const axis of axes.axes) {
    const a = project(axis.origin);
    const b = project(axis.end);
    const dx = b.x - a.x;
    const dy = b.y - a.y;
    const length = Math.hypot(dx, dy);
    if (!(length > 1)) continue;
    const markX = -dy / length;
    const markY = dx / length;
    let perpX = markX;
    let perpY = markY;
    const midX = (a.x + b.x) / 2;
    const midY = (a.y + b.y) / 2;
    if (perpX * (center.x - midX) + perpY * (center.y - midY) > 0) {
      perpX = -perpX;
      perpY = -perpY;
    }
    const anchor = perpX < -0.5 ? "end" : perpX > 0.5 ? "start" : "center";
    frames.push({ axis, project, a, b, midX, midY, markX, markY, perpX, perpY, anchor });
  }
  return frames;
}

function layoutLabels(frames, ctx, width, height) {
  const placed = [];
  const labels = [];
  for (const frame of frames) {
    const labeled = thinLabels(frame.axis, frame.project);
    let maxTickW = 0;
    for (const tick of frame.axis.ticks) {
      if (!tick.text || !labeled.has(tick)) continue;
      const p = frame.project(tick.at);
      const offset = frame.anchor === "center" ? TICK_LABEL_OFFSET : TICK_LABEL_SIDE_OFFSET;
      const x = p.x + frame.perpX * offset;
      const y = p.y + frame.perpY * offset;
      if (
        x < -LABEL_CLIP_MARGIN_X ||
        x > width + LABEL_CLIP_MARGIN_X ||
        y < -LABEL_CLIP_MARGIN_Y ||
        y > height + LABEL_CLIP_MARGIN_Y
      )
        continue;
      const textWidth = ctx.measureText(tick.text).width;
      if (textWidth > maxTickW) maxTickW = textWidth;
      const left =
        frame.anchor === "end" ? x - textWidth : frame.anchor === "start" ? x : x - textWidth / 2;
      const box = {
        left: left - LABEL_GAP,
        right: left + textWidth + LABEL_GAP,
        top: y - TICK_FONT_SIZE / 2 - LABEL_GAP,
        bottom: y + TICK_FONT_SIZE / 2 + LABEL_GAP,
      };
      if (placed.some((other) => overlaps(other, box))) continue;
      placed.push(box);
      labels.push({ text: tick.text, x, y, anchor: frame.anchor, box });
    }
    frame.maxTickW = maxTickW;
  }
  return labels;
}

// Fast conservative label room estimation: measures worst-case tick width (including a zoomed
// specimen like `"-0.025"` so zoomed-in labels never clip off the card) + optional AxesLabel
// room in O(1) text measurements rather than 80 full `buildAxes` passes.
export function labelPads(scene, view, _camera, _scaleX, _scaleY, _width, _height, ctx) {
  const flags = normalizeAxesFlags(scene.axes);
  if (!flags[0] && !flags[1] && !flags[2]) {
    return { left: 0, right: 0, top: 0, bottom: 0 };
  }
  const savedFont = ctx.font;
  ctx.font = TICK_FONT_SIZE + "px " + PLOT_FONT;
  let maxW = ctx.measureText(ZOOM_LABEL_SPECIMEN).width;
  for (let axis = 0; axis < 3; axis += 1) {
    if (!flags[axis]) continue;
    const majors = autoTicks(view[axis][0], view[axis][1]).majors;
    for (let i = 0; i < majors.length; i += 1) {
      const w = ctx.measureText(majors[i].t).width;
      if (w > maxW) maxW = w;
    }
  }
  const axisLabels = scene.labels?.axes || [null, null, null];
  let extraAxisW = 0;
  let extraAxisH = 0;
  ctx.font = AXIS_LABEL_FONT_SIZE + "px " + PLOT_FONT;
  for (let axis = 0; axis < 3; axis += 1) {
    const lbl = axisLabels[axis];
    if (!lbl || !flags[axis]) continue;
    const w = ctx.measureText(lbl.t || "").width;
    if (axis === 2) extraAxisW = Math.max(extraAxisW, w + AXIS_LABEL_GAP);
    else extraAxisH = Math.max(extraAxisH, AXIS_LABEL_FONT_SIZE + AXIS_LABEL_GAP);
  }
  ctx.font = savedFont;

  const sidePad = Math.ceil(TICK_LABEL_SIDE_OFFSET + maxW + LABEL_GAP + extraAxisW);
  const vertPad = Math.ceil(TICK_LABEL_OFFSET + TICK_FONT_SIZE * 0.6 + LABEL_GAP + extraAxisH);
  return {
    left: sidePad,
    right: Math.ceil(TICK_LABEL_SIDE_OFFSET + maxW * 0.65 + LABEL_GAP),
    top: vertPad,
    bottom: vertPad,
  };
}

// Paint tick marks, tick labels, and optional axis labels onto the 2D canvas.
// Returns positioned MathML axis labels (if any) for DOM overlay rendering.
export function drawAxesOverlay(ctx, axes, camera, scaleX, scaleY, width, height) {
  const frames = axisFrames(axes, camera, scaleX, scaleY, width, height);
  ctx.font = TICK_FONT_SIZE + "px " + PLOT_FONT;
  ctx.textBaseline = "middle";
  ctx.lineWidth = 0.5;
  ctx.strokeStyle = cssColor(axes.axisColor, 1);
  ctx.fillStyle = cssColor(axes.labelColor, 1);
  for (const frame of frames) {
    for (const tick of frame.axis.ticks) {
      const mark = tick.major ? TICK_MARK : MINOR_TICK_MARK;
      const p = frame.project(tick.at);
      ctx.beginPath();
      ctx.moveTo(p.x, p.y);
      ctx.lineTo(p.x + frame.markX * mark, p.y + frame.markY * mark);
      ctx.stroke();
    }
  }
  for (const label of layoutLabels(frames, ctx, width, height)) {
    ctx.textAlign = label.anchor;
    ctx.fillText(label.text, label.x, label.y);
  }

  // Axis labels (`AxesLabel`): drawn outward past tick labels at each axis midpoint.
  const mathLabels = [];
  ctx.font = AXIS_LABEL_FONT_SIZE + "px " + PLOT_FONT;
  for (const frame of frames) {
    const lbl = frame.axis.label;
    if (!lbl) continue;
    const clearDist =
      frame.anchor === "center"
        ? TICK_LABEL_OFFSET + TICK_FONT_SIZE + AXIS_LABEL_GAP * 0.6
        : TICK_LABEL_SIDE_OFFSET + (frame.maxTickW || 24) + AXIS_LABEL_GAP * 0.6;
    const lx = frame.midX + frame.perpX * clearDist;
    const ly = frame.midY + frame.perpY * clearDist;
    if (lbl.ml) {
      mathLabels.push({ ml: lbl.ml, x: lx, y: ly, anchor: frame.anchor });
    } else if (lbl.t) {
      ctx.textAlign = frame.anchor;
      ctx.fillText(lbl.t, lx, ly);
    }
  }
  return mathLabels;
}
