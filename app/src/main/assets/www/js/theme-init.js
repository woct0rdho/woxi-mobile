// Resolve the stored theme before first paint so the notebook does not flash the wrong
// background. Loaded as a classic script from index.html so CSP can keep `script-src 'self'`
// without `'unsafe-inline'`. `app.js` re-applies the theme once the module graph is ready.

(function () {
  let mode = "system";
  let dark = true;
  try {
    const saved = JSON.parse(localStorage.getItem("woxi.settings") || "null");
    if (saved && saved.theme) mode = saved.theme;
  } catch (err) {
    // first run
  }
  if (mode === "light") dark = false;
  else if (mode !== "dark") dark = window.matchMedia("(prefers-color-scheme: dark)").matches;
  document.documentElement.setAttribute("data-theme", dark ? "dark" : "light");
})();
