// The autosave state machine: revisions, single-flight debouncing with maximum-defer
// scheduling, immediate force-flush, and write-failure reporting.
//
// Invariants:
// - `revision` only grows. `submittedRevision` is the newest revision handed to the writer
//   (reset to `savedRevision` on failure so the next flush or edit retries it).
//   `savedRevision` is the newest durably committed revision for the current document.
// - Debounced saves are single-flight (`inFlight`): overlapping edits wait until the active
//   write returns instead of piling up on the writer. Explicit `flush()` sends a newer
//   revision immediately so backgrounding does not wait on a round-trip.
// - A failed write never leaves `revision <= savedRevision`.
// - Only an edit or an explicit flush schedules a write after a failure.
// - One failure toast per failing episode.

const AUTOSAVE_DEBOUNCE_MS = 800;
const AUTOSAVE_MAX_WAIT_MS = 5000;

function createAutosave({ write, onChange, onFailure }) {
  let timer = null;
  let dirtySince = null;
  let revision = 0;
  let submittedRevision = 0;
  let savedRevision = 0;
  let inFlight = false;
  let loading = false;
  let busy = false;
  let failureNotified = false;

  function cancelTimer() {
    if (timer !== null) {
      globalThis.clearTimeout(timer);
      timer = null;
    }
  }

  function notifyFailure() {
    if (failureNotified) return;
    failureNotified = true;
    onFailure();
  }

  function schedule() {
    if (loading || busy) return;
    cancelTimer();
    const now = globalThis.performance.now();
    if (dirtySince === null) dirtySince = now;
    const delay = Math.min(
      AUTOSAVE_DEBOUNCE_MS,
      Math.max(0, dirtySince + AUTOSAVE_MAX_WAIT_MS - now)
    );
    timer = globalThis.setTimeout(() => {
      timer = null;
      if (revision > submittedRevision) saveNow(false);
    }, delay);
  }

  function saveNow(force = false) {
    if (loading || busy || revision <= submittedRevision) return;
    if (inFlight && !force) return;
    // The max-defer window belongs to one attempt: after it fires (whether the write works
    // or not), the next edit starts a fresh trailing debounce instead of firing every key.
    dirtySince = null;
    submittedRevision = revision;
    inFlight = true;
    if (!write(revision)) {
      submittedRevision = savedRevision;
      inFlight = false;
      onChange();
      notifyFailure();
    }
  }

  function persist() {
    if (loading) return;
    revision += 1;
    onChange();
    schedule();
  }

  function complete(ok, written, matchesName) {
    if (!matchesName) return;
    const isLatest = !Number.isInteger(written) || written >= submittedRevision;
    if (isLatest) inFlight = false;
    if (!ok) {
      if (Number.isInteger(written) && written < savedRevision) return;
      if (isLatest) submittedRevision = savedRevision;
      if (revision <= savedRevision) revision = savedRevision + 1;
      onChange();
      notifyFailure();
      return;
    }
    failureNotified = false;
    if (Number.isInteger(written) && written > savedRevision) savedRevision = written;
    if (submittedRevision < savedRevision) submittedRevision = savedRevision;
    if (revision === savedRevision) {
      dirtySince = null;
      onChange();
    } else if (!inFlight && revision > submittedRevision) {
      schedule();
    }
  }

  function flush() {
    cancelTimer();
    if (busy) return false;
    if (revision > submittedRevision) saveNow(true);
    return true;
  }

  function markClean() {
    cancelTimer();
    dirtySince = null;
    savedRevision = revision;
    submittedRevision = revision;
    inFlight = false;
    failureNotified = false;
  }

  function markSaved(rev) {
    if (Number.isInteger(rev) && rev > savedRevision) savedRevision = rev;
    if (submittedRevision < savedRevision) submittedRevision = savedRevision;
    if (revision === savedRevision) {
      dirtySince = null;
      failureNotified = false;
    }
    onChange();
  }

  function markDirty() {
    revision += 1;
    onChange();
  }

  return {
    persist,
    schedule,
    cancelTimer,
    saveNow,
    complete,
    flush,
    markClean,
    markSaved,
    markDirty,
    isDirty: () => revision > savedRevision,
    currentRevision: () => revision,
    setLoading: (value) => {
      loading = !!value;
    },
    isLoading: () => loading,
    setBusy: (value) => {
      busy = !!value;
      if (busy) cancelTimer();
    },
    isBusy: () => busy,
  };
}

export { AUTOSAVE_DEBOUNCE_MS, AUTOSAVE_MAX_WAIT_MS, createAutosave };
