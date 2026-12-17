// Native RPC routing over `window.WoxiBridge` (WebMessageListener): requests carry an id
// and page token, and engine/plot/query replies arrive as unescaped raw payloads.

import assert from "node:assert/strict";
import { test } from "node:test";

const posted = [];
const listeners = [];
globalThis.window = {
  addEventListener() {},
  WoxiBridge: {
    postMessage(msg) {
      posted.push(msg);
    },
    addEventListener(type, fn) {
      if (type === "message") listeners.push(fn);
    },
  },
};

function emit(data) {
  for (const fn of listeners) fn({ data });
}

const { onNativeEvent, PAGE_TOKEN } = await import("../app/src/main/assets/www/js/runtime.js");
const { WoxiClient } = await import("../app/src/main/assets/www/js/woxi-client.js");

test("engine requests use the bridge RPC channel and raw newline replies", async () => {
  const client = new WoxiClient();
  const pending = client.evaluate("1 + 1");

  const header = JSON.parse(posted.at(-1));
  assert.equal(header.op, "engine");
  assert.equal(header.kind, "text");
  assert.equal(header.input, "1 + 1");
  assert.equal(header.t, PAGE_TOKEN);

  emit(JSON.stringify({ id: header.id, ok: true, raw: true }) + "\n[]");
  assert.equal(await pending, "[]");
});

test("plot and query requests send raw JSON bodies and decode raw replies", async () => {
  const client = new WoxiClient();

  const plot = client.plot("plot_view", { id: 1 });
  const [plotHead, plotBody] = posted.at(-1).split("\n");
  assert.equal(JSON.parse(plotHead).op, "plot");
  assert.deepEqual(JSON.parse(plotBody), { msg_type: "plot_view", content: { id: 1 } });
  emit(JSON.stringify({ id: JSON.parse(plotHead).id, ok: true, raw: true }) + '\n{"ok":1}');
  assert.deepEqual(await plot, { ok: 1 });

  const query = client.query("is_complete_request", {});
  const [queryHead] = posted.at(-1).split("\n");
  assert.equal(JSON.parse(queryHead).op, "query");
  emit(JSON.stringify({ id: JSON.parse(queryHead).id, ok: true, raw: true }) + "\n{}");
  assert.deepEqual(await query, {});
});

test("bridge error replies reject the pending promise and push events dispatch", async () => {
  const client = new WoxiClient();
  const failing = client.reset();
  const header = JSON.parse(posted.at(-1));
  emit(JSON.stringify({ id: header.id, ok: false, error: "stale page" }));
  await assert.rejects(failing, /stale page/);

  const received = [];
  const off = onNativeEvent("flush", (msg) => received.push(msg));
  emit(JSON.stringify({ event: "flush" }));
  off();
  emit(JSON.stringify({ event: "flush" }));
  assert.equal(received.length, 1);
});
