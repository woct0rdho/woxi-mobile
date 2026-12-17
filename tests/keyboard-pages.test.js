// The pad's eight pages: their grid geometry, the semantic columns, the symbol
// composition bases, and the swipe graph between them.

import assert from "node:assert/strict";
import { test } from "node:test";

const { NEXT, OPPOSITE, PAGES } = await import("../app/src/main/assets/www/js/keyboard-pages.js");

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

test("the keyboard has eight pages and every swipe leads to a real page", () => {
  assert.deepEqual(Object.keys(PAGES), [
    "math",
    "functions",
    "algebra",
    "symbols",
    "code",
    "letters",
    "plot",
    "wonder",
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
  assert.equal(NEXT.symbols.right, "code");
  assert.equal(NEXT.code.right, null);
  for (const id of ["math", "functions", "algebra", "symbols", "code"]) {
    assert.equal(NEXT[id].up, "letters");
    assert.equal(NEXT[id].down, "plot");
  }
  assert.equal(NEXT.letters.down, "math");
  assert.equal(NEXT.plot.up, "math");
  assert.equal(NEXT.plot.down, "wonder");
  assert.deepEqual(NEXT.wonder, { left: null, right: null, up: "plot", down: null });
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
  assert.deepEqual(labelsOf(rows, 5), ["E", "I", "Infinity", "\u00B0"]);
  assert.ok(!page.keys.some((key) => key.label === "Sqrt" || key.label === "Quotient"));
});

test("the algebra page puts FullSimplify to the right of Simplify at the upper right", () => {
  const page = PAGES.algebra;
  assert.equal(page.cols, 6);
  assert.equal(page.keys.length, 23);
  const rows = grid(page);
  assert.deepEqual(labelsOf(rows, 3), ["Simplify", "Expand", "Factor", "Together"]);
  assert.equal(rows[0][3].label, "Simplify");
  assert.equal(rows[0][4].label, "FullSimplify");
  assert.equal(rows[0][4].span, 2);
  assert.equal(rows[0][5], null);
  assert.deepEqual(labelsOf(rows, 0), ["Solve", "NSolve", "DSolve", "Reduce"]);
  assert.deepEqual(labelsOf(rows, 1), ["D", "Integrate", "Limit", "NIntegrate"]);
  assert.deepEqual(labelsOf(rows, 2), ["Sum", "Product", "Series", "Residue"]);
  assert.equal(rows[1][4].label, "Fit");
  assert.equal(rows[2][4].label, "FindFit");
  assert.equal(rows[3][4].label, "FindRoot");
  assert.equal(rows[1][5].label, "Minimize");
  assert.equal(rows[2][5].label, "Maximize");
  assert.equal(rows[3][5].label, "Assuming");
});

test("the code page carries programming constructs and Select instead of RandomReal", () => {
  const page = PAGES.code;
  assert.equal(page.cols, 6);
  assert.equal(page.keys.length, 24);
  const rows = grid(page);
  assert.deepEqual(labelsOf(rows, 0), ["If", "Which", "Switch", "Piecewise"]);
  assert.deepEqual(labelsOf(rows, 1), ["Do", "While", "For", "Return"]);
  assert.deepEqual(labelsOf(rows, 2), ["Module", "Block", "With", "Function"]);
  assert.deepEqual(labelsOf(rows, 3), ["Table", "Range", "Array", "Select"]);
  assert.deepEqual(labelsOf(rows, 4), ["Length", "Total", "Mean", "Sort"]);
  assert.deepEqual(labelsOf(rows, 5), ["Clear", "ClearAll", "Evaluate", "Print"]);
  for (const gone of ["RandomReal", "First", "Map", "Apply", "Flatten", "Join"]) {
    assert.ok(!page.keys.some((key) => key.label === gone), gone + " is not on the code page");
  }
});

test("the letters page is symmetric with Greek capitals under Shift", () => {
  const page = PAGES.letters;
  assert.equal(page.cols, 10);
  const rows = grid(page);
  const top = rows[2];
  assert.equal(top[0].action, "shift");
  assert.equal(top[9].action, "shift");
  assert.equal(top[0].span || 1, top[9].span || 1);
  assert.equal(rows[1][8].label, "l");
  assert.equal(top[8].label, "\u03BB");
  assert.equal(top[8].shiftLabel, "\u039B");
  assert.equal(rows[3][0].label, "\u03B1");
  assert.equal(rows[3][0].shiftLabel, "\u0391");
  assert.equal(rows[3][1].label, "\u03B2");
  assert.equal(rows[3][1].shiftLabel, "\u0392");
  assert.equal(rows[3][2].icon, "space");
  assert.equal(rows[3][2].span, 6);
  assert.equal(rows[3][8].label, "\u03B8");
  assert.equal(rows[3][8].shiftLabel, "\u0398");
  assert.equal(rows[3][9].label, "\u03C6");
  assert.equal(rows[3][9].shiftLabel, "\u03A6");
  assert.ok(!page.keys.some((key) => key.label === "," || key.label === "."));
  assert.ok(page.keys.some((key) => key.insert === "\n" && key.icon === "enter"));
});

test("the plot page pairs each 2D key above its 3D sibling", () => {
  const page = PAGES.plot;
  assert.equal(page.cols, 4);
  assert.equal(page.keys.length, 16);
  const rows = grid(page);
  assert.deepEqual(labelsOf(rows, 0), ["Plot", "Plot3D", "ParametricPlot", "ParametricPlot3D"]);
  assert.deepEqual(labelsOf(rows, 2), [
    "ContourPlot",
    "ContourPlot3D",
    "RegionPlot",
    "RegionPlot3D",
  ]);
  assert.equal(rows[1][1].label, "ListPlot3D");
  assert.equal(rows[3][1].label, "Histogram");
  assert.equal(rows[1][3].label, "SphericalPlot3D");
  assert.equal(rows[2][3].label, "RevolutionPlot3D");
  assert.equal(rows[3][2].label, "RegionPlot3D");
  assert.equal(rows[3][3].label, "Manipulate");
  for (const label of [
    "ParametricPlot",
    "ParametricPlot3D",
    "SphericalPlot3D",
    "RevolutionPlot3D",
  ]) {
    assert.ok(page.keys.find((key) => key.label === label).classes.includes("xs"));
  }
  for (const gone of ["BoxWhiskerChart", "ComplexPlot", "ComplexPlot3D", "VectorPlot", "Fit"]) {
    assert.ok(!page.keys.some((key) => key.label === gone), gone + " is not on the plot page");
  }
});

test("the wonder page shows four distinct Woxi domains beyond plot", () => {
  const page = PAGES.wonder;
  assert.equal(page.cols, 4);
  assert.equal(page.keys.length, 16);
  const rows = grid(page);
  assert.deepEqual(labelsOf(rows, 0), [
    "JuliaSetPlot",
    "TuringMachine",
    "CellularAutomaton",
    "RulePlot",
  ]);
  assert.deepEqual(labelsOf(rows, 1), [
    "MoleculePlot3D",
    "PeriodicTablePlot",
    "ChemicalData",
    "ElementData",
  ]);
  assert.deepEqual(labelsOf(rows, 2), [
    "GeoGraphics",
    "CountryData",
    "CityData",
    "AstronomicalData",
  ]);
  assert.deepEqual(labelsOf(rows, 3), ["Play", "SoundNote", "MusicScore", "Spectrogram"]);
  for (const label of ["CellularAutomaton", "PeriodicTablePlot"]) {
    assert.ok(page.keys.find((key) => key.label === label).classes.includes("xxxs"));
  }
  assert.ok(page.keys.find((key) => key.label === "MoleculePlot3D").classes.includes("xs"));
  assert.ok(page.keys.find((key) => key.label === "AstronomicalData").classes.includes("xxs"));
  for (const gone of [
    "ArrayPlot",
    "MoleculePlot",
    "Graph",
    "GraphData",
    "RandomGraph",
    "ExampleData",
  ]) {
    assert.ok(!page.keys.some((key) => key.label === gone), gone + " is not on the wonder page");
  }
});
