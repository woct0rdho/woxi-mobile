// The assist sheet: the full-height panel behind the bar's "more" actions - matches,
// a call's slots and options, diagnostics, and a symbol's documentation. It is a set
// of methods installed on `Assist`: the controller owns the state and the panel builds the
// DOM and runs the row actions.

import { callArgumentRange, identifierEnd, prefixSpan, scanContext } from "./assist-scan.js";
import { escapeHtml } from "./html.js";
import { roleLabel, STATUS_LABEL } from "./prototypes.js";
import { attachSheetDrag, resetSheetDrag } from "./sheet-drag.js";

const EXAMPLE_ROWS = 3;

export function installSheet(Assist) {
  Object.assign(Assist.prototype, {
    buildSheet,
    applyExample,
    openSheet,
    closeSheet,
    toggleSheet,
    renderSheet,
    emptyHint,
    matchRows,
    callRows,
    issueRows,
    aboutRows,
  });
}

function buildSheet() {
  const self = this;
  const root = document.createElement("div");
  root.id = "woxi-assist";
  root.className = "woxi-hidden";
  root.innerHTML =
    '<div id="woxi-assist-panel">' +
    '<div class="woxi-sheet-handle" aria-hidden="true"><span></span></div>' +
    '<div id="woxi-assist-head">' +
    '<div id="woxi-assist-tabs">' +
    '<button type="button" class="woxi-assist-tab" data-tab="matches" tabindex="-1">Matches</button>' +
    '<button type="button" class="woxi-assist-tab" data-tab="call" tabindex="-1">Call</button>' +
    '<button type="button" class="woxi-assist-tab" data-tab="about" tabindex="-1">About</button>' +
    '<button type="button" class="woxi-assist-tab" data-tab="issues" tabindex="-1">Issues</button>' +
    "</div>" +
    '<button type="button" id="woxi-assist-close" tabindex="-1">Close</button>' +
    "</div>" +
    '<div id="woxi-assist-body"></div>' +
    "</div>";
  document.body.appendChild(root);
  this.dom = root;

  // A tap must not take focus away from the entry: the user keeps typing while the
  // list is open, and the list keeps filtering.
  root.addEventListener("mousedown", function (event) {
    event.preventDefault();
  });
  root.addEventListener(
    "touchstart",
    function (event) {
      if (event.target === root) self.closeSheet();
    },
    { passive: true }
  );
  root.querySelector("#woxi-assist-close").addEventListener("click", function () {
    self.closeSheet();
  });
  attachSheetDrag(
    /** @type {HTMLElement | null} */ (root.querySelector("#woxi-assist-panel")),
    [
      /** @type {HTMLElement | null} */ (root.querySelector(".woxi-sheet-handle")),
      /** @type {HTMLElement | null} */ (root.querySelector("#woxi-assist-head")),
    ],
    function () {
      self.closeSheet();
    }
  );
  const tabs = root.querySelectorAll(".woxi-assist-tab");
  for (let i = 0; i < tabs.length; i += 1) {
    tabs[i].addEventListener("click", function (event) {
      const tab = event.currentTarget;
      if (!(tab instanceof Element)) return;
      self.sheetTab = tab.getAttribute("data-tab");
      self.renderSheet();
    });
  }
  root.querySelector("#woxi-assist-body").addEventListener("click", function (event) {
    const target = event.target;
    if (!(target instanceof Element)) return;
    const row = target.closest(
      "[data-assist-insert],[data-assist-template],[data-assist-option]," +
        "[data-assist-example],[data-assist-skeleton-call]," +
        "[data-assist-variant],[data-assist-fix],[data-assist-goto],[data-assist-range]"
    );
    if (!row) return;
    if (row.hasAttribute("data-assist-template")) {
      self.sink.evaluate(row.getAttribute("data-assist-template"));
      self.closeSheet();
    } else if (row.hasAttribute("data-assist-option")) {
      // A call-card option belongs in the call's options region. `applyOption`
      // appends it there instead of editing the argument under the caret.
      self.applyOption(row.getAttribute("data-assist-option"));
      self.closeSheet();
    } else if (row.hasAttribute("data-assist-example")) {
      const slot = Number(row.getAttribute("data-assist-slot"));
      self.applyExample(row.getAttribute("data-assist-example"), slot);
    } else if (row.hasAttribute("data-assist-skeleton-call")) {
      // The Call card's skeleton replaces the call it describes, keeping the head.
      if (self.applySkeletonAtCall(row.getAttribute("data-assist-skeleton-call"))) {
        self.closeSheet();
      }
    } else if (row.hasAttribute("data-assist-variant")) {
      const parts = row.getAttribute("data-assist-variant").split(":");
      self.variantChoice[self.variantKey(parts[0])] = Number(parts[1]);
      self.refresh();
      self.renderSheet();
    } else if (row.hasAttribute("data-assist-goto")) {
      if (self.sink.gotoDefinition) self.sink.gotoDefinition(row.getAttribute("data-assist-goto"));
      self.closeSheet();
    } else if (row.hasAttribute("data-assist-fix")) {
      // The payload is JSON in one attribute: the insert text can contain anything.
      const fix = JSON.parse(row.getAttribute("data-assist-fix"));
      if (fix) self.sink.replace(Number(fix.start), Number(fix.end), fix.insert, fix.insert.length);
      self.closeSheet();
    } else if (row.hasAttribute("data-assist-range")) {
      const range = row.getAttribute("data-assist-range").split(",");
      self.sink.select(Number(range[0]), Number(range[1]));
      self.closeSheet();
    } else {
      self.apply(row.getAttribute("data-assist-insert"));
    }
  });
}

function applyExample(example, slot) {
  const read = this.sink.read();
  if (!read) return;
  const ctx = scanContext(read.code, read.caret);
  if (!ctx.call || slot === null || slot === undefined || Number.isNaN(slot)) return;
  let text = example;
  const range = callArgumentRange(read.code, ctx.call.open, slot);
  const start = range.start;
  const end = range.end;
  if (range.missing) {
    // The call does not have this argument yet: append it with a separator, the way
    // the user would add the next argument.
    const inside = read.code.slice(ctx.call.open + 1, start).trim();
    const before = read.code.slice(0, start).trimEnd();
    if (inside && !/,$/.test(before)) text = ", " + text;
    else if (inside && /,$/.test(before)) text = " " + text;
  }
  // Keep one separator space when the argument starts after a comma. An argument that
  // already begins with whitespace keeps its indentation and the example follows it.
  let at = start;
  if (read.code.charAt(at) === " ") at += 1;
  else if (at > 0 && read.code.charAt(at - 1) === ",") text = " " + text;
  this.sink.replace(at, end, text, text.length);
}

function openSheet(tab) {
  if (!this.dom) return;
  if (tab) this.sheetTab = tab;
  this.sheetOpen = true;
  const keyboard = document.getElementById("woxi-keyboard");
  const height = keyboard ? Math.round(keyboard.getBoundingClientRect().height) : 0;
  // The scrim stops above the keys: the keyboard stays usable, so typing keeps
  // narrowing the list while it is open.
  this.dom.style.bottom = height + "px";
  resetSheetDrag(/** @type {HTMLElement | null} */ (this.dom.querySelector("#woxi-assist-panel")));
  this.dom.classList.remove("woxi-hidden");
  this.sheetScrollKey = "";
  this.ensureCatalog();
  const read = this.sink.read();
  if (read) {
    const info = this.contextFor(read);
    if (info.state === "candidates") {
      this.requestMatches(info.span.text, this.optionsContext(info, read), read);
    }
  }
  this.renderSheet();
}

// Every card-opening key goes through here: closed opens on its page, open on another
// page switches to its page, and open on its own page closes the card.
function toggleSheet(tab) {
  if (this.sheetOpen && this.sheetTab === tab) this.closeSheet();
  else this.openSheet(tab);
}

function closeSheet() {
  if (!this.sheetOpen) return;
  this.sheetOpen = false;
  this.about = null;
  if (this.dom) {
    resetSheetDrag(
      /** @type {HTMLElement | null} */ (this.dom.querySelector("#woxi-assist-panel"))
    );
    this.dom.classList.add("woxi-hidden");
  }
  // A candidates list requested while the sheet was open used the sheet's larger
  // limit. Ask for the bar's list again so a warning can repaint it.
  if (this.requestCurrentMatches) this.requestCurrentMatches();
}

function renderSheet() {
  if (!this.dom || !this.sheetOpen) return;
  const body = this.dom.querySelector("#woxi-assist-body");
  const tabs = this.dom.querySelectorAll(".woxi-assist-tab");
  for (let i = 0; i < tabs.length; i += 1) {
    const tab = tabs[i];
    const name = tab.getAttribute("data-tab");
    tab.classList.toggle("woxi-on", name === this.sheetTab);
    if (name === "issues") {
      const count = this.issues.items.length;
      tab.textContent = count ? "Issues (" + count + ")" : "Issues";
    }
  }
  let rows;
  if (this.sheetTab === "about") rows = this.aboutRows();
  else if (this.sheetTab === "call") rows = this.callRows();
  else if (this.sheetTab === "issues") rows = this.issueRows();
  else rows = this.matchRows();
  // Typing with the sheet open filters the list in place. Keep the scroll position for
  // the same list so a warning arriving or a row being added does not jump to the top.
  // A new tab or prefix starts at the top.
  const scrollKey =
    this.sheetTab === "matches"
      ? "matches:" + (this.candidates ? this.candidates.prefix : "")
      : this.sheetTab;
  const same = this.sheetScrollKey === scrollKey;
  const top = same ? body.scrollTop : 0;
  body.innerHTML = rows.length
    ? rows.join("")
    : '<div class="woxi-assist-empty">' + escapeHtml(this.emptyHint()) + "</div>";
  this.sheetScrollKey = scrollKey;
  if (same) body.scrollTop = top;
}

function emptyHint() {
  if (this.sheetTab === "about") return "Put the caret on a name to see what it is.";
  if (this.sheetTab === "call") return "Put the caret in a call to see its arguments.";
  if (this.sheetTab === "issues") {
    const read = this.sink.read();
    return read && read.code.trim() ? "No problems found." : "Nothing to check yet.";
  }
  const prefix = this.candidates && this.candidates.prefix;
  if (prefix) return 'No match for "' + prefix + '".';
  if (this.catalog && this.catalog.total) {
    return (
      this.catalog.total + " symbols from Woxi " + this.catalog.version + " . Type a name."
    );
  }
  return "Type a name to see matches.";
}

function statusBadge(status, category) {
  const label = STATUS_LABEL[status] || "";
  const parts = [];
  if (label) parts.push(label);
  if (category) parts.push(category);
  return parts.length
    ? '<span class="woxi-assist-meta">' + escapeHtml(parts.join(" \u00b7 ")) + "</span>"
    : "";
}

function matchRows() {
  const candidates = this.candidates;
  const names = candidates ? candidates.names : [];
  const details = candidates ? candidates.details : [];
  const rows = [];
  for (let i = 0; i < names.length; i += 1) {
    const detail = details[i] || {};
    rows.push(
      '<button type="button" class="woxi-assist-row" tabindex="-1" data-assist-insert="' +
        escapeHtml(names[i]) +
        '">' +
        '<span class="woxi-assist-name">' +
        escapeHtml(names[i]) +
        "</span>" +
        '<span class="woxi-assist-desc">' +
        escapeHtml(detail.description || "") +
        "</span>" +
        statusBadge(detail.status, detail.category) +
        "</button>"
    );
  }
  return rows;
}

// One clickable row per option in the Call card (defaults from `Options[head]`, with
// the ones already written in the call marked).
function optionRows(options, used) {
  const rows = [];
  for (let i = 0; i < options.length; i += 1) {
    const option = options[i];
    const name = option.name;
    const value = option.value;
    const set = used && used[name] ? " \u2713" : "";
    rows.push(
      '<button type="button" class="woxi-assist-row" tabindex="-1" data-assist-option="' +
        escapeHtml(name) +
        '">' +
        '<span class="woxi-assist-name">' +
        escapeHtml(name) +
        escapeHtml(set) +
        "</span>" +
        '<span class="woxi-assist-desc woxi-assist-code">' +
        escapeHtml(value || "") +
        "</span>" +
        "</button>"
    );
  }
  return rows;
}

function callRows() {
  const read = this.sink.read();
  if (!read) return [];
  const ctx = scanContext(read.code, read.caret);
  const head = ctx.head;
  if (!head) return [];
  const baseVariants = this.variantsOf(head);
  const active = baseVariants
    ? this.variantFor(
        head,
        this.positionalArgumentCount(read.code, ctx),
        baseVariants,
        read.code,
        ctx
      )
    : null;
  let variants = baseVariants || [];
  let activeIndex = active ? variants.indexOf(active) : -1;
  if (active && activeIndex < 0) {
    variants = variants.concat([active]);
    activeIndex = variants.length - 1;
  }
  const used = this.optionsInCall(read.code, ctx);
  const options = this.mergedOptions(head);
  // While an option name is being typed in the call's options slot, the list narrows to
  // the options containing it. The sheet is not modal to typing, so no filter field is
  // needed and the entry keeps the in-app keyboard.
  const info = this.contextFor(read);
  const filter =
    info.state === "candidates" && info.optionPrefix && info.ctx.head === head
      ? info.span.text
      : "";
  if (!this.inspectionOf(head)) {
    const self = this;
    this.inspectFor(head).then(function (loaded) {
      if (loaded && self.sheetOpen && self.sheetTab === "call") self.renderSheet();
    });
  }
  const rows = ['<div class="woxi-assist-about">'];
  if (active) {
    rows.push(
      '<div class="woxi-assist-call-head">' +
        '<span class="woxi-assist-about-name">' +
        escapeHtml(head) +
        "</span>" +
        "</div>"
    );
    for (let i = 0; i < active.length; i += 1) {
      const slot = active[i];
      const on = i === ctx.argIndex;
      rows.push(
        '<div class="woxi-assist-slotgroup' + (on ? " woxi-assist-slotgroup-on" : "") + '">'
      );
      rows.push(
        '<div class="woxi-assist-slot' +
          (on ? " woxi-assist-slot-on" : "") +
          '">' +
          '<span class="woxi-assist-slot-name">' +
          escapeHtml(slot.text) +
          "</span>" +
          '<span class="woxi-assist-slot-role">' +
          escapeHtml(roleLabel(slot.role)) +
          "</span>" +
          "</div>"
      );
      const examples = (slot.examples || []).slice(0, EXAMPLE_ROWS);
      if (examples.length) {
        rows.push('<div class="woxi-assist-examples">');
        for (let e = 0; e < examples.length; e += 1) {
          rows.push(
            '<button type="button" class="woxi-assist-chip" tabindex="-1" data-assist-slot="' +
              i +
              '" data-assist-example="' +
              escapeHtml(examples[e]) +
              '">' +
              escapeHtml(examples[e]) +
              "</button>"
          );
        }
        rows.push("</div>");
      }
      rows.push("</div>");
    }
    if (variants.length > 1) {
      rows.push('<div class="woxi-assist-section">Forms (' + variants.length + ")</div>");
      rows.push('<div class="woxi-assist-forms">');
      for (let v = 0; v < variants.length; v += 1) {
        const text = variants[v]
          .map(function (part) {
            return part.text;
          })
          .join(", ");
        const active = v === activeIndex;
        const content =
          '<span class="woxi-assist-name">' +
          escapeHtml(head) +
          "[" +
          escapeHtml(text) +
          "]</span>" +
          '<span class="woxi-assist-form-check">' +
          (active ? "\u2713" : "") +
          "</span>";
        if (active) {
          rows.push(
            '<div class="woxi-assist-row woxi-assist-formrow woxi-assist-formrow-on" aria-current="true">' +
              content +
              "</div>"
          );
        } else {
          rows.push(
            '<button type="button" class="woxi-assist-row woxi-assist-formrow" tabindex="-1" data-assist-variant="' +
              escapeHtml(head) +
              ":" +
              v +
              '">' +
              content +
              "</button>"
          );
        }
      }
      rows.push("</div>");
    }
    rows.push('<div class="woxi-assist-actions">');
    rows.push(
      '<button type="button" class="woxi-assist-action" tabindex="-1" data-assist-skeleton-call="' +
        escapeHtml(head) +
        '">Insert skeleton</button>'
    );
    rows.push("</div>");
  } else {
    // The docs give no form and the engine has no arity form (for example a zero-argument
    // or session symbol). The options section below still applies when the head has options.
    rows.push(
      '<div class="woxi-assist-call-head"><span class="woxi-assist-about-name">' +
        escapeHtml(head) +
        "</span></div>"
    );
    rows.push('<div class="woxi-assist-about-line">No argument form is known for this call.</div>');
  }
  const inspected = this.inspectionOf(head);
  const examples =
    inspected && inspected.info && inspected.info.examples ? inspected.info.examples : [];
  rows.push(...docExampleRows(examples));
  if (options && options.length) {
    let visible = options;
    if (filter) {
      const wanted = filter.toLowerCase();
      visible = options.filter(function (option) {
        return option.name.toLowerCase().indexOf(wanted) >= 0;
      });
    }
    rows.push(
      '<div class="woxi-assist-section">Options (' +
        visible.length +
        (filter ? " of " + options.length : "") +
        (filter ? ' matching "' + escapeHtml(filter) + '"' : "") +
        ")</div>"
    );
    rows.push(...optionRows(visible, used));
  }
  rows.push("</div>");
  return rows;
}

// Doc examples in the Call card reuse the template action: tapping one replaces the
// entry with the example and evaluates it. The About card shows the manual Woxi page
// content instead, non-clickable.
function docExampleRows(examples) {
  if (!examples || !examples.length) return [];
  const rows = ['<div class="woxi-assist-section">Examples (' + examples.length + ")</div>"];
  for (let i = 0; i < examples.length; i += 1) {
    const code = examples[i];
    rows.push(
      '<button type="button" class="woxi-assist-row" tabindex="-1" data-assist-template="' +
        escapeHtml(code) +
        '">' +
        '<span class="woxi-assist-example-code">' +
        escapeHtml(code) +
        "</span>" +
        "</button>"
    );
  }
  return rows;
}

function issueMessageHtml(message) {
  return escapeHtml(String(message || "")).replace(
    /`([^`]+)`/g,
    '<code class="woxi-assist-issue-code">$1</code>'
  );
}

function issueRows() {
  const rows = [];
  for (let i = 0; i < this.issues.items.length; i += 1) {
    const issue = this.issues.items[i];
    const message = issue.message || (issue.code === "syntax" ? "Invalid syntax" : "");
    let fix = "";
    if (issue.fix) {
      fix =
        '<button type="button" class="woxi-assist-chip" tabindex="-1" data-assist-fix="' +
        escapeHtml(JSON.stringify(issue.fix)) +
        '">' +
        escapeHtml(issue.fix.label) +
        "</button>";
    }
    const rangeAttr = Array.isArray(issue.range)
      ? ' data-assist-range="' + Number(issue.range[0]) + "," + Number(issue.range[1]) + '"'
      : "";
    rows.push(
      '<div class="woxi-assist-issue woxi-assist-issue-' +
        escapeHtml(issue.severity) +
        (rangeAttr ? " woxi-assist-issue-link" : "") +
        '"' +
        rangeAttr +
        ">" +
        '<span class="woxi-assist-issue-dot"></span>' +
        '<span class="woxi-assist-desc">' +
        issueMessageHtml(message) +
        "</span>" +
        fix +
        "</div>"
    );
  }
  return rows;
}

// Lightweight inline markdown for documentation text: links keep their label (no URLs
// or external navigation in the card), code spans get monospace styling and bold text
// is emphasized. Everything is escaped. The input is the pinned Woxi page wording.
function docInlineHtml(text) {
  const source = String(text || "").replace(/\[([^\]]+)\]\([^)]*\)/g, "$1");
  function render(value) {
    let out = "";
    let i = 0;
    while (i < value.length) {
      if (value.charAt(i) === "`") {
        const end = value.indexOf("`", i + 1);
        if (end > i + 1) {
          out +=
            '<code class="woxi-assist-doc-inline">' +
            escapeHtml(value.slice(i + 1, end)) +
            "</code>";
          i = end + 1;
          continue;
        }
      }
      if (value.startsWith("**", i)) {
        const end = value.indexOf("**", i + 2);
        if (end > i + 2) {
          out += "<strong>" + render(value.slice(i + 2, end)) + "</strong>";
          i = end + 2;
          continue;
        }
      }
      let j = i;
      while (j < value.length && value.charAt(j) !== "`" && !value.startsWith("**", j)) {
        j += 1;
      }
      if (j === i) j += 1;
      out += escapeHtml(value.slice(i, j));
      i = j;
    }
    return out;
  }
  return render(source);
}

// Documentation body blocks extracted from the pinned Woxi markdown page. Headings,
// text, lists and examples are read-only: the About card is a reference after running
// code, not an input shortcut.
function documentationRows(blocks) {
  const rows = [];
  for (let i = 0; i < blocks.length; i += 1) {
    const block = blocks[i];
    if (!block || typeof block !== "object") continue;
    const kind = block.kind;
    if (kind === "heading") {
      const level = Math.max(2, Math.min(4, Number(block.level) || 3));
      rows.push(
        '<div class="woxi-assist-doc-heading woxi-assist-doc-h' +
          level +
          '">' +
          docInlineHtml(block.text) +
          "</div>"
      );
    } else if (kind === "paragraph") {
      rows.push('<div class="woxi-assist-doc-p">' + docInlineHtml(block.text) + "</div>");
    } else if (kind === "list" && Array.isArray(block.items)) {
      rows.push('<ul class="woxi-assist-doc-list">');
      for (let j = 0; j < block.items.length; j += 1) {
        rows.push("<li>" + docInlineHtml(block.items[j]) + "</li>");
      }
      rows.push("</ul>");
    } else if (kind === "example") {
      const output = block.output ? escapeHtml(String(block.output)) : "";
      rows.push(
        '<div class="woxi-assist-doc-example">' +
          '<div class="woxi-assist-doc-input">' +
          escapeHtml(String(block.code || "")) +
          "</div>" +
          (output ? '<div class="woxi-assist-doc-output">' + output + "</div>" : "") +
          "</div>"
      );
    } else if (kind === "code") {
      rows.push(
        '<pre class="woxi-assist-doc-code">' + escapeHtml(String(block.text || "")) + "</pre>"
      );
    }
  }
  return rows;
}

function aboutRows() {
  const read = this.sink.read();
  if (!read) return [];
  const ctx = scanContext(read.code, read.caret);
  const span = prefixSpan(read.code, read.caret);
  // The name the caret is in or next to, not just the part before the caret: a caret
  // inside `Plot` asks for `Plot`, not for `Pl`. A caret on non-identifier text in an
  // argument (`Table[2|, ...]`) falls back to the enclosing call's head.
  let name = read.code.slice(span.start, identifierEnd(read.code, read.caret));
  if (!/^[A-Za-z$`][A-Za-z0-9$`]*$/.test(name)) name = "";
  if (!name && ctx.head) name = ctx.head;
  if (!name) return [];
  if (this.about && this.about.name === name) return this.about.rows;
  const self = this;
  const loading = ['<div class="woxi-assist-empty">Loading\u2026</div>'];
  this.about = { name: name, rows: loading };
  const finish = function (rows) {
    self.about = { name: name, rows: rows };
    if (self.sheetOpen && self.sheetTab === "about") self.renderSheet();
  };
  this.inspectFor(name).then(function (result) {
    // Another name was asked for while this one was on its way.
    if (!self.about || self.about.name !== name) return;
    const defined = self.definitions.find(function (definition) {
      return definition.name === name;
    });
    if (!result) {
      finish([
        '<div class="woxi-assist-about"><div class="woxi-assist-about-line">Unavailable.</div></div>',
      ]);
      return;
    }
    if (!result.found) {
      const rows = ['<div class="woxi-assist-about">'];
      rows.push('<div class="woxi-assist-about-name">' + escapeHtml(name) + "</div>");
      if (defined) {
        rows.push(
          '<button type="button" class="woxi-assist-row woxi-assist-goto" tabindex="-1" data-assist-goto="' +
            escapeHtml(name) +
            '"><span class="woxi-assist-label">defined in entry ' +
            (defined.entry + 1) +
            '</span><span class="woxi-assist-desc">go to definition \u203a</span></button>'
        );
        if (defined.params && defined.params.length) {
          rows.push(
            '<div class="woxi-assist-about-line">parameters: <span class="woxi-assist-code">' +
              escapeHtml(defined.params.join(", ")) +
              "</span></div>"
          );
        }
      } else {
        rows.push('<div class="woxi-assist-about-line">Nothing known about this name yet.</div>');
      }
      rows.push("</div>");
      finish(rows);
      return;
    }
    const meta = result.info;
    const documentation = Array.isArray(meta.documentation) ? meta.documentation : [];
    const hasDocProse = documentation.some(function (block) {
      return block && (block.kind === "paragraph" || block.kind === "list");
    });
    const lines = ['<div class="woxi-assist-about">'];
    lines.push('<div class="woxi-assist-about-name">' + escapeHtml(meta.name || name) + "</div>");
    lines.push(
      '<div class="woxi-assist-about-line">' + statusBadge(meta.status, meta.category) + "</div>"
    );
    if (meta.description && !hasDocProse) {
      lines.push('<div class="woxi-assist-about-line">' + escapeHtml(meta.description) + "</div>");
    }
    if (meta.attributes && meta.attributes.length) {
      lines.push(
        '<div class="woxi-assist-about-line">' +
          escapeHtml(attributeText(meta.attributes)) +
          "</div>"
      );
    }
    if (meta.arity) {
      const arity =
        meta.arity[1] === null
          ? meta.arity[0] + " or more arguments"
          : meta.arity[0] === meta.arity[1]
            ? meta.arity[0] + (meta.arity[0] === 1 ? " argument" : " arguments")
            : meta.arity[0] + " to " + meta.arity[1] + " arguments";
      lines.push('<div class="woxi-assist-about-line">' + escapeHtml(arity) + "</div>");
    }
    if (meta.status === "not_planned") {
      lines.push(
        '<div class="woxi-assist-about-line woxi-assist-warn">Woxi does not plan to support this.</div>'
      );
    } else if (meta.status === "not_implemented") {
      lines.push(
        '<div class="woxi-assist-about-line woxi-assist-warn">Not implemented in Woxi yet.</div>'
      );
    }
    if (documentation.length) {
      lines.push(...documentationRows(documentation));
    }
    if (defined) {
      lines.push(
        '<div class="woxi-assist-about-line">defined in entry ' + (defined.entry + 1) + "</div>"
      );
      if (defined.params && defined.params.length) {
        lines.push(
          '<div class="woxi-assist-about-line">parameters: <span class="woxi-assist-code">' +
            escapeHtml(defined.params.join(", ")) +
            "</span></div>"
        );
      }
    }
    lines.push("</div>");
    finish(lines);
  });
  return loading;
}

function attributeText(attributes) {
  const notes = [];
  const rest = [];
  for (let i = 0; i < attributes.length; i += 1) {
    const name = attributes[i];
    if (name === "HoldAll") notes.push("HoldAll: arguments are not evaluated");
    else if (name === "HoldFirst") notes.push("HoldFirst: first argument is not evaluated");
    else if (name === "HoldRest")
      notes.push("HoldRest: arguments after the first are not evaluated");
    else if (name === "Listable") notes.push("Listable: applies to each element");
    else if (name === "NumericFunction") notes.push("NumericFunction");
    else if (name === "Protected" || name === "ReadProtected") continue;
    else rest.push(name);
  }
  if (rest.length) notes.push(rest.join(", "));
  return notes.join(" \u00b7 ");
}
