// The plot renderer. One canvas draws everything an interactive plot shows: the background, the
// frame, grid and axis lines, ticks, tick labels, static texts - the scene the engine extracts
// from its picture (`engine/src/plot/scene/`) - and the series, from the samples it sends.
//
// The scene carries values, not pixel positions: a tick is a value in the drawing space, a label
// is an offset from its tick, the frame and the data rectangle are in the picture's own user
// units. A pan or a pinch is therefore one affine and a repaint - the frame and the card never
// move, and the labels follow their values at display rate. The picture's contents are never
// read back during a gesture (the SVG is only measured for its box), and there is no second
// rendering path: the same draw runs at rest and while a finger is down.
//
// The markup the engine also sends is never shown for an interactive plot. It is inserted hidden
// because it is what gets saved: the notebook keeps a picture of the plot for other readers,
// while the app draws the scene. The pinned box (the first scene's frame plus its bands and
// padding, set as the SVG's CSS size) keeps the card's size and the user-to-pixel scale constant
// from picture to picture.

import {
  fontPrefix,
  itemWidth,
  LABEL_LINE,
  labelBox,
  labelInk,
  PLOT_FONT,
  textBox,
} from "./plot-metrics.js";
import { linearAutoTicks } from "./plot-ticks.js";
import { parseMathMLElement } from "./render-output.js";

// The renderer's own measurements on its 360 px canvas: a plain dot is 2.3 px wide and an
// `Automatic` marker 3.5 px, so their radii are these fractions of the image width. The minimums
// are CSS pixels too. `paint` converts them to the picture's user units with the current scale.
const MIN_STROKE_CSS_PX = 0.6;
const MIN_MARKER_CSS_PX = 1.5;
const MIN_DASH_CSS_PX = 0.5;
// Woxi draws a filled scatter's stems at the renderer's 1-pixel stroke
// (`stroke_width(RESOLUTION_SCALE)` in plot.rs), which is this fraction of its 360 px reference
// width. A filled curve's area has no stroke.
const WOXI_REFERENCE_WIDTH = 360;
const STEM_WIDTH_FRACTION = 1 / WOXI_REFERENCE_WIDTH;
// Base font size (`--woxi-fs-md`) used for `.woxi-plot-ml` MathML overlay elements, scaled via
// CSS `transform: scale(...)` so we never write `.style.fontSize` (enforced by typography test).
const MATHML_BASE_PX = 14;
// Woxi's `CROSSING_LABEL_CLEARANCE` in `plot_axes.rs` (in display points on a 360-unit width).
const CROSSING_CLEARANCE_PT = 2.6;

// Woxi 0.5.0 default light/dark theme palettes (`woxi/src/functions/plot.rs` and
// `ThemeColors`). Pinned against live `woxi` output by `pins_woxi_light_and_dark_theme_palettes`.
const LIGHT_TO_DARK = {
  "#FFFFFF": "#1A1A1A",
  "#666666": "#999999",
  "#CCCCCC": "#444444",
  "#808080": "#808080",
  "#404040": "#999999",
  "#333333": "#E0E0E0",
  "#000000": "#E0E0E0",
};
const DARK_TO_LIGHT = {
  "#1A1A1A": "#FFFFFF",
  "#999999": "#666666",
  "#555555": "#666666",
  "#444444": "#CCCCCC",
  "#808080": "#808080",
  "#A0A0A0": "#404040",
  "#E0E0E0": "#333333",
};

function swapThemeColor(color, map) {
  if (typeof color !== "string") return color;
  const mapped = map[color.trim().toUpperCase()];
  return mapped || color;
}

function swapRunsTheme(runs, map) {
  if (!runs || !runs.length) return runs;
  return runs.map(function (run) {
    return run.c ? Object.assign({}, run, { c: swapThemeColor(run.c, map) }) : run;
  });
}

// Swaps only Woxi's default dark/light palette on a scene so theme toggles take effect in the
// current frame without a round trip. Explicit user colors (e.g. `Red`) stay untouched.
/**
 * @param {import('./types.js').Scene} scene
 * @param {boolean} isDark
 * @returns {import('./types.js').Scene}
 */
function rethemeScene(scene, isDark) {
  const target = !!isDark;
  if (!scene || !!scene.dark === target) return scene;
  const map = target ? LIGHT_TO_DARK : DARK_TO_LIGHT;
  return {
    box: scene.box,
    frame: scene.frame,
    rect: scene.rect,
    bg: swapThemeColor(scene.bg, map),
    fs: scene.fs ? { c: swapThemeColor(scene.fs.c, map), w: scene.fs.w } : scene.fs,
    rails: scene.rails,
    at: scene.at,
    dark: target,
    lines: scene.lines.map(function (line) {
      return Object.assign({}, line, { c: swapThemeColor(line.c, map) });
    }),
    ticks: scene.ticks.map(function (tick) {
      const l = tick.l
        ? Object.assign({}, tick.l, {
            c: swapThemeColor(tick.l.c, map),
            u: swapRunsTheme(tick.l.u, map),
          })
        : tick.l;
      return Object.assign({}, tick, { c: swapThemeColor(tick.c, map), l: l });
    }),
    texts: scene.texts.map(function (text) {
      return Object.assign({}, text, {
        c: swapThemeColor(text.c, map),
        u: swapRunsTheme(text.u, map),
      });
    }),
  };
}

// The affine from the drawing space (data units, or `log10` decades on a log axis) to the
// picture's own user units, for the drawing-space range `view` drawn onto the scene's data
// rectangle. `ax`/`ay` carry the sign: the picture's y axis grows downward, so the lowest value
// maps to the larger user y.
/**
 * @param {import('./types.js').Scene} scene
 * @param {import('./types.js').View} view
 * @returns {{ ax: number, bx: number, ay: number, by: number }|null}
 */
function sceneMapping(scene, view) {
  if (!scene || !scene.rect || !view || !view.x || !view.y) return null;
  const rect = scene.rect;
  const x0 = view.x[0];
  const x1 = view.x[1];
  const y0 = view.y[0];
  const y1 = view.y[1];
  if (!(x1 > x0) || !(y1 > y0)) return null;
  const ax = (rect[2] - rect[0]) / (x1 - x0);
  const bx = rect[0] - ax * x0;
  const ay = (rect[3] - rect[1]) / (y1 - y0);
  const by = rect[1] - ay * y0;
  if (!isFinite(ax) || !isFinite(ay) || ax === 0 || ay === 0) return null;
  return { ax: ax, bx: bx, ay: ay, by: by };
}

// Drawing space -> screen pixels for the range being drawn: `screenX = a * x + b` and
// `screenY = d * y + f`, in CSS pixels of the canvas.
/**
 * @param {import('./types.js').View} view
 * @param {import('./types.js').Scene} scene
 * @param {import('./types.js').UserRect} box
 * @param {number} scale
 * @returns {import('./types.js').Mapping|null}
 */
function dataMapping(view, scene, box, scale) {
  if (!scene || !scene.rect || !box || !(scale > 0)) return null;
  const map = sceneMapping(scene, view);
  if (!map) return null;
  return {
    a: map.ax * scale,
    b: (map.bx - box.x) * scale,
    d: map.ay * scale,
    f: (map.by - box.y) * scale,
  };
}

// Extra room kept beyond a label's extent, as a fraction of its font size, so that a wider value
// later still fits (the layout does not change for it).
const LABEL_SLACK = 0.35;
// Padding around the frame, as a fraction of its width: the card's own margin, so the canvas's
// background does not end exactly on the plot area. The frame's stroke gets its own half on top.
const FRAME_PAD = 0.004;
// The padding never goes below this, in user units (a fraction of a pixel on a phone), so a tiny
// picture still has an edge to draw.
const PAD_MIN_USER = 1;
// The wire names a tick's edge with one letter. A rail names its side in full.
const SIDE_FIELD = { l: "left", r: "right", t: "top", b: "bottom" };
// A tick whose position is within this much of the frame's edge is drawn. The renderer writes
// coordinates rounded to 0.1 user units. Half a user unit of slack also absorbs the frame's
// stroke without visibly moving the mark.
const FIT_SLACK = 0.5;

// Where a value line is drawn, in user units: its value through the mapping, kept a label's
// width inside the frame on the side its labels sit (its rail). A log axis's origin is its low
// end, so it always sits on the low rail. `line.o` is the axis the line is positioned on.
/**
 * @param {import('./types.js').SceneLine} line
 * @param {{ ax: number, bx: number, ay: number, by: number }} mapping
 * @param {import('./types.js').LogAxes|null} log
 * @param {[number, number, number, number]} frame
 * @param {import('./types.js').Rails|null} rails
 * @returns {number}
 */
function axisPosition(line, mapping, log, frame, rails) {
  const room = rails || { left: 0, right: 0, top: 0, bottom: 0 };
  const horizontal = line.o === "y";
  const low = horizontal ? frame[1] + room.top : frame[0] + room.left;
  const high = horizontal ? frame[1] + frame[3] - room.bottom : frame[0] + frame[2] - room.right;
  if (high < low) return (low + high) / 2;
  // A log axis's origin is its low end: the left of the frame for an x axis, the bottom of it
  // for a y axis (the larger user y), on that side's rail.
  if (log && log[line.o]) return horizontal ? high : low;
  const at = horizontal ? mapping.ay * line.v + mapping.by : mapping.ax * line.v + mapping.bx;
  return Math.min(high, Math.max(low, at));
}

// Where a filled series' baseline is, in the drawing space of the view being drawn. `Axis` is
// zero and `Value` is the user's value. `Bottom`/`Top` are the range the renderer is drawing
// now, which the view supplies (Woxi recomputes them from the render's `y_min`/`y_max`, so
// freezing the picture's range would leave the fill short of the frame edge after a pan). A
// payload without a kind has no baseline. The engine always sends one.
/**
 * @param {{ kind: 'axis'|'bottom'|'top'|'value', value?: number }|null} fill
 * @param {import('./types.js').View} view
 * @returns {number|null}
 */
function fillBaseline(fill, view) {
  if (!fill) return null;
  const y = view && view.y;
  if (fill.kind === "axis") return 0;
  if (fill.kind === "bottom" && y) return y[0];
  if (fill.kind === "top" && y) return y[1];
  if (fill.kind === "value" && typeof fill.value === "number") return fill.value;
  return null;
}

// A tick's base and tip, in user units. A tick on a frame edge stays where the picture drew it.
// One on an axis follows the axis's clamped position. The rail the axis stops on already keeps
// the mark inside the frame, so its direction is never reversed: the label side must not flip,
// and a reversed mark would cross its own label.
/**
 * @param {import('./types.js').SceneTick} tick
 * @param {import('./types.js').Scene} scene
 * @param {{ ax: number, bx: number, ay: number, by: number }} mapping
 * @param {import('./types.js').LogAxes|null} log
 * @param {{ x: number | null, y: number | null }} [axisPositions]
 * @returns {{ base: number, tip: number }|null}
 */
function tickPlace(tick, scene, mapping, log, axisPositions) {
  if (tick.k !== "a") return { base: tick.b, tip: tick.e };
  const baseAxis = tick.o === "x" ? "y" : "x";
  let base = axisPositions ? axisPositions[baseAxis] : undefined;
  if (base === undefined) {
    let line = null;
    for (let i = 0; i < scene.lines.length; i += 1) {
      if (scene.lines[i].o === baseAxis && scene.lines[i].k === "a") {
        line = scene.lines[i];
        break;
      }
    }
    if (!line) return null;
    base = axisPosition(line, mapping, log, scene.frame, scene.rails);
  }
  if (base === null) return null;
  const length = Math.abs(tick.e - tick.b);
  const direction = tick.e >= tick.b ? 1 : -1;
  return { base: base, tip: base + direction * length };
}

// Pins the card's shape onto the (hidden) markup: the layout box, as its width, height and
// aspect ratio. The SVG's own viewBox is left alone - it is the picture the notebook saves -
// and the box the canvas draws in comes from the same layout, so the card cannot resize when
// the renderer's margins change.
/**
 * @param {SVGSVGElement} svg
 * @param {import('./types.js').UserRect} box
 */
function pinBox(svg, box) {
  if (!svg || !box || !(box.width > 0) || !(box.height > 0)) return;
  svg.setAttribute("width", String(box.width));
  svg.setAttribute("height", String(box.height));
  if (svg.style) svg.style.aspectRatio = box.width + " / " + box.height;
}

// The layout a plot keeps, in its own coordinate space, fixed at the first scene:
// - The frame is the plot area. Its shape is the first scene's frame shape (the user's
//   `AspectRatio`), and it never moves or resizes.
// - Rails live inside the frame, on the sides an axis label sits on, and where its marks
//   point. An axis never comes closer to the frame's border than its labels or marks need, so a
//   pinned axis keeps its labels visible without an outer margin and without flipping them.
//   While the axis is not pinned the rail is just plot area.
// - Bands live outside the frame, on the sides an outside label sits on: a frame tick's
//   label (Woxi puts frame labels outside their edge, on whichever edges `FrameTicks` chose) or a
//   static label (`FrameLabel`, `PlotLabel`). Such a label is always at that edge, so the band is
//   always occupied - unlike a margin reserved for an axis that happens to be pinned.
// - The image box is the frame plus its bands plus a small padding for the frame's stroke.
/**
 * @param {import('./types.js').Scene} scene
 * @returns {import('./types.js').Layout|null}
 */
function layoutOf(scene) {
  if (!scene || !scene.frame || !scene.box || !(scene.box[2] > 0)) return null;
  const frame = scene.frame;
  const rails = { left: 0, right: 0, top: 0, bottom: 0 };
  const bands = { left: 0, right: 0, top: 0, bottom: 0 };
  const fonts = { left: 0, right: 0, top: 0, bottom: 0 };
  const extend = function (set, side, value, font) {
    if (!(value > 0)) return;
    const field = SIDE_FIELD[side];
    if (value > set[field]) set[field] = value;
    if (font > fonts[field]) fonts[field] = font;
  };
  // If Woxi placed an unframed axis on/near a frame edge and reserved an outer margin inside
  // `scene.box` for its tick labels (e.g. `Histogram`, `LogPlot`, `ReImPlot`, `DiscretePlot`, or
  // `Plot[Sin[x], {x, 1, 5}]`), keep that side in an outer band instead of an internal rail so
  // the axis stays at the frame edge instead of moving inward on top of solid bars or curves.
  const margin = {
    l: frame[0] - scene.box[0],
    r: scene.box[0] + scene.box[2] - (frame[0] + frame[2]),
    t: frame[1] - scene.box[1],
    b: scene.box[1] + scene.box[3] - (frame[1] + frame[3]),
  };
  const outside = { l: false, r: false, t: false, b: false };
  for (let i = 0; i < scene.ticks.length; i += 1) {
    const tick = scene.ticks[i];
    if (tick.k !== "a" || !tick.l || !Number.isFinite(tick.b)) continue;
    const box = labelBox(tick.l);
    const minMargin = tick.l.s * 0.25;
    if (tick.o === "x") {
      if (box.y1 > 0 && tick.b + box.y1 > frame[1] + frame[3] + FIT_SLACK && margin.b > minMargin) {
        outside.b = true;
      }
      if (box.y0 < 0 && tick.b + box.y0 < frame[1] - FIT_SLACK && margin.t > minMargin) {
        outside.t = true;
      }
    } else {
      if (box.x0 < 0 && tick.b + box.x0 < frame[0] - FIT_SLACK && margin.l > minMargin) {
        outside.l = true;
      }
      if (box.x1 > 0 && tick.b + box.x1 > frame[0] + frame[2] + FIT_SLACK && margin.r > minMargin) {
        outside.r = true;
      }
    }
  }
  const extendOverhang = function (side, tick, box, font) {
    if (!Number.isFinite(tick.at)) return;
    if (side === "t" || side === "b") {
      const leftOver = frame[0] - (tick.at + box.x0);
      const rightOver = tick.at + box.x1 - (frame[0] + frame[2]);
      if (leftOver > 0) extend(bands, "l", leftOver, font);
      if (rightOver > 0) extend(bands, "r", rightOver, font);
    } else {
      const topOver = frame[1] - (tick.at + box.y0);
      const bottomOver = tick.at + box.y1 - (frame[1] + frame[3]);
      if (topOver > 0) extend(bands, "t", topOver, font);
      if (bottomOver > 0) extend(bands, "b", bottomOver, font);
    }
  };
  for (let i = 0; i < scene.ticks.length; i += 1) {
    const tick = scene.ticks[i];
    const label = tick.l;
    const box = label ? labelBox(label) : null;
    if (tick.k === "a") {
      // A mark that points at a frame border needs its own length of rail there (unless that side
      // already uses an outer band): an axis stuck against that border keeps its marks inside the
      // frame, on whichever side it stops. This is every axis tick, labeled or not.
      const mark = Math.abs(tick.e - tick.b);
      if (mark > 0 && Number.isFinite(mark)) {
        const markFont = label ? label.s : 0;
        const markSide =
          tick.o === "x" ? (tick.e >= tick.b ? "b" : "t") : tick.e >= tick.b ? "r" : "l";
        extend(outside[markSide] ? bands : rails, markSide, mark, markFont);
      }
      if (!label) continue;
      // An axis label's reach from the axis, on the side it sits on.
      const side = tick.o === "x" ? (box.y1 > 0 ? "b" : "t") : box.x0 < 0 ? "l" : "r";
      const reach =
        side === "b" ? box.y1 : side === "t" ? -box.y0 : side === "l" ? -box.x0 : box.x1;
      extend(outside[side] ? bands : rails, side, reach, label.s);
      if (outside[side]) extendOverhang(side, tick, box, label.s);
    } else {
      if (!label) continue;
      // A frame tick's label is outside the edge the engine put the tick on. The scene carries
      // that edge (`s`): the base may sit a frame stroke's width inside the rectangle.
      const side = tick.s;
      if (!side) continue;
      const beyond =
        side === "l" ? -box.x0 : side === "r" ? box.x1 : side === "b" ? box.y1 : -box.y0;
      extend(bands, side, beyond, label.s);
      // A label centered near the edge's end overhangs the frame along that edge. Woxi's own
      // padding reserves room for it (`along_x`/`along_y` in plot_padding.rs), so the card does
      // too. Without this a top label at the frame's right end would have no room.
      extendOverhang(side, tick, box, label.s);
    }
  }
  for (let t = 0; t < scene.texts.length; t += 1) {
    const text = scene.texts[t];
    const bounds = textBox(text);
    if (bounds.x0 < frame[0]) extend(bands, "l", frame[0] - bounds.x0, text.s);
    if (bounds.x1 > frame[0] + frame[2]) {
      extend(bands, "r", bounds.x1 - (frame[0] + frame[2]), text.s);
    }
    if (bounds.y0 < frame[1]) extend(bands, "t", frame[1] - bounds.y0, text.s);
    if (bounds.y1 > frame[1] + frame[3]) {
      extend(bands, "b", bounds.y1 - (frame[1] + frame[3]), text.s);
    }
  }
  const sides = ["left", "right", "top", "bottom"];
  for (let k = 0; k < sides.length; k += 1) {
    const key = sides[k];
    // The slack goes only where something is already kept: an empty side costs nothing.
    if (rails[key] > 0) rails[key] += LABEL_SLACK * fonts[key];
    if (bands[key] > 0) bands[key] += LABEL_SLACK * fonts[key];
  }
  const pad = Math.max(PAD_MIN_USER, FRAME_PAD * frame[2], scene.fs ? scene.fs.w / 2 : 0);
  const left = bands.left + pad;
  const top = bands.top + pad;
  const right = bands.right + pad;
  const bottom = bands.bottom + pad;
  return {
    frame: [0, 0, frame[2], frame[3]],
    box: [-left, -top, frame[2] + left + right, frame[3] + top + bottom],
    rails: rails,
    pad: pad,
    refWidth: scene.box[2],
  };
}

// A scene drawn in the layout's coordinates: its frame onto the pinned frame, while font sizes,
// stroke widths, dashes, tick lengths, and label offsets scale by `refWidth / scene.box[2]`
// instead of `sx`/`sy`. That prevents ~9% text/stroke jumps when Woxi narrows `frame[2]` inside
// a fixed 3600-unit `viewBox` to make room for a wider label like `-100.0`.
/**
 * @param {import('./types.js').Scene} scene
 * @param {import('./types.js').Layout} layout
 * @returns {import('./types.js').Scene}
 */
function normalize(scene, layout) {
  if (!scene || !layout) return scene;
  const frame = scene.frame;
  const target = layout.frame;
  if (
    !frame ||
    !target ||
    !(frame[2] > 0) ||
    !(frame[3] > 0) ||
    !(target[2] > 0) ||
    !(target[3] > 0)
  ) {
    return scene;
  }
  const sx = target[2] / frame[2];
  const sy = target[3] / frame[3];
  if (!isFinite(sx) || !isFinite(sy) || sx <= 0 || sy <= 0) return scene;
  const refWidth = layout.refWidth > 0 ? layout.refWidth : scene.box ? scene.box[2] : 0;
  const ink =
    scene.box && scene.box[2] > 0 && refWidth > 0 ? refWidth / scene.box[2] : Math.min(sx, sy);
  const xAt = function (x) {
    return target[0] + (x - frame[0]) * sx;
  };
  const yAt = function (y) {
    return target[1] + (y - frame[1]) * sy;
  };
  const scaleRuns = function (runs) {
    if (!runs || !runs.length) return runs;
    return runs.map(function (run) {
      return run.dx ? Object.assign({}, run, { dx: run.dx * ink }) : run;
    });
  };
  const rect = scene.rect;
  const label = function (source) {
    if (!source) return source;
    const out = {
      t: source.t,
      dx: source.dx * ink,
      dy: source.dy * ink,
      a: source.a,
      s: source.s * ink,
      c: source.c,
    };
    if (source.u) out.u = scaleRuns(source.u);
    return out;
  };
  return {
    box: scene.box
      ? [xAt(scene.box[0]), yAt(scene.box[1]), refWidth, scene.box[3] * ink]
      : scene.box,
    frame: [target[0], target[1], target[2], target[3]],
    rect: [xAt(rect[0]), yAt(rect[1]), xAt(rect[2]), yAt(rect[3])],
    bg: scene.bg,
    fs: scene.fs ? { c: scene.fs.c, w: scene.fs.w * ink } : scene.fs,
    rails: layout.rails,
    at: scene.at,
    dark: scene.dark,
    lines: scene.lines.map(function (line) {
      return {
        o: line.o,
        v: line.v,
        c: line.c,
        w: line.w * ink,
        d: line.d
          ? line.d.map(function (dash) {
              return dash * ink;
            })
          : line.d,
        k: line.k,
      };
    }),
    ticks: scene.ticks.map(function (tick) {
      const across = tick.o === "x" ? yAt : xAt;
      const along = tick.o === "x" ? xAt : yAt;
      const base = across(tick.b);
      return {
        o: tick.o,
        v: tick.v,
        at: along(tick.at),
        b: base,
        e: base + (tick.e - tick.b) * ink,
        k: tick.k,
        s: tick.s,
        c: tick.c,
        w: tick.w * ink,
        l: label(tick.l),
      };
    }),
    texts: scene.texts.map(function (text) {
      const out = {
        t: text.t,
        x: xAt(text.x),
        y: yAt(text.y),
        a: text.a,
        s: text.s * ink,
        c: text.c,
        r: text.r ? { a: text.r.a, x: xAt(text.r.x), y: yAt(text.r.y) } : text.r,
      };
      if (text.u) out.u = scaleRuns(text.u);
      if (text.ml) out.ml = text.ml;
      if (text.i) out.i = true;
      if (text.b) out.b = true;
      if (typeof text.o === "number") out.o = text.o;
      return out;
    }),
  };
}

// The shaped box of a layout, as `mount` and `pinBox` take it. (The layout's box is the frame
// plus its bands and padding. A raw scene's box is the picture's viewBox and is not used to
// size the card - the layout is.)
/**
 * @param {import('./types.js').Layout} layout
 * @returns {import('./types.js').UserRect|null}
 */
function boxOf(layout) {
  if (!layout || !layout.box) return null;
  return { x: layout.box[0], y: layout.box[1], width: layout.box[2], height: layout.box[3] };
}

function measureHandle(handle) {
  if (!handle || !handle.svg || !handle.container) return null;
  const origin = handle.container.getBoundingClientRect();
  const element = handle.svg.getBoundingClientRect();
  if (!element || !(element.width > 0)) return null;
  handle.rect = {
    left: element.left - origin.left,
    top: element.top - origin.top,
    width: element.width,
    height: element.height,
  };
  if (handle.box && handle.box.width > 0) handle.scale = element.width / handle.box.width;
  return handle.rect;
}

/**
 * @param {HTMLElement} container
 * @param {import('./types.js').Scene} scene
 * @param {import('./types.js').Prepared|null} prepared
 * @param {import('./types.js').LogAxes|null} log
 * @param {import('./types.js').UserRect} box
 * @param {() => void} onResize
 * @returns {import('./types.js').Layer|null}
 */
function mount(container, scene, prepared, log, box, onResize) {
  if (!container || !scene || !box || !(box.width > 0) || !(box.height > 0)) return null;
  const svg = container.querySelector("svg");
  if (!svg) return null;
  const canvas = window.document.createElement("canvas");
  canvas.className = "woxi-plot-layer";
  canvas.setAttribute("aria-hidden", "true");
  const context = canvas.getContext("2d");
  if (!context) return null;
  container.appendChild(canvas);
  const handle = {
    container: container,
    svg: svg,
    canvas: canvas,
    context: context,
    scene: scene,
    prepared: prepared || null,
    log: log || { x: false, y: false },
    box: box,
    scale: 1,
    observer: null,
    viewportListener: null,
    rect: null,
    lastStyle: null,
    mathOverlay: null,
    mathKey: "",
  };
  if (onResize) {
    if (window.ResizeObserver) {
      handle.observer = new window.ResizeObserver(function () {
        measureHandle(handle);
        onResize();
      });
      handle.observer.observe(svg);
    } else if (window.addEventListener) {
      handle.viewportListener = function () {
        measureHandle(handle);
        onResize();
      };
      window.addEventListener("resize", handle.viewportListener);
    }
  }
  pinBox(svg, handle.box);
  svg.style.visibility = "hidden";
  measureHandle(handle);
  return handle;
}

// Swaps the hidden archival SVG beneath a live layer without touching its canvas, eliminating
// the blank-frame flash when a rest-time `plot_view` reply carries fresh markup.
/**
 * @param {import('./types.js').Layer} handle
 * @param {SVGSVGElement} newSvg
 */
function replaceSvg(handle, newSvg) {
  if (!handle || !newSvg) return;
  const oldSvg = handle.svg;
  if (oldSvg === newSvg) {
    measureHandle(handle);
    return;
  }
  if (handle.observer) {
    if (oldSvg) handle.observer.unobserve(oldSvg);
    handle.observer.observe(newSvg);
  }
  handle.svg = newSvg;
  measureHandle(handle);
}

// Sets the parts given. A null leaves that part as it is. Failed decodes are handled in the
// controller (they keep the samples and coverage that are still drawn), so this never needs to
// clear a part.
/**
 * @param {import('./types.js').Layer} handle
 * @param {import('./types.js').Scene|null} scene
 * @param {import('./types.js').Prepared|null} prepared
 * @param {import('./types.js').LogAxes|null} log
 */
function update(handle, scene, prepared, log) {
  if (!handle) return;
  if (scene) handle.scene = scene;
  if (prepared) handle.prepared = prepared;
  if (log) handle.log = log;
}

/**
 * @param {import('./types.js').Layer} handle
 */
function unmount(handle) {
  if (!handle) return;
  if (handle.observer) handle.observer.disconnect();
  if (handle.viewportListener) {
    window.removeEventListener("resize", handle.viewportListener);
    handle.viewportListener = null;
  }
  if (handle.svg) handle.svg.style.visibility = "";
  if (handle.canvas.parentNode) handle.canvas.parentNode.removeChild(handle.canvas);
  if (handle.mathOverlay && handle.mathOverlay.parentNode) {
    handle.mathOverlay.parentNode.removeChild(handle.mathOverlay);
  }
  handle.mathOverlay = null;
  handle.mathKey = "";
}

// Clips a drawing-space polygon against one axis-aligned half-plane (Sutherland-Hodgman), so
// steep fills (`Exp[x]`, `Gamma[x]`, `1/x`) never pass `f32`-overflowing coordinates to Skia.
function clipPolyEdge(poly, axis, limit, keepGreater) {
  const n = poly.length / 2;
  if (n < 3) return [];
  const out = [];
  let ax = poly[(n - 1) * 2];
  let ay = poly[(n - 1) * 2 + 1];
  let aIn = keepGreater
    ? axis === 0
      ? ax >= limit
      : ay >= limit
    : axis === 0
      ? ax <= limit
      : ay <= limit;
  for (let i = 0; i < n; i += 1) {
    const bx = poly[i * 2];
    const by = poly[i * 2 + 1];
    const bIn = keepGreater
      ? axis === 0
        ? bx >= limit
        : by >= limit
      : axis === 0
        ? bx <= limit
        : by <= limit;
    if (aIn !== bIn) {
      let ix;
      let iy;
      if (axis === 0) {
        const dx = bx - ax;
        const t = dx !== 0 && Number.isFinite(dx) ? (limit - ax) / dx : 0.5;
        ix = limit;
        iy = ay + t * (by - ay);
      } else {
        const dy = by - ay;
        const t = dy !== 0 && Number.isFinite(dy) ? (limit - ay) / dy : 0.5;
        ix = ax + t * (bx - ax);
        iy = limit;
      }
      if (Number.isFinite(ix) && Number.isFinite(iy)) out.push(ix, iy);
    }
    if (bIn) out.push(bx, by);
    ax = bx;
    ay = by;
    aIn = bIn;
  }
  return out;
}

// Clips and fills a drawing-space polygon inside `[dMinX, dMaxX] × [dMinY, dMaxY]` in `f64`
// before mapping to Canvas user coordinates.
function fillClippedPolygon(context, poly, mapping, dMinX, dMinY, dMaxX, dMaxY) {
  const n = poly.length / 2;
  if (n < 3) return;
  let allInside = true;
  for (let i = 0; i < n; i += 1) {
    const x = poly[i * 2];
    const y = poly[i * 2 + 1];
    if (x < dMinX || x > dMaxX || y < dMinY || y > dMaxY) {
      allInside = false;
      break;
    }
  }
  let clipped = poly;
  if (!allInside) {
    clipped = clipPolyEdge(clipped, 0, dMinX, true);
    clipped = clipPolyEdge(clipped, 0, dMaxX, false);
    clipped = clipPolyEdge(clipped, 1, dMinY, true);
    clipped = clipPolyEdge(clipped, 1, dMaxY, false);
  }
  const m = clipped.length / 2;
  if (m < 3) return;
  const ax = mapping.ax;
  const bx = mapping.bx;
  const ay = mapping.ay;
  const by = mapping.by;
  context.beginPath();
  context.moveTo(clipped[0] * ax + bx, clipped[1] * ay + by);
  for (let i = 1; i < m; i += 1) {
    context.lineTo(clipped[i * 2] * ax + bx, clipped[i * 2 + 1] * ay + by);
  }
  context.closePath();
  context.fill();
}

// The curve closed down to a horizontal baseline, for `Filling`.
function fillSeriesToBaseline(context, series, mapping, baseline, dMinX, dMinY, dMaxX, dMaxY) {
  const points = series.points;
  const count = series.count;
  if (count < 2) return;
  const base = Math.max(dMinY, Math.min(dMaxY, baseline));
  const poly = new Array((count + 2) * 2);
  poly[0] = points[0];
  poly[1] = base;
  for (let i = 0; i < count; i += 1) {
    poly[(i + 1) * 2] = points[i * 2];
    poly[(i + 1) * 2 + 1] = points[i * 2 + 1];
  }
  poly[(count + 1) * 2] = points[(count - 1) * 2];
  poly[(count + 1) * 2 + 1] = base;
  fillClippedPolygon(context, poly, mapping, dMinX, dMinY, dMaxX, dMaxY);
}

// The region between two single-run curves, for `Filling -> {i -> {j}}`.
function fillBetweenSeries(context, series, target, mapping, dMinX, dMinY, dMaxX, dMaxY) {
  const a = series.points;
  const b = target.points;
  const total = series.count + target.count;
  if (total < 3) return;
  const poly = new Array(total * 2);
  let k = 0;
  for (let i = 0; i < series.count; i += 1) {
    poly[k] = a[i * 2];
    poly[k + 1] = a[i * 2 + 1];
    k += 2;
  }
  for (let j = target.count - 1; j >= 0; j -= 1) {
    poly[k] = b[j * 2];
    poly[k + 1] = b[j * 2 + 1];
    k += 2;
  }
  fillClippedPolygon(context, poly, mapping, dMinX, dMinY, dMaxX, dMaxY);
}

// Liang-Barsky segment clipping in `f64` drawing space, writing clipped endpoints to `out`.
// Prevents Skia `f32` (`SkScalar`) overflow on off-screen values like `Exp[700]` or `Gamma[37]`
// and preserves full `f64` precision under deep zoom at large offsets.
function clipSegment(x0, y0, x1, y1, minX, minY, maxX, maxY, out) {
  if (
    x0 >= minX &&
    x0 <= maxX &&
    y0 >= minY &&
    y0 <= maxY &&
    x1 >= minX &&
    x1 <= maxX &&
    y1 >= minY &&
    y1 <= maxY
  ) {
    out.x0 = x0;
    out.y0 = y0;
    out.x1 = x1;
    out.y1 = y1;
    out.clippedStart = false;
    out.clippedEnd = false;
    return true;
  }
  if (
    (x0 < minX && x1 < minX) ||
    (x0 > maxX && x1 > maxX) ||
    (y0 < minY && y1 < minY) ||
    (y0 > maxY && y1 > maxY)
  ) {
    return false;
  }
  let t0 = 0;
  let t1 = 1;
  const dx = x1 - x0;
  const dy = y1 - y0;
  if (!Number.isFinite(dx) || !Number.isFinite(dy)) return false;
  // Left: x >= minX (-dx * t <= x0 - minX)
  if (dx === 0) {
    if (x0 < minX || x0 > maxX) return false;
  } else {
    const rLeft = (minX - x0) / dx;
    const rRight = (maxX - x0) / dx;
    const enterX = dx > 0 ? rLeft : rRight;
    const leaveX = dx > 0 ? rRight : rLeft;
    if (enterX > t0) t0 = enterX;
    if (leaveX < t1) t1 = leaveX;
    if (t0 > t1) return false;
  }
  // Bottom/Top: minY <= y <= maxY
  if (dy === 0) {
    if (y0 < minY || y0 > maxY) return false;
  } else {
    const rLow = (minY - y0) / dy;
    const rHigh = (maxY - y0) / dy;
    const enterY = dy > 0 ? rLow : rHigh;
    const leaveY = dy > 0 ? rHigh : rLow;
    if (enterY > t0) t0 = enterY;
    if (leaveY < t1) t1 = leaveY;
    if (t0 > t1) return false;
  }
  const cx0 = t0 > 0 ? Math.max(minX, Math.min(maxX, x0 + t0 * dx)) : x0;
  const cy0 = t0 > 0 ? Math.max(minY, Math.min(maxY, y0 + t0 * dy)) : y0;
  const cx1 = t1 < 1 ? Math.max(minX, Math.min(maxX, x0 + t1 * dx)) : x1;
  const cy1 = t1 < 1 ? Math.max(minY, Math.min(maxY, y0 + t1 * dy)) : y1;
  if (
    !Number.isFinite(cx0) ||
    !Number.isFinite(cy0) ||
    !Number.isFinite(cx1) ||
    !Number.isFinite(cy1)
  ) {
    return false;
  }
  out.x0 = cx0;
  out.y0 = cy0;
  out.x1 = cx1;
  out.y1 = cy1;
  out.clippedStart = t0 > 0;
  out.clippedEnd = t1 < 1;
  return true;
}

const CLIP_SEG = { x0: 0, y0: 0, x1: 0, y1: 0, clippedStart: false, clippedEnd: false };

function strokeClippedSeries(context, entry, mapping, dMinX, dMinY, dMaxX, dMaxY) {
  const pts = entry.points;
  const count = entry.count;
  const ax = mapping.ax;
  const bx = mapping.bx;
  const ay = mapping.ay;
  const by = mapping.by;
  let inPath = false;
  let anyDrawn = false;
  let allInside = true;
  context.beginPath();
  for (let i = 0; i < count - 1; i += 1) {
    const x0 = pts[i * 2];
    const y0 = pts[i * 2 + 1];
    const x1 = pts[(i + 1) * 2];
    const y1 = pts[(i + 1) * 2 + 1];
    if (!clipSegment(x0, y0, x1, y1, dMinX, dMinY, dMaxX, dMaxY, CLIP_SEG)) {
      inPath = false;
      allInside = false;
      continue;
    }
    if (!inPath || CLIP_SEG.clippedStart) {
      context.moveTo(CLIP_SEG.x0 * ax + bx, CLIP_SEG.y0 * ay + by);
    }
    context.lineTo(CLIP_SEG.x1 * ax + bx, CLIP_SEG.y1 * ay + by);
    anyDrawn = true;
    if (CLIP_SEG.clippedStart || CLIP_SEG.clippedEnd) allInside = false;
    inPath = !CLIP_SEG.clippedEnd;
  }
  if (!anyDrawn) return;
  if (entry.closed && allInside && inPath) context.closePath();
  context.stroke();
}

// The corner of a triangle marker as a fraction of its radius, from Woxi's `▲` outline: the
// apex is at (0, 4.33) and the base corners at (±4.99, -4.32) on its reference canvas (`▼` is
// the mirror). The client draws a triangle rather than the glyph, so the proportions travel.
const TRIANGLE_APEX = 4.33 / 4.99;
const TRIANGLE_BASE = 4.32 / 4.99;

function drawMarker(context, kind, x, y, radius, open) {
  context.beginPath();
  if (kind === "square") {
    context.rect(x - radius, y - radius, radius * 2, radius * 2);
  } else if (kind === "diamond") {
    context.moveTo(x, y - radius);
    context.lineTo(x + radius, y);
    context.lineTo(x, y + radius);
    context.lineTo(x - radius, y);
    context.closePath();
  } else if (kind === "up" || kind === "down") {
    const sign = kind === "up" ? -1 : 1;
    context.moveTo(x, y + sign * radius * TRIANGLE_APEX);
    context.lineTo(x + radius, y - sign * radius * TRIANGLE_BASE);
    context.lineTo(x - radius, y - sign * radius * TRIANGLE_BASE);
    context.closePath();
  } else {
    context.arc(x, y, radius, 0, Math.PI * 2);
  }
  if (open) {
    context.stroke();
  } else {
    context.fill();
  }
}

// Computes the vertical (`x`) and horizontal (`y`) axis positions and whether each is clamped
// to a rail, so perpendicular axes stop cleanly instead of stabbing through tick labels.
function axisSpanInfo(scene, mapping, log, frameRect, rails) {
  const room = rails || { left: 0, right: 0, top: 0, bottom: 0 };
  const frame = scene.frame;
  const xLow = frame[0] + room.left;
  const xHigh = frame[0] + frame[2] - room.right;
  const yLow = frame[1] + room.top;
  const yHigh = frame[1] + frame[3] - room.bottom;
  let xPos = null;
  let xClamped = null;
  let yPos = null;
  let yClamped = null;
  for (let i = 0; i < scene.lines.length; i += 1) {
    const line = scene.lines[i];
    if (line.k !== "a") continue;
    if (line.o === "x" && xPos === null) {
      xPos = axisPosition(line, mapping, log, frame, rails);
      if (log && log.x) {
        xClamped = "low";
      } else if (xHigh >= xLow) {
        const raw = mapping.ax * line.v + mapping.bx;
        if (raw < xLow - 0.5) xClamped = "low";
        else if (raw > xHigh + 0.5) xClamped = "high";
      }
    } else if (line.o === "y" && yPos === null) {
      yPos = axisPosition(line, mapping, log, frame, rails);
      if (log && log.y) {
        yClamped = "high";
      } else if (yHigh >= yLow) {
        const raw = mapping.ay * line.v + mapping.by;
        if (raw < yLow - 0.5) yClamped = "low";
        else if (raw > yHigh + 0.5) yClamped = "high";
      }
    }
  }
  const xStart = xClamped === "low" && xPos !== null ? xPos : frameRect.x;
  const xEnd = xClamped === "high" && xPos !== null ? xPos : frameRect.x + frameRect.width;
  const yStart = yClamped === "low" && yPos !== null ? yPos : frameRect.y;
  const yEnd = yClamped === "high" && yPos !== null ? yPos : frameRect.y + frameRect.height;
  return { xPos, yPos, xStart, xEnd, yStart, yEnd };
}

// Draws the value lines: an axis is clamped to its rails (and stops at a clamped perpendicular
// axis rail so it cannot stab through labels), a grid line is drawn at its value, and a fixed
// partial-frame line (`k === 'f'`) stays pinned to its frame edge.
function paintLines(context, scene, mapping, log, frameRect, rails, axes) {
  context.save();
  context.beginPath();
  context.rect(frameRect.x - 1, frameRect.y - 1, frameRect.width + 2, frameRect.height + 2);
  context.clip();
  for (let l = 0; l < scene.lines.length; l += 1) {
    const line = scene.lines[l];
    context.strokeStyle = line.c;
    context.lineWidth = line.w;
    context.setLineDash(line.d || []);
    context.beginPath();
    if (line.k === "f") {
      if (line.o === "x") {
        const x = line.v >= 0.5 ? frameRect.x + frameRect.width : frameRect.x;
        context.moveTo(x, frameRect.y);
        context.lineTo(x, frameRect.y + frameRect.height);
      } else {
        const y = line.v >= 0.5 ? frameRect.y + frameRect.height : frameRect.y;
        context.moveTo(frameRect.x, y);
        context.lineTo(frameRect.x + frameRect.width, y);
      }
      context.stroke();
      continue;
    }
    const along =
      line.k === "a"
        ? line.o === "x" && axes.xPos !== null
          ? axes.xPos
          : line.o === "y" && axes.yPos !== null
            ? axes.yPos
            : axisPosition(line, mapping, log, scene.frame, rails)
        : line.o === "x"
          ? mapping.ax * line.v + mapping.bx
          : mapping.ay * line.v + mapping.by;
    if (line.o === "x") {
      const y0 = line.k === "a" ? axes.yStart : frameRect.y;
      const y1 = line.k === "a" ? axes.yEnd : frameRect.y + frameRect.height;
      context.moveTo(along, y0);
      context.lineTo(along, y1);
    } else {
      const x0 = line.k === "a" ? axes.xStart : frameRect.x;
      const x1 = line.k === "a" ? axes.xEnd : frameRect.x + frameRect.width;
      context.moveTo(x0, along);
      context.lineTo(x1, along);
    }
    context.stroke();
  }
  context.setLineDash([]);
  context.restore();
}

// The series, mapped through the view and clipped in `f64` drawing space before touching Canvas,
// preventing Skia `f32` overflow and preserving precision under deep zoom.
function paintSeries(context, scene, prepared, mapping, view, scale) {
  if (!prepared) return;
  const dataRect = scene.rect;
  const rectLeft = Math.min(dataRect[0], dataRect[2]);
  const rectRight = Math.max(dataRect[0], dataRect[2]);
  const rectTop = Math.min(dataRect[1], dataRect[3]);
  const rectBottom = Math.max(dataRect[1], dataRect[3]);
  context.save();
  context.beginPath();
  context.rect(rectLeft, rectTop, rectRight - rectLeft, rectBottom - rectTop);
  context.clip();
  // The samples' stroke, dash and marker sizes are fractions of the picture's image width, which
  // is the scene's own box, not the card's (the card adds the label bands). `normalize` maps the
  // box like the frame, so a picture laid out again at another range keeps the same fraction.
  const image = scene.box[2];
  const strokeFloor = MIN_STROKE_CSS_PX / scale;
  const dashFloor = MIN_DASH_CSS_PX / scale;
  const markerFloor = MIN_MARKER_CSS_PX / scale;
  for (let i = 0; i < prepared.series.length; i += 1) {
    const entry = prepared.series[i];
    const lineWidth = Math.max(strokeFloor, entry.width * image);
    const pad = Math.max(20, lineWidth * 4);
    const xA = (rectLeft - pad - mapping.bx) / mapping.ax;
    const xB = (rectRight + pad - mapping.bx) / mapping.ax;
    const yA = (rectBottom + pad - mapping.by) / mapping.ay;
    const yB = (rectTop - pad - mapping.by) / mapping.ay;
    const dMinX = Math.min(xA, xB);
    const dMaxX = Math.max(xA, xB);
    const dMinY = Math.min(yA, yB);
    const dMaxY = Math.max(yA, yB);
    // The fill's baseline is a drawing-space value. A fixed value is pinned to the data. A
    // `Top`/`Bottom` reference follows the view, as Woxi's own render does.
    const baseline = fillBaseline(entry.fill, view);
    if (entry.fill && entry.fill.kind === "series") {
      const target =
        typeof entry.fill.to === "number" ? prepared.series[entry.fill.to] || null : null;
      if (target && target.count > 0 && entry.count > 0 && !entry.scatter) {
        context.globalAlpha = Math.max(0, Math.min(1, entry.fill.opacity));
        context.fillStyle = entry.fill.color || entry.color;
        fillBetweenSeries(context, entry, target, mapping, dMinX, dMinY, dMaxX, dMaxY);
        context.globalAlpha = 1;
      }
    } else if (entry.fill && baseline !== null && isFinite(baseline)) {
      context.globalAlpha = Math.max(0, Math.min(1, entry.fill.opacity));
      context.strokeStyle = entry.fill.color || entry.color;
      context.fillStyle = entry.fill.color || entry.color;
      if (entry.scatter) {
        // Woxi's stems are a one-pixel stroke on its 360 px reference canvas, whatever the
        // curve's `Thick`/`Thin`. The payload's fill opacity carries its 0.3 default.
        context.lineWidth = Math.max(strokeFloor, image * STEM_WIDTH_FRACTION);
        const clampedBase = Math.max(dMinY, Math.min(dMaxY, baseline));
        const baseY = clampedBase * mapping.ay + mapping.by;
        context.beginPath();
        for (let j = 0; j < entry.count; j += 1) {
          const sx = entry.points[j * 2];
          if (sx < dMinX || sx > dMaxX) continue;
          const sy = entry.points[j * 2 + 1];
          if ((sy < dMinY && baseline < dMinY) || (sy > dMaxY && baseline > dMaxY)) continue;
          const clampedY = Math.max(dMinY, Math.min(dMaxY, sy));
          const ux = sx * mapping.ax + mapping.bx;
          context.moveTo(ux, clampedY * mapping.ay + mapping.by);
          context.lineTo(ux, baseY);
        }
        context.stroke();
      } else {
        fillSeriesToBaseline(context, entry, mapping, baseline, dMinX, dMinY, dMaxX, dMaxY);
      }
      context.globalAlpha = 1;
    }
    if (entry.count > 1 && !entry.scatter) {
      context.globalAlpha = Math.max(0, Math.min(1, entry.opacity));
      context.strokeStyle = entry.color;
      context.lineWidth = lineWidth;
      context.lineJoin = "round";
      context.lineCap = entry.dashes && entry.dashes.indexOf(0) >= 0 ? "round" : "butt";
      if (entry.dashes) {
        const dashes = [];
        for (let d = 0; d < entry.dashes.length; d += 1) {
          dashes.push(Math.max(dashFloor, entry.dashes[d] * image));
        }
        context.setLineDash(dashes);
      } else {
        context.setLineDash([]);
      }
      strokeClippedSeries(context, entry, mapping, dMinX, dMinY, dMaxX, dMaxY);
      context.setLineDash([]);
      context.globalAlpha = 1;
    }
    if (entry.radius > 0) {
      const radius = Math.max(markerFloor, entry.radius * image);
      context.globalAlpha = Math.max(0, Math.min(1, entry.opacity));
      context.fillStyle = entry.color;
      context.strokeStyle = entry.color;
      context.lineWidth = lineWidth;
      const kind = entry.marker || "circle";
      for (let k = 0; k < entry.count; k += 1) {
        const px = entry.points[k * 2];
        const py = entry.points[k * 2 + 1];
        if (px < dMinX || px > dMaxX || py < dMinY || py > dMaxY) continue;
        const markerX = px * mapping.ax + mapping.bx;
        const markerY = py * mapping.ay + mapping.by;
        // Culled by the clip, not by the frame: outside it nothing would be drawn anyway.
        if (markerX < rectLeft - radius || markerX > rectRight + radius) continue;
        if (markerY < rectTop - radius || markerY > rectBottom + radius) continue;
        drawMarker(context, kind, markerX, markerY, radius, entry.markerOpen);
      }
      context.globalAlpha = 1;
    }
  }
  context.restore();
}

function paintStyledText(context, text, runs, x, y, size, anchor, color, italic, bold, opacity) {
  const alpha = typeof opacity === "number" && opacity < 1 ? opacity : 1;
  if (alpha < 1) context.globalAlpha = alpha;
  context.textBaseline = "alphabetic";
  if (!runs || !runs.length) {
    context.font = fontPrefix(italic, bold) + size + "px " + PLOT_FONT;
    context.fillStyle = color;
    context.textAlign = anchor === "middle" ? "center" : anchor === "end" ? "right" : "left";
    context.fillText(text, x, y);
    if (alpha < 1) context.globalAlpha = 1;
    return;
  }
  const totalW = itemWidth({ t: text, u: runs, s: size, i: italic, b: bold });
  let cursor = anchor === "middle" ? x - totalW / 2 : anchor === "end" ? x - totalW : x;
  context.textAlign = "left";
  for (let i = 0; i < runs.length; i += 1) {
    const run = runs[i];
    if (run.dx) cursor += run.dx;
    const runSize = size * (run.sc || 1);
    const dy = run.sh === "u" ? -0.38 * size : run.sh === "d" ? 0.22 * size : 0;
    context.font = fontPrefix(!!run.i, !!run.b) + runSize + "px " + PLOT_FONT;
    context.fillStyle = run.c || color;
    context.fillText(run.t, cursor, y + dy);
    cursor += itemWidth({ t: run.t, s: runSize, i: !!run.i, b: !!run.b });
  }
  if (alpha < 1) context.globalAlpha = 1;
}

// Reuses the tick-mark and label styling templates extracted from Woxi's scene to synthesize
// linear automatic ticks locally at 60 fps during pan/zoom.
function synthesizeAxisTicks(sceneTicks, axis, range, mapping) {
  const groups = new Map();
  for (let i = 0; i < sceneTicks.length; i += 1) {
    const tick = sceneTicks[i];
    if (tick.o !== axis) continue;
    const key = tick.k + ":" + (tick.s || "");
    let g = groups.get(key);
    if (!g) {
      g = { major: null, majorLen: -1, minor: null, minorLen: Infinity, label: null };
      groups.set(key, g);
    }
    const len = Math.abs(tick.e - tick.b);
    if (len > g.majorLen) {
      g.majorLen = len;
      g.major = tick;
    }
    if (!tick.l && len < g.minorLen) {
      g.minorLen = len;
      g.minor = tick;
    }
    if (tick.l && !g.label) g.label = tick.l;
  }
  if (!groups.size) return [];
  const generated = linearAutoTicks(range[0], range[1]);
  const out = [];
  groups.forEach(function (g) {
    const maj = g.major;
    if (!maj) return;
    const dir = maj.e >= maj.b ? 1 : -1;
    const minTick = g.minor;
    const minLen = minTick && g.minorLen < g.majorLen * 0.9 ? g.minorLen : g.majorLen * (2.4 / 4.0);
    const minE = maj.b + dir * minLen;
    for (let i = 0; i < generated.majors.length; i += 1) {
      const m = generated.majors[i];
      const at = axis === "x" ? mapping.ax * m.v + mapping.bx : mapping.ay * m.v + mapping.by;
      out.push({
        o: axis,
        v: m.v,
        at: at,
        b: maj.b,
        e: maj.e,
        k: maj.k,
        s: maj.s,
        c: maj.c,
        w: maj.w,
        l: g.label
          ? {
              t: m.t,
              dx: g.label.dx,
              dy: g.label.dy,
              a: g.label.a,
              s: g.label.s,
              c: g.label.c,
            }
          : null,
      });
    }
    for (let j = 0; j < generated.minors.length; j += 1) {
      const v = generated.minors[j];
      const at = axis === "x" ? mapping.ax * v + mapping.bx : mapping.ay * v + mapping.by;
      out.push({
        o: axis,
        v: v,
        at: at,
        b: minTick ? minTick.b : maj.b,
        e: minTick ? minTick.b + dir * minLen : minE,
        k: maj.k,
        s: maj.s,
        c: minTick ? minTick.c : maj.c,
        w: minTick ? minTick.w : maj.w,
        l: null,
      });
    }
  });
  return out;
}

function resolveTicks(scene, view, log, mapping, localTicks) {
  if (!localTicks || !scene.at || !view) return scene.ticks;
  const synthX = !!(scene.at[0] && !(log && log.x) && view.x);
  const synthY = !!(scene.at[1] && !(log && log.y) && view.y);
  if (!synthX && !synthY) return scene.ticks;
  const out = [];
  if (synthX) {
    const xs = synthesizeAxisTicks(scene.ticks, "x", view.x, mapping);
    for (let i = 0; i < xs.length; i += 1) out.push(xs[i]);
  }
  if (synthY) {
    const ys = synthesizeAxisTicks(scene.ticks, "y", view.y, mapping);
    for (let i = 0; i < ys.length; i += 1) out.push(ys[i]);
  }
  if (!synthX || !synthY) {
    for (let i = 0; i < scene.ticks.length; i += 1) {
      const t = scene.ticks[i];
      if ((t.o === "x" && !synthX) || (t.o === "y" && !synthY)) out.push(t);
    }
  }
  return out;
}

function boxesOverlap(a, b) {
  return a.x0 < b.x1 && a.x1 > b.x0 && a.y0 < b.y1 && a.y1 > b.y0;
}

// The ticks and their labels. Both follow the data at display rate. When `localTicks` is set and
// an axis uses automatic linear ticks, ticks are generated directly from Woxi's pinned algorithm.
function paintTicks(context, scene, mapping, view, log, frameRect, box, axes, localTicks) {
  const inside = {
    x: frameRect.x,
    y: frameRect.y,
    x1: frameRect.x + frameRect.width,
    y1: frameRect.y + frameRect.height,
  };
  const card = { x: box.x, y: box.y, x1: box.x + box.width, y1: box.y + box.height };
  const rails = scene.rails || { left: 0, right: 0, top: 0, bottom: 0 };
  const axisPositions = { x: axes.xPos, y: axes.yPos };
  const ticks = resolveTicks(scene, view, log, mapping, localTicks);
  const clearance =
    (CROSSING_CLEARANCE_PT * (scene.box ? scene.box[2] : WOXI_REFERENCE_WIDTH)) /
    WOXI_REFERENCE_WIDTH;
  const placed = [];
  for (let t = 0; t < ticks.length; t += 1) {
    const tick = ticks[t];
    const at = tick.o === "x" ? mapping.ax * tick.v + mapping.bx : mapping.ay * tick.v + mapping.by;
    const minAlong =
      tick.o === "x"
        ? tick.k === "a"
          ? axes.xStart
          : inside.x
        : tick.k === "a"
          ? axes.yStart
          : inside.y;
    const maxAlong =
      tick.o === "x"
        ? tick.k === "a"
          ? axes.xEnd
          : inside.x1
        : tick.k === "a"
          ? axes.yEnd
          : inside.y1;
    if (at < minAlong - FIT_SLACK || at > maxAlong + FIT_SLACK) continue;
    const mark = tickPlace(tick, scene, mapping, log, axisPositions);
    if (!mark) continue;
    context.strokeStyle = tick.c;
    context.lineWidth = tick.w;
    context.beginPath();
    if (tick.o === "x") {
      context.moveTo(at, mark.base);
      context.lineTo(at, mark.tip);
    } else {
      context.moveTo(mark.base, at);
      context.lineTo(mark.tip, at);
    }
    context.stroke();
    const label = tick.l;
    if (!label) continue;
    // Suppress an axis tick label sitting right on a perpendicular axis line that crosses past
    // the label's side (mirrors Woxi's `crossing_label_blocked` in `plot_axes.rs`).
    if (tick.k === "a") {
      if (
        tick.o === "x" &&
        axes.xPos !== null &&
        Math.abs(at - axes.xPos) < Math.max(2, label.s * 0.2)
      ) {
        const overrun = label.dy >= 0 ? axes.yEnd - mark.base : mark.base - axes.yStart;
        if (overrun > clearance) continue;
      } else if (
        tick.o === "y" &&
        axes.yPos !== null &&
        Math.abs(at - axes.yPos) < Math.max(2, label.s * 0.2)
      ) {
        const overrun = label.dx <= 0 ? mark.base - axes.xStart : axes.xEnd - mark.base;
        if (overrun > clearance) continue;
      }
    }
    const width = itemWidth(label);
    const inBand =
      tick.k === "a" &&
      ((tick.o === "x" && (label.dy >= 0 ? rails.bottom === 0 : rails.top === 0)) ||
        (tick.o === "y" && (label.dx <= 0 ? rails.left === 0 : rails.right === 0)));
    const bounds = tick.k === "a" && !inBand ? inside : card;
    if (tick.o === "x") {
      if (at - width / 2 < bounds.x || at + width / 2 > bounds.x1) continue;
    } else if (
      at - (LABEL_LINE * label.s) / 2 < bounds.y ||
      at + (LABEL_LINE * label.s) / 2 > bounds.y1
    ) {
      continue;
    }
    const labelBounds = labelInk(label, width);
    let labelX = tick.o === "x" ? at + label.dx : mark.base + label.dx;
    let labelY = tick.o === "x" ? mark.base + label.dy : at + label.dy;
    if (labelX + labelBounds.x0 < bounds.x) labelX += bounds.x - (labelX + labelBounds.x0);
    if (labelX + labelBounds.x1 > bounds.x1) labelX -= labelX + labelBounds.x1 - bounds.x1;
    if (labelY + labelBounds.y0 < bounds.y) labelY += bounds.y - (labelY + labelBounds.y0);
    if (labelY + labelBounds.y1 > bounds.y1) labelY -= labelY + labelBounds.y1 - bounds.y1;
    const rect = {
      x0: labelX + labelBounds.x0,
      y0: labelY + labelBounds.y0,
      x1: labelX + labelBounds.x1,
      y1: labelY + labelBounds.y1,
    };
    let collides = false;
    for (let p = 0; p < placed.length; p += 1) {
      if (boxesOverlap(rect, placed[p])) {
        collides = true;
        break;
      }
    }
    if (collides) continue;
    placed.push(rect);
    paintStyledText(
      context,
      label.t,
      label.u,
      labelX,
      labelY,
      label.s,
      label.a,
      label.c,
      false,
      false,
      1
    );
  }
}

// Static texts (titles, axis labels) rendered onto the canvas. MathML labels are rendered in the
// DOM overlay by `syncMathLabels` instead.
function paintTexts(context, scene) {
  for (let s = 0; s < scene.texts.length; s += 1) {
    const text = scene.texts[s];
    if (text.ml) continue;
    if (text.r) {
      context.save();
      context.translate(text.r.x, text.r.y);
      context.rotate((text.r.a * Math.PI) / 180);
      paintStyledText(
        context,
        text.t,
        text.u,
        text.x - text.r.x,
        text.y - text.r.y,
        text.s,
        text.a,
        text.c,
        !!text.i,
        !!text.b,
        text.o
      );
      context.restore();
    } else {
      paintStyledText(
        context,
        text.t,
        text.u,
        text.x,
        text.y,
        text.s,
        text.a,
        text.c,
        !!text.i,
        !!text.b,
        text.o
      );
    }
  }
}

// Mounts or updates the `pointer-events: none` MathML overlay for static expression labels.
// Cached by key so pan/zoom frames perform zero DOM mutations.
function syncMathLabels(handle, scene, rect, scale) {
  const doc = typeof window !== "undefined" ? window.document : null;
  if (!doc || !doc.createElement || !doc.importNode) return;
  let mathTexts = null;
  for (let i = 0; i < scene.texts.length; i += 1) {
    if (scene.texts[i].ml) {
      if (!mathTexts) mathTexts = [];
      mathTexts.push(scene.texts[i]);
    }
  }
  if (!mathTexts) {
    if (handle.mathOverlay && handle.mathOverlay.parentNode) {
      handle.mathOverlay.parentNode.removeChild(handle.mathOverlay);
      handle.mathOverlay = null;
      handle.mathKey = "";
    }
    return;
  }
  const box = handle.box;
  let key = rect.left.toFixed(1) + "," + rect.top.toFixed(1) + "," + scale.toFixed(5);
  for (let i = 0; i < mathTexts.length; i += 1) {
    const t = mathTexts[i];
    key +=
      "|" +
      t.x.toFixed(1) +
      "," +
      t.y.toFixed(1) +
      "," +
      t.s.toFixed(2) +
      "," +
      (t.r ? t.r.a.toFixed(1) : "0") +
      "," +
      t.c +
      "," +
      t.ml;
  }
  if (handle.mathKey === key && handle.mathOverlay) return;
  handle.mathKey = key;
  let overlay = handle.mathOverlay;
  if (!overlay) {
    overlay = doc.createElement("div");
    overlay.className = "woxi-plot-labels";
    overlay.setAttribute("aria-hidden", "true");
    handle.container.appendChild(overlay);
    handle.mathOverlay = overlay;
  }
  overlay.textContent = "";
  for (let i = 0; i < mathTexts.length; i += 1) {
    const t = mathTexts[i];
    const parsed = parseMathMLElement(t.ml);
    if (!parsed) continue;
    const span = doc.createElement("span");
    span.className = "woxi-plot-ml woxi-out-math";
    const left = rect.left + (t.x - box.x) * scale;
    const top = rect.top + (t.y - box.y) * scale;
    const zoom = (t.s * scale) / MATHML_BASE_PX;
    span.style.left = left.toFixed(2) + "px";
    span.style.top = top.toFixed(2) + "px";
    span.style.color = t.c;
    const rot = t.r && t.r.a ? " rotate(" + t.r.a + "deg)" : "";
    span.style.transform = "translate(-50%, -50%)" + rot + " scale(" + zoom.toFixed(4) + ")";
    span.appendChild(doc.importNode(parsed, true));
    overlay.appendChild(span);
  }
}

// Draws the scene and the series at `view`. Uses the cached SVG rect (refreshed on mount,
// `ResizeObserver`, and `replaceSvg`) and only writes `canvas.style.*` when changed.
/**
 * @param {import('./types.js').Layer} handle
 * @param {import('./types.js').View} view
 * @param {boolean} [localTicks]
 * @returns {boolean}
 */
function paint(handle, view, localTicks) {
  if (!handle || !view) return false;
  const scene = handle.scene;
  const canvas = handle.canvas;
  const context = handle.context;
  const box = handle.box;
  if (!scene || !box || !(box.width > 0) || !(box.height > 0)) return false;
  const rect = handle.rect && handle.rect.width > 0 ? handle.rect : measureHandle(handle);
  if (!rect || !(rect.width > 0)) return false;
  const mapping = sceneMapping(scene, view);
  if (!mapping) return false;
  const scale = rect.width / box.width;
  handle.scale = scale;
  const dpr = window.devicePixelRatio || 1;
  const pixelWidth = Math.max(1, Math.round(rect.width * dpr));
  const pixelHeight = Math.max(1, Math.round(rect.height * dpr));
  if (canvas.width !== pixelWidth || canvas.height !== pixelHeight) {
    canvas.width = pixelWidth;
    canvas.height = pixelHeight;
  }
  const nextStyle = {
    left: rect.left + "px",
    top: rect.top + "px",
    width: rect.width + "px",
    height: rect.height + "px",
  };
  const prev = handle.lastStyle;
  if (
    !prev ||
    prev.left !== nextStyle.left ||
    prev.top !== nextStyle.top ||
    prev.width !== nextStyle.width ||
    prev.height !== nextStyle.height
  ) {
    canvas.style.left = nextStyle.left;
    canvas.style.top = nextStyle.top;
    canvas.style.width = nextStyle.width;
    canvas.style.height = nextStyle.height;
    handle.lastStyle = nextStyle;
  }

  context.setTransform(dpr * scale, 0, 0, dpr * scale, -box.x * scale * dpr, -box.y * scale * dpr);
  context.clearRect(box.x, box.y, box.width, box.height);
  context.fillStyle = scene.bg;
  context.fillRect(box.x, box.y, box.width, box.height);

  const frame = scene.frame;
  const frameRect = { x: frame[0], y: frame[1], width: frame[2], height: frame[3] };
  const axes = axisSpanInfo(scene, mapping, handle.log, frameRect, scene.rails);
  paintLines(context, scene, mapping, handle.log, frameRect, scene.rails, axes);
  if (scene.fs) {
    context.strokeStyle = scene.fs.c;
    context.lineWidth = scene.fs.w;
    context.strokeRect(frameRect.x, frameRect.y, frameRect.width, frameRect.height);
  }
  paintSeries(context, scene, handle.prepared, mapping, view, scale);
  paintTicks(context, scene, mapping, view, handle.log, frameRect, box, axes, !!localTicks);
  paintTexts(context, scene);
  syncMathLabels(handle, scene, rect, scale);
  return true;
}

export {
  axisPosition,
  boxOf,
  dataMapping,
  fillBaseline,
  layoutOf,
  mount,
  normalize,
  paint,
  pinBox,
  replaceSvg,
  rethemeScene,
  sceneMapping,
  tickPlace,
  unmount,
  update,
};
