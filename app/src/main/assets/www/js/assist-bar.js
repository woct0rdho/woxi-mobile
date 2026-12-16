// The bar above the keys: idle keys, signature progress, iterator chips, candidate
// chips and warnings, plus the refresh loop that chooses which of those rows to show.

import { MAX_CHIPS } from "./assist-shared.js";
import { escapeHtml } from "./html.js";
import { BACK_KEY, BARS, CONTEXT_PAGE, EVAL_KEY } from "./keyboard-pages.js";
import { STATUS_LABEL } from "./prototypes.js";

const MAX_ITERATOR_CHIPS = 2;

function emptyCandidates(prefix, key) {
  return { key: key || "", prefix: prefix || "", names: [], details: [], total: 0 };
}

function idleKeys(extra) {
  const base = BARS[CONTEXT_PAGE];
  // The idle bar keeps its four equal keys. Notebook-defined functions are the names
  // the user is most likely to type next, so they take the middle slots in turn. The
  // remaining middle slot keeps the fixed default (Plot).
  const defs = this.definitions || [];
  const seen = Object.create(null);
  const recent = [];
  for (let i = defs.length - 1; i >= 0 && recent.length < 2; i -= 1) {
    const def = defs[i];
    if (def.kind !== "function" || !def.name || seen[def.name]) continue;
    if (def.name === "Plot" || def.name === "Solve") continue;
    seen[def.name] = true;
    recent.push({
      label: def.name,
      action: "assist",
      detail: { kind: "accept", name: def.name, type: "function" },
      classes: "fn chip",
      tooltip: "Defined in entry " + (def.entry + 1),
    });
  }
  const defaults = base.slice(1, -1).filter(function (key) {
    return !seen[key.label];
  });
  const middle = recent.concat(defaults).slice(0, 2);
  return base.slice(0, 1).concat(middle, extra || [], [base[base.length - 1]]);
}

/**
 * @param {import('./types.js').KeySpec[]} keys
 */
function setKeys(keys) {
  if (!this.keyboard) return;
  // Re-rendering replaces the buttons, and a button that disappears under a finger
  // never fires its click. Refreshes happen on every keystroke and caret move, so
  // identical key lists must leave the bar alone.
  const signature = keys
    .map(function (key) {
      return [
        key.label,
        key.html || "",
        key.action || "",
        key.classes || "",
        key.insert || "",
        key.tooltip || "",
        key.span === undefined ? "" : key.span,
        key.detail ? JSON.stringify(key.detail) : "",
      ].join("|");
    })
    .join(";");
  if (signature === this.keysSignature) return;
  this.keysSignature = signature;
  this.keyboard.setBarKeys(keys);
}

// Every non-candidate row (idle, signature, value, iterator, options) replaces a
// completion list. Clearing the candidate snapshot here keeps the Matches sheet from
// showing a list the bar has already left. Candidate paths set `this.candidates`
// themselves and call `setKeys` directly.
function renderRow(keys) {
  this.candidates = null;
  this.setKeys(keys);
}

// The warning chip is the only thing that turns amber, and it is offered only when
// the engine found something in finished input.
function issueKeys() {
  const issues = this.issues.items;
  if (!issues.length) return [];
  return [
    {
      label: "\u26A0 " + issues.length,
      action: "assist",
      detail: { kind: "issues" },
      classes: "fn warn",
      tooltip: issues.length === 1 ? "1 problem" : issues.length + " problems",
    },
  ];
}

function renderIdle(extra) {
  this.renderRow(this.idleKeys(extra));
}

// Completion applies here but has nothing to offer: the bar shows the default action
// keys, the same ones the idle state uses. Keep the prefix and request key for the
// sheet's empty hint (`No match for "..."`) and for a later warning repaint.
function renderNoMatches(prefix, key) {
  this.candidates = emptyCandidates(prefix, key);
  this.setKeys(this.idleKeys(this.issueKeys()));
  if (this.sheetOpen) this.renderSheet();
}

// A signature slot can be long (`{x, xmin, xmax}`). The active slot is shown in full.
// The others are shortened to their first element so the row stays readable in the
// equal-width bar.
function shortSlot(text) {
  if (!text || text.length <= 5) return text;
  if (text.charAt(0) === "{") {
    const inner = text.slice(1, -1);
    const parts = inner.split(",");
    const first = parts[0].trim();
    if (parts.length > 2 || (parts.length === 2 && parts[1].trim() === "...")) {
      return "{" + first + "}";
    }
    return text;
  }
  const comma = text.indexOf(", ");
  if (comma >= 0) return text.slice(0, comma);
  return text;
}

function renderSignature(variant, active, extra) {
  let html = "";
  const plain = [];
  for (let i = 0; i < variant.length; i += 1) {
    const full = variant[i].text;
    const text = i === active ? full : shortSlot(full);
    if (i > 0) html += '<span class="woxi-sig-sep">, </span>';
    html +=
      '<span class="woxi-sig' +
      (i === active ? " woxi-sig-on" : "") +
      '">' +
      escapeHtml(text) +
      "</span>";
    plain.push(full);
  }
  const extraKeys = extra || [];
  // A six-column row: Eval and Back each keep 1/6 of the bar, any warning chip keeps
  // 1/6, and the function signature spans the rest (4/6 normally, 3/6 beside a warning).
  // Tapping the signature opens or closes the Call card. There is no separate progress
  // key, because the highlighted slot already shows where the caret is in the form.
  const signatureSpan = Math.max(1, 6 - 2 - extraKeys.length);
  /**
   * @type {import('./types.js').KeySpec[]}
   */
  const keys = [
    EVAL_KEY,
    {
      label: "signature",
      html: html,
      action: "assist",
      detail: { kind: "call" },
      classes: "sig",
      span: signatureSpan,
      tooltip: "Open or close the Call card: " + plain.join(", "),
    },
    ...extraKeys,
    BACK_KEY,
  ];
  this.renderRow(keys);
}

// Value chips for a rule value position (`Frame -> |`). The option's declared default
// and safe curated values are offered. A tap inserts the value in place of the name
// being typed.
function showValues(head, option, extra) {
  if (this.optionsOf(head) === null && this.ensureCallMeta) this.ensureCallMeta(head);
  const values = this.optionValuesFor(head, option);
  const keys = [EVAL_KEY];
  for (let i = 0; i < values.length && i < MAX_CHIPS; i += 1) {
    const text = values[i];
    keys.push({
      label: text,
      action: "assist",
      detail: { kind: "value", name: text, value: true },
      classes: "fn chip",
      tooltip: option + " \u2192 " + text + " (of " + head + ")",
    });
  }
  if (keys.length === 1) {
    this.renderIdle(extra || []);
    return;
  }
  this.renderRow(keys.concat(extra || [], [BACK_KEY]));
}

function showIterator(slot, extra) {
  const keys = [EVAL_KEY];
  // The examples carry the docs examples extracted for the slot's form. Asking
  // the slot is what lets a concrete example such as Table's `{i, 5}` reach the bar.
  const examples = [];
  const source = slot.examples || [];
  for (let i = 0; i < source.length && examples.length < MAX_ITERATOR_CHIPS; i += 1) {
    const text = String(source[i]).trim();
    if (text.charAt(0) !== "{" || examples.indexOf(text) >= 0) continue;
    examples.push(text);
  }
  for (let i = 0; i < examples.length; i += 1) {
    const text = examples[i];
    keys.push({
      label: text,
      action: "assist",
      detail: { kind: "accept", name: text },
      classes: "fn chip",
      tooltip: "Fill the iterator with " + text,
    });
  }
  this.renderRow(keys.concat(extra || [], [BACK_KEY]));
}

function chipKeys(names, details, total) {
  const warningKeys = this.issueKeys();
  // The completion row has 4, 5 or 6 equal buttons: Eval, 1-3 chips, a sheet button
  // (`+N` when some matches are hidden, `⋯` when every match is already shown) and
  // Back. A warning chip costs one chip slot so a six-button row never becomes seven.
  const budget = MAX_CHIPS - warningKeys.length;
  const shown = Math.min(names.length, budget);
  const keys = [EVAL_KEY];
  for (let i = 0; i < shown; i += 1) {
    const detail = details[i] || {};
    const dimmed = detail.status === "not_implemented" || detail.status === "not_planned";
    keys.push({
      label: names[i],
      action: "assist",
      detail: {
        kind: "accept",
        name: names[i],
        type: detail.type,
        arity: detail.arity,
        option: detail.option === true,
        callOption: detail.callOption === true,
        value: detail.value === true,
      },
      classes: dimmed ? "fn chip dim" : "fn chip",
      tooltip:
        (detail.description || names[i]) +
        (detail.callOption ? " (option of this call: inserts -> )" : "") +
        (dimmed ? " (" + STATUS_LABEL[detail.status] + ")" : ""),
    });
  }
  const hidden = total - shown;
  keys.push({
    label: hidden > 0 ? "+" + hidden : "\u22EF",
    action: "assist",
    detail: { kind: "more" },
    classes: "fn",
    tooltip: hidden > 0 ? hidden + " more matches" : "All matches",
  });
  return keys.concat(warningKeys, [BACK_KEY]);
}

function refresh() {
  const read = this.sink.read();
  if (!read) {
    if (this.sheetOpen) this.closeSheet();
    this.renderIdle([]);
    return;
  }
  this.ensurePrototypes();
  this.scheduleDefinitions();
  this.scheduleDiagnostics(read.code);
  const extra = this.issueKeys();
  const info = this.contextFor(read);
  // A head without generated forms (an undocumented builtin, or a docs page with only
  // no-argument examples) gets its arity fallback, options and examples from one
  // inspect request.
  if (info.ctx.head && info.ctx.call && !this.variantsOf(info.ctx.head)) {
    this.ensureCallMeta(info.ctx.head);
  }
  if (info.state === "candidates") {
    this.requestMatches(info.span.text, this.optionsContext(info, read), read);
    return;
  }
  this.renderContext(info, extra);
}

// The states other than candidates share one dispatcher. `refresh` and `refreshBar`
// differ only in how they obtain the data, not in which row they show.
function renderContext(info, extra) {
  // None of these rows is a completion list. Clearing here also covers states whose
  // row arrives later (`showOptions` while its inspect answer is on its way).
  this.candidates = null;
  if (info.state === "options") this.showOptions(info.ctx.head, extra);
  else if (info.state === "value") this.showValues(info.ctx.head, info.ruleOption, extra);
  else if (info.state === "iterator") this.showIterator(info.iterator, extra);
  else if (info.state === "signature") {
    this.renderSignature(info.variant, Math.min(info.ctx.argIndex, info.variant.length - 1), extra);
  } else this.renderIdle(extra);
  // The sheet is deliberately not modal to typing. If it is open, its Matches tab must
  // not keep rows from a candidates state the caret has already left.
  if (this.sheetOpen) this.renderSheet();
}

// Repaint only the bar, without re-running the (debounced) analysis. It reaches the same
// state `refresh` does, so a warning that arrives late keeps an iterator row, an option row
// or a completion list instead of replacing it with the bare signature.
function refreshBar() {
  const read = this.sink.read();
  if (!read) return;
  const extra = this.issueKeys();
  const info = this.contextFor(read);
  if (info.state === "candidates") {
    // Only the list for this exact request. A list for an earlier keystroke, another
    // entry or another options context is on its way out and the request for this one
    // will paint it, with the warning chip.
    const key = this.matchesKey(info.span.text, this.matchLimit(), this.optionsContext(info, read));
    if (!this.candidates || this.candidates.key !== key) return;
    if (this.candidates.names.length) {
      this.setKeys(
        this.chipKeys(this.candidates.names, this.candidates.details, this.candidates.total)
      );
    } else {
      this.renderNoMatches(info.span.text, key);
    }
    return;
  }
  this.renderContext(info, extra);
}

export function installBar(Assist) {
  Object.assign(Assist.prototype, {
    idleKeys,
    setKeys,
    renderRow,
    issueKeys,
    renderIdle,
    renderNoMatches,
    renderSignature,
    showIterator,
    showValues,
    chipKeys,
    refresh,
    renderContext,
    refreshBar,
  });
}
