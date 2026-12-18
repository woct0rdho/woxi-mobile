// The keyboard's page data: every key on every page and the swipe
// graph between pages. Nothing here needs the DOM. `keyboard.js` renders and gestures it.

// A function key inserts `Name[]` with the caret inside. A hold inserts the named
// skeleton from help.json. `extra` can add a grid span or extra key classes.
function fn(label, extra) {
  const key = { label: label, call: true, classes: "fn" };
  return extra ? Object.assign(key, extra) : key;
}

// A Greek or Hebrew letter key with an explicit shifted glyph and optional long-press variant.
function gk(label, shiftLabel, alt) {
  const key = { label: label, shiftLabel: shiftLabel };
  if (alt !== undefined) key.alt = alt;
  return key;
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
      fn("ComplexExp", { head: "ComplexExpand" }),
      fn("FindRoot"),
      fn("DSolve"),
      fn("NIntegrate"),
      fn("Series"),
      fn("Factor"),
      fn("TrigReduce"),
      fn("Minimize"),
      fn("NDSolve"),
      fn("Limit"),
      fn("Residue"),
      fn("Together"),
      fn("Apart"),
      fn("Maximize"),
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
  data: {
    id: "data",
    cols: 6,
    // Lists, summary stats, data & fitting, random sampling, probability, session & formatting.
    keys: [
      fn("Table"),
      fn("Total"),
      fn("Tally"),
      fn("RandInt", { head: "RandomInteger" }),
      fn("PDF"),
      fn("Clear"),
      fn("Range"),
      fn("Mean"),
      fn("Quartiles"),
      fn("RandReal", { head: "RandomReal" }),
      fn("CDF"),
      fn("TeXForm"),
      fn("Length"),
      fn("Median"),
      fn("Correl", { head: "Correlation" }),
      fn("RandSample", { head: "RandomSample" }),
      fn("Expect", { head: "Expectation" }),
      fn("Rationalize"),
      fn("Sort"),
      fn("StdDev", { head: "StandardDeviation" }),
      fn("Fit"),
      fn("RandVar", { head: "RandomVariate" }),
      fn("Prob", { head: "Probability" }),
      fn("Timing"),
    ],
  },
  letters: {
    id: "letters",
    cols: 10,
    keys: [
      { label: "q" },
      { label: "w" },
      { label: "e" },
      { label: "r", shiftAlt: "\u211C" },
      { label: "t" },
      { label: "y" },
      { label: "u" },
      { label: "i", shiftAlt: "\u2111" },
      { label: "o", alt: "\u2205" },
      { label: "p", alt: "\u2118" },
      { label: "a" },
      { label: "s" },
      { label: "d", alt: "\u00F0", shiftAlt: "\u00D0" },
      { label: "f" },
      { label: "g" },
      { label: "h", alt: "\u210F" },
      { label: "j" },
      { label: "k" },
      { label: "l", alt: "\u2113" },
      { label: "\u23CE", insert: "\n", icon: "enter" },
      { label: "\u21E7", action: "shift", classes: "fn" },
      { label: "z" },
      { label: "x" },
      { label: "c" },
      { label: "v" },
      { label: "b" },
      { label: "n" },
      { label: "m" },
      { label: ",", shiftLabel: "_" },
      { label: "\u21E7", action: "shift", classes: "fn" },
      { label: "[", shiftLabel: "{" },
      { label: "]", shiftLabel: "}" },
      { label: "\u2423", insert: " ", icon: "space", span: 6 },
      { label: "\u2190", action: "left" },
      { label: "\u2192", action: "right" },
    ],
  },
  greek: {
    id: "greek",
    cols: 8,
    // Rows 1-3: the 24 Greek letters in alphabetical order, with curly/variant forms on hold.
    // Row 4: symmetric Shift keys flanking archaic Greek (digamma, stigma, koppa, sampi)
    // and Hebrew (aleph/gimel, bet/dalet).
    keys: [
      gk("\u03B1", "\u0391"),
      gk("\u03B2", "\u0392"),
      gk("\u03B3", "\u0393"),
      gk("\u03B4", "\u0394"),
      gk("\u03B5", "\u0395", "\u03F5"),
      gk("\u03B6", "\u0396"),
      gk("\u03B7", "\u0397"),
      gk("\u03B8", "\u0398", "\u03D1"),
      gk("\u03B9", "\u0399"),
      gk("\u03BA", "\u039A", "\u03F0"),
      gk("\u03BB", "\u039B"),
      gk("\u03BC", "\u039C"),
      gk("\u03BD", "\u039D"),
      gk("\u03BE", "\u039E"),
      gk("\u03BF", "\u039F"),
      gk("\u03C0", "\u03A0", "\u03D6"),
      gk("\u03C1", "\u03A1", "\u03F1"),
      gk("\u03C3", "\u03A3", "\u03C2"),
      gk("\u03C4", "\u03A4"),
      gk("\u03C5", "\u03A5", "\u03D2"),
      gk("\u03C6", "\u03A6", "\u03D5"),
      gk("\u03C7", "\u03A7"),
      gk("\u03C8", "\u03A8"),
      gk("\u03C9", "\u03A9", "\u2127"),
      { label: "\u21E7", action: "shift", classes: "fn" },
      gk("\u03DD", "\u03DC"),
      gk("\u03DB", "\u03DA"),
      gk("\u03DF", "\u03DE"),
      gk("\u03E1", "\u03E0"),
      gk("\u2135", "\u2137"),
      gk("\u2136", "\u2138"),
      { label: "\u21E7", action: "shift", classes: "fn" },
    ],
  },
  plot: {
    id: "plot",
    cols: 5,
    // Curves/3D, polar/data/charts, contours/fields, show/graphics/graph, audio/interactive.
    keys: [
      fn("Plot"),
      fn("PolarPlot"),
      fn("ContourPlot"),
      fn("Show"),
      fn("Play"),
      fn("Plot3D"),
      fn("ListPlot"),
      fn("ContourPlot3D"),
      fn("Graphics"),
      fn("ListPlay"),
      fn("ParamPlot", { head: "ParametricPlot" }),
      fn("MatrixPlot"),
      fn("DensityPlot"),
      fn("Graphics3D"),
      fn("Spectrogram"),
      fn("ParamPlot3D", { head: "ParametricPlot3D" }),
      fn("Histogram"),
      fn("VectorPlot"),
      fn("Graph"),
      fn("Manipulate"),
    ],
  },
  linalg: {
    id: "linalg",
    cols: 6,
    // Left 3 columns: linear algebra & vectors (core, systems/vec, spectral/pow/vec).
    // Right 3 columns: number theory & combinatorics (primes/rep, modular, base/counting).
    keys: [
      fn("Det"),
      fn("RowReduce"),
      fn("Eigensystem"),
      fn("FactorInt", { head: "FactorInteger" }),
      fn("GCD"),
      fn("BaseForm"),
      fn("Inverse"),
      fn("LinearSolve"),
      fn("MatrixPower"),
      fn("Prime"),
      fn("LCM"),
      fn("EulerPhi"),
      fn("Transpose"),
      fn("NullSpace"),
      fn("SVD", { head: "SingularValueDecomposition" }),
      fn("NextPrime"),
      fn("PowerMod"),
      fn("PartitionsP"),
      fn("MatrixForm"),
      fn("Norm"),
      fn("Cross"),
      fn("ContFrac", { head: "ContinuedFraction" }),
      fn("ChineseRem", { head: "ChineseRemainder" }),
      fn("Multinomial"),
    ],
  },
};

// Navigation is a graph of pages plus one remembered step. A swipe moves from the
// current page in that direction:
//
//                         greek
//                           |
//                        letters
//                           |
//  algebra -- functions -- math -- symbols -- data
//                           |
//                          plot
//                           |
//                         linalg
//
// Every middle page swipes up to letters and down to plot. Every vertical page swipes
// left to functions and right to symbols, stepping along greek - letters - math - plot -
// linalg vertically.
//
// The page a swipe came from is remembered together with the direction that led to
// it, and only the exact opposite swipe uses that memory (so every swipe is undone by
// the opposite one). Nothing older is kept. A swipe at the end of an axis changes
// nothing and keeps the remembered step.
const NEXT = {
  math: { left: "functions", right: "symbols", up: "letters", down: "plot" },
  functions: { left: "algebra", right: "math", up: "letters", down: "plot" },
  algebra: { left: null, right: "functions", up: "letters", down: "plot" },
  symbols: { left: "math", right: "data", up: "letters", down: "plot" },
  data: { left: "symbols", right: null, up: "letters", down: "plot" },
  letters: { left: "functions", right: "symbols", up: "greek", down: "math" },
  greek: { left: "functions", right: "symbols", up: null, down: "letters" },
  plot: { left: "functions", right: "symbols", up: "math", down: "linalg" },
  linalg: { left: "functions", right: "symbols", up: "plot", down: null },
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
  label: "\u232B",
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
