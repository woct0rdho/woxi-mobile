// App-policy tables for typing help: option/value shortcuts and the value-vs-call
// classification. Argument forms and documentation examples no longer live here: they
// are generated from the pinned Woxi docs into `engine/data/help.json` (see
// `docs/doc_extraction.md`) and served by the engine. The tables below are choices the
// app makes (which options keep the interactive renderer live, which option values are
// safe one-tap chips, which symbols stand for values), not documentation.
const STATUS_LABEL = {
  implemented: "implemented",
  partial: "partially implemented",
  not_implemented: "not implemented",
  not_planned: "not supported",
  unknown: "",
};

// The text an option chip inserts after its name. One spelling for the bar, the call
// card and the completion metadata.
const OPTION_ARROW = " -> ";

// Symbols that stand for a value rather than a call. Accepting one inserts just the
// name: `Pi[` or `False[` would be nonsense. System variables (`$Name`) are values too.
const CONSTANTS = [
  "Above",
  "After",
  "Algebraics",
  "All",
  "Automatic",
  "Axis",
  "Before",
  "Below",
  "Booleans",
  "Bottom",
  "Catalan",
  "Center",
  "Complexes",
  "ComplexInfinity",
  "Degree",
  "E",
  "EulerGamma",
  "False",
  "Full",
  "Glaisher",
  "GoldenRatio",
  "I",
  "Indeterminate",
  "Infinity",
  "Integers",
  "Khinchin",
  "Left",
  "MachinePrecision",
  "None",
  "Nothing",
  "Null",
  "Pi",
  "Primes",
  "Rationals",
  "Reals",
  "Right",
  "Top",
  "TraditionalForm",
  "True",
  "Large",
  "Medium",
  "Small",
  "Tiny",
  "Bold",
  "Italic",
  "Underlined",
  "Plain",
];

// Option names for heads Woxi does not declare `Options[...]` for (Plot3D, ContourPlot and
// the other plot heads). Only options the interactive scene path accepts are listed, so
// offering one cannot silently turn an interactive plot into a still picture.
const CURATED_OPTIONS = {
  Plot3D: [
    "PlotRange",
    "ImageSize",
    "Boxed",
    "Axes",
    "PlotStyle",
    "ColorFunction",
    "ColorFunctionScaling",
    "Mesh",
    "MeshStyle",
    "BoundaryStyle",
    "ViewPoint",
    "ViewProjection",
    "PlotPoints",
    "MaxRecursion",
  ],
  ListPlot3D: [
    "PlotRange",
    "ImageSize",
    "Axes",
    "PlotStyle",
    "ColorFunction",
    "ColorFunctionScaling",
    "Mesh",
    "MeshStyle",
    "PlotPoints",
    "MaxRecursion",
  ],
  ParametricPlot3D: [
    "PlotRange",
    "ImageSize",
    "Boxed",
    "Axes",
    "BoxRatios",
    "PlotStyle",
    "ColorFunction",
    "ColorFunctionScaling",
    "Mesh",
    "MeshStyle",
    "ViewPoint",
    "ViewProjection",
    "PlotPoints",
  ],
  SphericalPlot3D: [
    "PlotRange",
    "ImageSize",
    "Boxed",
    "Axes",
    "BoxRatios",
    "PlotStyle",
    "ColorFunction",
    "ColorFunctionScaling",
    "Mesh",
    "MeshStyle",
    "ViewPoint",
    "ViewProjection",
    "PlotPoints",
  ],
  ContourPlot3D: [
    "ImageSize",
    "Boxed",
    "Axes",
    "Contours",
    "ContourStyle",
    "Mesh",
    "MeshStyle",
    "ViewPoint",
    "ViewProjection",
    "PlotPoints",
  ],
  RegionPlot3D: [
    "ImageSize",
    "Boxed",
    "Axes",
    "PlotStyle",
    "Mesh",
    "MeshStyle",
    "ViewPoint",
    "ViewProjection",
    "PlotPoints",
  ],
  ContourPlot: [
    "PlotRange",
    "ImageSize",
    "AspectRatio",
    "Frame",
    "FrameLabel",
    "FrameStyle",
    "FrameTicks",
    "Axes",
    "AxesLabel",
    "AxesOrigin",
    "Ticks",
    "GridLines",
    "GridLinesStyle",
    "PlotStyle",
    "PlotLabel",
    "PlotTheme",
  ],
  RegionPlot: [
    "PlotRange",
    "ImageSize",
    "AspectRatio",
    "Frame",
    "FrameLabel",
    "Axes",
    "AxesLabel",
    "Ticks",
    "GridLines",
    "PlotStyle",
    "PlotLabel",
    "PlotTheme",
  ],
  DensityPlot: [
    "PlotRange",
    "ImageSize",
    "AspectRatio",
    "Frame",
    "FrameLabel",
    "Axes",
    "AxesLabel",
    "Ticks",
    "GridLines",
    "PlotLabel",
  ],
  PolarPlot: [
    "PlotRange",
    "ImageSize",
    "AspectRatio",
    "Axes",
    "AxesLabel",
    "Ticks",
    "GridLines",
    "PlotStyle",
    "PlotLabel",
    "PlotTheme",
  ],
  ParametricPlot: [
    "PlotRange",
    "ImageSize",
    "AspectRatio",
    "Axes",
    "AxesLabel",
    "Ticks",
    "GridLines",
    "PlotStyle",
    "PlotLabel",
    "PlotTheme",
  ],
};

// Values offered after `Name ->`. Only a short, safe list per option. An option's own
// declared default from `Options[f]` is added in front when it is a plain name. Boolean
// defaults also offer their counterpart, so `Frame ->` gives both True and False.
const OPTION_VALUES = {
  Frame: ["True", "False"],
  Axes: ["True", "False"],
  Boxed: ["True", "False"],
  Mesh: ["None", "All", "Automatic"],
  GridLines: ["Automatic", "None"],
  PlotRange: ["Automatic", "All", "Full"],
  AspectRatio: ["Automatic", "1"],
  Filling: ["Axis", "Automatic", "None"],
  PlotStyle: ["Red", "Blue", "Green", "Black", "Dashed", "Thick"],
  ViewProjection: ['"Orthographic"', '"Perspective"'],
  Exclusions: ["None", "Automatic"],
  ClippingStyle: ["Automatic", "None"],
  ColorFunction: ["Automatic", "None"],
  BoundaryStyle: ["None", "Automatic"],
  Background: ["White", "None"],
};

function curatedOptions(head) {
  if (!Object.prototype.hasOwnProperty.call(CURATED_OPTIONS, head)) return [];
  return CURATED_OPTIONS[head].map(function (name) {
    return { name: name, value: "" };
  });
}

function curatedOptionValues(option) {
  if (!Object.prototype.hasOwnProperty.call(OPTION_VALUES, option)) return [];
  return OPTION_VALUES[option].slice();
}

// Whether accepting `name` should open a call (`Sin[`) or insert the name alone
// (`Pi`, a session variable, `$Failed`). `value` comes from the engine metadata for
// symbols that evaluate to values (named colors, shorthand directives).
function isCallName(name, type, value) {
  if (!name) return false;
  if (value === true) return false;
  if (type === "variable") return false;
  if (name.charAt(0) === "$") return false;
  return CONSTANTS.indexOf(name) < 0;
}

function roleLabel(role) {
  if (role === "iterator") return "iterator";
  if (role === "option") return "option";
  if (role === "options") return "options";
  if (role === "number") return "number";
  if (role === "data") return "data";
  if (role === "list") return "list";
  if (role === "symbol") return "symbol";
  return "expression";
}

export { curatedOptions, curatedOptionValues, isCallName, OPTION_ARROW, roleLabel, STATUS_LABEL };
