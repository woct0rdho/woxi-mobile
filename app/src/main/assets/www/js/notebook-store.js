// Notebook files: one real .ipynb per notebook, in app-private storage.
//
// The renderer owns the document model. Writes cross `window.WoxiBridge` as a raw payload
// after the JSON header (no double-escaping), using JS-side single-flight debouncing (with
// immediate force-flush on background/switch). Reads stream straight from `NotebookFiles`
// via `fetch("/notebooks/<name>")`. Opening a file parses and renders its saved outputs
// without evaluating. `session.js` replays lazily on demand.

import { createAutosave } from "./autosave.js";
import { addEntry, focusEntry, renderNotebook, updateTitle } from "./entries.js";
import { invalidateEvaluations } from "./evaluation-generation.js";
import * as WoxiNotebook from "./notebook.js";
import { DEFAULT_NAME, displayTitle, isEvaluated } from "./notebook-model.js";
import * as WoxiRender from "./render-output.js";
import { errMessage, log, nativeInvoke, nativeSend, runtime, state, toast } from "./runtime.js";
import { invalidateSession, startFreshSession } from "./session.js";

let readGeneration = 0;
let readAbort = null;
let inFlightWrite = null;

const autosave = createAutosave({
  write: writeRevision,
  onChange: () => updateTitle(autosave.isDirty()),
  onFailure: () => toast("Could not save the notebook"),
});

function cancelPendingRead() {
  readGeneration += 1;
  if (readAbort) {
    readAbort.abort();
    readAbort = null;
  }
  return readGeneration;
}

function beginRead() {
  const gen = cancelPendingRead();
  readAbort = new AbortController();
  return { gen, signal: readAbort.signal };
}

function writeRevision(rev) {
  const targetName = state.fileName;
  if (!targetName || !window.WoxiBridge) return false;
  let json;
  try {
    json = WoxiNotebook.serialize(state);
  } catch (err) {
    log("serialize failed: " + errMessage(err));
    return false;
  }
  const tracked = nativeInvoke("autosave", { name: targetName }, json).then(
    (res) => {
      const ok = Boolean(res && res.ok);
      if (!ok && targetName === state.fileName) log("autosave failed: " + targetName);
      autosave.complete(ok, rev, targetName === state.fileName);
    },
    (err) => {
      if (targetName === state.fileName) log("autosave failed: " + errMessage(err));
      autosave.complete(false, rev, targetName === state.fileName);
    }
  );
  inFlightWrite = tracked;
  void tracked.finally(() => {
    if (inFlightWrite === tracked) inFlightWrite = null;
  });
  return true;
}

export function beginPage() {
  return nativeInvoke("beginPage").catch(() => null);
}

export function persist() {
  autosave.persist();
}

export function isDirty() {
  return autosave.isDirty();
}

// Synchronous handoff of any pending debounce (safe in `pagehide`/`visibilitychange`),
// returning a promise that resolves once the current notebook's in-flight write settles.
export function flushAutosave() {
  if (!autosave.flush()) return Promise.resolve();
  const pending = inFlightWrite;
  nativeSend("flushAutosave");
  return pending || Promise.resolve();
}

async function allocateName(requested) {
  const res = await nativeInvoke("nextNotebookName", { base: requested || DEFAULT_NAME });
  if (res && typeof res.name === "string" && res.name) return res.name;
  throw new Error("Could not allocate a notebook name");
}

export async function canonicalNotebookName(title) {
  try {
    const res = await nativeInvoke("canonicalNotebookName", { title });
    return res && typeof res.name === "string" ? res.name : "";
  } catch {
    return "";
  }
}

function replaceDocument(name, parsedEntries, options = {}) {
  cancelPendingRead();
  autosave.setLoading(true);
  try {
    autosave.markClean();
    invalidateSession();
    invalidateEvaluations();
    state.fileName = name;
    state.entries = [];
    state.nextId = 1;
    state.activeId = null;
    state.evaluating = false;
    for (let i = 0; i < parsedEntries.length; i += 1) {
      const parsed = parsedEntries[i];
      const entry = addEntry(parsed.input || "", { render: false, cellId: parsed.cellId });
      entry.executionCount = parsed.executionCount;
      const items = Array.isArray(parsed.items) && parsed.items.length ? parsed.items : null;
      entry.items = items;
      entry.evaluatedInput = isEvaluated(entry) ? parsed.input || "" : null;
      entry.output = items ? WoxiRender.renderItems(items).html : "";
      entry.widgets = [];
    }
    if (!state.entries.length) addEntry("", { render: false });
    renderNotebook();
    if (options.notifyCurrent !== false) nativeSend("setCurrentNotebook", { name });
    updateTitle(autosave.isDirty());
    runtime.assist?.invalidate();
  } finally {
    autosave.setLoading(false);
  }
  if (options.freshSession) {
    void startFreshSession().catch((err) => log("reset failed: " + errMessage(err)));
  }
  if (options.writeImmediately) {
    autosave.markDirty();
    autosave.saveNow(true);
  } else if (options.dirty) {
    persist();
  }
  if (options.focus !== false && state.entries[0]) focusEntry(state.entries[0]);
}

async function fetchNotebook(name, signal) {
  const response = await fetch("/notebooks/" + encodeURIComponent(name), {
    cache: "no-store",
    signal,
  });
  if (!response.ok) return null;
  const text = await response.text();
  if (!text) return null;
  const headerName = response.headers.get("X-Woxi-Name");
  return {
    name: headerName ? decodeURIComponent(headerName) : name,
    text,
    pending: response.headers.get("X-Woxi-Pending") === "1",
  };
}

export async function restore(last) {
  if (!last || typeof last.name !== "string" || !last.name) return false;
  return (
    (await openStoredNotebook(last.name, {
      skipFlush: true,
      focus: false,
      announce: false,
      errorPrefix: "Could not open ",
    })) === "ok"
  );
}

export async function newNotebook(options = {}) {
  if (autosave.isBusy()) return;
  if (!options.skipFlush) void flushAutosave();
  const gen = cancelPendingRead();
  let name;
  try {
    name = await allocateName(DEFAULT_NAME);
  } catch (err) {
    toast(errMessage(err));
    return;
  }
  if (gen !== readGeneration) return;
  replaceDocument(name, [], { freshSession: true });
}

export function createDefaultNotebook() {
  return newNotebook({ skipFlush: true });
}

export async function openNextOrDefault() {
  const remaining = await listNotebooks();
  if (remaining.length) {
    const outcome = await openStoredNotebook(remaining[0].name, { skipFlush: true });
    if (outcome !== "failed") return;
  }
  await createDefaultNotebook();
}

export function clearNotebook() {
  if (autosave.isLoading() || autosave.isBusy()) return;
  const hadContent = state.entries.some(
    (entry) => (entry.input && entry.input.length > 0) || isEvaluated(entry)
  );
  if (!hadContent && state.entries.length <= 1) {
    if (state.entries[0]) focusEntry(state.entries[0]);
    return;
  }
  replaceDocument(state.fileName, [], { notifyCurrent: false, dirty: true });
}

export async function listNotebooks() {
  try {
    const list = await nativeInvoke("listNotebooks");
    return Array.isArray(list) ? list : [];
  } catch (err) {
    log("listNotebooks failed: " + errMessage(err));
    return [];
  }
}

export function openNotebook() {
  if (autosave.isBusy()) return;
  void flushAutosave();
  nativeSend("openFile");
}

export async function exportNotebook(nameOverride) {
  if (autosave.isBusy()) return;
  await flushAutosave();
  const name = nameOverride || state.fileName || DEFAULT_NAME;
  // Stream from disk for saved/dirty notebooks. Only send the ~300 B payload for an
  // untouched blank notebook that has never been written.
  const isBlank =
    state.entries.length === 1 && !state.entries[0].input && !isEvaluated(state.entries[0]);
  let fallback = null;
  if (isBlank && !autosave.isDirty()) {
    try {
      fallback = WoxiNotebook.serialize(state);
    } catch {
      fallback = null;
    }
  }
  if (!nativeSend("exportFile", fallback ? { name, fallback } : { name })) {
    toast("Cannot start the export");
  }
}

// Returns "ok", "superseded" (a newer open/new/import won), or "failed".
export async function openStoredNotebook(name, options = {}) {
  if (autosave.isBusy()) return "failed";
  if (name === state.fileName) return "ok";
  const { gen, signal } = beginRead();
  const errorPrefix = options.errorPrefix || "Cannot read ";
  try {
    if (!options.skipFlush) {
      await flushAutosave();
      if (gen !== readGeneration) return "superseded";
    }
    const loaded = await fetchNotebook(name, signal);
    if (gen !== readGeneration) return "superseded";
    if (!loaded) {
      toast(errorPrefix + displayTitle(name));
      return "failed";
    }
    await loadNotebookFromText(loaded.text, loaded.name, {
      existing: true,
      pending: loaded.pending,
      focus: options.focus,
      announce: options.announce,
    });
    return "ok";
  } catch (err) {
    if (gen !== readGeneration || (err instanceof Error && err.name === "AbortError")) {
      return "superseded";
    }
    log("open failed: " + errMessage(err));
    toast(errorPrefix + displayTitle(name));
    return "failed";
  }
}

export async function fetchAndImport(info) {
  if (!info || typeof info.id !== "string" || !info.id) return false;
  try {
    const response = await fetch("/imports/" + encodeURIComponent(info.id), { cache: "no-store" });
    const text = response.ok ? await response.text() : "";
    if (!text) {
      toast("Could not read file");
      return false;
    }
    void flushAutosave();
    await loadNotebookFromText(text, info.name || DEFAULT_NAME, { existing: false });
    return true;
  } catch (err) {
    toast("Cannot read notebook: " + errMessage(err));
    return false;
  }
}

export async function renameStoredNotebook(oldName, newName) {
  if (autosave.isBusy()) return { ok: false, message: "Operation in progress" };
  if (oldName !== state.fileName) {
    return nativeInvoke("renameNotebook", { oldName, newName }).catch(() => ({
      ok: false,
      message: "Cannot rename the notebook",
    }));
  }
  let json;
  try {
    json = WoxiNotebook.serialize(state);
  } catch (err) {
    return { ok: false, message: "Cannot rename notebook: " + errMessage(err) };
  }
  const capturedRev = autosave.currentRevision();
  autosave.setBusy(true);
  try {
    const res = await nativeInvoke("renameNotebook", { oldName, newName }, json);
    if (res && res.ok) {
      if (state.fileName === res.oldName) state.fileName = res.newName;
      autosave.markSaved(capturedRev);
    } else if (res && res.written) {
      autosave.markSaved(capturedRev);
    }
    return res || { ok: false, message: "Cannot rename the notebook" };
  } catch {
    return { ok: false, message: "Cannot rename the notebook" };
  } finally {
    autosave.setBusy(false);
    if (autosave.isDirty()) autosave.schedule();
    updateTitle(autosave.isDirty());
  }
}

export async function deleteStoredNotebook(name) {
  if (autosave.isBusy()) return { ok: false, message: "Operation in progress" };
  const isCurrent = name === state.fileName;
  if (isCurrent) autosave.setBusy(true);
  let deleted = false;
  try {
    const res = await nativeInvoke("deleteNotebook", { name });
    deleted = Boolean(res && res.ok);
    return res || { ok: false, message: "Cannot delete the notebook" };
  } catch {
    return { ok: false, message: "Cannot delete the notebook" };
  } finally {
    if (isCurrent) {
      if (deleted) autosave.markClean();
      autosave.setBusy(false);
      if (!deleted && state.fileName === name && autosave.isDirty()) autosave.schedule();
    }
  }
}

export async function loadNotebookFromText(text, fileName, options = {}) {
  if (autosave.isBusy()) return;
  const existing = options.existing === true;
  const pending = options.pending === true;
  const notebook = WoxiNotebook.parse(text);
  const gen = cancelPendingRead();
  const name = existing ? fileName || DEFAULT_NAME : await allocateName(fileName || DEFAULT_NAME);
  if (gen !== readGeneration) return;
  replaceDocument(name, notebook.entries, {
    writeImmediately: !existing || pending,
    focus: options.focus,
  });
  if (options.announce === false) return;
  if (notebook.skippedCells) {
    log("opened " + name + ": skipped " + notebook.skippedCells + " non-code cell(s)");
    toast("Opened " + name + ". Non-code cells were skipped");
  } else {
    toast("Opened " + name);
  }
}
