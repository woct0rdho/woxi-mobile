// Caret context and the writes that depend on it: the iterator row must only claim the
// iterator slot's own empty pair, and the call-card actions must target the slot or the
// options region rather than whatever happens to be under the caret.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

globalThis.window = {
  addEventListener() {},
};

const { Assist } = await import("../app/src/main/assets/www/js/assist.js");
const HELP = JSON.parse(readFileSync(new URL("../engine/data/help.json", import.meta.url), "utf8"));

// The app loads the generated help data from the engine at startup. Tests load the same
// artifact directly so the documented forms are exercised synchronously.
function newAssist(sink) {
  const assist = new Assist(sink);
  assist.forms = HELP.heads;
  return assist;
}

function assistWith(code, caret) {
  const calls = [];
  const assist = newAssist({
    read() {
      return { code: code, caret: caret, selStart: caret, selEnd: caret };
    },
    replace(start, end, text, after) {
      calls.push({ start: start, end: end, text: text, caret: after });
    },
  });
  return { assist: assist, calls: calls };
}

function stateAt(code, caret) {
  return assistWith(code, caret).assist.contextFor({ code: code, caret: caret }).state;
}

test("an iterator row claims only an empty iterator argument", () => {
  assert.equal(stateAt("Table[x, {}]", 10), "iterator");
  assert.equal(stateAt("Table[x, {i, 10}]", 10), "signature");
  assert.equal(stateAt("Table[x, {i, {}}]", 14), "signature");
  assert.equal(stateAt("Table[x, { } + 1]", 10), "signature");
});

test("a chip fills the empty iterator pair, not a nested list", () => {
  const empty = assistWith("Table[x, {}]", 10);
  empty.assist.apply("{i, 10}");
  assert.deepEqual(empty.calls, [{ start: 9, end: 11, text: "{i, 10}", caret: 7 }]);
});

test("the call card's example replaces its own slot", () => {
  const call = assistWith("Plot[Sin[x], {x, 0, 1}]", 7);
  call.assist.applyExample("{y, 0, 2}", 1);
  assert.equal(call.calls.length, 1);
  assert.equal(call.calls[0].start, 13);
  assert.equal(call.calls[0].end, 22);
  assert.equal(call.calls[0].text, "{y, 0, 2}");
});

test("a missing slot is appended before the call's closing bracket", () => {
  const call = assistWith("Plot[Sin[x]]", 7);
  call.assist.applyExample("{y, 0, 2}", 1);
  assert.deepEqual(call.calls, [{ start: 11, end: 11, text: ", {y, 0, 2}", caret: 11 }]);
});

test("a call-card option is appended to the options region", () => {
  const call = assistWith("Plot[Sin[x]]", 7);
  call.assist.applyOption("Frame");
  assert.deepEqual(call.calls, [{ start: 11, end: 11, text: ", Frame -> ", caret: 11 }]);
});

test("a global option symbol in an options region gets its arrow", () => {
  const code = "Plot3D[Sin[x] Sin[y], {x, 0, 1}, {y, 0, 1}, Ax";
  const assist = assistWith(code, code.length);
  assist.assist.candidates = {
    key: "",
    prefix: "Ax",
    names: ["Axes"],
    details: [{ type: "function", option: true, callOption: false }],
    total: 1,
  };
  assist.assist.apply("Axes", undefined, { option: true });
  assert.equal(assist.calls.length, 1);
  assert.equal(assist.calls[0].text, "Axes -> ");
  assert.equal(assist.calls[0].caret, 8);
});

test("inspect caches the options and arity one request answers", async () => {
  let requests = 0;
  const assist = newAssist({ read() {} });
  assist.query = function () {
    requests += 1;
    return Promise.resolve({
      status: "ok",
      content: {
        found: true,
        metadata: {
          _woxi: { name: "Plot", arity: [1, null], optionDefaults: [["Frame", "False"]] },
        },
      },
    });
  };
  const inspected = await assist.inspectFor("Plot");
  const again = await assist.inspectFor("Plot");
  assert.equal(requests, 1);
  assert.equal(inspected, again);
  assert.deepEqual(inspected.info.optionDefaults, [{ name: "Frame", value: "False" }]);
  assert.deepEqual(assist.optionsOf("Plot"), [{ name: "Frame", value: "False" }]);
  assert.deepEqual(assist.callArityOf("Plot"), [1, null]);
});

test("the options context carries the call and the options already used", () => {
  const code = "Plot[Sin[x], {x, 0, 1}, Frame -> True, Fra";
  const assist = assistWith(code, code.length).assist;
  const info = assist.contextFor({ code: code, caret: code.length });
  const context = assist.optionsContext(info, { code: code, caret: code.length });
  assert.deepEqual(context, { head: "Plot", used: ["Frame"] });
});

test("an option after a two-argument form does not select the larger overload", () => {
  const code = "Solve[x^2 == 1, x, ]";
  const caret = code.length - 1;
  const info = assistWith(code, caret).assist.contextFor({ code: code, caret: caret });
  assert.equal(info.variant.length, 2);
  assert.equal(info.state, "options");
});

test("a numeric literal is not an option prefix", () => {
  const code = "Plot[f, {x, 0, 1}, 1]";
  const info = assistWith(code, code.length - 1).assist.contextFor({
    code: code,
    caret: code.length - 1,
  });
  assert.equal(info.state, "signature");
});

test("a prototype name that exists on Object.prototype does not crash", () => {
  assert.equal(stateAt("constructor[", 12), "idle");
});

test("nextSlot leaves a filled call and a nested list", () => {
  function nextSlotAt(code, caret) {
    let at = null;
    const assist = newAssist({
      read() {
        return { code: code, caret: caret, selStart: caret, selEnd: caret };
      },
      replace() {},
      setCaret(value) {
        at = value;
      },
    });
    assist.nextSlot();
    return at;
  }

  const code = "Plot[Sin[x], {x, 0, 1}]";
  assert.equal(nextSlotAt(code, 20), code.length);
  assert.equal(nextSlotAt(code, 9), code.indexOf("]") + 1);
});

test("a chip replaces a whole identifier when the caret is inside it", () => {
  const assist = assistWith("Sin[x]", 2);
  assist.assist.candidates = {
    key: "",
    prefix: "Si",
    names: ["Sin"],
    details: [{ type: "function" }],
    total: 1,
  };
  assist.assist.apply("Sin");
  assert.deepEqual(assist.calls, [{ start: 0, end: 3, text: "Sin", caret: 3 }]);

  const rename = assistWith("Sin[x]", 2);
  rename.assist.candidates = {
    key: "",
    prefix: "Si",
    names: ["Cos"],
    details: [{ type: "function" }],
    total: 1,
  };
  rename.assist.apply("Cos");
  assert.deepEqual(rename.calls, [{ start: 0, end: 3, text: "Cos", caret: 3 }]);
});

test("a chip on an existing call head does not add a skeleton", () => {
  const assist = assistWith("Sin[x]", 2).assist;
  assert.equal(assist.applySkeleton("Sin", { chip: true }), false);
});

test("an option of the call is not wrapped into a skeleton", () => {
  const assist = assistWith("f[", 2).assist;
  assert.equal(assist.applySkeleton("Plot", { callOption: true }), false);
});

test("an occupied argument is not an options slot", () => {
  const cases = [
    ["Plot[Sin[x], {x, -5, 5}, Frame -> True]", "Frame"],
    ["Plot[Sin[x], {x, -5, 5}, 1]", "1"],
    ["Plot[Sin[x], {x, -5, 5}, {x, 0, 1}]", "{x, 0, 1}"],
    ['Plot[Sin[x], {x, -5, 5}, "text"]', '"text"'],
  ];
  for (const [code, content] of cases) {
    assert.equal(stateAt(code, code.indexOf(content)), "signature", code);
  }
  const empty = "Plot[Sin[x], {x, -5, 5}, ]";
  assert.equal(stateAt(empty, empty.length - 1), "options");
});

test("an option accepted inside an existing rule keeps its arrow", () => {
  const code = "Plot[Sin[x], {x, -5, 5}, Axes -> True]";
  const caret = code.indexOf("Axes") + 4;
  const call = assistWith(code, caret);
  call.assist.candidates = {
    key: "",
    prefix: "Axes",
    names: ["Axes"],
    details: [{ type: "function", option: true, callOption: true }],
    total: 1,
  };
  call.assist.apply("Axes");
  assert.deepEqual(call.calls, [
    { start: code.indexOf("Axes"), end: code.indexOf("Axes") + 4, text: "Axes", caret: 4 },
  ]);
});

test("the Call card lists every form and marks the active one", () => {
  const code = "Table[x, 3]";
  const caret = code.length - 1;
  const assist = newAssist({
    read() {
      return { code: code, caret: caret, selStart: caret, selEnd: caret };
    },
  });
  assist.inspections.set("Table", {
    found: true,
    info: { optionDefaults: [], examples: ["Table[x, 3]", "Table[i^2, {i, 5}]"] },
    optionNames: new Set(),
  });
  const rows = assist.callRows();
  const html = rows.join("");
  assert.ok(html.includes("Forms (5)"), html);
  assert.ok(html.indexOf("Forms (5)") < html.indexOf("Insert skeleton"), html);
  assert.ok(html.includes("Examples (2)"), html);
  assert.ok(!html.includes("from Woxi docs"), html);
  assert.ok(html.includes("woxi-assist-call-head"), html);
  assert.ok(html.includes("woxi-assist-call-pos"), html);
  assert.ok(html.includes("woxi-assist-slotgroup"), html);
  assert.ok(html.includes("woxi-assist-section"), html);
  assert.ok(html.includes("Table[expr, n]"), html);
  assert.ok(html.includes("Table[expr, {i, max}]"), html);
  assert.ok(html.includes("Table[expr, {i, min, max}]"), html);
  assert.ok(html.includes("Table[expr, {i, min, max, step}]"), html);
  const otherButtons = rows.filter(function (row) {
    return row.indexOf("data-assist-variant=") >= 0;
  });
  // Four other forms as buttons. The active form is the marked line, not a button.
  assert.equal(otherButtons.length, 4);
  assert.ok(
    otherButtons.every(function (row) {
      return row.indexOf('data-assist-variant="Table:0"') < 0;
    })
  );
});

test("an inspection that arrives after a prefix asks for matches again", async () => {
  const code = "Foo[1, x";
  const assist = newAssist({
    read() {
      return { code: code, caret: code.length, selStart: code.length, selEnd: code.length };
    },
  });
  assist.query = function () {
    return Promise.resolve({
      status: "ok",
      content: {
        found: true,
        metadata: { _woxi: { name: "Foo", arity: [1, null], optionDefaults: [] } },
      },
    });
  };
  let requested = 0;
  assist.refreshBar = function () {};
  assist.requestCurrentMatches = function () {
    requested += 1;
  };
  assist.ensureCallMeta("Foo");
  await new Promise(function (resolve) {
    setTimeout(resolve, 0);
  });
  assert.equal(requested, 1);
});

test("nextSlot fills a missing slot before a closed call's bracket", () => {
  const calls = [];
  const assist = newAssist({
    read() {
      return { code: "Plot[Sin[x]]", caret: 11, selStart: 11, selEnd: 11 };
    },
    replace(start, end, text, caret) {
      calls.push({ start: start, end: end, text: text, caret: caret });
    },
    setCaret() {
      calls.push({ setCaret: true });
    },
  });
  assist.nextSlot();
  assert.deepEqual(calls, [{ start: 11, end: 11, text: ", ", caret: 2 }]);
});

test("nextSlot leaves a call whose form is complete", () => {
  let at = null;
  const code = "Plot[Sin[x], {x, 0, 1}]";
  const assist = newAssist({
    read() {
      return {
        code: code,
        caret: code.length - 1,
        selStart: code.length - 1,
        selEnd: code.length - 1,
      };
    },
    replace() {},
    setCaret(value) {
      at = value;
    },
  });
  assist.nextSlot();
  assert.equal(at, code.length);
});

test("a rule value position shows values instead of idle", () => {
  const code = "Plot[Sin[x], {x, 0, 1}, Frame -> ]";
  const caret = code.length - 1;
  const { assist } = assistWith(code, caret);
  const info = assist.contextFor({ code: code, caret: caret, selStart: caret, selEnd: caret });
  assert.equal(info.state, "value");
  assert.equal(info.ruleOption, "Frame");
  const keys = [];
  assist.keyboard = {
    setBarKeys(list) {
      keys.splice(0, keys.length, ...list);
    },
  };
  assist.inspections.set("Plot", {
    info: { optionDefaults: [{ name: "Frame", value: "False" }] },
    optionNames: new Set(["Frame"]),
  });
  assist.showValues("Plot", "Frame", []);
  // The declared default comes first, then the counterpart curated value.
  assert.deepEqual(
    keys.map((key) => key.label),
    ["Eval", "False", "True", "\u2190"]
  );
  assert.equal(keys[1].detail.kind, "value");
  assert.equal(keys[1].detail.value, true);
});

test("curated options give heads Woxi declares nothing an options row", () => {
  const assist = newAssist({ read() {} });
  const names = assist.mergedOptions("Plot3D").map((option) => option.name);
  assert.ok(names.includes("PlotRange"), names.join(","));
  assert.ok(names.includes("Boxed"), names.join(","));
  // The head still has curated options before an inspect answer arrives.
  assert.ok(assist.mergedOptions("Plot3D").length > 0);
});

test("cached matches rank the active definition's parameters at each caret", () => {
  const code = "f[alpha_] := al; al";
  const outside = 19;
  const inside = 15;
  const assist = newAssist({
    read() {
      return { code: code, caret: outside, selStart: outside, selEnd: outside };
    },
    replace() {},
  });
  assist.definitions = [
    { entry: 0, name: "f", params: ["alpha"], start: 0, end: 1, full: [0, 16], kind: "function" },
  ];
  const base = {
    key: "al@24@0@1",
    prefix: "al",
    names: ["All", "Alternatives", "Alphabet"],
    details: [{ type: "function" }, { type: "function" }, { type: "function" }],
    total: 3,
  };
  assist.presentMatches(base, { code: code, caret: outside });
  assert.equal(assist.candidates.names[0], "All");
  assist.presentMatches(base, { code: code, caret: inside });
  assert.equal(assist.candidates.names[0], "alpha");
  // The cached base answer is not mutated by ranking one caret.
  assert.deepEqual(base.names, ["All", "Alternatives", "Alphabet"]);
});

test("an issue row carries its range for jumping to the problem", () => {
  const assist = newAssist({ read() {} });
  assist.issues = {
    code: "Plott[x]",
    items: [
      { severity: "warning", code: "spelling", message: "spelling", range: [0, 5], fix: null },
    ],
  };
  const html = assist.issueRows().join("");
  assert.ok(html.includes('data-assist-range="0,5"'), html);
});

test("the context bar never exceeds six equal-width buttons", () => {
  const assist = newAssist({ read() {} });
  assist.issues = {
    code: "x",
    items: [{ severity: "warning", code: "arity", message: "m", range: [0, 1] }],
  };
  const names = ["Alpha", "Beta", "Gamma"];
  const details = [{}, {}, {}];
  const withWarning = assist.chipKeys(names, details, 10);
  assert.deepEqual(
    withWarning.map((key) => key.label),
    ["Eval", "Alpha", "Beta", "+8", "⚠ 1", "←"]
  );
  assist.issues = { code: "", items: [] };
  const withoutWarning = assist.chipKeys(names, details, 10);
  assert.deepEqual(
    withoutWarning.map((key) => key.label),
    ["Eval", "Alpha", "Beta", "Gamma", "+7", "←"]
  );
  // One match still has four buttons: Eval, the chip, the sheet button and Back.
  const single = assist.chipKeys(["Alpha"], [{}], 1);
  assert.deepEqual(
    single.map((key) => key.label),
    ["Eval", "Alpha", "⋯", "←"]
  );
  // Every count stays between four and six buttons.
  for (let count = 1; count <= 3; count += 1) {
    for (const total of [count, count + 1, 100]) {
      const keys = assist.chipKeys(names.slice(0, count), details.slice(0, count), total);
      assert.ok(keys.length >= 4 && keys.length <= 6, count + "/" + total + ":" + keys.length);
    }
  }
  // The default idle bar keeps four keys when a notebook defines one function.
  assist.definitions = [{ entry: 0, name: "myFunc", kind: "function", params: [] }];
  const idle = assist.idleKeys([]);
  assert.deepEqual(
    idle.map((key) => key.label),
    ["Eval", "myFunc", "Plot", "←"]
  );
});

test("an options row with a warning drops to two chips", () => {
  const code = "Plot[Sin[x], {x, 0, 1}, ]";
  const caret = code.lastIndexOf("]");
  const { assist } = assistWith(code, caret);
  assist.issues = {
    code: "x",
    items: [{ severity: "warning", code: "arity", message: "m", range: [0, 1] }],
  };
  const keys = [];
  assist.keyboard = {
    setBarKeys(list) {
      keys.splice(0, keys.length, ...list);
    },
  };
  assist.renderOptions(
    "Plot",
    [
      { name: "Frame", value: "False" },
      { name: "Axes", value: "True" },
      { name: "PlotRange", value: "" },
      { name: "PlotStyle", value: "" },
    ],
    assist.issueKeys()
  );
  assert.deepEqual(
    keys.map((key) => key.label),
    ["Eval", "Frame", "Axes", "opts", "⚠ 1", "←"]
  );
});

test("the signature spans the columns the fixed keys leave", () => {
  const assist = newAssist({ read() {} });
  const keys = [];
  assist.keyboard = {
    setBarKeys(list) {
      keys.splice(0, keys.length, ...list);
    },
  };
  assist.renderSignature([{ text: "f" }, { text: "{x, xmin, xmax}" }], 0, []);
  assert.deepEqual(
    keys.map((key) => key.label),
    ["Eval", "signature", "1/2", "←"]
  );
  assert.deepEqual(
    keys.map((key) => key.span || 1),
    [1, 3, 1, 1]
  );
  assist.keysSignature = "";
  assist.renderSignature([{ text: "f" }, { text: "{x, xmin, xmax}" }], 0, [
    { label: "⚠ 1", action: "assist", detail: { kind: "issues" } },
  ]);
  assert.deepEqual(
    keys.map((key) => key.label),
    ["Eval", "signature", "⚠ 1", "1/2", "←"]
  );
  assert.deepEqual(
    keys.map((key) => key.span || 1),
    [1, 2, 1, 1, 1]
  );
});

test("an unfinished text is checked only once", async () => {
  const timers = [];
  const realSetTimeout = globalThis.window.setTimeout?.bind(globalThis.window);
  const realClearTimeout = globalThis.window.clearTimeout?.bind(globalThis.window);
  globalThis.window.setTimeout = function (callback) {
    timers.push(callback);
    return timers.length;
  };
  globalThis.window.clearTimeout = function () {};
  let requests = 0;
  const assist = newAssist({
    read() {
      return { code: "Sin[", caret: 4, selStart: 4, selEnd: 4 };
    },
  });
  assist.query = function () {
    requests += 1;
    return Promise.resolve({ status: "ok", content: { status: "incomplete", items: [] } });
  };
  try {
    assist.scheduleDiagnostics("Sin[");
    assert.equal(timers.length, 1);
    timers.shift()();
    await Promise.resolve();
    await Promise.resolve();
    assert.equal(requests, 1);
    assert.equal(assist.issues.code, "Sin[");
    assist.scheduleDiagnostics("Sin[");
    assert.equal(timers.length, 0);
    assert.equal(requests, 1);
  } finally {
    globalThis.window.setTimeout = realSetTimeout;
    globalThis.window.clearTimeout = realClearTimeout;
  }
});

test("a chip replaces the whole identifier even when the selection ends inside it", () => {
  const calls = [];
  const assist = newAssist({
    read() {
      return { code: "Sin[x]", caret: 1, selStart: 1, selEnd: 2 };
    },
    replace(start, end, text, caret) {
      calls.push({ start: start, end: end, text: text, caret: caret });
    },
  });
  assist.candidates = {
    key: "",
    prefix: "S",
    names: ["Cos"],
    details: [{ type: "function" }],
    total: 1,
  };
  assist.apply("Cos");
  // `i` was selected inside `Sin`. The whole head is replaced and the call stays.
  assert.deepEqual(calls, [{ start: 0, end: 3, text: "Cos", caret: 3 }]);
});

test("the About card asks for the whole identifier under the caret", async () => {
  const asked = [];
  const assist = newAssist({
    read() {
      return { code: "Plot[x]", caret: 2, selStart: 2, selEnd: 2 };
    },
  });
  assist.inspectFor = function (name) {
    asked.push(name);
    return new Promise(function () {});
  };
  assist.aboutRows();
  await Promise.resolve();
  assert.deepEqual(asked, ["Plot"]);
});

test("the sheet skeleton replaces the call or the name it describes", () => {
  function skeletonAssist(code, caret) {
    const calls = [];
    const assist = newAssist({
      read() {
        return { code: code, caret: caret, selStart: caret, selEnd: caret };
      },
      replace(start, end, text, after) {
        calls.push({ start: start, end: end, text: text, after: after });
      },
      select(start, end) {
        calls.push({ select: [start, end] });
      },
    });
    return { assist: assist, calls: calls };
  }

  // Call card: the current call is replaced, not nested inside itself. The generated
  // Plot form is `f, {x, min, max}` with the first validated doc example `{x, 0, Pi}`.
  const call = skeletonAssist("Plot[Sin[x], {x, 0, 1}]", 22);
  assert.equal(call.assist.applySkeletonAtCall("Plot"), true);
  assert.equal(call.calls.length, 2);
  assert.equal(call.calls[0].start, 0);
  assert.equal(call.calls[0].end, 23);
  assert.equal(call.calls[0].text, "Plot[f, {x, 0, Pi}]");
  assert.deepEqual(call.calls[1], { select: [5, 6] });

  // About card on a bare name: chip semantics replace the name under the caret.
  const plain = skeletonAssist("Plot", 4);
  assert.equal(plain.assist.applySkeletonAtCall("Plot"), false);
  assert.equal(plain.assist.applySkeleton("Plot", { chip: true }), true);
  assert.equal(plain.calls[0].start, 0);
  assert.equal(plain.calls[0].end, 4);
  assert.equal(plain.calls[0].text, "Plot[f, {x, 0, Pi}]");
  assert.deepEqual(plain.calls[1], { select: [5, 6] });
});

test("a diagnostics request carries the caret position", async () => {
  const timers = [];
  const realSetTimeout = globalThis.window.setTimeout?.bind(globalThis.window);
  const realClearTimeout = globalThis.window.clearTimeout?.bind(globalThis.window);
  globalThis.window.setTimeout = function (callback) {
    timers.push(callback);
    return timers.length;
  };
  globalThis.window.clearTimeout = function () {};
  let content = null;
  const assist = newAssist({
    read() {
      return { code: "Sin[]", caret: 4, selStart: 4, selEnd: 4 };
    },
  });
  assist.query = function (msgType, body) {
    content = body;
    return Promise.resolve({ status: "ok", content: { status: "complete", items: [] } });
  };
  try {
    assist.scheduleDiagnostics("Sin[]");
    timers.shift()();
    await Promise.resolve();
    assert.deepEqual(content, { code: "Sin[]", cursor_pos: 4 });
  } finally {
    globalThis.window.setTimeout = realSetTimeout;
    globalThis.window.clearTimeout = realClearTimeout;
  }
});

test("definitions are not requested again for an unchanged notebook", async () => {
  const timers = [];
  const realSetTimeout = globalThis.window.setTimeout?.bind(globalThis.window);
  const realClearTimeout = globalThis.window.clearTimeout?.bind(globalThis.window);
  globalThis.window.setTimeout = function (callback) {
    timers.push(callback);
    return timers.length;
  };
  globalThis.window.clearTimeout = function () {};
  let codes = ["f[x_] := x"];
  let requests = 0;
  const assist = newAssist({
    read() {
      return null;
    },
    codes() {
      return codes.slice();
    },
  });
  assist.query = function () {
    requests += 1;
    return Promise.resolve({ status: "ok", content: { entries: [[]] } });
  };
  try {
    assist.scheduleDefinitions();
    assert.equal(timers.length, 1);
    // A caret move / late repaint with the same text must not restart the timer.
    assist.scheduleDefinitions();
    assert.equal(timers.length, 1);
    timers.shift()();
    await Promise.resolve();
    await Promise.resolve();
    assert.equal(requests, 1);
    assist.scheduleDefinitions();
    assert.equal(timers.length, 0);
    // New text schedules a new request.
    codes = ["f[x_] := x", "g[y_] := y"];
    assist.scheduleDefinitions();
    assert.equal(timers.length, 1);
  } finally {
    globalThis.window.setTimeout = realSetTimeout;
    globalThis.window.clearTimeout = realClearTimeout;
  }
});

test("the generated docs forms cover every documented Table and Range form", () => {
  const assist = newAssist({ read() {} });
  const table = assist.variantsOf("Table");
  assert.deepEqual(
    table.map(function (form) {
      return form
        .map(function (slot) {
          return slot.text;
        })
        .join(", ");
    }),
    [
      "expr, n",
      "expr, {i, max}",
      "expr, {i, min, max}",
      "expr, {i, min, max, step}",
      "f, {i, min, max}, {j, min, max}",
    ]
  );
  assert.deepEqual(table[0][1].examples, ["3", "5"]);
  assert.deepEqual(table[1][1].examples, ["{i, 5}", "{i, 4}", "{i, 3}"]);
  const range = assist.variantsOf("Range").map(function (form) {
    return form
      .map(function (slot) {
        return slot.text;
      })
      .join(", ");
  });
  assert.deepEqual(range, ["n", "min, max", "min, max, step"]);
});

test("a form is chosen by the shape of the arguments typed", () => {
  function formText(code) {
    const caret = code.lastIndexOf("]");
    const assist = assistWith(code, caret).assist;
    const info = assist.contextFor({ code: code, caret: caret, selStart: caret, selEnd: caret });
    return info.variant
      .map(function (slot) {
        return slot.text;
      })
      .join(", ");
  }
  assert.equal(formText("Table[x, 3]"), "expr, n");
  assert.equal(formText("Table[i^2, {i, 5}]"), "expr, {i, max}");
  assert.equal(formText("Table[i, {i, 3, 7}]"), "expr, {i, min, max}");
  assert.equal(formText("Table[i, {i, 1, 10, 2}]"), "expr, {i, min, max, step}");
  assert.equal(formText("Table[i + j, {i, 1, 2}, {j, 1, 3}]"), "f, {i, min, max}, {j, min, max}");
  // A trailing comma continues into a longer form whose next slot is a typed shape.
  assert.equal(formText("Range[1, ]"), "min, max");
  assert.equal(formText("Range[1, 10, ]"), "min, max, step");
});

test("the whole call chooses its form, not only the arguments before the caret", () => {
  const code = "Table[i + j, {i, 1, 2}, {j, 1, 3}]";
  const expected = "f, {i, min, max}, {j, min, max}";
  for (const caret of [6, 10, 18, code.length - 1]) {
    const assist = assistWith(code, caret).assist;
    const info = assist.contextFor({ code: code, caret: caret, selStart: caret, selEnd: caret });
    assert.equal(
      info.variant
        .map(function (slot) {
          return slot.text;
        })
        .join(", "),
      expected
    );
    assert.equal(info.state, "signature");
  }
  const rows = assistWith(code, 6).assist.callRows();
  assert.ok(
    rows.some(function (row) {
      return (
        row.includes('aria-current="true"') &&
        row.includes("Table[f, {i, min, max}, {j, min, max}]")
      );
    }),
    rows.join("")
  );
});

test("a repeatable iterator form extends to calls with more iterators", () => {
  const code = "Table[i + j + k + l, {i, 1, 2}, {j, 1, 3}, {k, 1, 2}, {l, 1, 2}]";
  const assist = assistWith(code, 8).assist;
  const info = assist.contextFor({ code: code, caret: 8, selStart: 8, selEnd: 8 });
  assert.deepEqual(
    info.variant.map(function (slot) {
      return slot.text;
    }),
    ["f", "{i, min, max}", "{j, min, max}", "{k, min, max}", "{l, min, max}"]
  );
  assert.equal(info.variant.length, 5);
  assert.equal(info.state, "signature");
  assert.equal(info.variant[4].role, "iterator");
  assert.deepEqual(info.variant[4].examples, []);
  const html = assist.callRows().join("");
  assert.ok(html.includes("Forms (6)"), html);
  assert.ok(
    html.includes("Table[f, {i, min, max}, {j, min, max}, {k, min, max}, {l, min, max}]"),
    html
  );
  // A trailing comma opens the next iterator slot before it is typed.
  const trailing = "Table[i + j, {i, 1, 2}, {j, 1, 3}, ]";
  const beforeClose = trailing.length - 1;
  const trailingAssist = assistWith(trailing, beforeClose).assist;
  const trailingInfo = trailingAssist.contextFor({
    code: trailing,
    caret: beforeClose,
    selStart: beforeClose,
    selEnd: beforeClose,
  });
  assert.equal(trailingInfo.state, "signature");
  assert.deepEqual(
    trailingInfo.variant.map(function (slot) {
      return slot.text;
    }),
    ["f", "{i, min, max}", "{j, min, max}", "{k, min, max}"]
  );
  // An empty new iterator pair also keeps the signature visible. Its synthesized
  // slot has no examples, so the bar does not switch to an iterator chip row.
  const emptyBrace = "Table[i + j, {i, 1, 2}, {j, 1, 3}, {}]";
  const braceCaret = emptyBrace.indexOf("{}") + 1;
  const braceInfo = assistWith(emptyBrace, braceCaret).assist.contextFor({
    code: emptyBrace,
    caret: braceCaret,
    selStart: braceCaret,
    selEnd: braceCaret,
  });
  assert.equal(braceInfo.state, "signature");
  assert.equal(braceInfo.variant[3].text, "{k, min, max}");
});

test("the Call card narrows its options to the option name being typed", () => {
  const code = "Plot[Sin[x], {x, -5, 5}, Fra";
  const assist = newAssist({
    read() {
      return { code: code, caret: code.length, selStart: code.length, selEnd: code.length };
    },
  });
  assist.inspections.set("Plot", {
    found: true,
    info: {
      optionDefaults: [
        { name: "Frame", value: "False" },
        { name: "Axes", value: "True" },
        { name: "FrameLabel", value: "None" },
      ],
    },
    optionNames: new Set(["Frame", "Axes", "FrameLabel"]),
  });
  const html = assist.callRows().join("");
  assert.ok(html.includes('Options (2 of 3 matching "Fra")'), html);
  assert.ok(html.includes("FrameLabel"), html);
  assert.ok(html.includes("Frame"), html);
  assert.ok(!html.includes("Axes"), html);
});

test("the About card shows the app's help without a documentation URL", async () => {
  const assist = newAssist({
    read() {
      return { code: "Sin[x]", caret: 1, selStart: 1, selEnd: 1 };
    },
  });
  assist.inspectFor = function (name) {
    return Promise.resolve({
      found: true,
      info: {
        name: name,
        status: "implemented",
        category: "math",
        description: "Returns the sine of a number",
        attributes: ["Listable"],
        arity: [1, 1],
        optionDefaults: [],
        doc: "https://woxi.ad-si.com/docs/math/elementary/Sin",
      },
      optionNames: new Set(),
    });
  };
  assist.aboutRows();
  await Promise.resolve();
  await Promise.resolve();
  const html = assist.about.rows.join("");
  assert.ok(html.includes("Returns the sine of a number"), html);
  assert.ok(!html.includes("http"), html);
});

test("the About card renders manual documentation read-only", async () => {
  const assist = newAssist({
    read() {
      return { code: "Table[x, 3]", caret: 2, selStart: 2, selEnd: 2 };
    },
  });
  assist.inspectFor = function (name) {
    return Promise.resolve({
      found: true,
      info: {
        name: name,
        status: "implemented",
        category: "list",
        description: "Metadata summary",
        attributes: ["HoldAll"],
        arity: [1, null],
        optionDefaults: [{ name: "Frame", value: "False" }],
        documentation: [
          { kind: "paragraph", text: "Uses **bold** and `code`." },
          { kind: "heading", level: 3, text: "`Table[expr, n]`" },
          { kind: "list", items: ["A first item", "Second <tag>"] },
          { kind: "example", code: "Table[x, 3]", output: "{x, x, x}" },
          { kind: "code", text: "raw <code>" },
        ],
      },
      optionNames: new Set(["Frame"]),
    });
  };
  assist.aboutRows();
  await Promise.resolve();
  await Promise.resolve();
  const html = assist.about.rows.join("");
  assert.ok(html.includes("woxi-assist-doc-p"), html);
  assert.ok(html.includes("woxi-assist-doc-h3"), html);
  assert.ok(html.includes("woxi-assist-doc-inline"), html);
  assert.ok(html.includes("woxi-assist-doc-example"), html);
  assert.ok(html.includes("Table[x, 3]"), html);
  assert.ok(html.includes("{x, x, x}"), html);
  assert.ok(html.includes("&lt;tag&gt;"), html);
  assert.ok(html.includes("raw &lt;code&gt;"), html);
  assert.ok(!html.includes("data-assist-template"), html);
  assert.ok(!html.includes("data-assist-skeleton"), html);
  assert.ok(!html.includes("data-assist-option"), html);
  assert.ok(!html.includes("woxi-assist-doc-option"), html);
  assert.ok(!html.includes("Frame"), html);
  assert.ok(!html.includes("Forms ("), html);
  assert.ok(!html.includes("Metadata summary"), html);
});

test("issue rows show engine messages with inline code and no location word", () => {
  const assist = newAssist({ read() {} });
  assist.issues = {
    code: "Sin[] + x]",
    items: [
      {
        severity: "warning",
        code: "arity",
        message: "`Sin` expects 1 argument, got 0",
        range: [0, 3],
      },
      {
        severity: "error",
        code: "syntax",
        message: "Unmatched `]`",
        range: [10, 11],
      },
    ],
  };
  const html = assist.issueRows().join("");
  assert.ok(
    html.includes(
      "`Sin` expects 1 argument, got 0".replace(
        /`([^`]+)`/g,
        '<code class="woxi-assist-issue-code">$1</code>'
      )
    ),
    html
  );
  assert.ok(html.includes('<code class="woxi-assist-issue-code">]</code>'), html);
  assert.ok(!html.includes("here"), html);
  assert.ok(!html.includes("`Sin`"), html);
  assert.ok(html.includes("woxi-assist-issue-warning"), html);
  assert.ok(html.includes("woxi-assist-issue-error"), html);
});

test("the call key has no arrow and is the same whether the card is open or closed", () => {
  const keys = [];
  const assist = newAssist({
    read() {
      return { code: "Plot[", caret: 5, selStart: 5, selEnd: 5 };
    },
  });
  assist.setKeys = function (next) {
    keys.splice(0, keys.length, ...next);
  };
  const callKey = function () {
    return keys.find(function (key) {
      return key.detail && key.detail.kind === "call";
    });
  };
  assist.renderSignature([{ text: "f" }, { text: "{x, xmin, xmax}" }], 0, []);
  assert.equal(callKey().label, "1/2");
  assist.sheetOpen = true;
  assist.renderSignature([{ text: "f" }, { text: "{x, xmin, xmax}" }], 0, []);
  assert.equal(callKey().label, "1/2");
  assist.renderOptions("Plot", [{ name: "Frame", value: "False" }], []);
  assert.equal(callKey().label, "opts");
  assist.sheetOpen = false;
  assist.renderOptions("Plot", [{ name: "Frame", value: "False" }], []);
  assert.equal(callKey().label, "opts");
});

test("every card-opening key opens its page, switches to it, or closes when already there", () => {
  const calls = [];
  const assist = newAssist({ read() {} });
  assist.openSheet = function (tab) {
    calls.push("open:" + tab);
    this.sheetOpen = true;
    this.sheetTab = tab;
  };
  assist.closeSheet = function () {
    calls.push("close");
    this.sheetOpen = false;
  };
  const press = function (kind) {
    assist.action({ kind: kind });
  };
  press("call"); // closed -> Call opens
  press("call"); // Call already shown -> closes
  press("more"); // closed -> Matches opens
  press("call"); // Matches shown -> switches to Call
  press("issues"); // Call shown -> switches to Issues
  press("issues"); // Issues already shown -> closes
  press("more"); // closed -> Matches opens
  press("more"); // Matches already shown -> closes
  assert.deepEqual(calls, [
    "open:call",
    "close",
    "open:matches",
    "open:call",
    "open:issues",
    "close",
    "open:matches",
    "close",
  ]);
});
