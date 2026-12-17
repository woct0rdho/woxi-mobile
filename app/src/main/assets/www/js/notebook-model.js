// The pure part of the notebook model: notebook display titles, cell identity, evaluated
// state, and the order in which a restored session is replayed.

const DEFAULT_NAME = "Untitled.ipynb";
const CELL_ID = /^[0-9A-Za-z_-]{1,64}$/;
const CELL_ID_ALPHABET = "0123456789abcdef";
const CELL_ID_LENGTH = 8;

function displayTitle(fileName) {
  return String(fileName || "").replace(/\.ipynb$/i, "") || "Untitled";
}

function newCellId() {
  let out = "";
  for (let i = 0; i < CELL_ID_LENGTH; i++) {
    out += CELL_ID_ALPHABET.charAt(Math.floor(Math.random() * CELL_ID_ALPHABET.length));
  }
  return out;
}

function isValidCellId(value) {
  return typeof value === "string" && CELL_ID.test(value);
}

function uniqueCellId(value, used) {
  if (isValidCellId(value) && !used.has(value)) return value;
  let id = newCellId();
  while (used.has(id)) id = newCellId();
  return id;
}

// An entry is evaluated exactly when it has a persisted result: either an execution
// count (including an output-less evaluation) or at least one output item.
function isEvaluated(entry) {
  if (!entry) return false;
  if (Number.isInteger(entry.executionCount)) return true;
  return Array.isArray(entry.items) && entry.items.length > 0;
}

function replayInput(entry) {
  const value = entry.evaluatedInput === undefined ? entry.input : entry.evaluatedInput;
  return String(value || "");
}

function replayEntries(entries) {
  const ranked = [];
  for (let i = 0; i < entries.length; i += 1) {
    const entry = entries[i];
    if (!isEvaluated(entry) || !replayInput(entry).trim()) continue;
    ranked.push({
      entry,
      count: Number.isInteger(entry.executionCount) ? entry.executionCount : null,
      index: i,
    });
  }
  ranked.sort(function (a, b) {
    if (a.count === null && b.count === null) return a.index - b.index;
    if (a.count === null) return 1;
    if (b.count === null) return -1;
    return a.count - b.count || a.index - b.index;
  });
  return ranked.map((row) => row.entry);
}

function executionCounts(entries) {
  let fallback = 0;
  for (let i = 0; i < entries.length; i += 1) {
    const entry = entries[i];
    if (entry && Number.isInteger(entry.executionCount)) {
      fallback = Math.max(fallback, entry.executionCount);
    }
  }
  const counts = [];
  for (let i = 0; i < entries.length; i += 1) {
    const entry = entries[i];
    if (!isEvaluated(entry)) {
      counts.push(null);
    } else if (Number.isInteger(entry.executionCount)) {
      counts.push(entry.executionCount);
    } else {
      fallback += 1;
      counts.push(fallback);
    }
  }
  return counts;
}

function executionCountBase(entries) {
  let base = 0;
  const counts = executionCounts(entries);
  for (let i = 0; i < counts.length; i += 1) {
    if (Number.isInteger(counts[i])) base = Math.max(base, counts[i]);
  }
  return base;
}

function nextExecutionCount(entries) {
  return executionCountBase(entries) + 1;
}

export {
  DEFAULT_NAME,
  displayTitle,
  executionCountBase,
  executionCounts,
  isEvaluated,
  isValidCellId,
  newCellId,
  nextExecutionCount,
  replayEntries,
  replayInput,
  uniqueCellId,
};
