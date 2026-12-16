// App-policy tables in prototypes.js: the value-vs-call classification and the
// renderer-safe option/value chips. Argument forms and doc examples are generated from
// the pinned Woxi docs and tested through the engine and assist-context tests.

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

test("known value symbols stay bare", () => {
  for (const name of ["Full", "Center", "Top", "TraditionalForm", "Pi", "True"]) {
    assert.equal(isCallName(name, "function"), false, name);
  }
  // Engine `value` metadata keeps named colors and style directives bare too.
  for (const name of ["Red", "Dashed", "Thick", "Large"]) {
    assert.equal(isCallName(name, "function", true), false, name);
  }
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
