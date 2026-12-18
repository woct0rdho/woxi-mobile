// The pad's nine pages: their grid geometry, the semantic columns, the symbol
// composition bases, and the swipe graph between them.

import assert from "node:assert/strict";
import { test } from "node:test";

globalThis.window = { addEventListener() {} };

const { BACK_KEY, NEXT, OPPOSITE, PAGES } =
  await import("../app/src/main/assets/www/js/keyboard-pages.js");
const { altFor, insertFor, Keyboard, labelFor } =
  await import("../app/src/main/assets/www/js/keyboard.js");

// Lays a page out on its four-row grid the way the browser's auto-placement does. A
// spanning key returns its object at its first cell and null at the cells it covers.
function grid(page) {
  const rows = Array.from({ length: 4 }, () => Array(page.cols).fill(null));
  let row = 0;
  let col = 0;
  let covered = 0;
  for (const key of page.keys) {
    const span = key.span || 1;
    if (col + span > page.cols) {
      row += 1;
      col = 0;
    }
    assert.ok(row < 4, page.id + " overflows its four rows at " + key.label);
    for (let i = 0; i < span; i += 1) rows[row][col + i] = i === 0 ? key : null;
    covered += span;
    col += span;
    if (col === page.cols) {
      col = 0;
      row += 1;
    }
  }
  assert.equal(row, 4, page.id + " fills four rows");
  assert.equal(col, 0, page.id + " ends on a row boundary");
  assert.equal(covered, page.cols * 4, page.id + " covers every cell");
  return rows;
}

function labelsOf(rows, col) {
  return rows.map((row) => row[col] && row[col].label);
}

test("the keyboard has nine pages and every swipe leads to a real page", () => {
  assert.deepEqual(Object.keys(PAGES), [
    "math",
    "functions",
    "algebra",
    "symbols",
    "data",
    "letters",
    "greek",
    "plot",
    "linalg",
  ]);
  for (const [id, page] of Object.entries(PAGES)) {
    assert.equal(page.id, id);
    grid(page);
    for (const dir of Object.keys(OPPOSITE)) {
      const target = NEXT[id][dir];
      if (target !== null) assert.ok(PAGES[target], id + " " + dir + " -> " + target);
    }
  }
  assert.deepEqual(NEXT.math, {
    left: "functions",
    right: "symbols",
    up: "letters",
    down: "plot",
  });
  assert.equal(NEXT.functions.left, "algebra");
  assert.equal(NEXT.algebra.left, null);
  assert.equal(NEXT.symbols.right, "data");
  assert.equal(NEXT.data.right, null);
  for (const id of ["math", "functions", "algebra", "symbols", "data"]) {
    assert.equal(NEXT[id].up, "letters");
    assert.equal(NEXT[id].down, "plot");
  }
  for (const id of ["greek", "letters", "math", "plot", "linalg"]) {
    assert.equal(NEXT[id].left, "functions");
    assert.equal(NEXT[id].right, "symbols");
  }
  assert.equal(NEXT.letters.up, "greek");
  assert.equal(NEXT.letters.down, "math");
  assert.equal(NEXT.greek.up, null);
  assert.equal(NEXT.greek.down, "letters");
  assert.equal(NEXT.plot.up, "math");
  assert.equal(NEXT.plot.down, "linalg");
  assert.equal(NEXT.linalg.up, "plot");
  assert.equal(NEXT.linalg.down, null);
  assert.equal(BACK_KEY.label, "\u232B");
  assert.equal(BACK_KEY.action, "back");
});

test("the math page keeps its keypad, caret key and Pi, and its arithmetic column", () => {
  const page = PAGES.math;
  assert.equal(page.cols, 7);
  assert.equal(page.keys.length, 28);
  const rows = grid(page);
  const right = page.keys.find((key) => key.action === "right");
  assert.equal(right.label, "\u2192");
  assert.equal(right.insert, undefined);
  assert.ok(!page.keys.some((key) => key.label === "[ ]" || key.label === "]"));
  assert.equal(page.keys.find((key) => key.label === "Pi").insert, "Pi");
  assert.ok(!page.keys.some((key) => key.label === "T"));
  assert.deepEqual(labelsOf(rows, 5), ["/", "*", "-", "+"]);
  assert.deepEqual(labelsOf(rows, 0), ["Sin", "Cos", "Tan", "Log"]);
});

test("the symbols page composes operators from single glyphs with slash and backslash at the corners", () => {
  const page = PAGES.symbols;
  assert.equal(page.cols, 7);
  assert.equal(page.keys.length, 28);
  const rows = grid(page);
  assert.deepEqual(labelsOf(rows, 0), ["/", "*", "-", "+"]);
  assert.equal(rows[0][0].label, "/");
  assert.equal(rows[0][6].label, "\\");
  assert.ok(!page.keys.some((key) => key.label === ","));

  const byLabel = new Map(page.keys.map((key) => [key.label, key]));
  for (const label of [
    "/",
    "=",
    "<",
    "@",
    "_",
    "*",
    ":",
    ">",
    "~",
    "?",
    "$",
    "-",
    ";",
    "&",
    "#",
    "'",
    "%",
    "+",
    "!",
    "|",
    "^",
    ".",
    "`",
    "\\",
  ]) {
    assert.ok(byLabel.has(label), "base symbol " + label);
  }
  assert.equal(byLabel.get("[ ]").insert, "[|]");
  assert.equal(byLabel.get("{ }").insert, "{|}");
  assert.equal(byLabel.get("( )").insert, "(|)");
  assert.equal(byLabel.get('" "').insert, '"|"');
  assert.equal(byLabel.get("|").insert, "\\|");
  assert.equal(byLabel.get("\\").insert, undefined);
});

test("the functions page continues the math page's inverse column and puts unary functions in order", () => {
  const page = PAGES.functions;
  assert.equal(page.cols, 6);
  assert.equal(page.keys.length, 24);
  const rows = grid(page);
  const math = grid(PAGES.math);
  assert.deepEqual(labelsOf(rows, 0), ["ArcSin", "ArcCos", "ArcTan", "Log10"]);
  assert.deepEqual(labelsOf(math, 0), ["Sin", "Cos", "Tan", "Log"]);
  assert.deepEqual(labelsOf(rows, 1), ["N", "Abs", "Exp", "Gamma"]);
  assert.deepEqual(labelsOf(rows, 5), ["E", "I", "Infinity", "*Degree"]);
  assert.ok(!page.keys.some((key) => key.label === "Sqrt" || key.label === "Quotient"));
});

test("the algebra page groups solvers, calculus, paired rewriting columns and optimization", () => {
  const page = PAGES.algebra;
  assert.equal(page.cols, 6);
  assert.equal(page.keys.length, 24);
  const rows = grid(page);
  assert.deepEqual(labelsOf(rows, 0), ["Solve", "NSolve", "DSolve", "NDSolve"]);
  assert.deepEqual(labelsOf(rows, 1), ["D", "Integrate", "NIntegrate", "Limit"]);
  assert.deepEqual(labelsOf(rows, 2), ["Sum", "Product", "Series", "Residue"]);
  assert.deepEqual(labelsOf(rows, 3), ["Simplify", "Expand", "Factor", "Together"]);
  assert.deepEqual(labelsOf(rows, 4), ["FullSimpl", "ComplexExp", "TrigReduce", "Apart"]);
  assert.deepEqual(labelsOf(rows, 5), ["Reduce", "FindRoot", "Minimize", "Maximize"]);
  const byLabel = new Map(page.keys.map((key) => [key.label, key]));
  assert.equal(byLabel.get("FullSimpl").head, "FullSimplify");
  assert.equal(byLabel.get("ComplexExp").head, "ComplexExpand");
  assert.equal(rows[0][4].span, undefined);
});

test("the data page groups lists, summary stats, fitting, random, probability and session tools", () => {
  const page = PAGES.data;
  assert.equal(page.cols, 6);
  assert.equal(page.keys.length, 24);
  const rows = grid(page);
  assert.deepEqual(labelsOf(rows, 0), ["Table", "Range", "Length", "Sort"]);
  assert.deepEqual(labelsOf(rows, 1), ["Total", "Mean", "Median", "StdDev"]);
  assert.deepEqual(labelsOf(rows, 2), ["Tally", "Quartiles", "Correl", "Fit"]);
  assert.deepEqual(labelsOf(rows, 3), ["RandInt", "RandReal", "RandSample", "RandVar"]);
  assert.deepEqual(labelsOf(rows, 4), ["PDF", "CDF", "Expect", "Prob"]);
  assert.deepEqual(labelsOf(rows, 5), ["Clear", "TeXForm", "Rationalize", "Timing"]);
  const byLabel = new Map(page.keys.map((key) => [key.label, key]));
  assert.equal(byLabel.get("StdDev").head, "StandardDeviation");
  assert.equal(byLabel.get("Correl").head, "Correlation");
  assert.equal(byLabel.get("RandInt").head, "RandomInteger");
  assert.equal(byLabel.get("RandReal").head, "RandomReal");
  assert.equal(byLabel.get("RandSample").head, "RandomSample");
  assert.equal(byLabel.get("RandVar").head, "RandomVariate");
  assert.equal(byLabel.get("Expect").head, "Expectation");
  assert.equal(byLabel.get("Prob").head, "Probability");
});

test("the letters page is QWERTY with brackets/braces, comma/underscore, caret arrows and letter alts", () => {
  const page = PAGES.letters;
  assert.equal(page.cols, 10);
  const rows = grid(page);
  const byLabel = new Map(page.keys.map((key) => [key.label, key]));
  assert.equal(rows[2][0].action, "shift");
  assert.equal(rows[2][9].action, "shift");
  assert.equal(rows[2][0].span || 1, rows[2][9].span || 1);
  assert.equal(rows[2][7].label, "m");
  assert.equal(rows[2][8].label, ",");
  assert.equal(rows[2][8].shiftLabel, "_");
  assert.equal(labelFor(rows[2][8], true), "_");
  assert.equal(insertFor(rows[2][8], true), "_");

  assert.equal(rows[3][0].label, "[");
  assert.equal(rows[3][0].shiftLabel, "{");
  assert.equal(insertFor(rows[3][0], false), "[");
  assert.equal(insertFor(rows[3][0], true), "{");
  assert.equal(rows[3][1].label, "]");
  assert.equal(rows[3][1].shiftLabel, "}");
  assert.equal(insertFor(rows[3][1], false), "]");
  assert.equal(insertFor(rows[3][1], true), "}");
  assert.equal(rows[3][2].icon, "space");
  assert.equal(rows[3][2].span, 6);
  assert.equal(rows[3][8].label, "\u2190");
  assert.equal(rows[3][8].action, "left");
  assert.equal(rows[3][9].label, "\u2192");
  assert.equal(rows[3][9].action, "right");
  assert.ok(page.keys.some((key) => key.insert === "\n" && key.icon === "enter"));

  assert.equal(altFor(byLabel.get("d"), false), "\u00F0");
  assert.equal(altFor(byLabel.get("d"), true), "\u00D0");
  assert.equal(altFor(byLabel.get("h"), false), "\u210F");
  assert.equal(altFor(byLabel.get("l"), false), "\u2113");
  assert.equal(altFor(byLabel.get("o"), false), "\u2205");
  assert.equal(altFor(byLabel.get("p"), false), "\u2118");
  assert.equal(altFor(byLabel.get("i"), false), "");
  assert.equal(altFor(byLabel.get("i"), true), "\u2111");
  assert.equal(altFor(byLabel.get("r"), false), "");
  assert.equal(altFor(byLabel.get("r"), true), "\u211C");
});

test("the greek page orders all 24 Greek letters in 3x8 with variants on hold and archaic/Hebrew on row 4", () => {
  const page = PAGES.greek;
  assert.equal(page.cols, 8);
  assert.equal(page.keys.length, 32);
  const rows = grid(page);

  const lower = [
    ["α", "β", "γ", "δ", "ε", "ζ", "η", "θ"],
    ["ι", "κ", "λ", "μ", "ν", "ξ", "ο", "π"],
    ["ρ", "σ", "τ", "υ", "φ", "χ", "ψ", "ω"],
  ];
  const upper = [
    ["Α", "Β", "Γ", "Δ", "Ε", "Ζ", "Η", "Θ"],
    ["Ι", "Κ", "Λ", "Μ", "Ν", "Ξ", "Ο", "Π"],
    ["Ρ", "Σ", "Τ", "Υ", "Φ", "Χ", "Ψ", "Ω"],
  ];
  for (let r = 0; r < 3; r += 1) {
    assert.deepEqual(
      rows[r].map((key) => key.label),
      lower[r]
    );
    assert.deepEqual(
      rows[r].map((key) => labelFor(key, true)),
      upper[r]
    );
  }

  const byLabel = new Map(page.keys.map((key) => [key.label, key]));
  for (const [base, variant] of [
    ["ε", "ϵ"],
    ["θ", "ϑ"],
    ["κ", "ϰ"],
    ["π", "ϖ"],
    ["ρ", "ϱ"],
    ["σ", "ς"],
    ["υ", "ϒ"],
    ["φ", "ϕ"],
    ["ω", "℧"],
  ]) {
    assert.equal(altFor(byLabel.get(base), false), variant);
    assert.equal(altFor(byLabel.get(base), true), variant);
  }

  assert.equal(rows[3][0].action, "shift");
  assert.equal(rows[3][7].action, "shift");
  assert.deepEqual(
    rows[3].slice(1, 7).map((key) => key.label),
    ["ϝ", "ϛ", "ϟ", "ϡ", "ℵ", "ℶ"]
  );
  assert.deepEqual(
    rows[3].slice(1, 7).map((key) => labelFor(key, true)),
    ["Ϝ", "Ϛ", "Ϟ", "Ϡ", "ℷ", "ℸ"]
  );
  assert.ok(!page.keys.some((key) => key.icon === "space"));
});

test("the plot page groups curves/3D, data/charts, fields, graphics/graph and audio/interactive", () => {
  const page = PAGES.plot;
  assert.equal(page.cols, 5);
  assert.equal(page.keys.length, 20);
  const rows = grid(page);
  assert.deepEqual(labelsOf(rows, 0), ["Plot", "Plot3D", "ParamPlot", "ParamPlot3D"]);
  assert.deepEqual(labelsOf(rows, 1), ["PolarPlot", "ListPlot", "MatrixPlot", "Histogram"]);
  assert.deepEqual(labelsOf(rows, 2), [
    "ContourPlot",
    "ContourPlot3D",
    "DensityPlot",
    "VectorPlot",
  ]);
  assert.deepEqual(labelsOf(rows, 3), ["Show", "Graphics", "Graphics3D", "Graph"]);
  assert.deepEqual(labelsOf(rows, 4), ["Play", "ListPlay", "Spectrogram", "Manipulate"]);
  const byLabel = new Map(page.keys.map((key) => [key.label, key]));
  assert.equal(byLabel.get("ParamPlot").head, "ParametricPlot");
  assert.equal(byLabel.get("ParamPlot3D").head, "ParametricPlot3D");
});

test("the linalg page pairs linear algebra (left) with number theory and combinatorics (right)", () => {
  const page = PAGES.linalg;
  assert.equal(page.cols, 6);
  assert.equal(page.keys.length, 24);
  const rows = grid(page);
  assert.deepEqual(labelsOf(rows, 0), ["Det", "Inverse", "Transpose", "MatrixForm"]);
  assert.deepEqual(labelsOf(rows, 1), ["RowReduce", "LinearSolve", "NullSpace", "Norm"]);
  assert.deepEqual(labelsOf(rows, 2), ["Eigensystem", "MatrixPower", "SVD", "Cross"]);
  assert.deepEqual(labelsOf(rows, 3), ["FactorInt", "Prime", "NextPrime", "ContFrac"]);
  assert.deepEqual(labelsOf(rows, 4), ["GCD", "LCM", "PowerMod", "ChineseRem"]);
  assert.deepEqual(labelsOf(rows, 5), ["BaseForm", "EulerPhi", "PartitionsP", "Multinomial"]);
  const byLabel = new Map(page.keys.map((key) => [key.label, key]));
  assert.equal(byLabel.get("SVD").head, "SingularValueDecomposition");
  assert.equal(byLabel.get("FactorInt").head, "FactorInteger");
  assert.equal(byLabel.get("ContFrac").head, "ContinuedFraction");
  assert.equal(byLabel.get("ChineseRem").head, "ChineseRemainder");
});

test("no function call head is duplicated across the keyboard pages", () => {
  const seen = new Map();
  for (const [id, page] of Object.entries(PAGES)) {
    for (const key of page.keys) {
      if (!key.call) continue;
      const head = key.head || key.label;
      assert.equal(seen.has(head), false, head + " duplicated on " + seen.get(head) + " and " + id);
      seen.set(head, id);
    }
  }
});

test("shiftApplies, longPress, and swipe work across letters and greek", () => {
  const inserted = [];
  const fake = Object.create(Keyboard.prototype);
  fake.pageId = "letters";
  fake.back = null;
  fake.shift = 1; // SHIFT_ONESHOT
  fake.lastShiftTap = 1234;
  fake.handlers = {
    onInsert(text, caret) {
      inserted.push({ text, caret });
    },
    onLongPress() {
      return false;
    },
  };
  let rendered = 0;
  fake.renderPad = () => {
    rendered += 1;
  };

  // One-shot shift applies on current page, not on an incoming slide preview of greek.
  assert.equal(fake.shiftApplies(), true);
  assert.equal(fake.shiftApplies("letters"), true);
  assert.equal(fake.shiftApplies("greek"), false);
  assert.equal(fake.shiftApplies("math"), false);

  // Holding shifted `i` inserts `ℑ` and consumes one-shot shift.
  const iKey = PAGES.letters.keys.find((k) => k.label === "i");
  assert.equal(fake.longPress(iKey), true);
  assert.deepEqual(inserted, [{ text: "\u2111", caret: 0 }]);
  assert.equal(fake.shift, 0);
  assert.equal(fake.lastShiftTap, 0);
  assert.equal(rendered, 1);

  // Unshifted `i` has no long-press variant.
  assert.equal(fake.longPress(iKey), false);

  // Locked shift survives swipe from letters up to greek and shows in preview.
  fake.shift = 2; // SHIFT_LOCKED
  assert.equal(fake.shiftApplies("greek"), true);
  assert.equal(fake.applySwipe("up"), true);
  assert.equal(fake.pageId, "greek");
  assert.equal(fake.shift, 2);
  assert.equal(fake.shiftApplies(), true);

  // Holding `ω` inserts `℧` while keeping locked shift intact.
  const omegaKey = PAGES.greek.keys.find((k) => k.label === "\u03C9");
  assert.equal(fake.longPress(omegaKey), true);
  assert.deepEqual(inserted.at(-1), { text: "\u2127", caret: 0 });
  assert.equal(fake.shift, 2);

  // Swiping left from greek lands on functions. Opposite right swipe returns to greek.
  assert.equal(fake.applySwipe("left"), true);
  assert.equal(fake.pageId, "functions");
  assert.equal(fake.applySwipe("right"), true);
  assert.equal(fake.pageId, "greek");
});
