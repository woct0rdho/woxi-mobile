// Definitions: one debounced request for the whole notebook, and the parameters of the
// definition the caret is in (completion ranks those first).

const DEFINITIONS_MS = 400;

// Whether two notebook snapshots hold the same text. Unchanged entries are the same
// string objects, so comparing them is cheap and avoids hashing the whole notebook on
// every refresh (caret moves, late warnings, filter passes).
function sameCodes(a, b) {
  if (a === b) return true;
  if (!a || !b || a.length !== b.length) return false;
  for (let i = 0; i < a.length; i += 1) {
    if (a[i] !== b[i]) return false;
  }
  return true;
}

function activeParameters(read) {
  read = read || this.sink.read();
  if (!read || !this.definitions.length) return [];
  const entry = this.sink.entryId ? this.sink.entryId() : 0;
  for (let i = 0; i < this.definitions.length; i += 1) {
    const definition = this.definitions[i];
    if (definition.entry !== entry) continue;
    const full = definition.full || [definition.start, definition.end];
    if (read.caret >= full[0] && read.caret <= full[1]) {
      return definition.params || [];
    }
  }
  return [];
}

function scheduleDefinitions() {
  const self = this;
  if (!this.query || !this.sink.codes) return;
  const codes = this.sink.codes();
  // Caret moves and late answers refresh the bar without changing the text. The
  // snapshot also keys the debounce: an early refresh must not restart a pending timer.
  if (sameCodes(codes, this.definitionsCodes) && codes.length === this.definitionsEntries) {
    return;
  }
  this.definitionsCodes = codes.slice();
  // Definitions are indexed by entry. An insertion or deletion shifts those indexes,
  // so the old answer must not be used while the debounced new one is on its way. A
  // text edit inside the same number of entries keeps the old index layout.
  if (codes.length !== this.definitionsEntries) {
    this.definitions = [];
    this.definitionsEntries = codes.length;
    this.definitionsGeneration += 1;
    this.clearMatchCache();
  }
  if (this.definitionsTimer) window.clearTimeout(this.definitionsTimer);
  this.definitionsTimer = window.setTimeout(function () {
    self.definitionsTimer = null;
    const key = ++self.definitionsRevision;
    self.definitionsAsked = key;
    self.query("definitions_request", { codes: codes }).then(
      function (reply) {
        // A newer text, a newer request, or an evaluation has superseded this answer.
        if (self.definitionsAsked !== key) return;
        if (!reply || reply.status !== "ok" || !reply.content) {
          self.definitionsAsked = "";
          // The next refresh retries instead of assuming the text is current.
          self.definitionsCodes = null;
          return;
        }
        // The text may have changed while the answer was on its way. Compare the
        // snapshot by reference rather than hashing the notebook again.
        if (self.sink.codes && !sameCodes(self.sink.codes(), codes)) return;
        const entries = reply.content.entries || [];
        const flat = [];
        for (let index = 0; index < entries.length; index += 1) {
          for (let d = 0; d < entries[index].length; d += 1) {
            const definition = entries[index][d];
            flat.push({
              entry: index,
              name: definition.name,
              params: definition.params || [],
              start: definition.start,
              end: definition.end,
              full: definition.full || [definition.start, definition.end],
              kind: definition.kind,
            });
          }
        }
        self.definitions = flat;
        self.definitionsEntries = entries.length;
        self.definitionsGeneration += 1;
        // The previous answers were ranked without these definitions.
        self.clearMatchCache();
        self.about = null;
        // The idle bar shows the notebook's defined functions instead of Plot/Solve.
        self.refreshBar();
        if (self.sheetOpen && self.sheetTab === "about") self.renderSheet();
        // An answer that was in flight when the generation changed was dropped. Ask
        // again with the new definitions so the next repaint is not stale.
        self.requestCurrentMatches();
      },
      function () {
        // The next edit retries, unless a newer request has taken over.
        if (self.definitionsAsked === key) {
          self.definitionsAsked = "";
          self.definitionsCodes = null;
        }
      }
    );
  }, DEFINITIONS_MS);
}

export function installDefinitions(Assist) {
  Object.assign(Assist.prototype, {
    activeParameters,
    scheduleDefinitions,
  });
}
