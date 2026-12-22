// Main-thread client for the native Woxi engine (`libwoxi_jni.so`).
// All requests share `window.WoxiBridge` RPC routing (see `runtime.js`), and replies arrive
// as unescaped raw JSON payloads so plot SVGs and engine answers are not double-escaped.

import { nativeInvoke } from "./runtime.js";

async function callJson(op, msgType, content) {
  const text = await nativeInvoke(
    op,
    undefined,
    JSON.stringify({ msg_type: msgType, content: content || {} })
  );
  try {
    return JSON.parse(text);
  } catch {
    return null;
  }
}

export class WoxiClient {
  request(kind, input, body, bindings) {
    return nativeInvoke("engine", {
      kind,
      input: input || "",
      body: body || "",
      bindings: bindings || "",
    });
  }

  plot(msgType, content) {
    return callJson("plot", msgType, content);
  }

  query(msgType, content) {
    return callJson("query", msgType, content);
  }

  evaluate(input) {
    return this.request("text", input);
  }

  // Rebuilds session definitions silently without formatting SVGs or returning outputs.
  replay(input) {
    return this.request("replay", input);
  }

  reset() {
    return this.request("reset", "");
  }

  manipulate(body, bindings) {
    return this.request("manipulate", "", body, JSON.stringify(bindings || {}));
  }
}
