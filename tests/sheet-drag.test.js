// Swipe-down-to-dismiss thresholds and gesture lifecycle for bottom sheets.

import assert from "node:assert/strict";
import { test } from "node:test";

function makeEmitter() {
  const listeners = new Map();
  return {
    addEventListener(type, fn) {
      let list = listeners.get(type);
      if (!list) {
        list = [];
        listeners.set(type, list);
      }
      list.push(fn);
    },
    removeEventListener(type, fn) {
      const list = listeners.get(type);
      if (!list) return;
      const idx = list.indexOf(fn);
      if (idx >= 0) list.splice(idx, 1);
    },
    emit(type, event) {
      const list = (listeners.get(type) || []).slice();
      for (let i = 0; i < list.length; i += 1) {
        list[i](event);
      }
    },
    count(type) {
      return (listeners.get(type) || []).length;
    },
  };
}

const win = makeEmitter();
globalThis.window = win;

const { attachSheetDrag, resetSheetDrag, shouldDismissDrag } =
  await import("../app/src/main/assets/www/js/sheet-drag.js");

function makePanel(height) {
  const emitter = makeEmitter();
  return Object.assign(emitter, {
    style: { transform: "", transition: "" },
    getBoundingClientRect() {
      return { height };
    },
  });
}

function makeGrip() {
  const emitter = makeEmitter();
  return Object.assign(emitter, {
    captured: false,
    setPointerCapture() {
      this.captured = true;
    },
    hasPointerCapture() {
      return this.captured;
    },
    releasePointerCapture() {
      this.captured = false;
    },
  });
}

test("shouldDismissDrag requires distance past threshold or a quick downward flick", () => {
  assert.equal(shouldDismissDrag(20, 0.1, 400), false);
  assert.equal(shouldDismissDrag(99, 0.1, 400), false);
  assert.equal(shouldDismissDrag(100, 0.1, 400), true);
  // Short sheets clamp at the 56px minimum threshold.
  assert.equal(shouldDismissDrag(55, 0.1, 120), false);
  assert.equal(shouldDismissDrag(56, 0.1, 120), true);
  // Fast flick dismisses once past the 24px minimum distance.
  assert.equal(shouldDismissDrag(20, 1.2, 400), false);
  assert.equal(shouldDismissDrag(30, 0.8, 400), true);
});

test("dragging past threshold dismisses after transitionend and cleans up window listeners", () => {
  const panel = makePanel(320);
  const grip = makeGrip();
  let closed = 0;
  attachSheetDrag(panel, [grip], () => {
    closed += 1;
  });

  grip.emit("pointerdown", {
    pointerId: 1,
    isPrimary: true,
    pointerType: "touch",
    clientX: 100,
    clientY: 200,
    timeStamp: 0,
  });
  assert.equal(win.count("pointermove"), 1);

  win.emit("pointermove", { pointerId: 1, clientX: 102, clientY: 260, timeStamp: 100 });
  assert.equal(panel.style.transform, "translateY(60px)");
  assert.equal(grip.captured, true);

  win.emit("pointerup", {
    type: "pointerup",
    pointerId: 1,
    clientX: 102,
    clientY: 310,
    timeStamp: 400,
  });
  assert.equal(panel.style.transform, "translateY(100%)");
  assert.equal(win.count("pointermove"), 0);
  assert.equal(grip.captured, false);
  assert.equal(closed, 0);

  panel.emit("transitionend", { target: panel, propertyName: "transform" });
  assert.equal(closed, 1);
  assert.equal(panel.style.transform, "");
  assert.equal(panel.style.transition, "");
});

test("short drag snaps back without calling onClose", () => {
  const panel = makePanel(400);
  const grip = makeGrip();
  let closed = 0;
  attachSheetDrag(panel, [grip], () => {
    closed += 1;
  });

  grip.emit("pointerdown", {
    pointerId: 2,
    isPrimary: true,
    pointerType: "touch",
    clientX: 100,
    clientY: 200,
    timeStamp: 0,
  });
  win.emit("pointermove", { pointerId: 2, clientX: 100, clientY: 230, timeStamp: 100 });
  win.emit("pointerup", {
    type: "pointerup",
    pointerId: 2,
    clientX: 100,
    clientY: 230,
    timeStamp: 300,
  });
  assert.equal(panel.style.transform, "translateY(0)");
  panel.emit("transitionend", { target: panel, propertyName: "transform" });
  assert.equal(closed, 0);
  assert.equal(panel.style.transform, "");
});

test("horizontal drag cancels tracking so scrolling tabs is untouched", () => {
  const panel = makePanel(400);
  const grip = makeGrip();
  attachSheetDrag(panel, [grip], () => {
    assert.fail("must not close");
  });

  grip.emit("pointerdown", {
    pointerId: 3,
    isPrimary: true,
    pointerType: "touch",
    clientX: 100,
    clientY: 200,
    timeStamp: 0,
  });
  win.emit("pointermove", { pointerId: 3, clientX: 140, clientY: 205, timeStamp: 20 });
  assert.equal(win.count("pointermove"), 0);
  assert.equal(panel.style.transform, "");
});

test("resetSheetDrag cancels a pending dismiss callback when reopened mid-animation", () => {
  const panel = makePanel(320);
  const grip = makeGrip();
  let closed = 0;
  attachSheetDrag(panel, [grip], () => {
    closed += 1;
  });

  grip.emit("pointerdown", {
    pointerId: 4,
    isPrimary: true,
    pointerType: "touch",
    clientX: 100,
    clientY: 200,
    timeStamp: 0,
  });
  win.emit("pointermove", { pointerId: 4, clientX: 100, clientY: 320, timeStamp: 100 });
  win.emit("pointerup", {
    type: "pointerup",
    pointerId: 4,
    clientX: 100,
    clientY: 320,
    timeStamp: 300,
  });

  resetSheetDrag(panel);
  panel.emit("transitionend", { target: panel, propertyName: "transform" });
  assert.equal(closed, 0);
  assert.equal(panel.style.transform, "");
});
