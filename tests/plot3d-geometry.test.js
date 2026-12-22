import assert from "node:assert/strict";
import test from "node:test";

import {
  decodeSceneGeometry,
  geometryCounts,
} from "../app/src/main/assets/www/js/plot3d-geometry.js";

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

function u32(values) {
  const bytes = Buffer.alloc(values.length * 4);
  values.forEach((value, index) => bytes.writeUInt32LE(value, index * 4));
  return bytes.toString("base64");
}

function i8(values) {
  const bytes = Buffer.alloc(values.length);
  values.forEach((value, index) => bytes.writeInt8(value, index));
  return bytes.toString("base64");
}

function u8(values) {
  return Buffer.from(values).toString("base64");
}

function packInstances(items) {
  const chunks = [];
  for (const { floats, rgba } of items) {
    const buf = Buffer.alloc(floats.length * 4 + 4);
    floats.forEach((v, idx) => buf.writeFloatLE(v, idx * 4));
    for (let k = 0; k < 4; k += 1) buf[floats.length * 4 + k] = rgba[k];
    chunks.push(buf);
  }
  return Buffer.concat(chunks).toString("base64");
}

function scenePayload(overrides = {}) {
  return {
    origin: [0, 0, 0],
    scale: [1, 1, 1],
    mesh: {
      opaque: {
        v: f32([-1, 0, 0, 0, 1, 0, 1, 0, 0]),
        n: i8([0, 0, 127, 0, 0, 127, 0, 0, 127]),
        i: u16([0, 1, 2]),
        it: "u16",
        u: [225, 156, 36, 255],
      },
    },
    lines: {
      v: f32([-1, 0, 0, 1, 0, 0]),
      i: u16([0, 1]),
      it: "u16",
      u: [10, 20, 30, 255],
    },
    ...overrides,
  };
}

test("decodes indexed u16 opaque mesh and lines with uniform colors", () => {
  const decoded = decodeSceneGeometry(scenePayload());
  assert.equal(decoded.opaque.count, 3);
  assert.equal(decoded.opaque.indexType, "u16");
  assert.equal(decoded.opaque.colors, null);
  assert.deepEqual(decoded.opaque.uniformColor, [225, 156, 36, 255]);
  assert.equal(decoded.alpha, null);
  assert.equal(decoded.hasAlpha, false);
  assert.equal(decoded.lines.count, 2);
  assert.deepEqual(decoded.lines.uniformColor, [10, 20, 30, 255]);
  assert.deepEqual(geometryCounts(decoded), { faces: 1, segments: 1, instances: 0 });
});

test("decodes u32 transparent mesh with per-vertex colors and flags hasAlpha", () => {
  const decoded = decodeSceneGeometry(
    scenePayload({
      mesh: {
        alpha: {
          v: f32([0, 0, 0, 1, 0, 0, 0, 1, 0]),
          n: i8([0, 0, 127, 0, 0, 127, 0, 0, 127]),
          i: u32([0, 1, 2]),
          it: "u32",
          c: u8([255, 0, 0, 128, 0, 255, 0, 128, 0, 0, 255, 128]),
        },
      },
      lines: null,
    })
  );
  assert.equal(decoded.opaque, null);
  assert.equal(decoded.alpha.count, 3);
  assert.equal(decoded.alpha.indexType, "u32");
  assert.equal(decoded.alpha.colors.length, 12);
  assert.equal(decoded.hasAlpha, true);
});

test("splits instanced primitives into opaque and alpha typed arrays", () => {
  const decoded = decodeSceneGeometry({
    mesh: {},
    lines: null,
    inst: {
      spheres: packInstances([
        { floats: [0, 0, 0, 0.5], rgba: [200, 50, 50, 255] },
        { floats: [1, 0, 0, 0.25], rgba: [50, 50, 200, 128] },
      ]),
      cylinders: packInstances([{ floats: [0, 0, 0, 1, 0, 0, 0.1], rgba: [100, 100, 100, 255] }]),
      points: packInstances([{ floats: [0, 1, 0, 6], rgba: [0, 0, 0, 255] }]),
    },
  });
  assert.equal(decoded.inst.spheres.opaque.count, 1);
  assert.equal(decoded.inst.spheres.alpha.count, 1);
  assert.equal(decoded.inst.cylinders.opaque.count, 1);
  assert.equal(decoded.inst.points.opaque.count, 1);
  assert.equal(decoded.hasAlpha, true);
  assert.deepEqual(geometryCounts(decoded), { faces: 0, segments: 0, instances: 4 });
});

test("rejects malformed buffers, out-of-range indices, non-finite values, and empty scenes", () => {
  assert.throws(
    () =>
      decodeSceneGeometry(
        scenePayload({
          mesh: {
            opaque: {
              v: f32([0, 0, 0, 1, 0, 0, 0, 1, 0]),
              n: i8([0, 0, 127, 0, 0, 127, 0, 0, 127]),
              i: u16([0, 1, 9]),
              it: "u16",
              u: [255, 0, 0, 255],
            },
          },
        })
      ),
    /outside the vertex buffer/
  );
  assert.throws(
    () =>
      decodeSceneGeometry(
        scenePayload({
          mesh: {
            opaque: {
              v: f32([0, 0, Number.NaN, 1, 0, 0, 0, 1, 0]),
              n: i8([0, 0, 127, 0, 0, 127, 0, 0, 127]),
              i: u16([0, 1, 2]),
              it: "u16",
              u: [255, 0, 0, 255],
            },
          },
        })
      ),
    /non-finite/
  );
  assert.throws(
    () => decodeSceneGeometry({ mesh: {}, lines: null, inst: {} }),
    /no drawable geometry/
  );
});
