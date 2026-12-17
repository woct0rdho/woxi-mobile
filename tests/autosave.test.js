// The autosave state machine without the app: deterministic Node mock timers, a recording
// writer and change/failure hooks.

import assert from "node:assert/strict";
import { test } from "node:test";

import {
  AUTOSAVE_DEBOUNCE_MS,
  AUTOSAVE_MAX_WAIT_MS,
  createAutosave,
} from "../app/src/main/assets/www/js/autosave.js";

function setup(t, options = {}) {
  t.mock.timers.enable({ apis: ["setTimeout", "Date"], now: 0 });
  t.mock.method(globalThis.performance, "now", () => Date.now());
  const state = { writes: [], changes: 0, failures: 0, accept: options.accept !== false };
  const autosave = createAutosave({
    write(revision) {
      state.writes.push({ revision, at: Date.now() });
      return options.onWrite ? options.onWrite(revision, Date.now(), state) : state.accept;
    },
    onChange() {
      state.changes += 1;
    },
    onFailure() {
      state.failures += 1;
    },
  });
  return {
    autosave,
    state,
    tick: (ms) => t.mock.timers.tick(ms),
  };
}

test("a burst of edits is debounced into one write and a completion clears dirty", (t) => {
  const { autosave, state, tick } = setup(t);
  autosave.persist();
  tick(500);
  autosave.persist();
  tick(AUTOSAVE_DEBOUNCE_MS - 1);
  assert.equal(state.writes.length, 0);
  assert.equal(autosave.isDirty(), true);
  tick(1);
  assert.deepEqual(state.writes, [{ revision: 2, at: 1300 }]);
  autosave.complete(true, 2, true);
  assert.equal(autosave.isDirty(), false);
  assert.equal(state.failures, 0);
});

test("continuous typing writes at the maximum defer", (t) => {
  const { autosave, state, tick } = setup(t);
  autosave.persist();
  for (let i = 1; i <= 63; i += 1) {
    tick(100);
    if (i % 3 === 0) autosave.persist();
  }
  assert.equal(state.writes.length > 0, true);
  assert.equal(state.writes[0].at, AUTOSAVE_MAX_WAIT_MS);
  assert.equal(state.writes[0].revision, 17);
  assert.equal(autosave.isDirty(), true);
});

test("flush does not resend an already in-flight revision until it fails or edits arrive", (t) => {
  const { autosave, state, tick } = setup(t);
  autosave.persist();
  tick(AUTOSAVE_DEBOUNCE_MS);
  assert.equal(state.writes.length, 1);

  // Repeated flushes (e.g. onPause followed by onStop) skip the identical revision.
  assert.equal(autosave.flush(), true);
  assert.equal(autosave.flush(), true);
  assert.equal(state.writes.length, 1);

  // A failure resets submittedRevision so the next flush retries it.
  autosave.complete(false, 1, true);
  assert.equal(state.failures, 1);
  assert.equal(autosave.flush(), true);
  assert.equal(state.writes.length, 2);

  // A newer edit while revision 1 is in flight does flush.
  autosave.persist();
  assert.equal(autosave.flush(), true);
  assert.equal(state.writes.length, 3);
  assert.equal(state.writes[2].revision, 2);
});

test("debounced saves are single-flight while explicit flush forces a newer revision", (t) => {
  const { autosave, state, tick } = setup(t);
  autosave.persist();
  tick(AUTOSAVE_DEBOUNCE_MS);
  assert.deepEqual(state.writes, [{ revision: 1, at: 800 }]);

  // An edit whose debounce fires while revision 1 is still in flight waits for completion.
  autosave.persist();
  tick(AUTOSAVE_DEBOUNCE_MS);
  assert.equal(state.writes.length, 1);

  // Completing revision 1 schedules a fresh debounce for the pending revision 2.
  autosave.complete(true, 1, true);
  assert.equal(autosave.isDirty(), true);
  tick(AUTOSAVE_DEBOUNCE_MS);
  assert.deepEqual(state.writes, [
    { revision: 1, at: 800 },
    { revision: 2, at: 2400 },
  ]);

  // Explicit flush while revision 2 is in flight skips if unchanged, forces if newer.
  assert.equal(autosave.flush(), true);
  assert.equal(state.writes.length, 2);
  autosave.persist();
  assert.equal(autosave.flush(), true);
  assert.equal(state.writes.length, 3);
  assert.equal(state.writes[2].revision, 3);
  autosave.complete(true, 3, true);
  assert.equal(autosave.isDirty(), false);
  assert.equal(state.failures, 0);
});

test("a failed write keeps dirty, notifies once, and starts a fresh window", (t) => {
  const { autosave, state, tick } = setup(t, { accept: false });
  autosave.persist();
  tick(AUTOSAVE_DEBOUNCE_MS);
  assert.equal(state.writes.length, 1);
  assert.equal(autosave.isDirty(), true);
  assert.equal(state.failures, 1);
  tick(6000);
  assert.equal(state.writes.length, 1);

  autosave.persist();
  tick(AUTOSAVE_DEBOUNCE_MS - 1);
  assert.equal(state.writes.length, 1);
  tick(1);
  assert.equal(state.writes.length, 2);
  assert.equal(state.failures, 1);

  autosave.complete(false, 2, true);
  assert.equal(state.failures, 1);
  assert.equal(autosave.isDirty(), true);

  autosave.complete(true, 2, true);
  assert.equal(autosave.isDirty(), false);
  autosave.persist();
  tick(AUTOSAVE_DEBOUNCE_MS);
  autosave.complete(false, 3, true);
  assert.equal(state.failures, 2);
});

test("an older completion leaves a newer edit dirty and ignores mismatched names", (t) => {
  const { autosave, state, tick } = setup(t);
  autosave.persist();
  tick(AUTOSAVE_DEBOUNCE_MS);
  autosave.persist();
  // Completion for another file is ignored even while busy.
  autosave.setBusy(true);
  autosave.complete(true, 2, false);
  autosave.setBusy(false);
  assert.equal(autosave.isDirty(), true);

  autosave.complete(true, 1, true);
  assert.equal(autosave.isDirty(), true);
  tick(AUTOSAVE_DEBOUNCE_MS);
  assert.equal(state.writes.length, 2);
  assert.equal(state.writes[1].revision, 2);
  autosave.complete(true, 2, true);
  assert.equal(autosave.isDirty(), false);
  autosave.complete(false, 1, true);
  assert.equal(autosave.isDirty(), false);
  assert.equal(state.failures, 0);
});

test("busy pauses flush and scheduling; markSaved clears up to the captured revision", (t) => {
  const { autosave, state, tick } = setup(t);
  autosave.persist();
  const captured = autosave.currentRevision();
  autosave.setBusy(true);
  assert.equal(autosave.flush(), false);
  tick(5000);
  assert.equal(state.writes.length, 0);
  autosave.markSaved(captured);
  autosave.setBusy(false);
  assert.equal(autosave.isDirty(), false);

  // If still dirty after busy ends (e.g. failed rename), caller can re-schedule.
  autosave.persist();
  autosave.setBusy(true);
  tick(5000);
  assert.equal(state.writes.length, 0);
  autosave.setBusy(false);
  autosave.schedule();
  tick(AUTOSAVE_DEBOUNCE_MS);
  assert.equal(state.writes.length, 1);
});

test("markClean cancels pending writes; loading blocks persist and saveNow", (t) => {
  const { autosave, state, tick } = setup(t);
  autosave.persist();
  tick(100);
  autosave.markClean();
  assert.equal(autosave.isDirty(), false);
  tick(2000);
  assert.equal(state.writes.length, 0);

  autosave.setLoading(true);
  autosave.persist();
  autosave.saveNow();
  assert.equal(autosave.isDirty(), false);
  assert.equal(state.writes.length, 0);
  autosave.setLoading(false);

  autosave.markDirty();
  autosave.saveNow();
  assert.equal(state.writes.length, 1);
});
