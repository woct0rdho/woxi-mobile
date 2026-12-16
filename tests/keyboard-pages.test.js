// The pad's caret and bracket keys: the math page's right arrow is a plain one-character
// caret move, and the `[ ]` pair key lives where the old `]` key was, on the script page.

import assert from "node:assert/strict";
import { test } from "node:test";

const { PAGES } = await import("../app/src/main/assets/www/js/keyboard-pages.js");

test("the math page has a right-arrow key and no bracket pair key", () => {
  const keys = PAGES.math.keys;
  const right = keys.find((key) => key.action === "right");
  assert.ok(right, "a right-arrow key");
  assert.equal(right.label, "\u2192");
  assert.equal(right.insert, undefined);
  assert.ok(!keys.some((key) => key.label === "[ ]" || key.label === "]"));
  assert.equal(keys.length, 28);
});

test("the script page carries the bracket pair key in the old close-bracket slot", () => {
  const keys = PAGES.script.keys;
  const brackets = keys.find((key) => key.label === "[ ]");
  assert.ok(brackets, "the [ ] key");
  assert.equal(brackets.insert, "[|]");
  assert.ok(!keys.some((key) => key.label === "]"));
  assert.equal(keys[keys.length - 1], brackets);
  assert.equal(keys.length, 24);
});

test("symbol-only keys declare their icons", () => {
  const letters = PAGES.letters.keys;
  assert.equal(letters.find((key) => key.insert === "\n").icon, "enter");
  assert.equal(letters.find((key) => key.insert === " ").icon, "space");
  assert.ok(letters.some((key) => key.action === "shift"));
});
