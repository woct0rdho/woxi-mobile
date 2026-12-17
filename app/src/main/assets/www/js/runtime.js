// The app's shared runtime: the notebook state every component edits, the elements boot
// fills in, the services (engine, keyboard, assist) that come and go with the activity,
// and the single `window.WoxiBridge` JSON-RPC channel to Kotlin (`WebMessageListener`).

export const PAGE_TOKEN = globalThis.crypto.randomUUID();

export const state = {
  fileName: null,
  entries: [],
  nextId: 1,
  activeId: null,
  settings: { theme: "system" },
  evaluating: false,
  sessionRestored: true,
};

// Elements boot resolves once. Every feature reads them from here.
export const els = {
  notebook: null,
  title: null,
  overlay: null,
  sheet: null,
  sheetTitle: null,
  sheetBody: null,
  toast: null,
  splash: null,
};

// Refs to the activity's services, set once during boot.
export const runtime = {
  engine: null,
  keyboard: null,
  assist: null,
  automation: false,
};

export function errMessage(err) {
  return err instanceof Error ? err.message : String(err);
}

export function el(tag, cls, text) {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (text !== undefined) node.textContent = text;
  return node;
}

// A button is a command, not a field. Canceling mousedown keeps the caret and assist bar
// on the active entry while the click still arrives.
export function keepFocus(node) {
  if (!node) return node;
  node.addEventListener("mousedown", function (event) {
    event.preventDefault();
  });
  return node;
}

// `window.WoxiBridge` wire format: one-line JSON header, optionally followed by `\n` and
// an unescaped raw string payload (for notebook snapshots and engine JSON replies).
let nextRpcId = 1;
const pendingRpc = new Map();
const eventListeners = new Map();
let attachedBridge = null;

function handleBridgeMessage(event) {
  const data = typeof event?.data === "string" ? event.data : "";
  if (!data) return;
  const newline = data.indexOf("\n");
  let msg;
  try {
    msg = JSON.parse(newline < 0 ? data : data.slice(0, newline));
  } catch (err) {
    return;
  }
  if (typeof msg.id === "number") {
    const pending = pendingRpc.get(msg.id);
    if (!pending) return;
    pendingRpc.delete(msg.id);
    if (msg.ok) {
      pending.resolve(msg.raw ? (newline < 0 ? "" : data.slice(newline + 1)) : msg.result);
    } else {
      pending.reject(new Error(typeof msg.error === "string" ? msg.error : "native error"));
    }
    return;
  }
  if (typeof msg.event === "string") {
    const listeners = eventListeners.get(msg.event);
    if (!listeners) return;
    const raw = newline < 0 ? undefined : data.slice(newline + 1);
    for (const listener of listeners) {
      try {
        listener(msg, raw);
      } catch (err) {
        log("event " + msg.event + " failed: " + errMessage(err));
      }
    }
  }
}

function getBridge() {
  const bridge = window.WoxiBridge;
  if (!bridge) return null;
  if (bridge !== attachedBridge) {
    attachedBridge = bridge;
    bridge.addEventListener("message", handleBridgeMessage);
  }
  return bridge;
}

function encodeMessage(header, raw) {
  const line = JSON.stringify(header);
  return raw === undefined || raw === null ? line : line + "\n" + raw;
}

// Fire-and-forget message to the native shell. Returns false if unavailable or posting threw.
/**
 * @param {string} op
 * @param {Record<string, any>} [params]
 * @param {string | null} [raw]
 */
export function nativeSend(op, params, raw) {
  const bridge = getBridge();
  if (!bridge) return false;
  try {
    bridge.postMessage(encodeMessage({ op, t: PAGE_TOKEN, ...params }, raw));
    return true;
  } catch (err) {
    if (window.console) window.console.log("[woxi] native " + op + " failed: " + err.message);
    return false;
  }
}

// Request/response RPC over `window.WoxiBridge`.
/**
 * @param {string} op
 * @param {Record<string, any>} [params]
 * @param {string | null} [raw]
 * @returns {Promise<any>}
 */
export function nativeInvoke(op, params, raw) {
  const bridge = getBridge();
  if (!bridge) return Promise.reject(new Error("native bridge unavailable"));
  const id = nextRpcId++;
  return new Promise(function (resolve, reject) {
    pendingRpc.set(id, { resolve, reject });
    try {
      bridge.postMessage(encodeMessage({ id, op, t: PAGE_TOKEN, ...params }, raw));
    } catch (err) {
      pendingRpc.delete(id);
      reject(err instanceof Error ? err : new Error(String(err)));
    }
  });
}

// Subscribe to a push event from the native shell.
/**
 * @param {string} eventName
 * @param {(payload: any, raw?: string) => void} handler
 */
export function onNativeEvent(eventName, handler) {
  getBridge();
  let set = eventListeners.get(eventName);
  if (!set) {
    set = new Set();
    eventListeners.set(eventName, set);
  }
  set.add(handler);
  return function () {
    set.delete(handler);
  };
}

export function log(message) {
  if (nativeSend("log", { message: String(message) })) return;
  if (window.console) window.console.log("[woxi] " + message);
}

// Report uncaught boot/runtime errors to logcat so a failure under the splash leaves a trace.
window.addEventListener("error", function (event) {
  log(
    "error: " +
      event.message +
      " at " +
      (event.filename || "?") +
      ":" +
      event.lineno +
      ":" +
      event.colno
  );
});
window.addEventListener("unhandledrejection", function (event) {
  const reason = event.reason;
  log("unhandled rejection: " + (reason && reason.message ? reason.message : String(reason)));
});

let toastTimer = null;
const TOAST_MS = 1900;
export function toast(message) {
  if (!els.toast) return;
  els.toast.textContent = message;
  els.toast.className = "";
  if (toastTimer) clearTimeout(toastTimer);
  toastTimer = setTimeout(function () {
    els.toast.className = "woxi-hidden";
  }, TOAST_MS);
}
