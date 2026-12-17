// Woxi Mobile notebook UI: the composition root. Boot resolves the elements, binds the
// engine/keyboard/assist services, wires the entries' interaction hooks to the editor,
// evaluator and typing modules, and exposes the automation entry point. The behavior lives
// in the feature modules imported here. This file only decides what talks to what.

import * as WoxiAssist from "./assist.js";
import {
  clearActive,
  duplicateActive,
  formatNotebook,
  goToDefinition,
  handleKeyAction,
  handleKeyLongPress,
  insertText,
  jumpToDefinition,
  runTemplate,
} from "./editor.js";
import {
  activeEntry,
  autoGrowAll,
  focusEntry,
  focusInput,
  setActive,
  setHooks,
} from "./entries.js";
import { attachPlots, evaluateAll, submitActive } from "./evaluation.js";
import { canRedo, canUndo, recordEdit, redoEntry, undoEntry } from "./history.js";
import * as WoxiKeyboard from "./keyboard.js";
import { displayTitle } from "./notebook-model.js";
import {
  beginPage,
  canonicalNotebookName,
  clearNotebook,
  createDefaultNotebook,
  deleteStoredNotebook,
  exportNotebook,
  fetchAndImport,
  flushAutosave,
  listNotebooks,
  newNotebook,
  openNextOrDefault,
  openNotebook,
  openStoredNotebook,
  persist,
  renameStoredNotebook,
  restore,
} from "./notebook-store.js";
import { refreshAssist, refreshBarState } from "./refresh.js";
import * as WoxiRender from "./render-output.js";
import {
  el,
  els,
  keepFocus,
  log,
  nativeSend,
  onNativeEvent,
  runtime,
  state,
  toast,
} from "./runtime.js";
import { attachSheetDrag } from "./sheet-drag.js";
import { closeSheet, isSheetLocked, openSheet, setSheetLocked, sheetButton } from "./sheets.js";
import { loadThemeMode, setTheme } from "./theme.js";
import {
  liftEntry,
  readActiveText,
  recordSelection,
  replaceRange,
  selectRange,
  setCaret,
} from "./typing.js";
import { WoxiClient } from "./woxi-client.js";

// The automation page is opened by MainActivity with this flag only when the build
// enables it. A normal page never fetches test-hooks.js or exposes the test entry point.
const AUTOMATION = new URLSearchParams(window.location.search).has("automation");
let runTestAction = null;

export function showMenu() {
  openSheet("Menu", function (body) {
    body.appendChild(sheetButton("New notebook", "", newNotebook));
    body.appendChild(sheetButton("Notebooks...", "", showNotebooks));
    body.appendChild(sheetButton("Import notebook...", "", openNotebook));
    body.appendChild(sheetButton("Export notebook...", "", exportNotebook));
    body.appendChild(el("div", "woxi-sheet-sep"));
    body.appendChild(
      sheetButton("Evaluate notebook", "", async function () {
        if (state.evaluating) {
          toast("Already evaluating");
          return;
        }
        toast("Evaluating...");
        await evaluateAll();
        toast("Done");
      })
    );
    body.appendChild(sheetButton("Format notebook", "", formatNotebook));
    body.appendChild(el("div", "woxi-sheet-sep"));
    body.appendChild(sheetButton("Go to definition", "", goToDefinition));
    body.appendChild(sheetButton("Duplicate entry", "", duplicateActive));
    body.appendChild(sheetButton("Clear entry", "", clearActive));
    body.appendChild(sheetButton("Clear notebook", "", clearNotebook, { danger: true }));
  });
}

function formatBytes(bytes) {
  if (bytes < 1024) return bytes + " B";
  const units = ["KB", "MB", "GB"];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return (value >= 100 ? Math.round(value) : value.toFixed(1)) + " " + units[unit];
}

function fileSummary(file) {
  const parts = [];
  if (file.name === state.fileName) parts.push("current");
  if (Number.isFinite(file.modified)) {
    parts.push(new Date(file.modified).toLocaleString());
  }
  if (Number.isFinite(file.size)) parts.push(formatBytes(file.size));
  return parts.join(" \u00b7 ");
}

let notebooksSheetSeq = 0;

export async function showNotebooks() {
  const seq = ++notebooksSheetSeq;
  const files = await listNotebooks();
  if (seq !== notebooksSheetSeq) return;
  openSheet("Notebooks", function (body) {
    if (!files.length) {
      body.appendChild(el("div", "woxi-sheet-text", "No saved notebooks yet."));
      return;
    }
    files.forEach(function (file) {
      body.appendChild(notebookRow(file));
    });
  });
}

function backToNotebooks() {
  closeSheet();
  void showNotebooks();
}

function notebookRow(file) {
  const row = el("div", "woxi-sheet-row");
  const open = el("button", "woxi-sheet-item woxi-sheet-notebook");
  open.type = "button";
  keepFocus(open);
  open.appendChild(el("span", null, file.name));
  open.appendChild(el("small", null, fileSummary(file)));
  open.addEventListener("click", function () {
    closeSheet();
    void openStoredNotebook(file.name);
  });
  const more = el("button", "woxi-sheet-more", "\u22ee");
  more.type = "button";
  more.setAttribute("aria-label", "Actions for " + file.name);
  keepFocus(more);
  more.addEventListener("click", function () {
    showNotebookActions(file);
  });
  row.appendChild(open);
  row.appendChild(more);
  return row;
}

function showNotebookActions(file) {
  openSheet(file.name, function (body) {
    body.appendChild(
      sheetButton("Rename...", "", function () {
        showRenameNotebook(file);
      })
    );
    body.appendChild(
      sheetButton(
        "Delete...",
        "",
        function () {
          showDeleteNotebook(file);
        },
        { danger: true }
      )
    );
    body.appendChild(el("div", "woxi-sheet-sep"));
    body.appendChild(sheetButton("Back to notebooks", "", showNotebooks));
  });
}

function showRenameNotebook(file) {
  openSheet("Rename notebook", function (body) {
    const form = el("form", "woxi-sheet-form");
    const input = document.createElement("input");
    input.type = "text";
    input.className = "woxi-sheet-input";
    input.value = displayTitle(file.name);
    input.autocomplete = "off";
    input.spellcheck = false;
    input.setAttribute("autocapitalize", "words");
    input.setAttribute("aria-label", "Notebook name");
    form.appendChild(input);

    const actions = el("div", "woxi-sheet-actions");
    const cancel = el("button", "woxi-sheet-action", "Cancel");
    cancel.type = "button";
    keepFocus(cancel);
    cancel.addEventListener("click", backToNotebooks);
    const rename = el("button", "woxi-sheet-action woxi-sheet-action-primary", "Rename");
    rename.type = "submit";
    actions.appendChild(cancel);
    actions.appendChild(rename);
    form.appendChild(actions);

    form.addEventListener("submit", function (event) {
      event.preventDefault();
      void (async function () {
        const raw = input.value.trim();
        if (!raw) {
          toast("Enter a notebook name");
          input.focus();
          return;
        }
        input.disabled = true;
        cancel.disabled = true;
        rename.disabled = true;
        setSheetLocked(true);
        let result = null;
        try {
          const target = await canonicalNotebookName(raw);
          if (!target) {
            toast("Cannot rename the notebook");
            return;
          }
          if (target === file.name) {
            toast("Name unchanged");
            result = { unchanged: true };
            return;
          }
          result = await renameStoredNotebook(file.name, target);
        } finally {
          setSheetLocked(false);
          input.disabled = false;
          cancel.disabled = false;
          rename.disabled = false;
        }
        if (result && result.unchanged) {
          backToNotebooks();
          return;
        }
        if (result && result.ok) {
          toast("Renamed to " + result.newName);
        } else {
          toast((result && result.message) || "Could not rename the notebook");
        }
        backToNotebooks();
      })();
    });
    body.appendChild(form);
    setTimeout(function () {
      input.focus();
      input.select();
    }, 0);
  });
}

function showDeleteNotebook(file) {
  openSheet("Delete notebook", function (body) {
    body.appendChild(
      el(
        "div",
        "woxi-sheet-text",
        'Delete "' + file.name + '"? The file and its saved outputs cannot be recovered.'
      )
    );
    const actions = el("div", "woxi-sheet-actions");
    const cancel = el("button", "woxi-sheet-action", "Cancel");
    cancel.type = "button";
    keepFocus(cancel);
    cancel.addEventListener("click", backToNotebooks);
    const remove = el("button", "woxi-sheet-action woxi-sheet-action-danger", "Delete");
    remove.type = "button";
    keepFocus(remove);
    remove.addEventListener("click", function () {
      void (async function () {
        cancel.disabled = true;
        remove.disabled = true;
        setSheetLocked(true);
        const wasCurrent = state.fileName === file.name;
        let result;
        try {
          result = await deleteStoredNotebook(file.name);
        } finally {
          setSheetLocked(false);
          cancel.disabled = false;
          remove.disabled = false;
        }
        if (result && result.ok) {
          closeSheet();
          toast("Deleted " + (result.name || file.name));
          if (wasCurrent) {
            await openNextOrDefault();
          } else {
            await showNotebooks();
          }
        } else {
          toast((result && result.message) || "Could not delete the notebook");
          backToNotebooks();
        }
      })();
    });
    actions.appendChild(cancel);
    actions.appendChild(remove);
    body.appendChild(actions);
  });
}

export function showOptions() {
  openSheet("Options", function (body) {
    body.appendChild(el("div", "woxi-sheet-text", "Theme"));
    const modes = [
      ["system", "System", ""],
      ["light", "Light", ""],
      ["dark", "Dark", ""],
    ];
    modes.forEach(function (entry) {
      const mode = entry[0];
      const selected = state.settings.theme === mode;
      body.appendChild(
        sheetButton(
          entry[1],
          entry[2],
          function () {
            setTheme(mode);
          },
          { checked: selected }
        )
      );
    });
  });
}

function handleFileExported(payload) {
  if (!payload) return;
  if (payload.status === "ok") {
    toast("Exported " + payload.name);
  } else if (payload.status === "canceled") {
    toast("Export canceled");
  } else {
    toast(payload.message || "Could not export notebook");
  }
}

function handleFileImported(payload) {
  if (!payload) return;
  if (payload.status === "ok") {
    void fetchAndImport(payload);
  } else if (payload.status === "canceled") {
    toast("Nothing opened");
  } else {
    toast(payload.message || "Could not read file");
  }
}

function wireNativeEvents() {
  onNativeEvent("insets", function (payload) {
    const dpr = window.devicePixelRatio || 1;
    const root = window.document.documentElement;
    root.style.setProperty("--woxi-inset-top", (payload.top || 0) / dpr + "px");
    root.style.setProperty("--woxi-inset-bottom", (payload.bottom || 0) / dpr + "px");
    root.style.setProperty("--woxi-ime-height", (payload.ime || 0) / dpr + "px");
  });
  onNativeEvent("flush", function () {
    void flushAutosave();
  });
  onNativeEvent("back", function () {
    nativeSend("backResult", { handled: isSheetLocked() || closeTopPanel() });
  });
  onNativeEvent("fileExported", handleFileExported);
  onNativeEvent("fileImported", handleFileImported);
  if (AUTOMATION) {
    onNativeEvent("testAction", function (payload) {
      const action = payload.action;
      const argument = payload.argument || "";
      void (async function () {
        try {
          if (!runTestAction) throw new Error("test hooks not loaded");
          await runTestAction(action, argument);
        } catch (err) {
          log(
            "test action " + action + " failed: " + (err && err.message ? err.message : String(err))
          );
        } finally {
          log("test: done " + action);
        }
      })();
    });
  }
}

function hideSplash() {
  els.splash.className = "woxi-hidden";
  document.getElementById("woxi-app").className = "";
  // The automation actions that arrived while the page was booting wait for this (see
  // MainActivity.handleTestIntent). A normal page has no queue.
  if (AUTOMATION) nativeSend("testReady");
}

function overlayOpen() {
  return !!(els.overlay && els.overlay.className.indexOf("woxi-hidden") < 0);
}

// Android Back and the hardware Escape mean the same thing: close the panel on top, the
// assistance sheet first, then Menu/Options. One predicate keeps the two paths equal.
function closeTopPanel() {
  if (runtime.assist && runtime.assist.sheetOpen) {
    runtime.assist.closeSheet();
    return true;
  }
  if (overlayOpen()) {
    if (isSheetLocked()) return true;
    closeSheet();
    return true;
  }
  return false;
}

// Connects the entry view's user events to the modules that implement them.
function wireEntryHooks() {
  setHooks({
    onActive: function () {
      if (runtime.keyboard) runtime.keyboard.showContextPage();
      refreshAssist();
      refreshBarState();
    },
    onFocus: function (entry) {
      // The active-entry hook already refreshed the bar. Focusing only has to bring the
      // entry next to the keyboard.
      liftEntry(entry);
    },
    onInput: function () {
      // Hardware typing is a text edit too: the context row is where typing feedback
      // (signature, completion) lives, so a swipe to the cell/text page does not stick.
      if (runtime.keyboard) runtime.keyboard.showContextPage();
      persist();
      refreshAssist();
    },
    onBeforeInput: function (entry, event) {
      const type = event && event.inputType ? event.inputType : "";
      // The app owns the undo stack. A native undo would change the text without a
      // snapshot. Cancel it and run the app's command instead, so the two histories
      // cannot disagree.
      if (type === "historyUndo" || type === "historyRedo") {
        event.preventDefault();
        if (type === "historyUndo") undoEntry();
        else redoEntry();
        return;
      }
      const kind = type.indexOf("delete") === 0 ? "delete" : "type";
      // `beforeinput` cannot see where an edit ends, but an insertion knows: the caret lands
      // after the inserted text, which is what lets the next hardware key join its word.
      const input = entry.dom ? entry.dom.input : null;
      const start = input ? input.selectionStart : null;
      const after =
        type === "insertText" && typeof event.data === "string" && start !== null
          ? start + event.data.length
          : undefined;
      recordEdit(entry, kind, after);
    },
    onBlur: function () {
      setTimeout(refreshAssist, 0);
    },
    onSubmit: submitActive,
    onUndo: function () {
      if (runtime.keyboard) runtime.keyboard.showContextPage();
      undoEntry();
    },
    onRedo: function () {
      if (runtime.keyboard) runtime.keyboard.showContextPage();
      redoEntry();
    },
    attachPlots: attachPlots,
    onManipulate: function () {
      persist();
    },
  });
}

async function boot() {
  runtime.automation = AUTOMATION;
  els.notebook = document.getElementById("woxi-notebook");
  els.title = document.getElementById("woxi-title");
  els.overlay = document.getElementById("woxi-overlay");
  els.sheet = document.getElementById("woxi-sheet");
  els.sheetTitle = document.getElementById("woxi-sheet-title");
  els.sheetBody = document.getElementById("woxi-sheet-body");
  els.toast = document.getElementById("woxi-toast");
  els.splash = document.getElementById("woxi-splash");

  els.overlay.addEventListener("click", function (event) {
    if (event.target === els.overlay) closeSheet();
  });
  keepFocus(document.getElementById("woxi-sheet-close")).addEventListener("click", closeSheet);
  attachSheetDrag(
    els.sheet,
    [document.getElementById("woxi-sheet-handle"), document.getElementById("woxi-sheet-head")],
    closeSheet
  );
  // Rotation, keyboard and system-bar changes all change the wrapping width.
  window.addEventListener("resize", function () {
    autoGrowAll();
    if (runtime.keyboard) runtime.keyboard.fit();
  });
  // A caret-handle drag on Android reports only `selectionchange` - no click, keyup or
  // select - so the bar, and the selection copy used while the field is blurred, have
  // to follow it from here.
  document.addEventListener("selectionchange", function () {
    const focused = document.activeElement;
    if (!focused) return;
    for (let i = 0; i < state.entries.length; i += 1) {
      const entry = state.entries[i];
      if (entry.dom && entry.dom.input === focused) {
        if (state.activeId !== entry.id) setActive(entry);
        recordSelection(entry);
        return;
      }
    }
  });
  // The editor keeps the Android soft keyboard hidden. Only sheet text fields (the
  // notebook name in Rename) ask for it. Focus events tell the shell which one has the
  // focus, and running via the IME must never leave Gboard open over the in-app pad.
  document.addEventListener("focusin", function (event) {
    const target = event.target;
    if (target instanceof Element && target.classList.contains("woxi-sheet-input")) {
      nativeSend("setImeAllowed", { enabled: true });
    }
  });
  document.addEventListener("focusout", function (event) {
    const target = event.target;
    if (target instanceof Element && target.classList.contains("woxi-sheet-input")) {
      nativeSend("setImeAllowed", { enabled: false });
    }
  });
  window.addEventListener("pagehide", function () {
    nativeSend("setImeAllowed", { enabled: false });
    void flushAutosave();
  });
  document.addEventListener("visibilitychange", function () {
    if (document.visibilityState === "hidden") void flushAutosave();
  });
  // The hardware keyboard's Escape is this app's Back: close the sheet on top.
  document.addEventListener("keydown", function (event) {
    if (event.key !== "Escape") return;
    if (closeTopPanel()) event.preventDefault();
  });
  keepFocus(document.getElementById("woxi-btn-menu")).addEventListener("click", showMenu);
  keepFocus(document.getElementById("woxi-btn-options")).addEventListener("click", showOptions);

  wireEntryHooks();
  wireNativeEvents();

  // Construct the engine client before restoring or creating the default notebook so a
  // fresh notebook created after a renderer reload still resets the singleton interpreter.
  runtime.engine = new WoxiClient();

  runtime.keyboard = new WoxiKeyboard.Keyboard({
    onInsert: function (text, caret, key) {
      if (runtime.keyboard) runtime.keyboard.showContextPage();
      insertText(text, caret, key);
    },
    onAction: handleKeyAction,
    onLongPress: handleKeyLongPress,
    // A held key has already written its skeleton (or waits to be pressed as a tap) while
    // the finger is down. The bar is rebuilt under that finger, and the browser's end of
    // gesture can leave the focus on the key or on nothing. The entry keeps the caret, so
    // it takes the focus back once the gesture is over.
    onHoldRelease: function () {
      const entry = activeEntry();
      if (entry) focusInput(entry);
    },
    // The bar pages are defined in keyboard.js. Only their state (Undo/Redo dim when
    // there is nothing to undo or redo) depends on the notebook, so it is answered here.
    keyState: function (key) {
      const entry = activeEntry();
      if (key.action === "undo") return canUndo(entry) ? "" : "dim";
      if (key.action === "redo") return canRedo(entry) ? "" : "dim";
      return "";
    },
  });

  runtime.assist = new WoxiAssist.Assist({
    read: readActiveText,
    replace: replaceRange,
    setCaret: setCaret,
    select: selectRange,
    evaluate: runTemplate,
    gotoDefinition: jumpToDefinition,
    entryId: function () {
      const entry = activeEntry();
      return entry ? state.entries.indexOf(entry) : 0;
    },
    entryKey: function () {
      return state.activeId;
    },
    codes: function () {
      return state.entries.map(function (entry) {
        return entry.input || "";
      });
    },
  });
  runtime.assist.bind(runtime.keyboard, function (msgType, content) {
    if (!runtime.engine) return Promise.resolve(null);
    return runtime.engine.query(msgType, content);
  });
  refreshBarState();

  const bootInfo = await beginPage();
  nativeSend("setImeAllowed", { enabled: false });
  if (bootInfo && bootInfo.pendingExport) handleFileExported(bootInfo.pendingExport);

  let restored = false;
  if (bootInfo && bootInfo.pendingImport) {
    if (bootInfo.pendingImport.status === "ok") {
      restored = await fetchAndImport(bootInfo.pendingImport);
    } else if (bootInfo.pendingImport.status !== "canceled") {
      handleFileImported(bootInfo.pendingImport);
    }
  }
  if (!restored) restored = await restore(bootInfo && bootInfo.last);
  if (!restored) await createDefaultNotebook();
  state.settings.theme = loadThemeMode();
  setActive(state.entries[0]);
  setTheme(state.settings.theme);

  runtime.assist.ensurePrototypes();
  if (AUTOMATION) {
    try {
      const testHooks = await import("./test-hooks.js");
      runTestAction = testHooks.createTestAction({ showMenu: showMenu, showOptions: showOptions });
    } catch (err) {
      log("test hooks unavailable: " + (err instanceof Error ? err.message : String(err)));
    }
  }
  hideSplash();
  // Textareas built while #woxi-app was hidden had scrollHeight 0. Grow them now that the
  // shell is laid out, and again once the bundled faces (including unicode-range faces
  // like Woxi Greek loaded lazily on first Greek text) finish loading.
  autoGrowAll();
  if (runtime.keyboard) runtime.keyboard.fit();
  // The outputs were restored from the file. Wait for the real face before fitting their
  // pictures, then leave the engine idle: evaluation is demand-driven, not a launch step.
  const fonts = window.document.fonts;
  if (fonts) {
    await fonts.ready;
    if (fonts.addEventListener) {
      fonts.addEventListener("loadingdone", function () {
        autoGrowAll();
        if (runtime.keyboard) runtime.keyboard.fit();
      });
    }
  }
  autoGrowAll();
  if (runtime.keyboard) runtime.keyboard.fit();
  WoxiRender.fitGraphics(els.notebook);
  // Whichever notebook was loaded, it is now ready to be typed into: the active entry
  // owns the caret, so the caret is visible before the first tap in the text.
  focusEntry(state.entries[0]);
}

if (document.readyState === "loading") {
  document.addEventListener("DOMContentLoaded", function () {
    void boot();
  });
} else {
  void boot();
}
