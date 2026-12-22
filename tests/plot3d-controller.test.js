import assert from "node:assert/strict";
import test from "node:test";

import {
  attach,
  detach,
  firstController,
  isScene,
  lastController,
  rethemeTheme,
} from "../app/src/main/assets/www/js/plot3d.js";

function f32(values) {
  const bytes = Buffer.alloc(values.length * 4);
  values.forEach((value, index) => bytes.writeFloatLE(value, index * 4));
  return bytes.toString("base64");
}

function u16(values) {
  const bytes = Buffer.alloc(values.length * 2);
  values.forEach((value, index) => bytes.writeUInt16LE(value, index * 2));
  return bytes.toString("base64");
}

function i8(values) {
  const bytes = Buffer.alloc(values.length);
  values.forEach((value, index) => bytes.writeInt8(value, index));
  return bytes.toString("base64");
}

function scene(overrides = {}) {
  return {
    camera: { az: -1.07, el: 0.63, dist: 6.767569726275452, perspective: true },
    origin: [0, 0, 0],
    scale: [3, 3, 1],
    ranges: [
      [-3, 3],
      [-3, 3],
      [-1, 1],
    ],
    coverage: [
      [-3, 3],
      [-3, 3],
      [-1, 1],
    ],
    box: [1, 1, 0.4],
    mesh: {
      opaque: {
        v: f32([-1, 0, 0, 0, 1, 0, 1, 0, 0]),
        n: i8([0, 0, 127, 0, 0, 127, 0, 0, 127]),
        i: u16([0, 1, 2]),
        it: "u16",
        u: [225, 156, 36, 255],
      },
    },
    lines: null,
    theme: { background: "#ffffff", axis: [102, 102, 102], label: [102, 102, 102] },
    axes: [true, true, true],
    boxed: true,
    card: { width: null, height: null, full: false },
    ...overrides,
  };
}

function classList() {
  const values = new Set();
  return {
    add(value) {
      values.add(value);
    },
    remove(value) {
      values.delete(value);
    },
    contains(value) {
      return values.has(value);
    },
  };
}

function root() {
  const canvas = { getContext: () => null };
  const classes = classList();
  return {
    classList: classes,
    getAttribute: () => "0",
    querySelector(selector) {
      return selector === ".woxi-plot3d-canvas" ? canvas : null;
    },
    querySelectorAll(selector) {
      return selector === ".woxi-plot3d" ? [this] : [];
    },
  };
}

test("a 3D card without WebGL is hidden and is not registered", () => {
  const originalWarn = console.warn;
  console.warn = () => {};
  try {
    const element = root();
    attach(element, [{ plot3d: scene() }]);
    assert.ok(element.classList.contains("woxi-plot3d-unsupported"));
    assert.equal(firstController(), null);
    assert.equal(lastController(), null);
    detach(element);
  } finally {
    console.warn = originalWarn;
  }
});

test("isScene validates required scene fields and rejects reversed or zero-width ranges", () => {
  assert.equal(isScene(scene()), true);
  assert.equal(isScene(scene({ origin: null })), false);
  assert.equal(isScene(scene({ mesh: {}, lines: null, inst: {} })), false);
  assert.equal(
    isScene(
      scene({
        ranges: [
          [1, -1],
          [-3, 3],
          [-1, 1],
        ],
      })
    ),
    false
  );
  assert.equal(
    isScene(
      scene({
        ranges: [
          [-3, -3],
          [-3, 3],
          [-1, 1],
        ],
      })
    ),
    false
  );
});

test("rethemeTheme swaps default 3D light/dark palettes and preserves custom backgrounds", () => {
  const light = { background: "#ffffff", axis: [102, 102, 102], label: [102, 102, 102] };
  const dark = rethemeTheme(light, true);
  assert.deepEqual(dark, {
    background: "#1a1a1a",
    axis: [153, 153, 153],
    label: [153, 153, 153],
  });
  assert.deepEqual(rethemeTheme(dark, false), light);

  const custom = {
    background: "#ffeedd",
    axis: [10, 20, 30],
    label: [40, 50, 60],
    customBg: true,
  };
  assert.equal(rethemeTheme(custom, true), custom);

  const customWhite = {
    background: "#ffffff",
    axis: [102, 102, 102],
    label: [102, 102, 102],
    customBg: true,
  };
  assert.equal(rethemeTheme(customWhite, true), customWhite);
});
