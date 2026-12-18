// The keyboard's page data: every key on every page and the swipe
// graph between pages. Nothing here needs the DOM. `keyboard.js` renders and gestures it.

// A function key inserts `Name[]` with the caret inside. A hold inserts the named
// skeleton from help.json. `extra` can add a grid span or extra key classes.
function fn(label, extra) {
  const key = { label: label, call: true, classes: "fn" };
  return extra ? Object.assign(key, extra) : key;
}

/**
 * @type {Object<string, { id: string, cols: number, keys: import('./types.js').KeySpec[] }>}
 */
const PAGES = {
  math: {
    id: "math",
    cols: 7,
    keys: [
      fn("Sin"),
      { label: "x" },
      { label: "7" },
      { label: "8" },
      { label: "9" },
      { label: "/" },
      { label: "( )", insert: "(|)" },
      fn("Cos"),
      { label: "y" },
      { label: "4" },
      { label: "5" },
      { label: "6" },
      { label: "*" },
      { label: "^" },
      fn("Tan"),
      { label: "Pi", insert: "Pi" },
      { label: "1" },
      { label: "2" },
      { label: "3" },
      { label: "-" },
      fn("Sqrt"),
      fn("Log"),
      { label: "=" },
      { label: "," },
      { label: "0" },
      { label: "." },
      { label: "+" },
      { label: "\u2192", action: "right" },
    ],
  },
  functions: {
    id: "functions",
    cols: 6,
    keys: [
      fn("ArcSin"),
      fn("N"),
      fn("Re"),
      fn("Floor"),
      fn("Min"),
      { label: "E", insert: "E" },
      fn("ArcCos"),
      fn("Abs"),
      fn("Im"),
      fn("Ceiling"),
      fn("Max"),
      { label: "I", insert: "I" },
      fn("ArcTan"),
      fn("Exp"),
      fn("Conjugate"),
      fn("Round"),
      fn("Mod"),
      { label: "Infinity", insert: "Infinity" },
      fn("Log10"),
      fn("Gamma"),
      fn("Arg"),
      fn("Sign"),
      fn("Binomial"),
      { label: "*Degree", insert: "*Degree" },
    ],
  },
  algebra: {
    id: "algebra",
    cols: 6,
    keys: [
      fn("Solve"),
      fn("D"),
      fn("Sum"),
      fn("Simplify"),
      fn("FullSimpl", { head: "FullSimplify" }),
      fn("Reduce"),
      fn("NSolve"),
      fn("Integrate"),
      fn("Product"),
      fn("Expand"),
      fn("Fit"),
      fn("Minimize"),
      fn("DSolve"),
      fn("Limit"),
      fn("Series"),
      fn("Factor"),
      fn("FindFit"),
      fn("Maximize"),
      fn("NDSolve"),
      fn("NIntegrate"),
      fn("Residue"),
      fn("Together"),
      fn("FindRoot"),
      fn("Assuming"),
    ],
  },
  symbols: {
    id: "symbols",
    cols: 7,
    keys: [
      { label: "/" },
      { label: "=" },
      { label: "<" },
      { label: "@" },
      { label: "_" },
      { label: "( )", insert: "(|)" },
      { label: "\\" },
      { label: "*" },
      { label: ":" },
      { label: ">" },
      { label: "~" },
      { label: "?" },
      { label: "[ ]", insert: "[|]" },
      { label: "$" },
      { label: "-" },
      { label: ";" },
      { label: "&" },
      { label: "#" },
      { label: "'" },
      { label: "{ }", insert: "{|}" },
      { label: "%" },
      { label: "+" },
      { label: "!" },
      { label: "|", insert: "\\|" },
      { label: "^" },
      { label: "." },
      { label: '" "', insert: '"|"' },
      { label: "`" },
    ],
  },
  code: {
    id: "code",
    cols: 6,
    keys: [
      fn("If"),
      fn("Do"),
      fn("Module"),
      fn("Table"),
      fn("Length"),
      fn("Clear"),
      fn("Which"),
      fn("While"),
      fn("Block"),
      fn("Range"),
      fn("Total"),
      fn("ClearAll"),
      fn("Switch"),
      fn("For"),
      fn("With"),
      fn("Array"),
      fn("Mean"),
      fn("Evaluate"),
      fn("Piecewise"),
      fn("Return"),
      fn("Function"),
      fn("Select"),
      fn("Sort"),
      fn("Print"),
    ],
  },
  letters: {
    id: "letters",
    cols: 10,
    keys: [
      { label: "q" },
      { label: "w" },
      { label: "e" },
      { label: "r" },
      { label: "t" },
      { label: "y" },
      { label: "u" },
      { label: "i" },
      { label: "o" },
      { label: "p" },
      { label: "a" },
      { label: "s" },
      { label: "d" },
      { label: "f" },
      { label: "g" },
      { label: "h" },
      { label: "j" },
      { label: "k" },
      { label: "l" },
      { label: "\u23CE", insert: "\n", icon: "enter" },
      { label: "\u21E7", action: "shift", classes: "fn" },
      { label: "z" },
      { label: "x" },
      { label: "c" },
      { label: "v" },
      { label: "b" },
      { label: "n" },
      { label: "m" },
      { label: "\u03BB", shiftLabel: "\u039B" },
      { label: "\u21E7", action: "shift", classes: "fn" },
      { label: "\u03B1", shiftLabel: "\u0391" },
      { label: "\u03B2", shiftLabel: "\u0392" },
      { label: "\u2423", insert: " ", icon: "space", span: 6 },
      { label: "\u03B8", shiftLabel: "\u0398" },
      { label: "\u03C6", shiftLabel: "\u03A6" },
    ],
  },
  plot: {
    id: "plot",
    cols: 4,
    keys: [
      fn("Plot"),
      fn("ListPlot"),
      fn("ContourPlot"),
      fn("DensityPlot"),
      fn("Plot3D"),
      fn("ListPlot3D"),
      fn("ContourPlot3D"),
      fn("SphericalPlot3D"),
      fn("ParamPlot", { head: "ParametricPlot" }),
      fn("ListLinePlot"),
      fn("RegionPlot"),
      fn("RevolPlot3D", { head: "RevolutionPlot3D" }),
      fn("ParamPlot3D", { head: "ParametricPlot3D" }),
      fn("Histogram"),
      fn("RegionPlot3D"),
      fn("Manipulate"),
    ],
  },
  linalg: {
    id: "linalg",
    cols: 6,
    // Left 3 columns: linear algebra (core, systems/vec, spectral/decompositions).
    // Right 3 columns: number theory & combinatorics (primes/rep, modular, base/counting).
    keys: [
      fn("Det"),
      fn("RowReduce"),
      fn("Eigensystem"),
      fn("FactorInteger"),
      fn("GCD"),
      fn("BaseForm"),
      fn("Inverse"),
      fn("LinearSolve"),
      fn("QRDecomp", { head: "QRDecomposition" }),
      fn("Prime"),
      fn("ExtendedGCD"),
      fn("EulerPhi"),
      fn("Transpose"),
      fn("NullSpace"),
      fn("MatrixExp"),
      fn("NextPrime"),
      fn("PowerMod"),
      fn("PartitionsP"),
      fn("MatrixForm"),
      fn("Norm"),
      fn("SVD", { head: "SingularValueDecomposition" }),
      fn("ContinuedFrac", { head: "ContinuedFraction" }),
      fn("ChineseRem", { head: "ChineseRemainder" }),
      fn("Multinomial"),
    ],
  },
};

// Navigation is a graph of pages plus one remembered step. A swipe moves from the
// current page in that direction:
//
//                        letters
//                           |
//  algebra -- functions -- math -- symbols -- code
//                           |
//                          plot
//                           |
//                         linalg
//
// Every middle page swipes up to letters and down to plot. The letters and plot pages
// swipe left to functions and right to symbols, and down/up to math. Down from plot
// reaches the linalg page. Its other directions end the axis.
//
// The page a swipe came from is remembered together with the direction that led to
// it, and only the exact opposite swipe uses that memory (so every swipe is undone by
// the opposite one). Nothing older is kept. A swipe at the end of an axis changes
// nothing and keeps the remembered step.
const NEXT = {
  math: { left: "functions", right: "symbols", up: "letters", down: "plot" },
  functions: { left: "algebra", right: "math", up: "letters", down: "plot" },
  algebra: { left: null, right: "functions", up: "letters", down: "plot" },
  symbols: { left: "math", right: "code", up: "letters", down: "plot" },
  code: { left: "symbols", right: null, up: "letters", down: "plot" },
  letters: { left: "functions", right: "symbols", up: null, down: "math" },
  plot: { left: "functions", right: "symbols", up: "math", down: "linalg" },
  linalg: { left: null, right: null, up: "plot", down: null },
};
const OPPOSITE = { left: "right", right: "left", up: "down", down: "up" };

// The context page is the first bar page. The assist replaces its keys while it is bound.
const CONTEXT_PAGE = 0;

// The two action keys every bar row shares. They are exported so the assist builds the
// same Eval/Back buttons instead of defining a second pair with different widths.
const EVAL_KEY = {
  label: "Eval",
  action: "enter",
  classes: "ok",
};
const BACK_KEY = {
  label: "\u2190",
  action: "back",
  classes: "danger",
};

// The action bar above the keys: three pages, swiped left/right in a loop.
/**
 * @type {import('./types.js').KeySpec[][]}
 */
const BARS = [
  [
    EVAL_KEY,
    {
      label: "Plot",
      call: true,
      classes: "fn",
    },
    {
      label: "Solve",
      call: true,
      classes: "fn",
    },
    BACK_KEY,
  ],
  // The state of Undo/Redo (dim when there is nothing to undo or redo) comes from the
  // app through `handlers.keyState`. The keys themselves live here, like every page.
  [
    { label: "Undo", action: "undo", classes: "fn" },
    { label: "Redo", action: "redo", classes: "fn" },
    { label: "Insert", action: "new" },
    { label: "Delete", action: "delete", classes: "fn danger" },
  ],
  [
    { label: "Cut", action: "cut" },
    { label: "Copy", action: "copy" },
    { label: "Paste", action: "paste" },
    { label: "Format", action: "format" },
  ],
];

export { BACK_KEY, BARS, CONTEXT_PAGE, EVAL_KEY, NEXT, OPPOSITE, PAGES };
