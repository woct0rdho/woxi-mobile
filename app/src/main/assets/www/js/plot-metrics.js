// Text metrics. The label's baseline and its line box are the renderer's own (Woxi's
// `plot_padding.rs`: Arial's ascent 1854/2048 em and line height 2288/2048 em, the units the
// renderer writes its label offsets in). The device draws the face the saved SVG uses (Atkinson
// Hyperlegible Next) and measures its advance with the canvas. A headless layout (the unit tests)
// installs a fallback measure with `setFallbackMeasure`. The app never does.

const PLOT_FONT = '"Woxi Greek", "Atkinson Hyperlegible Next", sans-serif';
const MAX_WIDTH_CACHE = 512;

if (typeof document !== "undefined" && document.fonts && document.fonts.load) {
  document.fonts.load("100px " + PLOT_FONT).catch(function () {});
  document.fonts.load('100px "Woxi Greek"', "\u03B1").catch(function () {});
}
const LABEL_ASCENT = 1854 / 2048;
const LABEL_LINE = 2288 / 2048;

let measureContext = null;
let fallbackMeasure = null;
const widthCache = new Map();

// Installs the measure a canvas-less layout uses. Tests pass Woxi's Arial advance table
// (`tests/plot-metrics-fallback.js`). The app leaves this unset, because every WebView has a
// 2D canvas.
function setFallbackMeasure(measure) {
  fallbackMeasure = measure;
  widthCache.clear();
}

function fontPrefix(italic, bold) {
  return (italic ? "italic " : "") + (bold ? "bold " : "");
}

// The advance of a label in user units, measured in the face the saved picture uses.
/**
 * @param {string} text
 * @param {number} size
 * @param {boolean} [italic]
 * @param {boolean} [bold]
 * @returns {number}
 */
function textWidth(text, size, italic, bold) {
  if (!text) return 0;
  if (measureContext === null) {
    measureContext = false;
    if (typeof document !== "undefined" && document.createElement) {
      const canvas = document.createElement("canvas");
      if (canvas.getContext) measureContext = canvas.getContext("2d") || false;
    }
  }
  const str = String(text);
  const roundedSize = Math.round(size * 100) / 100;
  const prefix = fontPrefix(italic, bold);
  const key = roundedSize + "|" + prefix + "|" + str;
  const cached = widthCache.get(key);
  if (cached !== undefined) return cached;

  let widest = 0;
  if (measureContext) {
    measureContext.font = prefix + size + "px " + PLOT_FONT;
    const lines = str.split("\n");
    for (let l = 0; l < lines.length; l += 1) {
      const width = measureContext.measureText(lines[l]).width;
      if (width > widest) widest = width;
    }
  } else {
    widest = fallbackMeasure ? fallbackMeasure(str, size) : 0;
  }
  if (widthCache.size >= MAX_WIDTH_CACHE) {
    const first = widthCache.keys().next().value;
    if (first !== undefined) widthCache.delete(first);
  }
  widthCache.set(key, widest);
  return widest;
}

// Total advance of a line of inline styled runs in user units.
/**
 * @param {import('./types.js').TextRun[] | null | undefined} runs
 * @param {number} size
 * @returns {number}
 */
function runsWidth(runs, size) {
  if (!runs || !runs.length) return 0;
  let total = 0;
  for (let i = 0; i < runs.length; i += 1) {
    const run = runs[i];
    if (run.dx) total += run.dx;
    total += textWidth(run.t, size * (run.sc || 1), !!run.i, !!run.b);
  }
  return total;
}

// Advance of a tick label or static text (respecting inline styled runs when present).
/**
 * @param {{ t: string, u?: import('./types.js').TextRun[] | null, s: number, i?: boolean, b?: boolean }} item
 * @returns {number}
 */
function itemWidth(item) {
  if (item.u && item.u.length) return runsWidth(item.u, item.s);
  return textWidth(item.t, item.s, !!item.i, !!item.b);
}

// A tick label's box relative to its tick's base, in user units.
/**
 * @param {import('./types.js').TickLabel} label
 * @param {number=} width
 * @returns {{ x0: number, y0: number, x1: number, y1: number }}
 */
function labelBox(label, width) {
  if (width === undefined) width = itemWidth(label);
  const x0 = label.dx - (label.a === "middle" ? width / 2 : label.a === "end" ? width : 0);
  const y0 = label.dy - LABEL_ASCENT * label.s;
  return { x0: x0, y0: y0, x1: x0 + width, y1: y0 + LABEL_LINE * label.s };
}

// A label's ink relative to its anchor (the baseline point `fillText` is given).
function labelInk(label, width) {
  if (width === undefined) width = itemWidth(label);
  const x0 = label.a === "middle" ? -width / 2 : label.a === "end" ? -width : 0;
  return {
    x0: x0,
    x1: x0 + width,
    y0: -LABEL_ASCENT * label.s,
    y1: (LABEL_LINE - LABEL_ASCENT) * label.s,
  };
}

// A static text's box in the scene's user units, after the rotation the renderer asked for.
function textBox(text) {
  let x0;
  let y0;
  let x1;
  let y1;
  if (text.ml) {
    // MathML labels are centered at `(x, y)` and can be stacked fractions (~2.4 em tall).
    const halfW = text.s * 2.2;
    const halfH = text.s * 1.4;
    x0 = text.x - halfW;
    y0 = text.y - halfH;
    x1 = text.x + halfW;
    y1 = text.y + halfH;
  } else {
    const width = itemWidth(text);
    x0 = text.x - (text.a === "middle" ? width / 2 : text.a === "end" ? width : 0);
    y0 = text.y - LABEL_ASCENT * text.s;
    x1 = x0 + width;
    y1 = y0 + LABEL_LINE * text.s;
  }
  const rotation = text.r;
  if (!rotation) return { x0: x0, y0: y0, x1: x1, y1: y1 };
  const cos = Math.cos((rotation.a * Math.PI) / 180);
  const sin = Math.sin((rotation.a * Math.PI) / 180);
  const xs = [];
  const ys = [];
  const corners = [
    [x0, y0],
    [x1, y0],
    [x1, y1],
    [x0, y1],
  ];
  for (let i = 0; i < corners.length; i += 1) {
    const dx = corners[i][0] - rotation.x;
    const dy = corners[i][1] - rotation.y;
    xs.push(rotation.x + dx * cos - dy * sin);
    ys.push(rotation.y + dx * sin + dy * cos);
  }
  return {
    x0: Math.min.apply(null, xs),
    y0: Math.min.apply(null, ys),
    x1: Math.max.apply(null, xs),
    y1: Math.max.apply(null, ys),
  };
}

export {
  fontPrefix,
  itemWidth,
  LABEL_ASCENT,
  LABEL_LINE,
  labelBox,
  labelInk,
  PLOT_FONT,
  runsWidth,
  setFallbackMeasure,
  textBox,
  textWidth,
};
