// Theme selection: the CSS variables, the native window and the interpreter's typesetting
// all follow one resolved light/dark mode. MathML outputs and `currentColor` SVGs adapt
// instantaneously to `[data-theme]` without re-evaluating the notebook (preserving stateful
// or random results). Newly evaluated cells and plots pick up the updated native flag.

import { retheme as rethemePlots } from "./plot-interact.js";
import { retheme as rethemePlots3D } from "./plot3d.js";
import { log, nativeSend, state } from "./runtime.js";

const DARK_QUERY = window.matchMedia("(prefers-color-scheme: dark)");
const SETTINGS_KEY = "woxi.settings";
const THEMES = ["system", "light", "dark"];

// The inline script in index.html resolves the saved mode before first paint. This is the
// own, validated read used once the module graph is ready.
export function loadThemeMode() {
  try {
    const saved = JSON.parse(window.localStorage.getItem(SETTINGS_KEY) || "null");
    if (saved && THEMES.indexOf(saved.theme) >= 0) return saved.theme;
  } catch (err) {
    // Settings are optional.
  }
  return "system";
}

function persistSettings() {
  try {
    window.localStorage.setItem(SETTINGS_KEY, JSON.stringify(state.settings));
  } catch (err) {
    log("settings persist failed: " + (err instanceof Error ? err.message : String(err)));
  }
}

// Follow the device setting while the user has chosen 'system'.
const onSystemThemeChange = function () {
  if (state.settings.theme === "system") setTheme("system");
};
DARK_QUERY.addEventListener("change", onSystemThemeChange);

export function resolveTheme(mode) {
  if (mode === "light" || mode === "dark") return mode;
  return DARK_QUERY.matches ? "dark" : "light";
}

export function setTheme(mode) {
  state.settings.theme = mode;
  const resolved = resolveTheme(mode);
  window.document.documentElement.setAttribute("data-theme", resolved);
  rethemePlots(window.document, resolved === "dark");
  rethemePlots3D(window.document, resolved === "dark");
  nativeSend("setTheme", { theme: resolved });
  persistSettings();
}
