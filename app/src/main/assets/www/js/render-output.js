// Interpreter output -> notebook HTML.
// The engine answers with Woxi's structured output items:
// {"type":"text","text":"x^3/3","mathml":"<math ...>"} typeset math result (or plain text)
// {"type":"graphics","svg":"<svg ...>"}                plot / graphic / drawing panel
// {"type":"graphics","svg":"...","audio":"...","mime":"audio/wav"}  music score
// {"type":"sound","audio":"...","mime":"audio/wav"}    playable audio
// {"type":"print","text":"..."}                        Print output
// {"type":"warning","text":"...","spans":[["g"|"t"|"c"|"p","..."]]} interpreter message
// {"type":"error","text":"..."}                        parse / evaluation error
// {"type":"manipulate","body":"...","controls":[...],
//  "initial":{"mathml":"...","text":"..."}|{"svg":"..."}|{"text":"..."}} interactive panel
// This module sanitizes MathML/SVG strictly via DOMParser and mounts them with
// `document.importNode`, skipping XMLSerializer + innerHTML re-parsing.

import { escapeHtml } from "./html.js";
import { html as plot3dHtml } from "./plot3d.js";
import * as shape from "./svg-shape.js";
import { DEFAULT_SLIDER_STEP, SLIDER_STEPS } from "./widgets.js";

const SVG_NS = "http://www.w3.org/2000/svg";
const MATHML_NS = "http://www.w3.org/1998/Math/MathML";
const XLINK_NS = "http://www.w3.org/1999/xlink";
const SAFE_MATHML_TAGS = new Set([
  "math",
  "mrow",
  "mi",
  "mn",
  "mo",
  "mtext",
  "mspace",
  "mfrac",
  "msqrt",
  "mroot",
  "msub",
  "msup",
  "msubsup",
  "munder",
  "mover",
  "munderover",
  "mtable",
  "mtr",
  "mtd",
  "mpadded",
  "mphantom",
  "mstyle",
]);
const SAFE_MATHML_ATTRS = new Set([
  "xmlns",
  "display",
  "mathvariant",
  "stretchy",
  "form",
  "lspace",
  "rspace",
  "largeop",
  "movablelimits",
  "symmetric",
  "minsize",
  "maxsize",
  "accent",
  "accentunder",
  "linethickness",
  "width",
  "height",
  "depth",
  "dir",
  "class",
  "style",
  "columnspan",
  "rowspan",
  "href",
]);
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
const NUMERIC_DIM = /^(?:\d+\.?\d*|\.\d+)$/;
const SAFE_MATHML_HREF = /^https?:\/\/\S+$/i;
const WARNING_TAG = /^([A-Za-z0-9$`]+::[A-Za-z0-9$_]+:)/;
// Large static non-plot SVGs (e.g. dense 2D contour/density graphics or fallback SVGs) are
// rendered via a sanitized `blob:` URL `<img>` so Chromium decodes and caches them off the
// DOM layout tree instead of attaching 10,000+ SVG DOM nodes.
const LARGE_STATIC_SVG_BYTES = 200_000;

function isSafeMathMLAttribute(attr) {
  const name = attr.name.toLowerCase();
  if (!SAFE_MATHML_ATTRS.has(name)) return false;
  const value = String(attr.value || "");
  if (name === "xmlns") return value === MATHML_NS;
  if (name === "href") return SAFE_MATHML_HREF.test(value.trim());
  if (name === "style") return !UNSAFE_STYLE.test(value) && !EXTERNAL_URL_REF.test(value);
  return true;
}

function sanitizeMathMLElement(element) {
  const attrs = Array.from(element.attributes);
  for (let i = 0; i < attrs.length; i += 1) {
    if (!isSafeMathMLAttribute(attrs[i])) element.removeAttribute(attrs[i].name);
  }
  const children = Array.from(element.childNodes);
  for (let i = 0; i < children.length; i += 1) {
    const child = children[i];
    if (child.nodeType === 3) continue;
    if (child.nodeType === 1) {
      const childTag = (child.localName || child.nodeName).toLowerCase();
      const childNs = child.namespaceURI;
      if ((childNs === null || childNs === MATHML_NS) && SAFE_MATHML_TAGS.has(childTag)) {
        sanitizeMathMLElement(child);
        continue;
      }
    }
    element.removeChild(child);
  }
}

function parseMathMLElement(mathml) {
  if (typeof mathml !== "string" || !mathml.trim()) return null;
  if (typeof globalThis.DOMParser !== "function") return null;
  const doc = new globalThis.DOMParser().parseFromString(mathml, "application/xml");
  const root = doc && doc.documentElement;
  if (!root || (root.localName || root.nodeName).toLowerCase() !== "math") return null;
  if (root.namespaceURI !== null && root.namespaceURI !== MATHML_NS) return null;
  if (doc.getElementsByTagName && doc.getElementsByTagName("parsererror").length > 0) return null;
  sanitizeMathMLElement(root);
  return root;
}

function addClass(element, cls) {
  if (!cls) return;
  const existing = (element.getAttribute("class") || "").trim();
  if (!existing) {
    element.setAttribute("class", cls);
    return;
  }
  const parts = existing.split(/\s+/);
  if (!parts.includes(cls)) element.setAttribute("class", existing + " " + cls);
}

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

function sanitizeSvgElement(element, scan) {
  const tag = (element.localName || element.nodeName).toLowerCase();
  const attrs = element.attributes;
  for (let i = attrs.length - 1; i >= 0; i -= 1) {
    if (!isSafeSvgAttribute(tag, attrs[i])) {
      element.removeAttribute(attrs[i].name);
    }
  }
  if (scan && element !== scan.root) {
    if (tag === "rect" && scan.baseW > 0 && scan.baseH > 0) {
      const fill = (element.getAttribute("fill") || "").trim().toLowerCase();
      if (fill && fill !== "none" && fill !== "transparent") {
        const w = parseFloat(element.getAttribute("width") || "0");
        const h = parseFloat(element.getAttribute("height") || "0");
        if (w >= scan.baseW * BACKGROUND_COVERAGE && h >= scan.baseH * BACKGROUND_COVERAGE) {
          scan.hasBackground = true;
        }
      }
    }
    if (tag === "svg") scan.hasNestedSvg = true;
    const cls = element.getAttribute("class");
    if (cls && cls.includes("music-button")) scan.hasMusic = true;
    if (tag === "text") {
      scan.textCount += 1;
      const ff = element.getAttribute("font-family");
      if (ff === "monospace" || (!ff && scan.rootMono)) scan.monoCount += 1;
    }
  }
  const children = element.childNodes || [];
  for (let i = children.length - 1; i >= 0; i -= 1) {
    const child = children[i];
    if (child.nodeType === 1) {
      const childTag = (child.localName || child.nodeName).toLowerCase();
      const childNs = child.namespaceURI;
      if ((childNs === null || childNs === SVG_NS) && SAFE_SVG_TAGS.has(childTag)) {
        sanitizeSvgElement(child, scan);
      } else {
        element.removeChild(child);
      }
    } else if (child.nodeType !== 3) {
      element.removeChild(child);
    }
  }
}

// Notebook files can be edited or imported, so SVG is parsed strictly as XML and scrubbed
// against an element/attribute allowlist (failing closed if DOMParser is unavailable).
// Adds a fallback `viewBox` from numeric `width`/`height` and appends `cls`.
function parseSvgElement(svg, cls, isPlot) {
  if (typeof svg !== "string" || !svg.trim()) return null;
  if (typeof globalThis.DOMParser !== "function") return null;
  const doc = new globalThis.DOMParser().parseFromString(svg, "image/svg+xml");
  const root = doc && doc.documentElement;
  if (!root || (root.localName || root.nodeName).toLowerCase() !== "svg") return null;
  if (root.namespaceURI !== null && root.namespaceURI !== SVG_NS) return null;
  if (doc.getElementsByTagName && doc.getElementsByTagName("parsererror").length > 0) return null;
  const width = (root.getAttribute("width") || "").trim();
  const height = (root.getAttribute("height") || "").trim();
  let baseW = 0;
  let baseH = 0;
  if (width && height && NUMERIC_DIM.test(width) && NUMERIC_DIM.test(height)) {
    baseW = parseFloat(width);
    baseH = parseFloat(height);
    if (!root.hasAttribute("viewBox")) {
      root.setAttribute("viewBox", "0 0 " + width + " " + height);
    }
  }
  const scan = {
    root,
    baseW,
    baseH,
    rootMono: root.getAttribute("font-family") === "monospace",
    hasBackground: false,
    hasMusic: false,
    hasNestedSvg: false,
    textCount: 0,
    monoCount: 0,
  };
  sanitizeSvgElement(root, scan);
  addClass(root, cls);
  const scrollable =
    !isPlot &&
    !root.hasAttribute("font-size") &&
    !scan.hasBackground &&
    !scan.hasMusic &&
    scan.textCount > 0 &&
    (scan.hasNestedSvg || scan.monoCount === scan.textCount);
  return { root, scrollable, hasMusic: scan.hasMusic };
}

function emitStaticGraphic(parsed, rawLength, imports, allowBlob) {
  if (
    allowBlob &&
    imports &&
    rawLength >= LARGE_STATIC_SVG_BYTES &&
    !parsed.scrollable &&
    !parsed.hasMusic &&
    typeof globalThis.Blob === "function" &&
    typeof globalThis.URL?.createObjectURL === "function"
  ) {
    if (!parsed.root.getAttribute("xmlns")) {
      parsed.root.setAttribute("xmlns", SVG_NS);
    }
    const xml = serializeXml(parsed.root);
    if (xml) {
      const url = globalThis.URL.createObjectURL(
        new globalThis.Blob([xml], { type: "image/svg+xml;charset=utf-8" })
      );
      return (
        '<img class="woxi-graphic-img" src="' +
        escapeHtml(url) +
        '" data-woxi-blob="1" alt="" decoding="async">'
      );
    }
  }
  return emitXmlNode(parsed.root, imports, SVG_NS);
}

// Revokes any `blob:` URLs attached to large static SVG `<img>` elements before removal.
function revokeImages(root) {
  if (!root || !root.querySelectorAll || typeof globalThis.URL?.revokeObjectURL !== "function") {
    return;
  }
  const imgs = root.querySelectorAll('img[data-woxi-blob="1"]');
  for (let i = 0; i < imgs.length; i += 1) {
    const src = imgs[i].getAttribute("src");
    if (src && src.startsWith("blob:")) {
      globalThis.URL.revokeObjectURL(src);
    }
    imgs[i].removeAttribute("data-woxi-blob");
  }
}

function serializeXml(node) {
  if (typeof globalThis.XMLSerializer !== "function") return "";
  return new globalThis.XMLSerializer().serializeToString(node);
}

// Emits a sanitized SVG/MathML root either as a placeholder slot for `mountItems` to swap
// via `document.importNode` (avoiding XMLSerializer + innerHTML re-parsing) or as XML text.
// Nodes parsed without an explicit `xmlns` (namespaceURI === null) fall back to serialized
// markup so the HTML parser upgrades them into the right foreign-content namespace.
function emitXmlNode(node, imports, expectedNs) {
  if (imports && node.namespaceURI === expectedNs) {
    const index = imports.length;
    imports.push(node);
    return '<span data-woxi-slot="' + index + '"></span>';
  }
  return serializeXml(node);
}

// A graphic keeps its pixel size: `fitGraphics` trims it to its ink and CSS shrinks it
// to the card, never stretches it (only a plot fills).
function graphicSvg(svg) {
  const parsed = parseSvgElement(svg, "woxi-graphic", false);
  return parsed ? serializeXml(parsed.root) : "";
}

// A `data:` URI from an engine sound item, or "" when the host had no audio bytes.
// Only a plain audio MIME and base64 characters reach the attribute.
function audioDataUri(audio, mime) {
  const data = String(audio || "").replace(/[^A-Za-z0-9+/=]/g, "");
  if (!data) return "";
  const kind = /^audio\/[A-Za-z0-9.+-]+$/.test(String(mime || "")) ? mime : "audio/wav";
  return "data:" + kind + ";base64," + data;
}

// A playable sound item: the browser's audio controls over the data URI. Hides Chromium's
// overflow menu (download/speed/cast) since file saving is handled at the app level. A sound
// whose bytes could not be captured (a file-backed Audio) still gets the player chrome.
function soundHtml(item) {
  const src = audioDataUri(item.audio, item.mime);
  const label = item.label
    ? '<div class="woxi-sound-label">' + escapeHtml(item.label) + "</div>"
    : "";
  return (
    '<div class="woxi-out woxi-sound">' +
    label +
    '<audio class="woxi-sound-player" controls controlsList="nodownload noplaybackrate" disableRemotePlayback preload="metadata"' +
    (src ? ' src="' + escapeHtml(src) + '"' : "") +
    "></audio></div>"
  );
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

function manipulateHtml(item, index, imports) {
  const controls = item.controls || [];
  const parts = [];
  for (let i = 0; i < controls.length; i++) parts.push(controlHtml(controls[i], i));
  const view = manipulateViewHtml(item.initial, imports, index);

  return (
    '<div class="woxi-out woxi-manipulate" data-woxi-body="' +
    escapeHtml(item.body || "") +
    '" data-woxi-item="' +
    index +
    '">' +
    '<div class="woxi-manipulate-view">' +
    view +
    "</div>" +
    (parts.length ? '<div class="woxi-manipulate-controls">' + parts.join("") + "</div>" : "") +
    "</div>"
  );
}

function manipulateViewHtml(view, imports, itemIndex) {
  if (view && view.plot3d) {
    const slotKey = itemIndex !== undefined && itemIndex !== null ? "m:" + itemIndex : "m:0";
    return plot3dHtml(view.plot3d, slotKey);
  }
  if (view && view.mathml) {
    const math = parseMathMLElement(view.mathml);
    if (math) {
      return '<div class="woxi-out-math">' + emitXmlNode(math, imports, MATHML_NS) + "</div>";
    }
  }
  if (view && view.svg) {
    const parsed = parseSvgElement(view.svg, "woxi-graphic", false);
    if (parsed) {
      const cls = parsed.scrollable ? "woxi-out-graphic woxi-out-scroll" : "woxi-out-graphic";
      const body = emitStaticGraphic(parsed, view.svg.length, imports, true);
      return '<div class="' + cls + '">' + body + "</div>";
    }
  }
  return '<div class="woxi-out-text">' + escapeHtml((view && view.text) || "") + "</div>";
}

// The view of a `Manipulate`: interactive 3D plot, typeset math, graphic, or plain text.
function manipulateView(view, itemIndex) {
  return manipulateViewHtml(view, null, itemIndex);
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

function warningHtml(item) {
  if (Array.isArray(item.spans) && item.spans.length) {
    let body = "";
    for (let i = 0; i < item.spans.length; i += 1) {
      const span = item.spans[i];
      if (!Array.isArray(span) || span.length < 2) continue;
      const kind = span[0];
      const text = escapeHtml(span[1]);
      if (kind === "g") body += '<span class="woxi-warn-tag">' + text + "</span>";
      else if (kind === "c") body += '<span class="woxi-warn-code">' + text + "</span>";
      else if (kind === "p") body += '<span class="woxi-warn-pre">' + text + "</span>";
      else body += text;
    }
    return '<div class="woxi-out woxi-out-warning">' + body + "</div>";
  }
  const raw = String(item.text || "");
  if (raw.includes("\n") && /(?:^|\n) {2}/.test(raw)) {
    return (
      '<div class="woxi-out woxi-out-warning"><span class="woxi-warn-pre">' +
      escapeHtml(raw) +
      "</span></div>"
    );
  }
  const match = WARNING_TAG.exec(raw);
  if (match) {
    return (
      '<div class="woxi-out woxi-out-warning"><span class="woxi-warn-tag">' +
      escapeHtml(match[1]) +
      "</span>" +
      escapeHtml(raw.slice(match[1].length)) +
      "</div>"
    );
  }
  return '<div class="woxi-out woxi-out-warning">' + escapeHtml(raw) + "</div>";
}

function itemToHtml(item, index, imports) {
  if (!item || !item.type) return "";
  switch (item.type) {
    case "text": {
      if (item.mathml) {
        const math = parseMathMLElement(item.mathml);
        if (math) {
          return (
            '<div class="woxi-out woxi-out-math">' +
            emitXmlNode(math, imports, MATHML_NS) +
            "</div>"
          );
        }
      }
      return '<div class="woxi-out woxi-out-text">' + escapeHtml(item.text || "") + "</div>";
    }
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
      const parsed = parseSvgElement(item.svg, "woxi-graphic", Boolean(item.plot));
      const svgMarkup = parsed
        ? emitStaticGraphic(
            parsed,
            typeof item.svg === "string" ? item.svg.length : 0,
            imports,
            !item.plot && !src
          )
        : "";
      return (
        '<div class="woxi-out woxi-out-graphic' +
        (item.plot ? " woxi-plot" : "") +
        (src ? " woxi-music" : "") +
        (parsed && parsed.scrollable && !src ? " woxi-out-scroll" : "") +
        '"' +
        view +
        ">" +
        (src
          ? '<audio class="woxi-embedded-audio" preload="none" src="' +
            escapeHtml(src) +
            '"></audio>'
          : "") +
        svgMarkup +
        "</div>"
      );
    }
    case "sound":
      return soundHtml(item);
    case "print":
      return '<div class="woxi-out woxi-out-print">' + escapeHtml(item.text) + "</div>";
    case "warning":
      return warningHtml(item);
    case "error":
      return '<div class="woxi-out woxi-out-error">' + escapeHtml(item.text) + "</div>";
    case "manipulate":
      return manipulateHtml(item, index, imports);
    default:
      return '<div class="woxi-out woxi-out-text">' + escapeHtml(item.text || "") + "</div>";
  }
}

function hydrateSlots(container, imports) {
  if (!imports.length || !container.querySelectorAll) return;
  const slots = container.querySelectorAll("span[data-woxi-slot]");
  const adopt = typeof document.adoptNode === "function";
  for (let i = 0; i < slots.length; i += 1) {
    const slot = slots[i];
    const index = Number(slot.getAttribute("data-woxi-slot"));
    const node = Number.isInteger(index) ? imports[index] : null;
    if (!node || !slot.parentNode) continue;
    imports[index] = null;
    slot.parentNode.replaceChild(
      adopt ? document.adoptNode(node) : document.importNode(node, true),
      slot
    );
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
  for (let i = 0; i < items.length; i++) html += itemToHtml(items[i], i, null);
  return { items: items, html: html };
}

// Renders an engine answer directly into `container`, importing sanitized SVG/MathML nodes
// with `document.importNode` to skip the `XMLSerializer` + `innerHTML` re-parse pass.
function mountItems(container, json) {
  const canImport =
    typeof globalThis.document !== "undefined" && typeof document.importNode === "function";
  if (!canImport) {
    const rendered = renderItems(json);
    container.innerHTML = rendered.html;
    return { items: rendered.items };
  }
  const parsed = parseItems(json);
  if (parsed.items === null) {
    container.innerHTML =
      '<div class="woxi-out woxi-out-error">Unreadable engine answer: ' +
      escapeHtml(parsed.error) +
      "</div>";
    return { items: null };
  }
  const items = parsed.items;
  const imports = [];
  let html = "";
  for (let i = 0; i < items.length; i += 1) html += itemToHtml(items[i], i, imports);
  container.innerHTML = html;
  hydrateSlots(container, imports);
  return { items: items };
}

// Mounts an updated `Manipulate` view directly into `container`, adopting sanitized SVG/MathML
// nodes when available.
function mountManipulateView(container, view, itemIndex) {
  const canImport =
    typeof globalThis.document !== "undefined" &&
    (typeof document.adoptNode === "function" || typeof document.importNode === "function");
  if (!canImport) {
    container.innerHTML = manipulateViewHtml(view, null, itemIndex);
    return;
  }
  const imports = [];
  container.innerHTML = manipulateViewHtml(view, imports, itemIndex);
  hydrateSlots(container, imports);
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
  mountItems,
  mountManipulateView,
  parseMathMLElement,
  parseSvgElement,
  plotSummary,
  renderItems,
  revokeImages,
  stopAudio,
  wireAudio,
};
