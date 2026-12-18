// Pins `plot-ticks.js` character-for-character against `tests/fixtures/ticks.json`, generated from
// live Woxi 0.5.0 output by `pins_linear_auto_ticks_against_fixture`.

import assert from "node:assert/strict";
import fs from "node:fs";
import { test } from "node:test";

import {
  directionalPad,
  movedShare,
  needsDensify,
  panViewFrom,
} from "../app/src/main/assets/www/js/plot-gesture.js";
import { rethemeScene } from "../app/src/main/assets/www/js/plot-layer.js";
import {
  formatTickWithStep,
  linearAutoTicks,
  minorTickDivisions,
  tickStepBelow,
} from "../app/src/main/assets/www/js/plot-ticks.js";

const CASES = JSON.parse(
  fs.readFileSync(new URL("./fixtures/ticks.json", import.meta.url), "utf8")
);

test("linearAutoTicks matches live Woxi 0.5.0 fixture across all ranges", () => {
  for (const entry of CASES) {
    const [lo, hi] = entry.range;
    const got = linearAutoTicks(lo, hi);
    const label = `[${lo}, ${hi}] framed=${entry.framed}`;
    assert.equal(
      got.majors.length,
      entry.majors.length,
      `${label}: major count got=${JSON.stringify(got.majors)} want=${JSON.stringify(entry.majors)}`
    );
    for (let i = 0; i < entry.majors.length; i += 1) {
      assert.ok(
        Math.abs(got.majors[i].v - entry.majors[i].v) <= entry.tol,
        `${label} tick ${i}: pos ${got.majors[i].v} vs ${entry.majors[i].v}`
      );
      assert.equal(
        got.majors[i].t,
        entry.majors[i].t,
        `${label} tick ${i}: text ${JSON.stringify(got.majors[i].t)} vs ${JSON.stringify(entry.majors[i].t)}`
      );
    }
    assert.equal(got.minors.length, entry.minor_count, `${label}: minor count`);
  }
});

test("tickStepBelow and minorTickDivisions follow Woxi 0.5.0 rules", () => {
  assert.equal(tickStepBelow(7.5), 1);
  assert.equal(tickStepBelow(8.0), 2);
  assert.equal(tickStepBelow(16.0), 5);
  assert.equal(minorTickDivisions(1), 5);
  assert.equal(minorTickDivisions(2), 4);
  assert.equal(minorTickDivisions(5), 5);
  assert.equal(minorTickDivisions(0.2), 4);
  assert.equal(formatTickWithStep(-1e-12, 0.5), "0.0");
  assert.equal(formatTickWithStep(100000, 50000), "100\u2009000");
});

test("rethemeScene swaps Woxi default palette and preserves explicit user colors", () => {
  const light = {
    box: [0, 0, 100, 100],
    frame: [0, 0, 100, 100],
    rect: [0, 100, 100, 0],
    bg: "#FFFFFF",
    fs: { c: "#666666", w: 2 },
    dark: false,
    lines: [
      { o: "x", v: 0, k: "a", c: "#666666", w: 2 },
      { o: "y", v: 0, k: "a", c: "#FF0000", w: 2 },
    ],
    ticks: [
      {
        o: "x",
        v: 1,
        at: 50,
        b: 50,
        e: 45,
        k: "a",
        c: "#666666",
        w: 2,
        l: { t: "1", dx: 0, dy: 10, a: "middle", s: 10, c: "#404040" },
      },
    ],
    texts: [{ t: "Title", x: 50, y: 10, a: "middle", s: 12, c: "#333333" }],
  };
  const dark = rethemeScene(light, true);
  assert.equal(dark.dark, true);
  assert.equal(dark.bg, "#1A1A1A");
  assert.equal(dark.lines[0].c, "#999999");
  assert.equal(dark.lines[1].c, "#FF0000", "explicit red preserved");
  assert.equal(dark.ticks[0].l.c, "#999999");
  assert.equal(dark.texts[0].c, "#E0E0E0");
  // Same-theme call returns the original object untouched.
  assert.equal(rethemeScene(dark, true), dark);
  // Round-trip back to light restores default colors.
  const back = rethemeScene(dark, false);
  assert.equal(back.bg, "#FFFFFF");
  assert.equal(back.lines[0].c, "#666666");
  assert.equal(back.lines[1].c, "#FF0000");
});

test("needsDensify scales threshold by level and directionalPad biases toward motion", () => {
  const samples = { dn: true, d: [0, 100] };
  const basis = { x: 100, y: 100 };
  // 5x zoom triggers level 1 (ratio 0.2 < 0.25) but NOT level 2 (0.2 >= 0.0625).
  assert.equal(needsDensify({ x: [0, 20], y: [0, 100] }, samples, 0, basis), true);
  assert.equal(needsDensify({ x: [0, 20], y: [0, 100] }, samples, 1, basis), false);
  // 20x zoom (ratio 0.05 < 0.0625) triggers level 2, including on y-axis alone.
  assert.equal(needsDensify({ x: [0, 100], y: [0, 5] }, samples, 1, basis), true);
  // movedShare captures upper-bound changes when lower bound stays anchored.
  assert.equal(movedShare([0, 10], [0, 20]), 1);
  // directionalPad favors the direction of travel and respects the two-axis cap.
  const right = directionalPad(2, 1, false);
  assert.ok(right[1] > right[0] && right[1] <= 4);
  const left = directionalPad(2, -1, false);
  assert.ok(left[0] > left[1] && left[0] <= 4);
  assert.deepEqual(directionalPad(2, 0, false), [2, 2]);
  const two = directionalPad(1, 1, true);
  assert.ok(two[0] <= 1 && two[1] <= 1);
  // Pushing one log axis past +MAX_LOG_EXPONENT clamps only that axis, keeping the other movable.
  const view = { id: 1, x: [0, 10], y: [292, 300] };
  const moved = panViewFrom(view, -100, 1000, { a: 10, b: 0, d: -10, f: 0 }, { x: false, y: true });
  assert.deepEqual(moved.x, [10, 20]);
  assert.deepEqual(moved.y, [292, 300]);
});
