// Typeset output -> HTML, without the app: the client re-expresses a result's size in em
// against the font size the engine recorded for the layout, and only the opening tag is
// rewritten, so a width inside the drawing is not mistaken for the canvas.

import assert from "node:assert/strict";
import { test } from "node:test";

import { envelopeAspect, projectedEnvelope } from "../app/src/main/assets/www/js/plot3d-maths.js";

// Minimal strict XML DOMParser/XMLSerializer shim for Node so tests exercise the real
// DOM-based SVG allowlist sanitizer in `render-output.js` without any regex fallback in
// production code.
function decodeXml(str) {
  return str
    .replace(/&#x([0-9a-fA-F]+);/g, (_, hex) => String.fromCodePoint(parseInt(hex, 16)))
    .replace(/&#([0-9]+);/g, (_, dec) => String.fromCodePoint(parseInt(dec, 10)))
    .replace(/&quot;/g, '"')
    .replace(/&apos;/g, "'")
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&amp;/g, "&");
}
function escapeXmlAttr(str) {
  return String(str).replace(/&/g, "&amp;").replace(/"/g, "&quot;").replace(/</g, "&lt;");
}
function escapeXmlText(str) {
  return String(str).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
}
function makeElement(name, attrs, ns) {
  const local = name.includes(":") ? name.split(":")[1] : name;
  return {
    nodeType: 1,
    nodeName: name,
    localName: local,
    namespaceURI: ns,
    attributes: attrs.map((a) => ({ ...a })),
    childNodes: [],
    getAttribute(k) {
      const f = this.attributes.find((a) => a.name === k);
      return f ? f.value : null;
    },
    hasAttribute(k) {
      return this.attributes.some((a) => a.name === k);
    },
    setAttribute(k, v) {
      const f = this.attributes.find((a) => a.name === k);
      if (f) f.value = String(v);
      else this.attributes.push({ name: k, value: String(v) });
    },
    removeAttribute(k) {
      this.attributes = this.attributes.filter((a) => a.name !== k);
    },
    removeChild(child) {
      this.childNodes = this.childNodes.filter((c) => c !== child);
    },
  };
}
function parseStrictXml(input) {
  let i = 0;
  const n = input.length;
  const fail = () => ({
    documentElement: makeElement("parsererror", [], null),
    getElementsByTagName: (t) => (t === "parsererror" ? [{}] : []),
  });
  const skipWs = () => {
    while (i < n && /\s/.test(input[i])) i += 1;
  };
  const stack = [];
  let root = null;
  skipWs();
  while (i < n) {
    if (input[i] === "<") {
      if (input.startsWith("<!--", i)) {
        const end = input.indexOf("-->", i + 4);
        if (end < 0) return fail();
        if (stack.length) stack.at(-1).childNodes.push({ nodeType: 8 });
        i = end + 3;
        continue;
      }
      if (input.startsWith("<?", i)) {
        const end = input.indexOf("?>", i + 2);
        if (end < 0) return fail();
        if (stack.length) stack.at(-1).childNodes.push({ nodeType: 7 });
        i = end + 2;
        continue;
      }
      if (input[i + 1] === "/") {
        i += 2;
        const m = /^[A-Za-z_][A-Za-z0-9_.:-]*/.exec(input.slice(i));
        if (!m || !stack.length) return fail();
        i += m[0].length;
        skipWs();
        if (input[i] !== ">") return fail();
        i += 1;
        const top = stack.pop();
        if (top.nodeName !== m[0]) return fail();
        if (!stack.length) skipWs();
        continue;
      }
      if (root && !stack.length) return fail();
      i += 1;
      const m = /^[A-Za-z_][A-Za-z0-9_.:-]*/.exec(input.slice(i));
      if (!m) return fail();
      const tag = m[0];
      i += tag.length;
      const attrs = [];
      let selfClosing = false;
      while (i < n) {
        const hadWs = i < n && /\s/.test(input[i]);
        skipWs();
        if (input.startsWith("/>", i)) {
          selfClosing = true;
          i += 2;
          break;
        }
        if (input[i] === ">") {
          i += 1;
          break;
        }
        if (!hadWs) return fail();
        const am = /^[A-Za-z_][A-Za-z0-9_.:-]*/.exec(input.slice(i));
        if (!am) return fail();
        i += am[0].length;
        skipWs();
        if (input[i] !== "=") return fail();
        i += 1;
        skipWs();
        const q = input[i];
        if (q !== '"' && q !== "'") return fail();
        const end = input.indexOf(q, i + 1);
        if (end < 0) return fail();
        const val = decodeXml(input.slice(i + 1, end));
        if (val.includes("<")) return fail();
        attrs.push({ name: am[0], value: val });
        i = end + 1;
      }
      const xmlnsAttr = attrs.find((a) => a.name === "xmlns");
      const ns = xmlnsAttr ? xmlnsAttr.value : stack.length ? stack.at(-1).namespaceURI : null;
      const el = makeElement(tag, attrs, ns);
      if (stack.length) stack.at(-1).childNodes.push(el);
      else root = el;
      if (!selfClosing) stack.push(el);
      else if (!stack.length) skipWs();
    } else {
      const next = input.indexOf("<", i);
      const raw = next < 0 ? input.slice(i) : input.slice(i, next);
      if (!stack.length) {
        if (raw.trim()) return fail();
      } else {
        stack.at(-1).childNodes.push({ nodeType: 3, data: decodeXml(raw) });
      }
      i = next < 0 ? n : next;
    }
  }
  if (!root || stack.length) return fail();
  return { documentElement: root, getElementsByTagName: () => [] };
}
function serializeXml(node) {
  if (node.nodeType === 3) return escapeXmlText(node.data);
  if (node.nodeType !== 1) return "";
  const attrs = node.attributes
    .map((a) => " " + a.name + '="' + escapeXmlAttr(a.value) + '"')
    .join("");
  if (!node.childNodes.length) return "<" + node.nodeName + attrs + "/>";
  return (
    "<" +
    node.nodeName +
    attrs +
    ">" +
    node.childNodes.map(serializeXml).join("") +
    "</" +
    node.nodeName +
    ">"
  );
}
globalThis.DOMParser = class {
  parseFromString(str) {
    return parseStrictXml(str);
  }
};
globalThis.XMLSerializer = class {
  serializeToString(node) {
    return serializeXml(node);
  }
};

const { manipulateView, mountItems, renderItems } =
  await import("../app/src/main/assets/www/js/render-output.js");

const ROOT =
  '<svg xmlns="http://www.w3.org/2000/svg" width="38" height="15">' +
  '<g><text x="0" y="11.2" font-family="monospace" font-size="14.0">x</text></g></svg>';

function graphic(svg) {
  return renderItems(JSON.stringify([{ type: "graphics", svg: svg }])).html;
}

test("a graphic svg adds a fallback viewBox and keeps pixel dimensions", () => {
  const html = graphic(ROOT);
  assert.match(html, /width="38"/);
  assert.match(html, /height="15"/);
  assert.match(html, /viewBox="0 0 38 15"/);
  assert.match(html, /class="woxi-graphic"/);
});

test("an existing class is preserved alongside woxi-graphic, and an existing viewBox is kept", () => {
  const html = graphic(ROOT.replace("<svg ", '<svg class="custom" viewBox="0 0 1 1" '));
  assert.equal((html.match(/<svg[^>]*class="/g) || []).length, 1);
  assert.match(html, /class="custom woxi-graphic"/);
  assert.equal((html.match(/viewBox="/g) || []).length, 1);
  assert.match(html, /viewBox="0 0 1 1"/);
});

test("an svg without a size keeps no viewBox and still gets woxi-graphic", () => {
  const html = graphic('<svg xmlns="http://www.w3.org/2000/svg"><g/></svg>');
  assert.doesNotMatch(html, /viewBox=/);
  assert.match(html, /class="woxi-graphic"/);
});

test("a sound item renders an audio player from its data URI", () => {
  const html = renderItems([
    { type: "sound", audio: "UklGRg==", mime: "audio/wav", label: "tone.wav" },
  ]).html;
  assert.match(html, /class="woxi-out woxi-sound"/);
  assert.match(html, /class="woxi-sound-label">tone\.wav</);
  assert.match(
    html,
    /<audio class="woxi-sound-player" controls controlsList="nodownload noplaybackrate" disableRemotePlayback preload="metadata" src="data:audio\/wav;base64,UklGRg=="><\/audio>/
  );
});

test("a sound item keeps only a plain audio MIME and base64 data", () => {
  const html = renderItems([
    {
      type: "sound",
      audio: 'UklGRg==" onerror="x',
      mime: 'audio/wav" onerror="x',
    },
  ]).html;
  assert.doesNotMatch(html, /" onerror=/);
  assert.match(html, /src="data:audio\/wav;base64,UklGRg==onerror=x"/);
});

test("a graphic with embedded audio carries a hidden player and wiring class", () => {
  const html = renderItems([
    {
      type: "graphics",
      svg: '<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><g/></svg>',
      audio: "UklGRg==",
      mime: "audio/wav",
    },
  ]).html;
  assert.match(html, /class="woxi-out woxi-out-graphic woxi-music"/);
  assert.match(
    html,
    /<audio class="woxi-embedded-audio" preload="none" src="data:audio\/wav;base64,UklGRg=="><\/audio><svg/
  );
});

const PLOT3D_THEME = {
  background: "#ffffff",
  axis: [102, 102, 102],
  label: [102, 102, 102],
};

function scene3d(overrides = {}) {
  return {
    camera: { az: -1.07, el: 0.63, dist: 6.68, perspective: true },
    origin: [0, 0, 0],
    scale: [1, 1, 1],
    ranges: [
      [-1, 1],
      [-1, 1],
      [-1, 1],
    ],
    box: [1, 1, 1],
    mesh: {
      opaque: {
        v: "AAAAAAAAAAAAAAAA",
        n: "AAAA",
        i: "AAAA",
        it: "u16",
        u: [225, 156, 36, 255],
      },
    },
    lines: null,
    coverage: [
      [-1, 1],
      [-1, 1],
      [-1, 1],
    ],
    card: { width: null, height: null, full: false },
    theme: PLOT3D_THEME,
    axes: [true, true, true],
    boxed: true,
    ...overrides,
  };
}

test("a 3D scene renders a single display canvas card, not an SVG", () => {
  const html = renderItems([{ type: "graphics", plot3d: scene3d() }]).html;
  assert.match(html, /class="woxi-out woxi-out-graphic woxi-plot3d"/);
  assert.match(html, /data-woxi-plot3d="0"/);
  assert.match(html, /woxi-plot3d-canvas/);
  assert.doesNotMatch(html, /<svg/);
});

test("a Manipulate with a 3D plot renders an interactive 3D card", () => {
  const html = renderItems([
    {
      type: "manipulate",
      body: "Plot3D[Sin[a x] Cos[y], {x, -2, 2}, {y, -2, 2}]",
      controls: [{ kind: "continuous", name: "a", min: 1, max: 3, initial: "1" }],
      initial: { plot3d: scene3d() },
    },
  ]).html;
  assert.match(html, /woxi-manipulate/);
  assert.match(html, /data-woxi-plot3d="m:0"/);
  assert.match(html, /woxi-plot3d-canvas/);
});

test("a 3D ImageSize sets the fixed card aspect", () => {
  const plot3d = scene3d({ card: { width: 300, height: 200, full: false } });
  const html = renderItems([{ type: "graphics", plot3d: plot3d }]).html;
  assert.match(html, /--woxi-plot3d-width: 300px/);
  assert.match(html, /--woxi-plot3d-aspect: 1\.5/);
});

test("a 3D Automatic pair keeps Woxi's fixed square card", () => {
  const plot3d = scene3d({ card: { width: 360, height: 360, full: false } });
  const html = renderItems([{ type: "graphics", plot3d: plot3d }]).html;
  assert.match(html, /--woxi-plot3d-width: 360px/);
  assert.match(html, /--woxi-plot3d-aspect: 1/);
});

test("a 3D theme sets the card background", () => {
  const plot3d = scene3d({
    theme: { background: "#1a1a1a", axis: [153, 153, 153], label: [153, 153, 153] },
  });
  const html = renderItems([{ type: "graphics", plot3d: plot3d }]).html;
  assert.match(html, /--woxi-plot3d-bg: #1a1a1a/);
});

test("a 3D theme background is only emitted as a hex color", () => {
  const plot3d = scene3d({
    theme: { background: "red; background:url(x)", axis: [153, 153, 153], label: [153, 153, 153] },
  });
  const html = renderItems([{ type: "graphics", plot3d: plot3d }]).html;
  assert.doesNotMatch(html, /--woxi-plot3d-bg/);
});

test("a bare 3D width lets the height follow the box, and a full-width card does too", () => {
  for (const card of [
    { width: null, height: null, full: true },
    { width: 300, height: null, full: false },
  ]) {
    const plot3d = scene3d({ card });
    const html = renderItems([{ type: "graphics", plot3d: plot3d }]).html;
    // The card's shape is the box's rotation envelope, not the first frame's: the box
    // has to stay inside it at every camera orientation.
    const envelope = projectedEnvelope(plot3d.box, plot3d.camera);
    const aspect = envelopeAspect(envelope);
    assert.match(html, new RegExp("--woxi-plot3d-aspect: " + aspect));
    assert.notEqual(Math.round(aspect * 100), 100, "this box's envelope is not square");
  }
  const plot3d = scene3d({ card: { width: null, height: null, full: true } });
  const html = renderItems([{ type: "graphics", plot3d: plot3d }]).html;
  assert.match(html, /--woxi-plot3d-width: 100%/);
});

test("a malformed 3D scene renders an error, not a broken notebook", () => {
  const html = renderItems([
    { type: "graphics", plot3d: { camera: {}, ranges: [], box: [] } },
  ]).html;
  assert.match(html, /woxi-out-error/);
  assert.doesNotMatch(html, /woxi-plot3d/);
});

test("a text item without svg stays plain text", () => {
  const html = renderItems(JSON.stringify([{ type: "text", text: "1/3" }])).html;
  assert.equal(html, '<div class="woxi-out woxi-out-text">1/3</div>');
});

test("an already parsed item array renders without another JSON pass", () => {
  const result = renderItems([{ type: "text", text: "1/3" }]);
  assert.deepEqual(result.items, [{ type: "text", text: "1/3" }]);
  assert.equal(result.html, '<div class="woxi-out woxi-out-text">1/3</div>');
});

test("a plot keeps its pixels and its viewBox", () => {
  const plot =
    '<svg xmlns="http://www.w3.org/2000/svg" width="400" height="300" viewBox="0 0 400 300">' +
    '<rect width="400" height="300"/><text x="1" y="2">x</text></svg>';
  const html = renderItems(JSON.stringify([{ type: "graphics", svg: plot }])).html;
  assert.match(html, /class="woxi-graphic"/);
  assert.match(html, /viewBox="0 0 400 300"/);
});

test("an unreadable answer reports the parse error", () => {
  const result = renderItems("{not json");
  assert.equal(result.items, null);
  assert.match(result.html, /Unreadable engine answer: /);
});

test("an empty answer renders nothing", () => {
  const result = renderItems("[]");
  assert.deepEqual(result.items, []);
  assert.equal(result.html, "");
});

test("a drawing panel graphic keeps its pixels and does not scroll", () => {
  const panel =
    '<svg xmlns="http://www.w3.org/2000/svg" width="268" height="172" viewBox="0 0 268 172"' +
    ' font-family="monospace" font-size="14">' +
    '<text x="14" y="20">hi</text></svg>';
  const html = graphic(panel);
  assert.match(html, /woxi-out-graphic/);
  assert.doesNotMatch(html, /woxi-out-scroll/);
  assert.match(html, /class="woxi-graphic"/);
  assert.match(html, /width="268"/);
});

test("a manipulate view renders MathML, a graphic, or result text", () => {
  const mathml = '<math xmlns="http://www.w3.org/1998/Math/MathML"><mi>x</mi></math>';
  assert.match(manipulateView({ mathml, text: "x" }), /class="woxi-out-math"/);
  assert.match(manipulateView({ svg: ROOT }), /class="woxi-graphic"/);
  assert.equal(manipulateView({ text: "25" }), '<div class="woxi-out-text">25</div>');
  assert.equal(manipulateView(undefined), '<div class="woxi-out-text"></div>');
});

test("a restored slider keeps a numeric initial value that is not the minimum", () => {
  const html = renderItems(
    JSON.stringify([
      {
        type: "manipulate",
        body: "x",
        controls: [{ kind: "continuous", name: "a", min: 1, max: 3, initial: "2.5" }],
        initial: { svg: ROOT },
      },
    ])
  ).html;
  assert.match(html, /type="range"[^>]*value="2\.5"/);
  assert.match(html, /data-woxi-value="a">2\.5</);
});

test("an imported svg is stripped of active content", () => {
  const dirty =
    '<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10" onload="alert(1)">' +
    "<script>alert(1)</script><foreignObject><div>x</div></foreignObject>" +
    '<set attributeName="onbegin" to="alert(1)"/>' +
    '<use href="data:image/svg+xml;base64,PHN2Zz4="/>' +
    '<a href="&#106;avascript:alert(1)"><text>bad</text></a>' +
    '<rect filter="url(https://evil.example/x)" style="background:url(https://evil.example/y)"/>' +
    '<text x="0" y="10">x</text></svg>';
  const html = renderItems(JSON.stringify([{ type: "graphics", svg: dirty }])).html;
  assert.doesNotMatch(
    html,
    /script|foreignObject|onload|<set|data:image\/svg|javascript:|evil\.example/i
  );
  assert.match(html, /<text/);

  // Classic regex-sanitizer bypasses (slash separator, non-svg root, trailing HTML, XHTML).
  for (const bypass of [
    "<svg/onload=alert(1)>",
    "<img src=x onerror=alert(1)>",
    "<svg xmlns='http://www.w3.org/2000/svg'></svg><img src=x onerror=alert(1)>",
    '<svg xmlns="http://www.w3.org/1999/xhtml"><script>alert(1)</script></svg>',
  ]) {
    const out = renderItems(JSON.stringify([{ type: "graphics", svg: bypass }])).html;
    assert.doesNotMatch(out, /<svg|<img|script|onerror|onload/i);
  }

  // Safe local fragment references and raster data URIs on <image> are preserved.
  const safe =
    '<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">' +
    '<defs><linearGradient id="g1"/></defs>' +
    '<rect fill="url(#g1)"/><use href="#g1"/>' +
    '<image href="data:image/png;base64,iVBORw0KGgo="/></svg>';
  const safeHtml = renderItems(JSON.stringify([{ type: "graphics", svg: safe }])).html;
  assert.match(safeHtml, /fill="url\(#g1\)"/);
  assert.match(safeHtml, /href="#g1"/);
  assert.match(safeHtml, /data:image\/png;base64,iVBORw0KGgo=/);
});

test("MathML is rendered and scrubbed against an explicit allowlist", () => {
  const dirty =
    '<math xmlns="http://www.w3.org/1998/Math/MathML" display="block" onclick="alert(1)">' +
    "<script>alert(1)</script>" +
    '<mrow style="background:url(https://evil.example/a)" class="wm-frame">' +
    '<mi style="color:rgb(255,0,0)" href="javascript:alert(1)">x</mi>' +
    '<mrow class="wm-link" href="https://example.com"><mtext>ok</mtext></mrow>' +
    '<mo style="color:expression(alert(1))">+</mo>' +
    '<mn>1</mn></mrow><a href="https://evil.example"><mi>bad</mi></a></math>';
  const html = renderItems([{ type: "text", text: "x + 1", mathml: dirty }]).html;
  assert.match(html, /^<div class="woxi-out woxi-out-math"><math\b/);
  assert.doesNotMatch(html, /script|onclick|javascript:|evil\.example|expression|<a\b/i);
  assert.match(html, /class="wm-frame"/);
  assert.match(html, /<mi style="color:rgb\(255,0,0\)">x<\/mi>/);
  assert.match(html, /class="wm-link" href="https:\/\/example\.com"/);
  assert.match(html, /<mo>\+<\/mo><mn>1<\/mn>/);
});

test("malformed MathML falls back to plain text", () => {
  const html = renderItems([{ type: "text", text: "1 + x", mathml: "<math><broken></math>" }]).html;
  assert.equal(html, '<div class="woxi-out woxi-out-text">1 + x</div>');
});

test("transparent monospace graphic SVGs scroll while opaque-background graphics shrink", () => {
  const transparentGraphic =
    '<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20">' +
    '<rect fill="none" stroke="currentColor" width="40" height="20"/>' +
    '<text font-family="monospace" fill="currentColor">a</text></svg>';
  assert.match(graphic(transparentGraphic), /woxi-out-graphic woxi-out-scroll/);

  const opaquePlot =
    '<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20">' +
    '<rect fill="white" width="40" height="20"/>' +
    '<text font-family="monospace" fill="black">a</text></svg>';
  assert.doesNotMatch(graphic(opaquePlot), /woxi-out-scroll/);
});

test("warnings render W1 structured spans and plain-text reloaded fallbacks", () => {
  const spanned = renderItems([
    {
      type: "warning",
      text: "Power::infy: Infinite expression 1/0 encountered.",
      spans: [
        ["g", "Power::infy:"],
        ["t", " Infinite expression "],
        ["c", "1/0"],
        ["t", " encountered."],
      ],
    },
  ]).html;
  assert.equal(
    spanned,
    '<div class="woxi-out woxi-out-warning"><span class="woxi-warn-tag">Power::infy:</span> Infinite expression <span class="woxi-warn-code">1/0</span> encountered.</div>'
  );

  const plainSingle = renderItems([
    { type: "warning", text: "Part::part_w$1: Part 5 does not exist." },
  ]).html;
  assert.match(plainSingle, /<span class="woxi-warn-tag">Part::part_w\$1:<\/span> Part 5/);

  const plainMulti = renderItems([{ type: "warning", text: "  1\n  -\n  0" }]).html;
  assert.match(plainMulti, /<span class="woxi-warn-pre"> {2}1\n {2}-\n {2}0<\/span>/);
});

test("mountItems imports sanitized MathML and SVG nodes directly via document.importNode", () => {
  const prevDoc = globalThis.document;
  const imported = [];
  const replaced = [];
  try {
    globalThis.document = {
      importNode(node, deep) {
        assert.equal(deep, true);
        imported.push(node.localName);
        return { imported: true, localName: node.localName };
      },
    };
    const container = {
      html: "",
      set innerHTML(value) {
        this.html = value;
      },
      querySelectorAll(selector) {
        assert.equal(selector, "span[data-woxi-slot]");
        const matches = [...this.html.matchAll(/<span data-woxi-slot="(\d+)"><\/span>/g)];
        return matches.map((m) => ({
          getAttribute: () => m[1],
          parentNode: {
            replaceChild(next) {
              replaced.push(next);
            },
          },
        }));
      },
    };
    const items = [
      {
        type: "text",
        text: "x",
        mathml: '<math xmlns="http://www.w3.org/1998/Math/MathML"><mi>x</mi></math>',
      },
      { type: "graphics", svg: ROOT },
    ];
    const result = mountItems(container, items);
    assert.deepEqual(result.items, items);
    assert.deepEqual(imported, ["math", "svg"]);
    assert.equal(replaced.length, 2);
    assert.doesNotMatch(container.html, /<math|<svg/);
  } finally {
    if (prevDoc === undefined) delete globalThis.document;
    else globalThis.document = prevDoc;
  }
});
