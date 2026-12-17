// Enforces the app's tiered font-size scale across the WebView stylesheet, HTML, and JS.
// Every fixed UI font size must come from the `--woxi-fs-*` tokens in `:root` (or the
// `--woxi-out-size` alias). Relative `em`/`%` optical tweaks inside MathML and dynamic
// fit-to-width shrinking inside `Keyboard.fitKeys` are the only allowed exceptions.

import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const WWW = path.join(ROOT, "app", "src", "main", "assets", "www");
const CSS_DIR = path.join(WWW, "css");
const JS_DIR = path.join(WWW, "js");

const EXPECTED_TIERS = ["xs", "sm", "md", "lg", "xl", "display"];
const DYNAMIC_FIT_JS_ALLOWLIST = new Set(["keyboard.js"]);

function stripCssComments(src) {
  return src.replace(/\/\*[\s\S]*?\*\//g, (m) => m.replace(/[^\n]/g, " "));
}

function stripJsComments(src) {
  return src.replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:\\])\/\/.*/g, "$1");
}

function isAllowedFontSizeValue(raw) {
  const value = raw.trim().replace(/\s*!important$/i, "");
  if (value === "inherit") return true;
  if (/^var\(--woxi-(?:fs-(?:xs|sm|md|lg|xl|display)|out-size)\)$/.test(value)) return true;
  if (/^(?:\d+(?:\.\d+)?|\.\d+)(?:em|%)$/.test(value)) return true;
  if (/^(?:max|min|clamp)\((?:[^()]+|var\(--woxi-fs-[a-z]+\))+\)$/.test(value)) {
    // Disallow raw pixel literals inside max/min/clamp. Require tier tokens or relative units.
    return !/(?:\d+(?:\.\d+)?|\.\d+)(?:px|pt|rem)\b/i.test(value);
  }
  return false;
}

test("type-scale tokens in app.css are complete and strictly increasing", () => {
  const css = stripCssComments(fs.readFileSync(path.join(CSS_DIR, "app.css"), "utf8"));
  const rootMatch = css.match(/:root\s*\{([\s\S]*?)\}/);
  assert.ok(rootMatch, "expected a :root block in app.css");
  const rootBody = rootMatch[1];

  const values = [];
  for (const tier of EXPECTED_TIERS) {
    const match = rootBody.match(new RegExp(`--woxi-fs-${tier}\\s*:\\s*(\\d+(?:\\.\\d+)?)px\\s*;`));
    assert.ok(match, `missing --woxi-fs-${tier} px token in :root`);
    values.push({ tier, px: Number(match[1]) });
  }
  for (let i = 1; i < values.length; i += 1) {
    assert.ok(
      values[i].px > values[i - 1].px,
      `expected --woxi-fs-${values[i].tier} (${values[i].px}px) > --woxi-fs-${values[i - 1].tier} (${values[i - 1].px}px)`
    );
  }
  const defined = [...rootBody.matchAll(/--woxi-fs-([a-z0-9-]+)\s*:/g)].map((m) => m[1]);
  assert.deepEqual(
    defined.sort(),
    [...EXPECTED_TIERS].sort(),
    "unexpected or duplicate --woxi-fs-* token in :root"
  );
  assert.match(
    rootBody,
    /--woxi-out-size\s*:\s*var\(--woxi-fs-md\)\s*;/,
    "--woxi-out-size must alias --woxi-fs-md"
  );
});

test("every CSS font-size declaration uses a tier token or relative em/% value", () => {
  const files = fs.readdirSync(CSS_DIR).filter((name) => name.endsWith(".css"));
  assert.ok(files.length > 0);
  const violations = [];
  for (const file of files) {
    const css = stripCssComments(fs.readFileSync(path.join(CSS_DIR, file), "utf8"));
    const re = /\bfont-size\s*:\s*([^;{}]+)(?=[;}])/gi;
    let match;
    while ((match = re.exec(css)) !== null) {
      const value = match[1].trim();
      if (!isAllowedFontSizeValue(value)) {
        const line = css.slice(0, match.index).split("\n").length;
        violations.push(`${file}:${line}: font-size: ${value}`);
      }
    }
    const shorthand = /(?:^|[;{])\s*font\s*:\s*([^;{}]+)(?=[;}])/gi;
    while ((match = shorthand.exec(css)) !== null) {
      const value = match[1].trim();
      if (value !== "inherit") {
        const line = css.slice(0, match.index).split("\n").length;
        violations.push(`${file}:${line}: font shorthand must be 'inherit' (got '${value}')`);
      }
    }
  }
  assert.deepEqual(violations, [], "disallowed font-size values:\n" + violations.join("\n"));
});

test("no CSS rules or keyboard pages reintroduce hardcoded xs/xxs/xxxs key-size classes", () => {
  const css = fs.readFileSync(path.join(CSS_DIR, "app.css"), "utf8");
  assert.doesNotMatch(css, /\.woxi-key-x{1,3}s\b/);
  const pages = fs.readFileSync(path.join(JS_DIR, "keyboard-pages.js"), "utf8");
  assert.doesNotMatch(pages, /\b(?:xs|xxs|xxxs)\b/);
});

test("only allowlisted JS writes .style.fontSize and HTML/JS avoid inline font-size", () => {
  const violations = [];
  for (const file of fs.readdirSync(JS_DIR).filter((name) => name.endsWith(".js"))) {
    const src = stripJsComments(fs.readFileSync(path.join(JS_DIR, file), "utf8"));
    if (!DYNAMIC_FIT_JS_ALLOWLIST.has(file) && /\.style\.fontSize\s*=/.test(src)) {
      violations.push(`js/${file}: writes .style.fontSize`);
    }
    if (/\bfont-size\s*:\s*[^"'}\s]/.test(src)) {
      violations.push(`js/${file}: inline font-size string`);
    }
  }
  for (const file of fs.readdirSync(WWW).filter((name) => name.endsWith(".html"))) {
    const src = fs.readFileSync(path.join(WWW, file), "utf8");
    if (/\bfont-size\s*:/i.test(src)) {
      violations.push(`${file}: inline font-size`);
    }
  }
  assert.deepEqual(violations, [], "disallowed inline font sizes:\n" + violations.join("\n"));
});
