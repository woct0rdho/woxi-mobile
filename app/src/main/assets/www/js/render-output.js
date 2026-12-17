// Interpreter output -> notebook HTML.
// The engine answers with Woxi's structured output items:
// {"type":"text","text":"x^3/3","svg":"<svg ...>"}    typeset result
// {"type":"graphics","svg":"<svg ...>"}               plot / graphics
// {"type":"graphics","svg":"...","audio":"...","mime":"audio/wav"}  music score
// {"type":"sound","audio":"...","mime":"audio/wav"} playable audio
// {"type":"print","text":"..."}                       Print output
// {"type":"warning","text":"..."}                     interpreter message
// {"type":"error","text":"..."}                       parse / evaluation error
// {"type":"manipulate","body":"...","controls":[...],
//  "initial":{"svg":"..."}}                           interactive controls
// This module turns them into the HTML the notebook renders, and re-creates the
// Manipulate controls and sound/music buttons that live-update their view.

import { escapeHtml } from "./html.js";
import { html as plot3dHtml } from "./plot3d.js";
import * as shape from "./svg-shape.js";
import { DEFAULT_SLIDER_STEP, SLIDER_STEPS } from "./widgets.js";

const SVG_NS = "http://www.w3.org/2000/svg";
const XLINK_NS = "http://www.w3.org/1999/xlink";
const SAFE_SVG_TAGS = new Set([
  "svg",
  "g",
  "defs",
  "symbol",
  "use",
  "clippath",
  "mask",
  "pattern",
  "lineargradient",
  "radialgradient",
  "stop",
  "text",
  "tspan",
  "textpath",
  "title",
  "desc",
  "rect",
  "circle",
  "ellipse",
  "line",
  "polyline",
  "polygon",
  "path",
  "image",
  "marker",
  "filter",
  "feblend",
  "fecolormatrix",
  "fecomponenttransfer",
  "fecomposite",
  "feconvolvematrix",
  "fediffuselighting",
  "fedisplacementmap",
  "fedistantlight",
  "fedropshadow",
  "feflood",
  "fefunca",
  "fefuncb",
  "fefuncg",
  "fefuncr",
  "fegaussianblur",
  "feimage",
  "femerge",
  "femergenode",
  "femorphology",
  "feoffset",
  "fepointlight",
  "fespecularlighting",
  "fespotlight",
  "fetile",
  "feturbulence",
  "switch",
]);
const BLOCKED_ATTRS = new Set(["srcdoc", "formaction", "action", "autofocus", "ping"]);
const URL_REF_ATTRS = new Set([
  "fill",
  "stroke",
  "clip-path",
  "mask",
  "filter",
  "marker-start",
  "marker-mid",
  "marker-end",
  "cursor",
  "style",
]);
const LOCAL_FRAGMENT = /^#[A-Za-z_][A-Za-z0-9_.:-]*$/;
const SAFE_RASTER_DATA = /^data:image\/(?:png|jpeg|gif|webp);base64,[A-Za-z0-9+/=\s]+$/i;
const EXTERNAL_URL_REF = /url\s*\(\s*['"]?(?!#)/i;
const UNSAFE_STYLE = /expression\s*\(|javascript:|@import|<!--/i;
const NUMERIC_DIM = /^[0-9.]+$/;

function isSafeSvgAttribute(tag, attr) {
  const name = attr.name.toLowerCase();
  const value = String(attr.value || "");
  if (name.startsWith("on") || BLOCKED_ATTRS.has(name)) return false;
  if (name === "xmlns") return value === SVG_NS;
  if (name === "xmlns:xlink") return value === XLINK_NS;
  if (name.startsWith("xmlns:")) return false;
  if (name === "href" || name === "xlink:href") {
    const trimmed = value.trim();
    return LOCAL_FRAGMENT.test(trimmed) || (tag === "image" && SAFE_RASTER_DATA.test(trimmed));
  }
  if (name === "style" && UNSAFE_STYLE.test(value)) return false;
  if (URL_REF_ATTRS.has(name) && EXTERNAL_URL_REF.test(value)) return false;
  if (/^\s*javascript:/i.test(value)) return false;
  return true;
}

function sanitizeSvgElement(element) {
  const tag = (element.localName || element.nodeName).toLowerCase();
  const attrs = Array.from(element.attributes);
  for (let i = 0; i < attrs.length; i += 1) {
    if (!isSafeSvgAttribute(tag, attrs[i])) {
      element.removeAttribute(attrs[i].name);
    }
  }
  const children = Array.from(element.childNodes);
  for (let i = 0; i < children.length; i += 1) {
    const child = children[i];
    if (child.nodeType === 3) continue;
    if (child.nodeType === 1) {
      const childTag = (child.localName || child.nodeName).toLowerCase();
      const childNs = child.namespaceURI;
      if ((childNs === null || childNs === SVG_NS) && SAFE_SVG_TAGS.has(childTag)) {
        sanitizeSvgElement(child);
        continue;
      }
    }
    element.removeChild(child);
  }
}

// Notebook files can be edited or imported, so SVG is parsed strictly as XML and scrubbed
// against an element/attribute allowlist (failing closed if DOMParser is unavailable).
// Rewrites the root viewBox, em dimensions (when `base` is given) and class on the DOM node.
function openTag(svg, cls, base) {
  if (typeof svg !== "string" || !svg.trim()) return "";
  if (
    typeof globalThis.DOMParser !== "function" ||
    typeof globalThis.XMLSerializer !== "function"
  ) {
    return "";
  }
  const doc = new globalThis.DOMParser().parseFromString(svg, "image/svg+xml");
  const root = doc && doc.documentElement;
  if (!root || (root.localName || root.nodeName).toLowerCase() !== "svg") return "";
  if (root.namespaceURI !== null && root.namespaceURI !== SVG_NS) return "";
  if (doc.getElementsByTagName && doc.getElementsByTagName("parsererror").length > 0) return "";
  sanitizeSvgElement(root);
  const width = root.getAttribute("width");
  const height = root.getAttribute("height");
  if (width && height && NUMERIC_DIM.test(width) && NUMERIC_DIM.test(height)) {
    if (!root.hasAttribute("viewBox")) {
      root.setAttribute("viewBox", "0 0 " + width + " " + height);
    }
    if (base > 0) {
      root.setAttribute("width", (parseFloat(width) / base).toFixed(3) + "em");
      root.setAttribute("height", (parseFloat(height) / base).toFixed(3) + "em");
    }
  }
  if (!root.hasAttribute("class")) root.setAttribute("class", cls);
  return new globalThis.XMLSerializer().serializeToString(root);
}

// The font size the box layout was asked for, written by the engine's typesetting pass
// on the root element. It is not the largest run: `Style[x, 24]` keeps the 14 px layout
// and draws one glyph larger. A document without it is one the pass refused: it keeps
// the layout's own pixels instead of being re-expressed in em.
function layoutFontSize(svg) {
  const found = /^<svg\b[^>]*\sdata-woxi-font-size="([0-9.]+)"/.exec(String(svg));
  return found ? parseFloat(found[1]) : 0;
}

// A typeset result keeps the layout's own scale: its size is re-expressed in em against
// the size the layout used, and `.woxi-out-math` sets that size (14 px), so a result
// draws at the layout's scale instead of being stretched or shrunk to a fixed CSS
// height. Wide results scroll rather than shrink. Only the opening tag is rewritten, so
// a `width` in the drawing (`<rect>` of a frame) cannot be mistaken for the canvas. A
// document the pass refused has no recorded size and keeps its pixels.
function typesetSvg(svg) {
  return openTag(svg, "woxi-svg", layoutFontSize(svg));
}

// A graphic keeps its pixel size: `fitGraphics` trims it to its ink and CSS shrinks it
// to the card, never stretches it (only a plot fills).
function graphicSvg(svg) {
  return openTag(svg, "woxi-graphic");
}

// A `data:` URI from an engine sound item, or "" when the host had no audio bytes.
// Only a plain audio MIME and base64 characters reach the attribute.
function audioDataUri(audio, mime) {
  const data = String(audio || "").replace(/[^A-Za-z0-9+/=]/g, "");
  if (!data) return "";
  const kind = /^audio\/[A-Za-z0-9.+-]+$/.test(String(mime || "")) ? mime : "audio/wav";
  return "data:" + kind + ";base64," + data;
}

// A playable sound item: the browser's audio controls over the data URI. A sound whose
// bytes could not be captured (a file-backed Audio) still gets the player chrome.
function soundHtml(item) {
  const src = audioDataUri(item.audio, item.mime);
  const label = item.label
    ? '<div class="woxi-sound-label">' + escapeHtml(item.label) + "</div>"
    : "";
  return (
    '<div class="woxi-out woxi-sound">' +
    label +
    '<audio class="woxi-sound-player" controls preload="metadata"' +
    (src ? ' src="' + escapeHtml(src) + '"' : "") +
    "></audio></div>"
  );
}

// A document that names a font size on its root is not a box layout: the layout writes a
// size per run, so a root size means another renderer drew the picture (`QuestionObject`
// is the one Woxi produces). Such a document is shown as a picture, not as math: a
// question panel is a form with its own margins and must not be em-sized or stretched.
function isDrawing(svg) {
  return /^<svg\b[^>]*\sfont-size=/.test(String(svg));
}

// Trimming a graphics SVG to its ink (see `fitGraphics`) keeps this much margin, as a
// fraction of the canvas width, clamped to a few pixels so a thumbnail is not trimmed to
// nothing and a full-width plot does not gain a visible border.
const FIT_PAD_FRACTION = 0.012;
const FIT_PAD_MIN_PX = 2;
const FIT_PAD_MAX_PX = 6;
// A background rectangle is the one that covers the picture: anything smaller is a frame
// or a legend box drawn inside it.
const BACKGROUND_COVERAGE = 0.98;
function controlHtml(control, index) {
  const name = control.name || "c" + index;
  const kind = control.kind || "";
  const value = control.initial;
  const attrs =
    ' data-woxi-control="' + escapeHtml(name) + '" data-woxi-kind="' + escapeHtml(kind) + '"';
  let input;

  if (kind === "checkbox") {
    const checked = String(value).toLowerCase() === "true" ? " checked" : "";
    input = '<input type="checkbox"' + attrs + checked + ">";
  } else if (control.values && control.values.length) {
    let options = "";
    for (let i = 0; i < control.values.length; i++) {
      const option = control.values[i];
      const selected = String(option) === String(value) ? " selected" : "";
      options +=
        '<option value="' +
        escapeHtml(option) +
        '"' +
        selected +
        ">" +
        escapeHtml(option) +
        "</option>";
    }
    input = "<select" + attrs + ">" + options + "</select>";
  } else if (typeof control.min === "number" && typeof control.max === "number") {
    let step = control.step;
    if (step === undefined || step === null) {
      const range = control.max - control.min;
      step = range > 0 ? range / SLIDER_STEPS : DEFAULT_SLIDER_STEP;
    }
    const initial = typeof value === "number" ? value : Number(value);
    input =
      '<input type="range"' +
      attrs +
      ' min="' +
      control.min +
      '" max="' +
      control.max +
      '" step="' +
      step +
      '" value="' +
      (Number.isFinite(initial) ? initial : control.min) +
      '">';
  } else {
    input = '<input type="text"' + attrs + ' value="' + escapeHtml(value) + '">';
  }

  return (
    '<label class="woxi-control">' +
    '<span class="woxi-control-label">' +
    escapeHtml(name) +
    "</span>" +
    input +
    '<span class="woxi-control-value" data-woxi-value="' +
    escapeHtml(name) +
    '">' +
    escapeHtml(String(value)) +
    "</span>" +
    "</label>"
  );
}

function manipulateHtml(item, index) {
  const controls = item.controls || [];
  const parts = [];
  for (let i = 0; i < controls.length; i++) parts.push(controlHtml(controls[i], i));
  const view = manipulateView(item.initial);

  return (
    '<div class="woxi-out woxi-manipulate" data-woxi-body="' +
    escapeHtml(item.body || "") +
    '" data-woxi-item="' +
    index +
    '">' +
    '<div class="woxi-out-graphic woxi-manipulate-view">' +
    view +
    "</div>" +
    (parts.length ? '<div class="woxi-manipulate-controls">' + parts.join("") + "</div>" : "") +
    "</div>"
  );
}

// The view of a `Manipulate`: a picture when the body is a graphic, otherwise its value as
// text in the same face and size as a stored result. `plot-interact.js` refreshes the same
// view, so the first render and a slider change cannot disagree about the typography.
function manipulateView(view) {
  if (view && view.svg) return graphicSvg(view.svg);
  return '<div class="woxi-out-text">' + escapeHtml((view && view.text) || "") + "</div>";
}

// The fields of a plot payload that outlive the session, as one object: what the markup
// records and what a rebuilt controller gets back. The samples' coverage (`d`/`dy`) and
// everything else describe the session that produced the samples, not the notebook. A
// restored notebook must not claim samples it has not got. `plot-interact.js` caches this
// same object, so the live path and the restored one cannot disagree about the shape.
function plotSummary(plot) {
  if (!plot) return null;
  return { id: plot.id, x: plot.x, y: plot.y, s: plot.s, dn: plot.dn };
}

function itemToHtml(item, index) {
  if (!item || !item.type) return "";
  switch (item.type) {
    case "text":
      if (!item.svg) {
        return '<div class="woxi-out woxi-out-text">' + escapeHtml(item.text) + "</div>";
      }
      // A text item is typeset math unless the document says it drew itself (a question
      // panel). That one is a picture and is sized and trimmed like a graphic.
      return isDrawing(item.svg)
        ? '<div class="woxi-out woxi-out-graphic">' + graphicSvg(item.svg) + "</div>"
        : '<div class="woxi-out woxi-out-math">' + typesetSvg(item.svg) + "</div>";
    case "graphics": {
      // A 3D scene is drawn by `plot3d.js`. The engine item carries its geometry and
      // camera instead of a megabyte of SVG.
      if (item.plot3d) return plot3dHtml(item.plot3d, index);
      // A 2D plot carries a handle and the range it shows, so the plot can be
      // panned and zoomed without re-evaluating what the user typed. Only what a
      // rebuilt controller needs is persisted: the samples' coverage and the densify
      // level belong to the session that produced the samples (plot-interact.js).
      const view = item.plot
        ? ' data-woxi-plot="' + escapeHtml(JSON.stringify(plotSummary(item.plot))) + '"'
        : "";
      const src = item.audio ? audioDataUri(item.audio, item.mime) : "";
      return (
        '<div class="woxi-out woxi-out-graphic' +
        (item.plot ? " woxi-plot" : "") +
        (src ? " woxi-music" : "") +
        '"' +
        view +
        ">" +
        (src
          ? '<audio class="woxi-embedded-audio" preload="none" src="' +
            escapeHtml(src) +
            '"></audio>'
          : "") +
        graphicSvg(item.svg) +
        "</div>"
      );
    }
    case "sound":
      return soundHtml(item);
    case "print":
      return '<div class="woxi-out woxi-out-print">' + escapeHtml(item.text) + "</div>";
    case "warning":
      return '<div class="woxi-out woxi-out-warning">' + escapeHtml(item.text) + "</div>";
    case "error":
      return '<div class="woxi-out woxi-out-error">' + escapeHtml(item.text) + "</div>";
    case "manipulate":
      return manipulateHtml(item, index);
    default:
      return '<div class="woxi-out woxi-out-text">' + escapeHtml(item.text || "") + "</div>";
  }
}

// Renders the engine's JSON answer, or an already parsed item array, into markup and the
// items it was made from (a plot's samples are in them, and the caller wires the plots from
// those without parsing the answer a second time). `items` is null when a JSON answer is
// unreadable.
function renderItems(json) {
  const parsed = parseItems(json);
  if (parsed.items === null) {
    return {
      items: null,
      html:
        '<div class="woxi-out woxi-out-error">Unreadable engine answer: ' +
        escapeHtml(parsed.error) +
        "</div>",
    };
  }
  const items = parsed.items;
  let html = "";
  for (let i = 0; i < items.length; i++) html += itemToHtml(items[i], i);
  return { items: items, html: html };
}

// The items of an engine answer, or the reason it is not readable.
function parseItems(json) {
  if (!json) return { items: [] };
  if (Array.isArray(json)) return { items: json };
  try {
    const items = JSON.parse(json);
    if (!items || !items.length) return { items: [] };
    return { items: items };
  } catch (err) {
    return { items: null, error: err.message };
  }
}

function inkBackground(svg, baseW, baseH) {
  const children = svg.children || [];
  for (let i = 0; i < children.length; i += 1) {
    const child = children[i];
    if (child.tagName && child.tagName.toLowerCase() === "rect") {
      // A background is filled. A frame (`Framed`, a legend box) is an outline that is part
      // of the picture: hiding it to measure the ink and then stretching it to the result
      // would cut its stroke at the box's edge.
      if (child.getAttribute("fill") === "none") continue;
      const w = parseFloat(child.getAttribute("width"));
      const h = parseFloat(child.getAttribute("height"));
      if (w >= baseW * BACKGROUND_COVERAGE && h >= baseH * BACKGROUND_COVERAGE) return child;
    }
  }
  return null;
}

// Writes a box onto an SVG, and stretches the background rectangle to it so the plot still fills
// its card. `mark` records how the box was chosen: `1` for a measurement of this element.
function applyBox(svg, box, background, mark) {
  svg.setAttribute("viewBox", box.viewBox);
  svg.setAttribute("width", String(box.width));
  svg.setAttribute("height", String(box.height));
  // CSS gives the element `width: 100%; height: auto`, so the rendered height comes from the
  // intrinsic ratio. State that ratio explicitly instead of relying on the browser to recompute
  // it from the attributes.
  if (svg.style) svg.style.aspectRatio = box.width + " / " + box.height;
  svg.setAttribute("data-woxi-fit", mark);
  if (background) {
    background.setAttribute("x", String(box.x));
    background.setAttribute("y", String(box.y));
    background.setAttribute("width", String(box.width));
    background.setAttribute("height", String(box.height));
  }
}

// Trims every graphics SVG under `root` (plots, charts, contour and 3D renders,
// and the view of a Manipulate). `root` may be the notebook output or the
// graphics container of a Manipulate itself. Typeset math is left untouched, and so is
// a picture a graphic holds: only the graphic's own root SVG is fitted.
//
// The work is split into phases over all the SVGs: skip and prepare (hide backgrounds),
// measure every SVG with getBBox, then restore backgrounds and write the boxes. Hiding and
// measuring one SVG at a time forces a fresh layout of the whole notebook for every
// picture, which is what made restoring a large notebook slow.
function prepareGraphicsSvg(svg) {
  if (!svg) return null;
  // A scene plot is drawn by the canvas at the layout's box, which `pinBox` owns. The picture's
  // own viewBox is what a reader sees, and trimming it here would make the saved picture differ
  // from the one the canvas draws for no benefit. The class check also keeps a re-fit off a plot.
  if (svg.closest && svg.closest(".woxi-plot")) return null;
  // A graphic can hold another SVG - the typeset math of a Frame, a plot inside a Panel - which
  // its host placed and sized. Trimming that one would change the host's scale, so only the
  // graphic's own root is fitted.
  if (svg.parentElement && svg.parentElement.closest("svg")) return null;
  if (svg.getAttribute("data-woxi-fit") === "1") return null;
  let baseW = 0;
  let baseH = 0;
  let minX = 0;
  let minY = 0;
  const box = shape.viewBoxOf(svg);
  if (box) {
    minX = box.x;
    minY = box.y;
    baseW = box.width;
    baseH = box.height;
  }
  if (!(baseW > 0) || !(baseH > 0)) {
    baseW = parseFloat(svg.getAttribute("width"));
    baseH = parseFloat(svg.getAttribute("height"));
  }
  if (!(baseW > 0) || !(baseH > 0)) return null;

  const background = inkBackground(svg, baseW, baseH);
  let hidden = null;
  if (background) {
    hidden = background.style.display;
    background.style.display = "none";
  }
  return {
    svg: svg,
    background: background,
    hidden: hidden,
    minX: minX,
    minY: minY,
    baseW: baseW,
    baseH: baseH,
    ink: null,
  };
}

function finishGraphicsSvg(task) {
  const svg = task.svg;
  const background = task.background;
  if (background) background.style.display = task.hidden || "";
  // getBBox returns zeros for an element that is not rendered (a hidden page, a splash).
  const drawing = task.ink && task.ink.width > 0 && task.ink.height > 0 ? task.ink : null;
  if (!drawing) return;

  const pad = Math.min(FIT_PAD_MAX_PX, Math.max(FIT_PAD_MIN_PX, task.baseW * FIT_PAD_FRACTION));
  const x = Math.max(task.minX, drawing.x - pad);
  const y = Math.max(task.minY, drawing.y - pad);
  const w = Math.min(task.minX + task.baseW - x, drawing.width + 2 * pad);
  let h = Math.min(task.minY + task.baseH - y, drawing.height + 2 * pad);
  if (!(w > 0) || !(h > 0)) return;
  // The picture's own bottom margin, where an axis at the frame's edge draws its labels: a
  // picture is taller than its ink when the axis has left the view, and the card keeps that room
  // so a still picture is framed the way the renderer laid it out.
  h = Math.max(h, task.minY + task.baseH - y);

  applyBox(
    svg,
    { x: x, y: y, width: w, height: h, viewBox: x + " " + y + " " + w + " " + h },
    background,
    "1"
  );
}

function fitGraphics(root) {
  if (!root || !root.querySelectorAll) return;
  let svgs = Array.from(root.querySelectorAll(".woxi-out-graphic > svg"));
  if (!svgs.length && root.matches && root.matches(".woxi-out-graphic")) {
    svgs = Array.from(root.children).filter(function (child) {
      return child.tagName && child.tagName.toLowerCase() === "svg";
    });
  }
  const tasks = [];
  for (let i = 0; i < svgs.length; i++) {
    const task = prepareGraphicsSvg(svgs[i]);
    if (task) tasks.push(task);
  }
  if (!tasks.length) return;
  for (let i = 0; i < tasks.length; i++) {
    try {
      tasks[i].ink = tasks[i].svg.getBBox();
    } catch (err) {
      tasks[i].ink = null;
    }
  }
  for (let i = 0; i < tasks.length; i++) finishGraphicsSvg(tasks[i]);
}

// Toggles the play/pause glyphs of a MusicScore's own buttons. The Woxi SVG carries a
// hidden `.music-pause` group inside the play button.
function setMusicPlaying(wrapper, playing) {
  const plays = wrapper.querySelectorAll(".music-play");
  const pauses = wrapper.querySelectorAll(".music-pause");
  for (let i = 0; i < plays.length; i++) {
    if (playing) plays[i].setAttribute("display", "none");
    else plays[i].removeAttribute("display");
  }
  for (let i = 0; i < pauses.length; i++) {
    if (playing) pauses[i].removeAttribute("display");
    else pauses[i].setAttribute("display", "none");
  }
}

// Wires the play/stop buttons in a displayed MusicScore SVG to its embedded audio. The
// `data-woxi-audio-wired` mark keeps a re-wire after a rebuild from adding a second set
// of listeners to the same buttons.
function wireAudio(root) {
  if (!root || !root.querySelectorAll) return;
  const wrappers = root.querySelectorAll(".woxi-music");
  for (let i = 0; i < wrappers.length; i++) {
    const wrapper = wrappers[i];
    if (wrapper.getAttribute("data-woxi-audio-wired") === "1") continue;
    wrapper.setAttribute("data-woxi-audio-wired", "1");
    const audio = wrapper.querySelector(".woxi-embedded-audio");
    if (!audio) continue;
    const buttons = wrapper.querySelectorAll(".music-button[data-action]");
    for (let b = 0; b < buttons.length; b++) {
      const button = buttons[b];
      button.addEventListener("click", function (event) {
        event.preventDefault();
        event.stopPropagation();
        const action = button.getAttribute("data-action");
        if (action === "play") {
          if (audio.paused) {
            const played = audio.play();
            if (played && typeof played.catch === "function") {
              played.catch(function () {
                setMusicPlaying(wrapper, false);
              });
            }
            setMusicPlaying(wrapper, true);
          } else {
            audio.pause();
            setMusicPlaying(wrapper, false);
          }
        } else if (action === "stop") {
          audio.pause();
          try {
            audio.currentTime = 0;
          } catch (err) {
            // A data URI that failed to decode has no seekable time. Stop still resets glyphs.
          }
          setMusicPlaying(wrapper, false);
        }
      });
    }
    audio.addEventListener("ended", function () {
      try {
        audio.currentTime = 0;
      } catch (err) {
        // See above.
      }
      setMusicPlaying(wrapper, false);
    });
    audio.addEventListener("pause", function () {
      setMusicPlaying(wrapper, false);
    });
  }
}

// Stops and rewinds every player under `root` before its output is replaced or rebuilt.
function stopAudio(root) {
  if (!root || !root.querySelectorAll) return;
  const audios = root.querySelectorAll("audio");
  for (let i = 0; i < audios.length; i++) {
    try {
      audios[i].pause();
      audios[i].currentTime = 0;
    } catch (err) {
      // An element without playable media has no currentTime. Pausing is enough.
    }
  }
  const wrappers = root.querySelectorAll(".woxi-music");
  for (let i = 0; i < wrappers.length; i++) setMusicPlaying(wrappers[i], false);
}

export {
  escapeHtml,
  fitGraphics,
  graphicSvg,
  manipulateView,
  plotSummary,
  renderItems,
  stopAudio,
  wireAudio,
};
