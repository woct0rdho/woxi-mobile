// App-policy tables in prototypes.js: the renderer-safe option/value chips and the
// value-vs-call rule. Argument forms, documentation examples and the value metadata
// for constants and evaluated values come from the engine / pinned Woxi docs.

import assert from "node:assert/strict";
import { test } from "node:test";

import {
  curatedOptions,
  curatedOptionValues,
  isCallName,
} from "../app/src/main/assets/www/js/prototypes.js";

test("a table-less implemented function is still a call", () => {
  for (const name of ["Print", "Show", "Directive", "Manipulate"]) {
    assert.equal(isCallName(name, "function"), true, name);
  }
});

test("engine value metadata keeps constants, colors and directives bare", () => {
  // Symbolic constants (`constant_symbols.txt`) and evaluated values
  // (`value_symbols.txt`) both arrive as `value: true` from the engine.
  for (const name of [
    "Full",
    "Center",
    "Top",
    "TraditionalForm",
    "Pi",
    "True",
    "Red",
    "Dashed",
    "Thick",
    "Large",
  ]) {
    assert.equal(isCallName(name, "function", true), false, name);
  }
  // Session variables and system variables stay bare without value metadata.
  assert.equal(isCallName("x", "variable"), false);
  assert.equal(isCallName("$Name", "function"), false);
});

test("curated options and values are limited to known tables", () => {
  const names = curatedOptions("Plot3D").map((option) => option.name);
  assert.ok(names.includes("PlotRange"));
  assert.ok(names.includes("Boxed"));
  assert.deepEqual(curatedOptions("NoSuchHead"), []);
  assert.deepEqual(curatedOptions("constructor"), []);
  assert.deepEqual(curatedOptionValues("Frame"), ["True", "False"]);
  assert.deepEqual(curatedOptionValues("constructor"), []);
});
