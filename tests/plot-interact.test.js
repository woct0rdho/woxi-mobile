import assert from "node:assert/strict";
import test from "node:test";

import {
  attach,
  controller,
  detach,
  rebind,
  seedsOf,
} from "../app/src/main/assets/www/js/plot-interact.js";

function makeCanvasCtx() {
  return {
    font: "",
    textAlign: "",
    textBaseline: "",
    fillStyle: "",
    strokeStyle: "",
    lineWidth: 1,
    globalAlpha: 1,
    setTransform() {},
    clearRect() {},
    fillRect() {},
    save() {},
    restore() {},
    beginPath() {},
    rect() {},
    clip() {},
    moveTo() {},
    lineTo() {},
    closePath() {},
    stroke() {},
    fill() {},
    arc() {},
    setLineDash() {},
    translate() {},
    rotate() {},
    fillText() {},
    measureText(text) {
      return { width: text.length * 6 };
    },
  };
}

function makeMockPlotDom(viewPayload) {
  const listeners = new Map();
  const attrs = new Map([["data-woxi-plot", JSON.stringify(viewPayload)]]);
  const children = [];
  const rect = { left: 0, top: 0, width: 360, height: 240 };

  const svg = {
    tagName: "svg",
    style: {},
    parentNode: null,
    getBoundingClientRect: () => rect,
    setAttribute() {},
    removeAttribute() {},
  };

  const makeEl = (tag) => ({
    tagName: tag.toUpperCase(),
    className: "",
    style: {},
    width: 360,
    height: 240,
    parentNode: null,
    innerHTML: "",
    setAttribute() {},
    removeAttribute() {},
    getContext: () => makeCanvasCtx(),
    getBoundingClientRect: () => rect,
    appendChild(child) {
      child.parentNode = this;
      return child;
    },
    removeChild(child) {
      child.parentNode = null;
      return child;
    },
  });

  const doc = {
    documentElement: {
      getAttribute: (name) => (name === "data-theme" ? "light" : null),
    },
    createElement: (tag) => makeEl(tag),
  };

  const container = {
    isConnected: true,
    ownerDocument: doc,
    style: {},
    children,
    getAttribute: (name) => attrs.get(name) ?? null,
    setAttribute: (name, value) => attrs.set(name, String(value)),
    querySelector: (sel) => (sel === "svg" ? svg : null),
    querySelectorAll: (sel) => (sel === ".woxi-plot" ? [container] : []),
    getBoundingClientRect: () => rect,
    appendChild(child) {
      child.parentNode = container;
      children.push(child);
      return child;
    },
    insertBefore(child) {
      child.parentNode = container;
      children.unshift(child);
      return child;
    },
    removeChild(child) {
      child.parentNode = null;
      const idx = children.indexOf(child);
      if (idx >= 0) children.splice(idx, 1);
      return child;
    },
    addEventListener(type, fn) {
      if (!listeners.has(type)) listeners.set(type, new Set());
      listeners.get(type).add(fn);
    },
    removeEventListener(type, fn) {
      listeners.get(type)?.delete(fn);
    },
    emit(type, event) {
      for (const fn of Array.from(listeners.get(type) || [])) {
        fn({
          type,
          pointerId: 1,
          clientX: 180,
          clientY: 120,
          preventDefault() {},
          ...event,
        });
      }
    },
  };
  svg.parentNode = container;
  children.push(svg);
  return container;
}

function makeSeed(id = 7) {
  return {
    id,
    scene: {
      box: [0, 0, 360, 240],
      frame: [36, 20, 300, 190],
      rect: [36, 210, 336, 20],
      bg: "#ffffff",
      dark: false,
      at: [true, true],
      lines: [
        { o: "x", v: 0, k: "a", c: "#666666", w: 1 },
        { o: "y", v: 0, k: "a", c: "#666666", w: 1 },
      ],
      ticks: [],
      texts: [],
    },
    prepared: {
      series: [
        {
          points: new Float64Array([-3, 0, 0, 1, 3, 0]),
          count: 3,
          closed: false,
          color: "#5e81b5",
          width: 2,
          opacity: 1,
          dashes: null,
          fill: null,
          scatter: false,
          marker: null,
          markerOpen: false,
          radius: 0,
        },
      ],
    },
    log: { x: false, y: false },
    coverage: { d: [-3, 3], dy: null },
  };
}

async function withFakeWindow(doc, fn) {
  let clock = 1000;
  let rafQueue = [];
  const prevWindow = globalThis.window;
  globalThis.window = /** @type {any} */ ({
    document: doc,
    devicePixelRatio: 1,
    performance: { now: () => clock },
    requestAnimationFrame(cb) {
      rafQueue.push(cb);
      return rafQueue.length;
    },
    cancelAnimationFrame() {},
  });
  const advance = (ms) => {
    clock += ms;
  };
  const flushRaf = () => {
    const q = rafQueue;
    rafQueue = [];
    for (const cb of q) cb(clock);
  };
  try {
    return await fn({ advance, flushRaf });
  } finally {
    globalThis.window = prevWindow;
  }
}

test("2D plot double-tap resets a panned plot instantaneously without triggering refine", async () => {
  const initView = { id: 7, x: [-3, 3], y: [-1, 1], s: true, dn: false };
  const container = makeMockPlotDom(initView);
  await withFakeWindow(container.ownerDocument, ({ advance, flushRaf }) => {
    const sent = [];
    const send = (msgType, content) => {
      sent.push({ msgType, content });
      return new Promise(() => {});
    };

    attach(container, send, null, [makeSeed(7)]);
    const ctrl = controller(container);
    assert.ok(ctrl);

    // Drag right by 90px (panning view away from [-3, 3]).
    container.emit("pointerdown", { pointerId: 1, clientX: 180, clientY: 120 });
    advance(16);
    container.emit("pointermove", { pointerId: 1, clientX: 270, clientY: 120 });
    advance(16);
    container.emit("pointerup", { pointerId: 1, clientX: 270, clientY: 120 });

    const panned = ctrl.state().wanted;
    assert.ok(Math.abs(panned.x[0] - -3) > 0.5, `expected pan shift, got ${panned.x}`);
    sent.length = 0;

    // Double-tap with tiny 2px finger jitter within 120ms -> restores exact initial view!
    advance(200);
    container.emit("pointerdown", { pointerId: 2, clientX: 180, clientY: 120 });
    container.emit("pointermove", { pointerId: 2, clientX: 182, clientY: 121 });
    container.emit("pointerup", { pointerId: 2, clientX: 182, clientY: 121 });
    advance(120);
    container.emit("pointerdown", { pointerId: 3, clientX: 181, clientY: 119 });
    container.emit("pointerup", { pointerId: 3, clientX: 181, clientY: 119 });
    flushRaf();

    const after = ctrl.state();
    assert.deepEqual(after.wanted.x, [-3, 3]);
    assert.deepEqual(after.wanted.y, [-1, 1]);
    assert.equal(ctrl.refineDue(), false);
    assert.ok(
      sent.every((m) => m.msgType !== "plot_refine"),
      `reset must not ask for plot_refine: ${JSON.stringify(sent)}`
    );

    detach(container);
  });
});

test("2D plot double-tap ignores cancelled/slow/distant taps and survives notebook rebuild", async () => {
  const initView = { id: 9, x: [-3, 3], y: [-1, 1], s: true, dn: false };
  const container = makeMockPlotDom(initView);
  await withFakeWindow(container.ownerDocument, async ({ advance, flushRaf }) => {
    let resolveInFlight = null;
    const sent = [];
    const send = (msgType, content) => {
      sent.push({ msgType, content });
      return new Promise((resolve) => {
        resolveInFlight = resolve;
      });
    };

    attach(container, send, null, [makeSeed(9)]);
    const ctrl = controller(container);

    // Pan away and flush so a request goes in-flight.
    container.emit("pointerdown", { pointerId: 1, clientX: 180, clientY: 120 });
    advance(16);
    container.emit("pointermove", { pointerId: 1, clientX: 240, clientY: 120 });
    advance(16);
    container.emit("pointerup", { pointerId: 1, clientX: 240, clientY: 120 });
    flushRaf();
    const pannedX = ctrl.state().wanted.x.slice();

    // Two slow taps (> 300ms apart) do NOT reset.
    advance(400);
    container.emit("pointerdown", { pointerId: 2, clientX: 180, clientY: 120 });
    container.emit("pointerup", { pointerId: 2, clientX: 180, clientY: 120 });
    advance(400);
    container.emit("pointerdown", { pointerId: 3, clientX: 180, clientY: 120 });
    container.emit("pointerup", { pointerId: 3, clientX: 180, clientY: 120 });
    assert.deepEqual(ctrl.state().wanted.x, pannedX);

    // Two distant taps (> 48px apart) do NOT reset.
    advance(400);
    container.emit("pointerdown", { pointerId: 4, clientX: 80, clientY: 120 });
    container.emit("pointerup", { pointerId: 4, clientX: 80, clientY: 120 });
    advance(100);
    container.emit("pointerdown", { pointerId: 5, clientX: 260, clientY: 120 });
    container.emit("pointerup", { pointerId: 5, clientX: 260, clientY: 120 });
    assert.deepEqual(ctrl.state().wanted.x, pannedX);

    // Cancelled second tap does NOT reset.
    advance(400);
    container.emit("pointerdown", { pointerId: 6, clientX: 180, clientY: 120 });
    container.emit("pointerup", { pointerId: 6, clientX: 180, clientY: 120 });
    advance(100);
    container.emit("pointerdown", { pointerId: 7, clientX: 180, clientY: 120 });
    container.emit("pointercancel", { pointerId: 7, clientX: 180, clientY: 120 });
    assert.deepEqual(ctrl.state().wanted.x, pannedX);

    // Double-tap while an older request is in flight: stale reply must be discarded on resolve!
    advance(400);
    container.emit("pointerdown", { pointerId: 8, clientX: 180, clientY: 120 });
    container.emit("pointerup", { pointerId: 8, clientX: 180, clientY: 120 });
    advance(100);
    container.emit("pointerdown", { pointerId: 9, clientX: 180, clientY: 120 });
    container.emit("pointerup", { pointerId: 9, clientX: 180, clientY: 120 });
    assert.deepEqual(ctrl.state().wanted.x, [-3, 3]);

    // Resolve the stale in-flight pan reply -> must NOT overwrite the reset view!
    if (resolveInFlight) {
      resolveInFlight({
        status: "ok",
        content: { plot: { id: 9, x: pannedX, y: [-1, 1] } },
      });
      await Promise.resolve();
      await Promise.resolve();
    }
    assert.deepEqual(ctrl.state().wanted.x, [-3, 3]);

    // Simulate notebook rebuild after panning: `seedsOf` carries `initial` to the new container.
    container.emit("pointerdown", { pointerId: 10, clientX: 180, clientY: 120 });
    container.emit("pointermove", { pointerId: 10, clientX: 260, clientY: 120 });
    container.emit("pointerup", { pointerId: 10, clientX: 260, clientY: 120 });
    const pannedAfter = ctrl.state().wanted;
    const seeds = seedsOf(container);
    detach(container);

    const rebuilt = makeMockPlotDom({ id: 9, x: pannedAfter.x, y: pannedAfter.y, s: true });
    attach(rebuilt, send, null, seeds);
    const rebuiltCtrl = controller(rebuilt);
    assert.deepEqual(rebuiltCtrl.state().wanted.x, pannedAfter.x);

    advance(400);
    rebuilt.emit("pointerdown", { pointerId: 11, clientX: 180, clientY: 120 });
    rebuilt.emit("pointerup", { pointerId: 11, clientX: 180, clientY: 120 });
    advance(100);
    rebuilt.emit("pointerdown", { pointerId: 12, clientX: 180, clientY: 120 });
    rebuilt.emit("pointerup", { pointerId: 12, clientX: 180, clientY: 120 });
    assert.deepEqual(rebuiltCtrl.state().wanted.x, [-3, 3]);
    assert.deepEqual(rebuiltCtrl.state().wanted.y, [-1, 1]);

    detach(rebuilt);
  });
});

test("a restored unbound 2D plot rebinds its handle and propagates bound state", async () => {
  const initView = { id: 42, x: [-3, 3], y: [-1, 1], s: true, dn: false };
  const container = makeMockPlotDom(initView);
  await withFakeWindow(container.ownerDocument, () => {
    const seed = { ...makeSeed(42), bound: false };
    attach(container, () => Promise.resolve({ status: "ok", content: {} }), null, [seed]);
    const ctrl = controller(container);
    assert.equal(ctrl.seed().bound, false);
    assert.equal(ctrl.seed().id, 42);
    rebind(container, 7);
    assert.equal(ctrl.seed().bound, true);
    assert.equal(ctrl.seed().id, 7);
    assert.equal(JSON.parse(container.getAttribute("data-woxi-plot")).id, 7);
    const rebuiltSeeds = seedsOf(container);
    assert.equal(rebuiltSeeds.length, 1);
    assert.equal(rebuiltSeeds[0].bound, true);
    assert.equal(rebuiltSeeds[0].id, 7);
    detach(container);
  });
});

test("requestPlot replays and resolves the rebound handle for an unbound plot", async () => {
  const prevWindow = globalThis.window;
  globalThis.window = /** @type {any} */ ({
    addEventListener() {},
    performance: { now: () => 1000 },
    requestAnimationFrame() {
      return 0;
    },
    cancelAnimationFrame() {},
  });
  try {
    const { runtime, state } = await import("../app/src/main/assets/www/js/runtime.js");
    const { invalidateSession } = await import("../app/src/main/assets/www/js/session.js");
    const { requestPlot } = await import("../app/src/main/assets/www/js/evaluation.js");
    const calls = [];
    let handle = null;
    let rebound = 9;
    runtime.engine = {
      reset() {
        calls.push("reset");
        return Promise.resolve();
      },
      replay(input) {
        calls.push("replay:" + input);
        handle = rebound;
        return Promise.resolve("[]");
      },
      plot(msgType, content) {
        calls.push([msgType, content.handle]);
        return Promise.resolve({ status: "ok", content: {} });
      },
    };
    state.entries = [{ input: "Plot[Sin[x], {x, -1, 1}]", executionCount: 1, items: [] }];
    invalidateSession();
    const reply = await requestPlot(
      "plot_view",
      { handle: 1, x: [0, 1], y: [-1, 1] },
      false,
      () => handle
    );
    assert.deepEqual(reply, { status: "ok", content: {} });
    assert.deepEqual(calls, ["reset", "replay:Plot[Sin[x], {x, -1, 1}]", ["plot_view", 9]]);
    assert.equal(state.sessionRestored, true);

    // Releasing an unbound handle never touches the engine.
    calls.length = 0;
    const released = await requestPlot("plot_release", { handle: 1 }, false);
    assert.equal(released.status, "ok");
    assert.deepEqual(calls, []);

    // An unbound request whose plot was not rebound returns ExpiredHandle without calling plot.
    invalidateSession();
    calls.length = 0;
    handle = null;
    rebound = null;
    const failed = await requestPlot("plot_view", { handle: 1 }, false, () => handle);
    assert.equal(failed.status, "error");
    assert.equal(failed.ename, "ExpiredHandle");
    assert.deepEqual(calls, ["reset", "replay:Plot[Sin[x], {x, -1, 1}]"]);
  } finally {
    globalThis.window = prevWindow;
  }
});
