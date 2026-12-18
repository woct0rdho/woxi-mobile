// Property tests for the transforms: instead of a hand-picked case per rule, a seeded generator
// walks many views and scenes and asserts the invariants the subsystem is held to. A sign that
// flips or an anchor that drifts shows up here without a device, an engine or an APK.

import assert from "node:assert/strict";
import fs from "node:fs";
import { test } from "node:test";

import {
  DENSIFY_MAX_LEVEL,
  fractionOf,
  MAX_LOG_EXPONENT,
  MAX_REFINE_PAD,
  needsVerticalDetail,
  panViewFrom,
  REFINE_NEAR,
  refineKind,
  refinePad,
  ZOOM_IN,
  zoomViewFrom,
} from "../app/src/main/assets/www/js/plot-gesture.js";
import {
  axisPosition,
  boxOf as sceneBoxOf,
  dataMapping,
  fillBaseline,
  layoutOf,
  normalize,
  paint,
  sceneMapping,
  tickPlace,
} from "../app/src/main/assets/www/js/plot-layer.js";
import { setFallbackMeasure } from "../app/src/main/assets/www/js/plot-metrics.js";
import { build as buildSamples } from "../app/src/main/assets/www/js/plot-samples.js";
import { plotSummary } from "../app/src/main/assets/www/js/render-output.js";
import { estimateWidth } from "./plot-metrics-fallback.js";

// Paint's label boxes need a measure without a DOM: the app's canvas is absent here.
setFallbackMeasure(estimateWidth);

// `refineKind` is the production decision. This keeps the tests reading like the question.
const needsRefine = (view, samples, basis) => refineKind(view, samples, basis) !== null;

const FIXTURE = JSON.parse(
  fs.readFileSync(new URL("./fixtures/protocol.json", import.meta.url), "utf8")
);

// One whole scene, written by the engine's own extraction (`plot/scene/` regenerates it): the
// field names below are the contract between the two languages, so a rename on either side must
// fail a test instead of silently drawing blank axes.
const ENGINE_SCENE = JSON.parse(
  fs.readFileSync(new URL("./fixtures/scene.json", import.meta.url), "utf8")
);

// A deterministic generator, so a failing case can be replayed from its index.
function sequence(seed) {
  let state = seed >>> 0;
  return function next() {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    return state / 4294967296;
  };
}

const CASES = 200;

// A picture whose frame sits inside its box, with the data inset from the frame the way Woxi's
// field layout does it. `rect[1]` is the user y of the lowest data value (the larger user y).
function sceneOf(next) {
  const frame = [20 + 40 * next(), 20 + 40 * next(), 0, 0];
  frame[2] = 260 + 80 * next();
  frame[3] = 160 + 60 * next();
  const inset = 4 + 10 * next();
  return {
    box: [0, 0, frame[2] + 2 * frame[0], frame[3] + 2 * frame[1]],
    frame,
    rect: [
      frame[0] + inset,
      frame[1] + frame[3] - inset,
      frame[0] + frame[2] - inset,
      frame[1] + inset,
    ],
    bg: "#FFFFFF",
    fs: { c: "#666666", w: 2 },
    lines: [{ o: "x", v: 0, c: "#666666", w: 2, k: "g" }],
    ticks: [],
    texts: [],
  };
}

function boxOf(scene) {
  return {
    x: 0,
    y: 0,
    width: scene.frame[2] + 2 * scene.frame[0],
    height: scene.frame[3] + 2 * scene.frame[1],
  };
}

test("a saved view keeps the range and the sample capability flags", () => {
  // The attribute is what a rebuild reads back. The samples and the scene are session state and
  // are deliberately absent.
  const saved = plotSummary({ id: 4, x: [-1, 1], y: [-1, 1], s: true, dn: false, a: 0.5 });
  assert.deepEqual(saved, { id: 4, x: [-1, 1], y: [-1, 1], s: true, dn: false });
  assert.deepEqual(plotSummary({ id: 4, x: [-1, 1], y: [-1, 1], s: false, dn: true }), {
    id: 4,
    x: [-1, 1],
    y: [-1, 1],
    s: false,
    dn: true,
  });
});

test("an axes plot keeps its frame whole and puts its labels in rails", () => {
  const scene = {
    box: [0, 0, 3600, 2240],
    frame: [5, 5, 3580, 2213],
    rect: [5, 2218, 3585, 5],
    bg: "#FFFFFF",
    fs: null,
    lines: [
      { o: "y", v: 0, c: "#666666", w: 2, k: "a" },
      { o: "x", v: 0, c: "#666666", w: 2, k: "a" },
    ],
    ticks: [
      {
        o: "x",
        v: 2,
        b: 1111,
        e: 1071,
        c: "#666666",
        w: 2,
        k: "a",
        l: { t: "-2", dx: 0, dy: 120, a: "middle", s: 100, c: "#666666" },
      },
      {
        o: "y",
        v: 1,
        b: 1795,
        e: 1835,
        c: "#666666",
        w: 2,
        k: "a",
        l: { t: "-1.0", dx: -30, dy: 35, a: "end", s: 100, c: "#666666" },
      },
    ],
    texts: [],
  };
  const layout = layoutOf(scene);
  // The frame is the plot area: the first scene's frame shape, at the layout's origin.
  assert.deepEqual(layout.frame, [0, 0, 3580, 2213]);
  // Rails live inside the frame, on the sides the labels or the marks need. The box only
  // holds the padding. The x tick's mark points up (a stuck axis at the top keeps it inside)
  // and the y tick's points right (a stuck axis at the right keeps that one inside).
  assert.ok(layout.rails.bottom > 0, "a rail below");
  assert.ok(layout.rails.left > 0, "a rail left");
  assert.ok(layout.rails.right >= 40, "a rail right for the y marks");
  assert.ok(layout.rails.top >= 40, "a rail top for the x marks");
  assert.ok(Math.abs(layout.box[0] + layout.pad) < 1e-9, "no band left");
  assert.ok(Math.abs(layout.box[1] + layout.pad) < 1e-9, "no band top");
  assert.ok(Math.abs(layout.box[2] - (3580 + 2 * layout.pad)) < 1e-9, "no band right");
  assert.ok(Math.abs(layout.box[3] - (2213 + 2 * layout.pad)) < 1e-9, "no band bottom");
});

test("a frame label gets an outside band on every edge it sits on", () => {
  // `FrameTicks -> All`: labels outside on all four edges (Woxi puts each frame label outside its
  // edge), and no rails anywhere - frame labels never move, so their bands are always used.
  const scene = {
    box: [0, 0, 3600, 2300],
    frame: [232, 5, 3352, 2071],
    rect: [232, 2076, 3584, 5],
    bg: "#FFFFFF",
    fs: { c: "#666666", w: 10 },
    lines: [
      { o: "y", v: 0, c: "#666666", w: 2, k: "g" },
      { o: "x", v: 0, c: "#666666", w: 2, k: "g" },
    ],
    ticks: [
      {
        o: "x",
        v: 2,
        at: 1908,
        b: 2077,
        e: 2053,
        c: "#666666",
        w: 10,
        k: "f",
        s: "b",
        l: { t: "-2", dx: 0, dy: 120, a: "middle", s: 100, c: "#666666" },
      },
      {
        o: "y",
        v: 1,
        at: 1040,
        b: 232,
        e: 256,
        c: "#666666",
        w: 10,
        k: "f",
        s: "l",
        l: { t: "-1.0", dx: -30, dy: 25, a: "end", s: 100, c: "#666666" },
      },
      {
        o: "x",
        v: 2,
        at: 1908,
        b: 5,
        e: 29,
        c: "#666666",
        w: 10,
        k: "f",
        s: "t",
        l: { t: "2", dx: 0, dy: -50, a: "middle", s: 100, c: "#666666" },
      },
      {
        o: "y",
        v: 1,
        at: 1040,
        b: 3584,
        e: 3560,
        c: "#666666",
        w: 10,
        k: "f",
        s: "r",
        l: { t: "1.0", dx: 31, dy: 25, a: "start", s: 100, c: "#666666" },
      },
    ],
    texts: [],
  };
  const layout = layoutOf(scene);
  assert.deepEqual(layout.rails, { left: 0, right: 0, top: 0, bottom: 0 });
  assert.ok(layout.box[0] < -layout.pad, "a band left");
  assert.ok(layout.box[1] < -layout.pad, "a band top");
  assert.ok(layout.box[0] + layout.box[2] > layout.frame[2] + layout.pad, "a band right");
  assert.ok(layout.box[3] > layout.frame[3] + layout.pad, "a band bottom");
});

test("each frame edge grows only its own band", () => {
  const frame = [232, 5, 3352, 2071];
  const sides = {
    left: { o: "y", b: 232, e: 272, at: 1040, s: "l", dx: -30, dy: 35, a: "end" },
    right: { o: "y", b: 3584, e: 3544, at: 1040, s: "r", dx: 30, dy: 35, a: "start" },
    top: { o: "x", b: 5, e: 45, at: 1908, s: "t", dx: 0, dy: -50, a: "middle" },
    bottom: { o: "x", b: 2076, e: 2036, at: 1908, s: "b", dx: 0, dy: 120, a: "middle" },
  };
  for (const [side, shape] of Object.entries(sides)) {
    const scene = {
      box: [0, 0, 3600, 2300],
      frame,
      rect: [232, 2076, 3584, 5],
      bg: "#FFFFFF",
      fs: { c: "#666666", w: 10 },
      lines: [],
      ticks: [
        {
          o: shape.o,
          v: 1,
          at: shape.at,
          b: shape.b,
          e: shape.e,
          c: "#666666",
          w: 10,
          k: "f",
          s: shape.s,
          l: { t: "-1.0", dx: shape.dx, dy: shape.dy, a: shape.a, s: 100, c: "#666666" },
        },
      ],
      texts: [],
    };
    const layout = layoutOf(scene);
    assert.deepEqual(layout.rails, { left: 0, right: 0, top: 0, bottom: 0 }, side);
    const grows = {
      left: -layout.box[0] - layout.pad,
      top: -layout.box[1] - layout.pad,
      right: layout.box[2] - 3352 + layout.box[0] - layout.pad,
      bottom: layout.box[3] - 2071 + layout.box[1] - layout.pad,
    };
    for (const other of Object.keys(sides)) {
      if (other === side) {
        assert.ok(grows[other] > 0, `${side}: its band`);
      } else {
        assert.ok(Math.abs(grows[other]) < 1e-9, `${side}: no band on ${other}`);
      }
    }
  }
});

test("a static label outside the frame grows the box on its side", () => {
  const scene = {
    box: [0, 0, 3600, 2300],
    frame: [232, 5, 3352, 2071],
    rect: [232, 2076, 3584, 5],
    bg: "#FFFFFF",
    fs: { c: "#666666", w: 10 },
    lines: [],
    ticks: [],
    texts: [
      // A bottom frame label, below the frame.
      { t: "time", x: 1908, y: 2240, a: "middle", s: 100, c: "#666666" },
      // An inside title: it costs nothing.
      { t: "Sine", x: 1908, y: 150, a: "middle", s: 100, c: "#666666" },
    ],
  };
  const layout = layoutOf(scene);
  assert.ok(layout.box[3] > 2071 + layout.pad, "a band below the frame");
  assert.ok(Math.abs(layout.box[1] + layout.pad) < 1e-9, "no band above");
});

test("an axis line carries its origin, and a value outside the view clamps to the rail", () => {
  // The engine reports the axis's origin (0, or a user's `AxesOrigin`), never the edge it was
  // clamped to in the picture it rendered. Drawing the origin through the current view is what
  // makes a stale scene keep the axis still: when the origin is outside it clamps to the same
  // rail, and it moves in exactly when the view brings the origin inside.
  const frame = [0, 0, 1000, 1000];
  const rails = { left: 200, right: 150, top: 80, bottom: 120 };
  const scene = {
    box: [0, 0, 1000, 1000],
    frame,
    rect: [0, 1000, 1000, 0],
    rails,
    ticks: [],
    texts: [],
    lines: [
      { o: "x", v: 0, k: "a", c: "#666666", w: 2 },
      { o: "y", v: 0, k: "a", c: "#666666", w: 2 },
    ],
  };
  const left = sceneMapping(scene, { id: 1, x: [1, 3], y: [0.2, 1] }, null);
  const right = sceneMapping(scene, { id: 1, x: [-3, -1], y: [-3, -1] }, null);
  const inside = sceneMapping(scene, { id: 1, x: [-1, 1], y: [-1, 1] }, null);
  assert.equal(axisPosition(scene.lines[0], left, null, frame, rails), 200, "left rail");
  assert.equal(axisPosition(scene.lines[1], left, null, frame, rails), 880, "bottom rail");
  assert.equal(axisPosition(scene.lines[0], right, null, frame, rails), 850, "right rail");
  assert.equal(axisPosition(scene.lines[1], right, null, frame, rails), 80, "top rail");
  assert.equal(axisPosition(scene.lines[0], inside, null, frame, rails), 500, "the origin inside");
  assert.equal(axisPosition(scene.lines[1], inside, null, frame, rails), 500, "the x axis inside");
});

test("a stuck axis keeps its marks inside the frame on the side they point to", () => {
  const scene = {
    box: [0, 0, 1000, 1000],
    frame: [0, 0, 1000, 1000],
    rect: [0, 1000, 1000, 0],
    lines: [{ o: "x", v: 0, k: "a", c: "#666666", w: 2 }],
    ticks: [
      {
        o: "y",
        v: 0.5,
        b: 0,
        e: 40,
        k: "a",
        c: "#666666",
        w: 2,
        l: { t: "0.5", dx: -30, dy: 35, a: "end", s: 100, c: "#666666" },
      },
    ],
    texts: [],
  };
  const layout = layoutOf(scene);
  // The labels are on the left. The marks point right, so the right rail keeps them whole.
  assert.ok(layout.rails.left >= 200, "the label rail");
  assert.ok(layout.rails.right >= 40, "the mark rail");
  const pinned = { ...scene, rails: layout.rails };
  const atRight = { id: 1, x: [-6, -4], y: [-1, 1] };
  const mark = tickPlace(pinned.ticks[0], pinned, sceneMapping(pinned, atRight, null), null);
  assert.equal(mark.base, 1000 - layout.rails.right, "the axis stops a mark short of the border");
  assert.ok(mark.tip <= 1000, "the mark stays inside");
  assert.ok(mark.base - 30 - 200 >= 0, "the label stays inside");
});

test("an axis is clamped to its rail, and its ticks follow it", () => {
  // A horizontal axis (x) at y = 0, with a rail of 100 below it: the axis never comes closer to
  // the frame's bottom than that rail. A log y axis's origin is its low end, always the bottom.
  const scene = {
    frame: [0, 0, 1000, 1000],
    rect: [0, 1000, 1000, 0],
    rails: { left: 0, right: 0, top: 0, bottom: 100 },
    lines: [{ o: "y", v: 0, k: "a", c: "#666666", w: 2 }],
    ticks: [{ o: "x", v: 0.5, b: 500, e: 480, k: "a", c: "#666666", w: 2 }],
    texts: [],
  };
  const inside = { id: 1, x: [-1, 1], y: [-1, 1] };
  assert.equal(
    axisPosition(scene.lines[0], sceneMapping(scene, inside, null), null, scene.frame, scene.rails),
    500,
    "y = 0 in the middle of the view is drawn at its value"
  );
  const above = { id: 1, x: [-1, 1], y: [1, 3] };
  assert.equal(
    axisPosition(scene.lines[0], sceneMapping(scene, above, null), null, scene.frame, scene.rails),
    900,
    "y = 0 below the view stops at the bottom rail"
  );
  const log = { x: false, y: true };
  assert.equal(
    axisPosition(scene.lines[0], sceneMapping(scene, inside, log), log, scene.frame, scene.rails),
    900,
    "a log axis origin sits on the low rail"
  );
  assert.equal(tickPlace(scene.ticks[0], scene, sceneMapping(scene, inside, null), null).base, 500);
  const atBottom = tickPlace(scene.ticks[0], scene, sceneMapping(scene, above, null), null);
  assert.equal(atBottom.base, 900, "the tick follows the axis");
  assert.equal(atBottom.tip, 880, "and its mark points up, into the frame");
});

test("an unlabeled axis mark still reserves its rail", () => {
  // The mark rail is measured from every axis tick, not only the labeled ones: a plot can have
  // unlabeled major ticks (Woxi omits the label at the origin, for one), and a stuck axis must
  // still stop far enough inside the frame for their marks. The mark direction never flips.
  const scene = {
    box: [0, 0, 1000, 1000],
    frame: [0, 0, 1000, 1000],
    rect: [0, 1000, 1000, 0],
    lines: [{ o: "x", v: 0, k: "a", c: "#666666", w: 2 }],
    ticks: [{ o: "y", v: 0.5, b: 0, e: 40, k: "a", c: "#666666", w: 2 }],
    texts: [],
  };
  const layout = layoutOf(scene);
  assert.equal(layout.rails.right, 40);
  const pinned = { ...scene, rails: layout.rails };
  const mark = tickPlace(
    pinned.ticks[0],
    pinned,
    sceneMapping(pinned, { id: 1, x: [-6, -4], y: [-1, 1] }, null),
    null
  );
  assert.equal(mark.base, 1000 - layout.rails.right);
  assert.equal(mark.tip, 1000);
});

test("a fill baseline follows its kind and the view it is drawn at", () => {
  // `Axis` and `Value` are view-independent. `Bottom`/`Top` follow the drawing-space view
  // (already in decades on a log axis), matching Woxi's `reference_y(y_min, y_max)`.
  const view = { id: 1, x: [-1, 1], y: [2, 6] };
  const color = "#3D99CC";
  const fill = (kind, value) => ({ kind, value, color, opacity: 0.2 });
  assert.equal(fillBaseline(fill("axis"), view), 0);
  assert.equal(fillBaseline(fill("value", 5), view), 5);
  assert.equal(fillBaseline(fill("bottom"), view), 2);
  assert.equal(fillBaseline(fill("top"), view), 6);
  // A fill without a kind (not a shape the engine emits) has no baseline to draw to.
  assert.equal(fillBaseline({ value: 4, color, opacity: 0.2 }, view), null);
});

test("a later scene is drawn in the first scene's layout", () => {
  const next = sequence(0x1a70);
  for (let i = 0; i < CASES; i += 1) {
    const first = sceneOf(next);
    const layout = layoutOf(first);
    // The first scene becomes the layout: its frame moves to the layout's origin, its picture
    // box is mapped with it (its width is what the sample fractions are scaled by), and it
    // learns the rails.
    const pinned = normalize(first, layout);
    assert.deepEqual(pinned.frame, layout.frame, `frame ${i}`);
    assert.equal(pinned.box[2], first.box[2], `box width ${i}`);
    assert.equal(pinned.box[3], first.box[3], `box height ${i}`);
    assert.deepEqual(pinned.rails, layout.rails, `rails ${i}`);
    // Applying the layout again is a no-op in values (it always builds a new object, so a
    // scene can be mapped at any time without keeping a special case for "already mapped").
    assert.deepEqual(normalize(pinned, layout), pinned, `identity ${i}`);
    // A renderer that laid the same plot out differently at another range: wider margins, a
    // shorter frame, the labels at slightly different offsets.
    const frame = [10 + 60 * next(), 5 + 30 * next(), 0, 0];
    frame[2] = 240 + 120 * next();
    frame[3] = 140 + 100 * next();
    const later = {
      ...first,
      box: [0, 0, frame[2] + 2 * frame[0], frame[3] + 2 * frame[1]],
      frame,
      rect: [frame[0] + 6, frame[1] + frame[3] - 6, frame[0] + frame[2] - 6, frame[1] + 6],
      fs: { c: "#666666", w: 2 },
      lines: [{ o: "x", v: 0, c: "#666666", w: 2, k: "a", d: [10, 5] }],
      ticks: [
        {
          o: "x",
          v: 1.5,
          b: frame[1] + frame[3],
          e: frame[1] + frame[3] - 20,
          c: "#666666",
          w: 2,
          k: "a",
          l: { t: "1.5", dx: 2, dy: 30, a: "middle", s: 100, c: "#666666" },
        },
      ],
      texts: [
        {
          t: "value",
          x: frame[0] - 40,
          y: frame[1] + frame[3] / 2,
          a: "middle",
          s: 100,
          c: "#666666",
          r: { a: -90, x: frame[0] - 40, y: frame[1] + frame[3] / 2 },
        },
      ],
    };
    const drawn = normalize(later, layout);
    for (let k = 0; k < 4; k += 1) {
      assert.equal(drawn.frame[k], layout.frame[k], `frame ${i}/${k}`);
    }
    const sx = layout.frame[2] / later.frame[2];
    const sy = layout.frame[3] / later.frame[3];
    const ink = layout.refWidth / later.box[2];
    // The picture box width stays pinned to `layout.refWidth` so stroke/dash/marker fractions and
    // font sizes do not jump when Woxi narrows `frame[2]` inside a fixed viewBox for wider labels.
    assert.ok(Math.abs(drawn.box[2] - layout.refWidth) < 1e-9, `picture box width ${i}`);
    assert.ok(Math.abs(drawn.box[3] - later.box[3] * ink) < 1e-9, `picture box height ${i}`);
    const at = (x, y) => [
      layout.frame[0] + (x - later.frame[0]) * sx,
      layout.frame[1] + (y - later.frame[1]) * sy,
    ];
    assert.deepEqual(drawn.rect.slice(0, 2), at(later.rect[0], later.rect[1]), `rect ${i}`);
    assert.deepEqual(drawn.rect.slice(2), at(later.rect[2], later.rect[3]), `rect ${i}`);
    assert.equal(drawn.ticks[0].v, later.ticks[0].v, `tick value ${i}`);
    assert.equal(drawn.ticks[0].k, "a", `tick kind ${i}`);
    assert.equal(drawn.lines[0].k, "a", `line kind ${i}`);
    assert.ok(Math.abs(drawn.lines[0].d[0] - 10 * ink) < 1e-9, `dash on ${i}`);
    assert.ok(Math.abs(drawn.lines[0].d[1] - 5 * ink) < 1e-9, `dash off ${i}`);
    const baseY = at(0, later.ticks[0].b)[1];
    assert.ok(Math.abs(drawn.ticks[0].b - baseY) < 1e-9, `tick base ${i}`);
    assert.ok(
      Math.abs(drawn.ticks[0].e - (baseY + (later.ticks[0].e - later.ticks[0].b) * ink)) < 1e-9,
      `tick tip ${i}`
    );
    assert.equal(drawn.ticks[0].c, later.ticks[0].c, `tick color ${i}`);
    assert.ok(Math.abs(drawn.ticks[0].w - 2 * ink) < 1e-9, `tick width ${i}`);
    assert.equal(drawn.ticks[0].l.t, "1.5", `label ${i}`);
    assert.ok(Math.abs(drawn.ticks[0].l.dx - 2 * ink) < 1e-9, `label dx ${i}`);
    assert.ok(Math.abs(drawn.ticks[0].l.dy - 30 * ink) < 1e-9, `label dy ${i}`);
    // A rotated label keeps its angle and turns about the mapped anchor.
    assert.equal(drawn.texts[0].r.a, -90, `rotation ${i}`);
    assert.deepEqual(
      [drawn.texts[0].r.x, drawn.texts[0].r.y],
      at(later.texts[0].r.x, later.texts[0].r.y),
      `rotation anchor ${i}`
    );
    assert.deepEqual(
      [drawn.texts[0].x, drawn.texts[0].y],
      at(later.texts[0].x, later.texts[0].y),
      `text ${i}`
    );
  }
});

test("the layout gives the frame the first scene's shape and no label bands of its own", () => {
  const scene = sceneOf(sequence(0x1));
  const layout = layoutOf(scene);
  assert.deepEqual(layout.frame, [0, 0, scene.frame[2], scene.frame[3]]);
  assert.equal(layout.box[2], scene.frame[2] + 2 * layout.pad);
  assert.equal(layout.box[3], scene.frame[3] + 2 * layout.pad);
  assert.deepEqual(layout.rails, { left: 0, right: 0, top: 0, bottom: 0 });
});

test("the engine scene fixture carries every field the canvas draws", () => {
  const scene = ENGINE_SCENE;
  for (const key of ["box", "frame", "rect"]) {
    assert.ok(Array.isArray(scene[key]) && scene[key].length === 4, key);
    assert.ok(scene[key].every(Number.isFinite), key);
  }
  assert.equal(typeof scene.bg, "string");
  assert.ok(scene.fs === undefined || (typeof scene.fs.c === "string" && scene.fs.w > 0));
  assert.ok(scene.lines.length > 0 && scene.ticks.length > 0, "a scene has lines and ticks");
  for (const line of scene.lines) {
    assert.ok(line.o === "x" || line.o === "y", JSON.stringify(line));
    assert.ok(Number.isFinite(line.v) && Number.isFinite(line.w), JSON.stringify(line));
    assert.equal(typeof line.c, "string");
    assert.ok(line.k === "a" || line.k === "g", JSON.stringify(line));
    assert.ok(line.d === undefined || line.d.every(Number.isFinite), JSON.stringify(line));
  }
  // A frame with ticks on all four sides, and labels on the sides Woxi prints them.
  let labeled = 0;
  for (const tick of scene.ticks) {
    assert.ok(tick.o === "x" || tick.o === "y", JSON.stringify(tick));
    assert.ok(
      Number.isFinite(tick.v) &&
        Number.isFinite(tick.at) &&
        Number.isFinite(tick.b) &&
        Number.isFinite(tick.e),
      JSON.stringify(tick)
    );
    assert.equal(typeof tick.c, "string");
    assert.ok(tick.w > 0);
    assert.ok(tick.k === "a" || tick.k === "f", JSON.stringify(tick));
    if (tick.k === "f") {
      assert.ok(
        ["l", "r", "t", "b"].includes(tick.s),
        `a frame tick names its edge: ${JSON.stringify(tick)}`
      );
    } else {
      assert.equal(tick.s, undefined, JSON.stringify(tick));
    }
    if (tick.l) {
      labeled += 1;
      assert.equal(typeof tick.l.t, "string");
      assert.ok(
        Number.isFinite(tick.l.dx) && Number.isFinite(tick.l.dy) && tick.l.s > 0,
        JSON.stringify(tick.l)
      );
      assert.ok(["start", "middle", "end"].includes(tick.l.a));
      assert.equal(typeof tick.l.c, "string");
    }
  }
  assert.ok(labeled > 0, "the fixture has labeled ticks");
  assert.ok(
    scene.texts.some((text) => text.r),
    "the fixture has a rotated axis label"
  );
  for (const text of scene.texts) {
    assert.equal(typeof text.t, "string");
    assert.ok(
      Number.isFinite(text.x) && Number.isFinite(text.y) && text.s > 0,
      JSON.stringify(text)
    );
    assert.equal(typeof text.c, "string");
    if (text.r) {
      assert.ok(
        Number.isFinite(text.r.a) && Number.isFinite(text.r.x) && Number.isFinite(text.r.y)
      );
    }
  }
  assert.ok(
    scene.lines.some((line) => Array.isArray(line.d)),
    "the fixture has dashed grid lines"
  );
  // The client's own operations on the engine's output: the layout gives the frame the picture's
  // shape, keeps its frame labels outside (bands), and the scene maps data y upward.
  const layout = layoutOf(scene);
  assert.deepEqual(layout.frame, [0, 0, scene.frame[2], scene.frame[3]]);
  assert.deepEqual(layout.rails, { left: 0, right: 0, top: 0, bottom: 0 });
  assert.ok(layout.box[0] < -layout.pad, "a band left for the frame labels");
  assert.ok(layout.box[3] > scene.frame[3] + layout.pad, "a band below for the frame labels");
  const mapping = dataMapping({ id: 1, x: [-5, 5], y: [-1, 1] }, scene, sceneBoxOf(scene), 1, null);
  assert.ok(mapping && mapping.a > 0 && mapping.d < 0, "the fixture maps data y upward");
});

// Paint one scene into a fake canvas that records where the labels land. `paint` needs only a 2D
// context's surface here, so a clamp can be held to the position the scene asked for.
function paintedLabels(scene, view) {
  globalThis.window = { devicePixelRatio: 1 };
  try {
    const layout = layoutOf(scene);
    const drawn = normalize(scene, layout);
    const box = { x: layout.box[0], y: layout.box[1], width: layout.box[2], height: layout.box[3] };
    const texts = [];
    const strokes = [];
    let cur = null;
    const context = {
      font: "",
      fillStyle: "",
      strokeStyle: "",
      lineWidth: 1,
      globalAlpha: 1,
      textAlign: "left",
      textBaseline: "alphabetic",
      lineJoin: "",
      lineCap: "",
      setTransform() {},
      clearRect() {},
      save() {},
      restore() {},
      beginPath() {
        cur = null;
      },
      rect() {},
      clip() {},
      moveTo(x, y) {
        cur = { x1: x, y1: y, x2: x, y2: y };
      },
      lineTo(x, y) {
        if (cur) {
          cur.x2 = x;
          cur.y2 = y;
        }
      },
      stroke() {
        if (cur) strokes.push(cur);
        cur = null;
      },
      fill() {},
      setLineDash() {},
      strokeRect() {},
      closePath() {},
      arc() {},
      translate() {},
      rotate() {},
      fillRect() {},
      fillText(t, x, y) {
        texts.push({ t, x, y });
      },
    };
    const svg = {
      getBoundingClientRect: () => ({ left: 0, top: 0, width: box.width, height: box.height }),
    };
    const handle = {
      scene: drawn,
      container: { getBoundingClientRect: () => ({ left: 0, top: 0 }) },
      canvas: { style: {}, width: 0, height: 0 },
      context,
      box,
      svg,
      prepared: null,
      log: { x: false, y: false },
    };
    assert.equal(paint(handle, view), true);
    return { texts, strokes, layout, drawn };
  } finally {
    delete globalThis.window;
  }
}

test("a frame label is painted at its own baseline on every edge", () => {
  // The placement clamp uses the label's ink relative to its anchor. Using the layout's box
  // (relative to the tick base) counts the label's offset twice: a bottom frame label then gets
  // pushed up into the frame, which is exactly the overlap a screenshot showed.
  const scene = {
    box: [0, 0, 1100, 1200],
    frame: [0, 0, 1000, 1000],
    rect: [0, 1000, 1000, 0],
    bg: "#FFFFFF",
    fs: { c: "#666666", w: 10 },
    lines: [],
    ticks: [
      {
        o: "x",
        v: 0,
        at: 500,
        b: 1000,
        e: 965,
        k: "f",
        s: "b",
        c: "#666666",
        w: 10,
        l: { t: "0.0", dx: 0, dy: 120, a: "middle", s: 100, c: "#666666" },
      },
      {
        o: "x",
        v: 0,
        at: 500,
        b: 0,
        e: 35,
        k: "f",
        s: "t",
        c: "#666666",
        w: 10,
        l: { t: "0.0", dx: 0, dy: -51, a: "middle", s: 100, c: "#666666" },
      },
      {
        o: "y",
        v: 0,
        at: 500,
        b: 0,
        e: 35,
        k: "f",
        s: "l",
        c: "#666666",
        w: 10,
        l: { t: "0.0", dx: -30, dy: 25, a: "end", s: 100, c: "#666666" },
      },
      {
        o: "y",
        v: 0,
        at: 500,
        b: 1000,
        e: 965,
        k: "f",
        s: "r",
        c: "#666666",
        w: 10,
        l: { t: "0.0", dx: 30, dy: 25, a: "start", s: 100, c: "#666666" },
      },
    ],
    texts: [],
  };
  const { texts } = paintedLabels(scene, { id: 1, x: [-1, 1], y: [-1, 1] });
  const at = (x, y) => texts.find((text) => text.x === x && text.y === y);
  assert.ok(at(500, 1000 + 120), "bottom frame label on its baseline");
  assert.ok(at(500, 0 - 51), "top frame label on its baseline");
  assert.ok(at(0 - 30, 500 + 25), "left frame label beside its edge");
  assert.ok(at(1000 + 30, 500 + 25), "right frame label beside its edge");
});

test("a frame tick follows its value with the view, like an axis tick", () => {
  // A gesture draws the newest scene at the finger's view, so the scene's values map through a
  // range it was not rendered at. A frame tick is still a data value on a fixed edge: it moves
  // along that edge with the view, so the tick keeps up with the curve at display rate instead
  // of waiting for the next answer. A value that is no longer in the view is not drawn.
  const scene = {
    box: [0, 0, 1100, 1200],
    frame: [0, 0, 1000, 1000],
    rect: [0, 1000, 1000, 0],
    bg: "#FFFFFF",
    fs: { c: "#666666", w: 10 },
    lines: [],
    ticks: [
      {
        o: "x",
        v: 0.5,
        at: 750,
        b: 1000,
        e: 965,
        k: "f",
        s: "b",
        c: "#666666",
        w: 10,
        l: { t: "0.5", dx: 0, dy: 120, a: "middle", s: 100, c: "#666666" },
      },
    ],
    texts: [],
  };
  const at = (view) =>
    paintedLabels(scene, { id: 1, x: view, y: [-1, 1] }).texts.filter((text) => text.t === "0.5");
  // Value 0.5 is three quarters of the way across [-1, 1], and the middle of [0, 1].
  assert.equal(at([-1, 1])[0].x, 750);
  assert.equal(at([0, 1])[0].x, 500);
  // Outside the view its mark is not drawn, and its label must not be either.
  assert.equal(at([2, 3]).length, 0);
});

test("an axis label at a clamped rail stays below its axis", () => {
  // The same clamp applies to an axis label. A tick on the x axis (whose value is inside the
  // view) follows the axis to the bottom rail. Its label is 120 below that base, inside the
  // rail. Counted from the tick base twice, it would be pushed back onto the axis.
  const scene = {
    box: [0, 0, 1100, 1200],
    frame: [0, 0, 1000, 1000],
    rect: [0, 1000, 1000, 0],
    bg: "#FFFFFF",
    fs: { c: "#666666", w: 10 },
    lines: [{ o: "y", v: 0, k: "a", c: "#666666", w: 2 }],
    ticks: [
      {
        o: "x",
        v: 0,
        at: 500,
        b: 500,
        e: 460,
        k: "a",
        c: "#666666",
        w: 10,
        l: { t: "0", dx: 0, dy: 120, a: "middle", s: 100, c: "#666666" },
      },
    ],
    texts: [],
  };
  const { texts, layout } = paintedLabels(scene, { id: 1, x: [-1, 1], y: [1, 3] });
  const base = 1000 - layout.rails.bottom;
  assert.ok(base < 1000 - 100, "the axis is clamped off the frame bottom");
  assert.ok(
    texts.some((text) => text.t === "0" && text.y === base + 120),
    "the label sits below its clamped axis"
  );
});

test("an edge-placed axis label inside an outer picture margin goes to a band, not a rail", () => {
  const scene = {
    box: [0, 0, 1260, 1200],
    frame: [240, 10, 1000, 1000],
    rect: [240, 1010, 1240, 10],
    bg: "#FFFFFF",
    fs: null,
    lines: [
      { o: "x", v: 0, k: "a", c: "#666666", w: 2 },
      { o: "y", v: 0, k: "a", c: "#666666", w: 2 },
    ],
    ticks: [
      {
        o: "y",
        v: 0.5,
        at: 510,
        b: 240,
        e: 280,
        k: "a",
        c: "#666666",
        w: 2,
        l: { t: "0.5", dx: -30, dy: 35, a: "end", s: 100, c: "#666666" },
      },
      {
        o: "x",
        v: 0.5,
        at: 740,
        b: 1010,
        e: 970,
        k: "a",
        c: "#666666",
        w: 2,
        l: { t: "1", dx: 0, dy: 120, a: "middle", s: 100, c: "#666666" },
      },
    ],
    texts: [],
  };
  const { texts, layout } = paintedLabels(scene, { id: 1, x: [0, 1], y: [0, 1] });
  assert.equal(layout.rails.left, 0, "left uses an outer band instead of a rail");
  assert.equal(layout.rails.bottom, 0, "bottom uses an outer band instead of a rail");
  assert.ok(layout.box[0] < -200, "left band holds the y label");
  assert.ok(layout.box[1] + layout.box[3] > 1120, "bottom band holds the x label");
  const yLabel = texts.find((text) => text.t === "0.5");
  const xLabel = texts.find((text) => text.t === "1");
  assert.ok(yLabel && yLabel.x < 0, "y label stays outside the frame on the left");
  assert.ok(xLabel && xLabel.y > 1000, "x label stays outside the frame at the bottom");
});

test("an axis tick mark past a clamped perpendicular axis is not drawn", () => {
  const scene = {
    box: [0, 0, 1000, 1000],
    frame: [0, 0, 1000, 1000],
    rect: [0, 1000, 1000, 0],
    bg: "#FFFFFF",
    fs: null,
    lines: [
      { o: "x", v: 0, k: "a", c: "#666666", w: 2 },
      { o: "y", v: 0, k: "a", c: "#666666", w: 2 },
    ],
    ticks: [
      {
        o: "y",
        v: 0.5,
        at: 250,
        b: 500,
        e: 540,
        k: "a",
        c: "#666666",
        w: 2,
        l: { t: "0.5", dx: -30, dy: 35, a: "end", s: 100, c: "#666666" },
      },
      // At view x = [1, 3], x = 1.05 lands at x = 25 (inside the clamped left rail),
      // while x = 2.0 lands at x = 500 (past the clamped y axis).
      { o: "x", v: 1.05, at: 500, b: 500, e: 460, k: "a", c: "#666666", w: 2, l: null },
      { o: "x", v: 2.0, at: 500, b: 500, e: 460, k: "a", c: "#666666", w: 2, l: null },
    ],
    texts: [],
  };
  const { strokes, layout } = paintedLabels(scene, { id: 1, x: [1, 3], y: [-1, 1] });
  assert.ok(layout.rails.left > 100);
  const shortVertical = strokes.filter(
    (s) => Math.abs(s.x1 - s.x2) < 1e-6 && Math.abs(s.y2 - s.y1) < 100
  );
  assert.ok(
    shortVertical.every((s) => s.x1 >= layout.rails.left - 0.5),
    `stray tick left of clamped axis ${layout.rails.left}: ${JSON.stringify(shortVertical)}`
  );
  assert.ok(shortVertical.some((s) => Math.abs(s.x1 - 500) < 1));
});

test("a scene that cannot be mapped is left alone", () => {
  const scene = sceneOf(sequence(0x77));
  const layout = layoutOf(scene);
  assert.equal(normalize(scene, null), scene);
  assert.equal(normalize(null, layout), null);
  const flat = normalize({ ...scene, frame: [0, 0, 0, 0] }, layout);
  assert.equal(flat.frame[2], 0);
});

test("a pan moves the drawn curve by exactly the finger pixels (I1)", () => {
  const next = sequence(0x51ed);
  for (let i = 0; i < CASES; i += 1) {
    const scene = sceneOf(next);
    const box = boxOf(scene);
    const view = {
      id: 1,
      x: [-8 + 4 * next(), 4 + 8 * next()],
      y: [-3 + 2 * next(), 2 + 4 * next()],
    };
    const mapping = dataMapping(view, scene, box, 1, null);
    assert.ok(mapping, `mapping ${i}`);
    const dx = (next() - 0.5) * 200;
    const dy = (next() - 0.5) * 120;
    const panned = panViewFrom(view, dx, dy, mapping, null);
    assert.ok(panned, `pan ${i}`);
    const moved = dataMapping(panned, scene, box, 1, null);
    const point = [(view.x[0] + view.x[1]) / 2, (view.y[0] + view.y[1]) / 2];
    const before = { x: mapping.a * point[0] + mapping.b, y: mapping.d * point[1] + mapping.f };
    const after = { x: moved.a * point[0] + moved.b, y: moved.d * point[1] + moved.f };
    assert.ok(
      Math.abs(after.x - before.x - dx) < 1e-6,
      `case ${i}: x ${after.x - before.x} vs ${dx}`
    );
    assert.ok(
      Math.abs(after.y - before.y - dy) < 1e-6,
      `case ${i}: y ${after.y - before.y} vs ${dy}`
    );
  }
});

test("a tick keeps its label offset and follows the curve (I1, I6)", () => {
  const next = sequence(0x77aa);
  for (let i = 0; i < CASES; i += 1) {
    const scene = sceneOf(next);
    const box = boxOf(scene);
    const view = {
      id: 2,
      x: [-8 + 4 * next(), 4 + 8 * next()],
      y: [-3 + 2 * next(), 2 + 4 * next()],
    };
    const mapping = dataMapping(view, scene, box, 1, null);
    const tick = {
      o: "x",
      v: view.x[0] + 0.3 * (view.x[1] - view.x[0]),
      b: scene.frame[1] + scene.frame[3],
      e: scene.frame[1] + scene.frame[3] + 10,
    };
    tick.b = scene.rect[1] + 10;
    tick.e = tick.b + 10;
    const dx = (next() - 0.5) * 120;
    const panned = panViewFrom(view, dx, 0, mapping, null);
    const moved = dataMapping(panned, scene, box, 1, null);
    const beforeMark = tickPlace(tick, scene, sceneMapping(scene, view, null), null);
    const afterMark = tickPlace(tick, scene, sceneMapping(scene, panned, null), null);
    assert.ok(
      Math.abs(moved.a * tick.v + moved.b - (mapping.a * tick.v + mapping.b) - dx) < 1e-6,
      `case ${i}: ${moved.a * tick.v + moved.b - (mapping.a * tick.v + mapping.b)} vs ${dx}`
    );
    assert.ok(Math.abs(afterMark.base - beforeMark.base) < 1e-9, `case ${i}: tick height`);
  }
});

test("a zoom keeps its anchor under the finger on either axis type (I1)", () => {
  const next = sequence(0x2b3c);
  for (let i = 0; i < CASES; i += 1) {
    const log = { x: next() < 0.5, y: next() < 0.5 };
    const view = {
      id: 3,
      x: [-10 + 2 * next(), 2 + 10 * next()],
      y: [-10 + 2 * next(), 2 + 10 * next()],
    };
    const scene = sceneOf(next);
    const box = boxOf(scene);
    const fx = -0.5 + 2 * next();
    const fy = -0.5 + 2 * next();
    const factor = 0.3 + 2.5 * next();
    const zoomed = zoomViewFrom(view, factor, fx, fy, log);
    assert.ok(zoomed, `zoom ${i}`);
    const anchor = [
      view.x[0] + fx * (view.x[1] - view.x[0]),
      view.y[1] - fy * (view.y[1] - view.y[0]),
    ];
    const mapping = dataMapping(view, scene, box, 1);
    if (!mapping) continue;
    const anchorPixels = {
      x: mapping.a * anchor[0] + mapping.b,
      y: mapping.d * anchor[1] + mapping.f,
    };
    const after = fractionOf(zoomed, mapping, anchorPixels.x, anchorPixels.y);
    assert.ok(Math.abs(after.fx - fx) < 1e-9, `case ${i}: fx ${after.fx} vs ${fx}`);
    assert.ok(Math.abs(after.fy - fy) < 1e-9, `case ${i}: fy ${after.fy} vs ${fy}`);
  }
});

test("a logarithmic view stays within ±MAX_LOG_EXPONENT across pans and zooms (I7)", () => {
  const next = sequence(0x1ce);
  for (let i = 0; i < CASES; i += 1) {
    const log = { x: true, y: true };
    const view = {
      id: 4,
      x: [-300 + 300 * next(), -100 + 400 * next()],
      y: [-300 + 300 * next(), -100 + 400 * next()],
    };
    if (!(view.x[0] < view.x[1] && view.y[0] < view.y[1])) continue;
    const scene = sceneOf(next);
    const box = boxOf(scene);
    const mapping = dataMapping(view, scene, box, 1);
    if (!mapping) continue;
    const panned = panViewFrom(view, (next() - 0.5) * 4000, (next() - 0.5) * 4000, mapping, log);
    if (panned) {
      assert.ok(
        panned.x[0] >= -MAX_LOG_EXPONENT &&
          panned.x[1] <= MAX_LOG_EXPONENT &&
          panned.x[1] > panned.x[0],
        `case ${i}: ${panned.x}`
      );
      assert.ok(
        panned.y[0] >= -MAX_LOG_EXPONENT &&
          panned.y[1] <= MAX_LOG_EXPONENT &&
          panned.y[1] > panned.y[0],
        `case ${i}: ${panned.y}`
      );
    }
    const zoomed = zoomViewFrom(view, 0.2 + 3 * next(), 0.5, 0.5, log);
    assert.ok(zoomed, `zoom ${i}`);
    assert.ok(
      zoomed.x[0] >= -MAX_LOG_EXPONENT &&
        zoomed.x[1] <= MAX_LOG_EXPONENT &&
        zoomed.x[1] > zoomed.x[0],
      `case ${i}: ${zoomed.x}`
    );
    assert.ok(
      zoomed.y[0] >= -MAX_LOG_EXPONENT &&
        zoomed.y[1] <= MAX_LOG_EXPONENT &&
        zoomed.y[1] > zoomed.y[0],
      `case ${i}: ${zoomed.y}`
    );
  }
});

test("a re-sample is asked for only when the samples cannot serve the view (I2)", () => {
  const next = sequence(0xc0de);
  for (let i = 0; i < CASES; i += 1) {
    const d0 = -20 + 10 * next();
    const d1 = 20 + 10 * next();
    const width = d1 - d0;
    const samples = { s: true, dn: false, d: [d0, d1] };
    const view = { x: [d0 + width * next(), d0 + width * next()], y: [0, 1] };
    if (!(view.x[0] < view.x[1])) continue;
    const due = needsRefine(view, samples, { x: width, y: 1 });
    const outside = view.x[0] < d0 || view.x[1] > d1;
    const margin = Math.min(view.x[0] - d0, d1 - view.x[1]);
    const narrow = view.x[1] - view.x[0] < width * ZOOM_IN;
    assert.equal(
      due,
      outside || margin < (view.x[1] - view.x[0]) * REFINE_NEAR || narrow,
      `case ${i}: ${JSON.stringify(view)} against ${JSON.stringify(samples.d)}`
    );
    assert.equal(
      needsRefine(view, { s: false, dn: false, d: [d0, d1] }, { x: width, y: 1 }),
      false
    );
  }
});

test("the protocol constants agree with the shared fixture", () => {
  assert.equal(MAX_LOG_EXPONENT, FIXTURE.max_log_exponent);
  assert.equal(REFINE_NEAR, FIXTURE.refine_near);
  assert.equal(ZOOM_IN, FIXTURE.zoom_in);
  assert.equal(DENSIFY_MAX_LEVEL, FIXTURE.densify_max_level);
  assert.equal(MAX_REFINE_PAD, FIXTURE.max_refine_pad);
});

function encodeF64Pairs(pairs) {
  const bytes = new Uint8Array(pairs.length * 16);
  const view = new DataView(bytes.buffer);
  for (let i = 0; i < pairs.length; i += 1) {
    view.setFloat64(i * 16, pairs[i][0], true);
    view.setFloat64(i * 16 + 8, pairs[i][1], true);
  }
  return Buffer.from(bytes).toString("base64");
}

test("f64 sample decoding keeps full precision across extreme ranges and rejects malformed buffers", () => {
  const pairs = [
    [-2, Math.exp(-2)],
    [0, 1],
    [2, Math.exp(2)],
    [24, Math.exp(24)],
  ];
  const prepared = buildSamples({
    ok: true,
    lx: false,
    ly: false,
    x: [-2, 24],
    y: [Math.exp(-2), Math.exp(24)],
    s: [{ c: "#5e81b5", w: 0.005, p: encodeF64Pairs(pairs) }],
  });
  assert.ok(prepared);
  const pts = prepared.series[0].points;
  assert.equal(pts.length, 8);
  assert.equal(pts[2], 0);
  assert.equal(pts[3], 1);
  assert.equal(pts[5], Math.exp(2));
  assert.equal(pts[7], Math.exp(24));

  // Odd byte count (not a multiple of 16) and non-finite coordinates are refused.
  assert.equal(
    buildSamples({
      ok: true,
      x: [0, 1],
      y: [0, 1],
      s: [{ c: "#5e81b5", w: 0.005, p: Buffer.from(new Uint8Array(12)).toString("base64") }],
    }),
    null
  );
  assert.equal(
    buildSamples({
      ok: true,
      x: [0, 1],
      y: [0, 1],
      s: [{ c: "#5e81b5", w: 0.005, p: encodeF64Pairs([[0, Number.POSITIVE_INFINITY]]) }],
    }),
    null
  );
});

test("f64 drawing-space clipping keeps extreme off-screen strokes and fills within f32 bounds", () => {
  const scene = {
    box: [0, 0, 1000, 1000],
    frame: [100, 100, 800, 800],
    rect: [100, 900, 900, 100],
    bg: "#FFFFFF",
    fs: { c: "#666666", w: 2 },
    lines: [],
    ticks: [],
    texts: [],
  };
  const layout = layoutOf(scene);
  const drawn = normalize(scene, layout);
  const box = { x: layout.box[0], y: layout.box[1], width: layout.box[2], height: layout.box[3] };
  // Off-screen coordinates exceed IEEE-754 f32 max (3.4e38) like `Gamma[37]` or `Exp[700]`.
  const prepared = buildSamples({
    ok: true,
    lx: false,
    ly: false,
    x: [-1, 37],
    y: [-10, 1e300],
    s: [
      {
        c: "#5e81b5",
        w: 0.005,
        f: { k: "axis", c: "#5e81b5", o: 0.2 },
        p: encodeF64Pairs([
          [-1, 0.5],
          [0, 1.0],
          [1, 2.0],
          [2, 5.0],
          [3, 20.0],
          [37, 1.38e43],
          [700, 1e300],
        ]),
      },
    ],
  });
  assert.ok(prepared);
  const coords = [];
  let strokes = 0;
  let fills = 0;
  const context = {
    font: "",
    fillStyle: "",
    strokeStyle: "",
    lineWidth: 1,
    lineCap: "butt",
    lineJoin: "miter",
    globalAlpha: 1,
    textAlign: "left",
    textBaseline: "alphabetic",
    setTransform() {},
    clearRect() {},
    fillRect() {},
    strokeRect() {},
    save() {},
    restore() {},
    beginPath() {},
    rect() {},
    clip() {},
    closePath() {},
    setLineDash() {},
    moveTo(x, y) {
      coords.push([x, y]);
    },
    lineTo(x, y) {
      coords.push([x, y]);
    },
    stroke() {
      strokes += 1;
    },
    fill() {
      fills += 1;
    },
    fillText() {},
    arc() {},
  };
  globalThis.window = { devicePixelRatio: 1 };
  try {
    const ok = paint(
      {
        canvas: { width: 0, height: 0, style: {} },
        context,
        scene: drawn,
        prepared,
        log: { x: false, y: false },
        box,
        rect: { width: box.width, height: box.height },
        scale: 1,
        labelLayer: null,
        labelKey: "",
      },
      { id: 1, x: [-1, 4], y: [0, 10] },
      false
    );
    assert.equal(ok, true);
  } finally {
    delete globalThis.window;
  }
  assert.ok(strokes > 0, "visible clipped curve should stroke");
  assert.ok(fills > 0, "visible clipped fill polygon should fill");
  assert.ok(coords.length >= 6, "clipped stroke and fill emitted vertices");
  for (const [cx, cy] of coords) {
    assert.ok(
      Number.isFinite(cx) && Number.isFinite(cy) && Math.abs(cx) < 1e5 && Math.abs(cy) < 1e5,
      `canvas coordinate escaped safe f32 bounds: (${cx}, ${cy})`
    );
  }
});

test("pure vertical pans keep x locked while deep plunges and vertical zooms trigger tight refines", () => {
  // Initial 2% `PlotRangePadding` puts `view.x` slightly outside `samples.d`. A pure vertical pan
  // leaves `view.x === initialX` and must not trigger a 6-view horizontal coverage refine.
  const samples = { s: true, dn: false, d: [1e-7, 5] };
  const initialX = [-0.1, 5.1];
  const basis = { x: 5.2, y: 3.1 };
  assert.equal(refineKind({ x: [-0.1, 5.1], y: [-4, -1] }, samples, basis, { initialX }), null);
  // Moving x even slightly unlocks horizontal coverage refinement.
  assert.equal(
    refineKind({ x: [0.0, 5.2], y: [-4, -1] }, samples, basis, { initialX }),
    "coverage"
  );
  // A 4x vertical zoom-in on a 1D plot triggers a tight resolution refine.
  assert.equal(
    refineKind({ x: [-0.1, 5.1], y: [-1, -0.5] }, samples, basis, { initialX }),
    "resolution"
  );

  // Bounded `Sin[x]` panned into empty space above or below never triggers vertical refinement.
  const sinPrepared = {
    series: [{ scatter: false, points: new Float64Array([-5, 0, -2, -1, 0, 0, 2, 1, 5, 0]) }],
  };
  assert.equal(
    needsVerticalDetail(
      { x: [-5, 5], y: [5, 10] },
      sinPrepared,
      { s: true, d: [-5, 5] },
      [-1.05, 1.05]
    ),
    false
  );
  assert.equal(
    needsVerticalDetail(
      { x: [-5, 5], y: [-10, -5] },
      sinPrepared,
      { s: true, d: [-5, 5] },
      [-1.05, 1.05]
    ),
    false
  );

  // A plunging `LogPlot[Sin[x]]` curve refined down to `-12` decades needs no refine at `[-4, -2]`,
  // then triggers a tight `vertical` refine when panned near `-12`.
  const logPts = [];
  for (let d = 0; d >= -12; d -= 0.25) logPts.push(1.0 + Math.pow(10, d), d);
  const logPrepared = { series: [{ scatter: false, points: new Float64Array(logPts) }] };
  assert.equal(
    needsVerticalDetail({ x: [0, 4], y: [-4, -2] }, logPrepared, { s: true, d: [0, 4] }, [-2, 0]),
    false
  );
  assert.equal(
    refineKind(
      { x: [0, 4], y: [-12, -10] },
      { s: true, d: [0, 4] },
      { x: 4, y: 2 },
      { initialX: [0, 4], prepared: logPrepared, sampledY: [-2, 0] }
    ),
    "vertical"
  );
  assert.equal(refinePad("vertical", false, 5, 200, false), 0.5);

  // A visibly wide coarse vertical chord across the newly panned viewport triggers vertical
  // refinement, while a sub-pixel vertical asymptote already extending past the margin does not.
  const coarseLog = {
    series: [{ scatter: false, points: new Float64Array([1e-7, -16.1, 0.08, -2.5, 5, 1.6]) }],
  };
  assert.equal(
    needsVerticalDetail({ x: [-0.1, 5.1], y: [-10, -5] }, coarseLog, samples, [-1.5, 1.6]),
    true
  );
  const thinAsymptote = {
    series: [
      {
        scatter: false,
        points: new Float64Array([0.005, 200, 0.01, 100, 0.02, 50, 0.03, 33, 0.1, 10, 2, 0.5]),
      },
    ],
  };
  assert.equal(
    needsVerticalDetail(
      { x: [-2, 2], y: [45, 58] },
      thinAsymptote,
      { s: true, d: [-2, 2] },
      [-10, 10]
    ),
    false
  );
});
