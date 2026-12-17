// Shared swipe-down-to-dismiss gesture for bottom sheets (the modal sheet and the input
// assistance sheet). The gesture lives on the sheet's handle and header bar so vertical
// scrolling inside the sheet body stays native and horizontal scrolling on the assist
// tab strip keeps working.

const DRAG_SLOP = 8;
const MIN_DISMISS = 56;
const MAX_DISMISS = 100;
const DISMISS_RATIO = 0.25;
const FLICK_VELOCITY = 0.45;
const FLICK_MIN_DISTANCE = 24;
const DISMISS_MS = 140;
const SNAP_MS = 160;

/** @type {WeakMap<HTMLElement, { cancel: () => void, dismissing: boolean }>} */
const transitions = new WeakMap();
/** @type {WeakMap<HTMLElement, () => void>} */
const gestures = new WeakMap();

// Decides whether releasing a downward drag should dismiss the sheet instead of snapping
// back. `distance` and `height` are in CSS pixels. `velocity` is in px/ms (positive down).
/**
 * @param {number} distance
 * @param {number} velocity
 * @param {number} height
 */
export function shouldDismissDrag(distance, velocity, height) {
  const threshold = Math.min(MAX_DISMISS, Math.max(MIN_DISMISS, height * DISMISS_RATIO));
  return distance >= threshold || (distance >= FLICK_MIN_DISTANCE && velocity >= FLICK_VELOCITY);
}

// Cancels any in-flight dismiss or snap-back animation and clears inline drag styles.
// Call this when opening or closing a sheet so a stale timer cannot hide a reopened sheet.
/**
 * @param {HTMLElement | null} panel
 */
export function resetSheetDrag(panel) {
  if (!panel) return;
  const abort = gestures.get(panel);
  if (abort) abort();
  const active = transitions.get(panel);
  if (active) {
    active.cancel();
    transitions.delete(panel);
  }
  panel.style.transition = "";
  panel.style.transform = "";
}

/**
 * @param {HTMLElement} panel
 * @param {number} ms
 * @param {boolean} dismissing
 * @param {() => void} done
 */
function finishTransition(panel, ms, dismissing, done) {
  const prev = transitions.get(panel);
  if (prev) prev.cancel();
  let settled = false;
  function onEnd(event) {
    if (event.target !== panel || event.propertyName !== "transform") return;
    settle();
  }
  const timer = setTimeout(settle, ms + 30);
  function cancel() {
    if (settled) return;
    settled = true;
    clearTimeout(timer);
    panel.removeEventListener("transitionend", onEnd);
  }
  function settle() {
    if (settled) return;
    cancel();
    transitions.delete(panel);
    done();
  }
  panel.addEventListener("transitionend", onEnd);
  transitions.set(panel, { cancel, dismissing });
}

// Wires vertical downward dragging on `grips` to translate `panel` and invoke `onClose`
// when released past the dismiss threshold or flicked down.
/**
 * @param {HTMLElement | null} panel
 * @param {Array<HTMLElement | null>} grips
 * @param {() => void} onClose
 */
export function attachSheetDrag(panel, grips, onClose) {
  if (!panel || !grips || !grips.length) return;
  let pointerId = null;
  /** @type {HTMLElement | null} */
  let captureGrip = null;
  let startX = 0;
  let startY = 0;
  let prevY = 0;
  let prevTime = 0;
  let currY = 0;
  let currTime = 0;
  let dragging = false;
  let suppressClick = false;

  function clearGesture() {
    if (
      captureGrip &&
      pointerId !== null &&
      typeof captureGrip.releasePointerCapture === "function"
    ) {
      try {
        if (
          typeof captureGrip.hasPointerCapture !== "function" ||
          captureGrip.hasPointerCapture(pointerId)
        ) {
          captureGrip.releasePointerCapture(pointerId);
        }
      } catch {
        // Synthetic or already-released pointer.
      }
    }
    pointerId = null;
    captureGrip = null;
    dragging = false;
    gestures.delete(panel);
    window.removeEventListener("pointermove", onMove);
    window.removeEventListener("pointerup", onUp);
    window.removeEventListener("pointercancel", onUp);
  }

  /** @param {PointerEvent} event */
  function onMove(event) {
    if (event.pointerId !== pointerId) return;
    const dx = event.clientX - startX;
    const dy = event.clientY - startY;
    if (!dragging) {
      if (Math.abs(dx) > DRAG_SLOP && Math.abs(dx) > Math.abs(dy)) {
        clearGesture();
        return;
      }
      if (dy < -DRAG_SLOP) {
        clearGesture();
        return;
      }
      if (dy <= DRAG_SLOP) return;
      dragging = true;
      panel.style.transition = "none";
      if (captureGrip && typeof captureGrip.setPointerCapture === "function") {
        try {
          captureGrip.setPointerCapture(pointerId);
        } catch {
          // Synthetic pointer events cannot be captured.
        }
      }
    }
    if (event.timeStamp - currTime >= 30) {
      prevY = currY;
      prevTime = currTime;
      currY = event.clientY;
      currTime = event.timeStamp;
    }
    panel.style.transform = "translateY(" + Math.max(0, dy) + "px)";
  }

  /** @param {PointerEvent} event */
  function onUp(event) {
    if (event.pointerId !== pointerId) return;
    const wasDragging = dragging;
    clearGesture();
    if (!wasDragging) return;
    suppressClick = true;
    setTimeout(function () {
      suppressClick = false;
    }, 0);
    const dy = Math.max(0, event.clientY - startY);
    const height =
      typeof panel.getBoundingClientRect === "function" ? panel.getBoundingClientRect().height : 0;
    const refY = event.timeStamp - currTime >= 15 ? currY : prevY;
    const refTime = event.timeStamp - currTime >= 15 ? currTime : prevTime;
    const dt = event.timeStamp - refTime;
    const velocity = dt > 0 ? (event.clientY - refY) / dt : 0;
    if (event.type !== "pointercancel" && shouldDismissDrag(dy, velocity, height)) {
      panel.style.transition = "transform " + DISMISS_MS + "ms ease-out";
      panel.style.transform = "translateY(100%)";
      finishTransition(panel, DISMISS_MS, true, function () {
        resetSheetDrag(panel);
        onClose();
      });
    } else {
      panel.style.transition = "transform " + SNAP_MS + "ms ease-out";
      panel.style.transform = "translateY(0)";
      finishTransition(panel, SNAP_MS, false, function () {
        resetSheetDrag(panel);
      });
    }
  }

  for (let i = 0; i < grips.length; i += 1) {
    const grip = grips[i];
    if (!grip) continue;
    grip.addEventListener(
      "click",
      function (event) {
        if (!suppressClick) return;
        event.preventDefault();
        event.stopPropagation();
        suppressClick = false;
      },
      true
    );
    grip.addEventListener("pointerdown", function (event) {
      if (pointerId !== null || event.isPrimary === false) return;
      if (event.pointerType === "mouse" && event.button !== 0) return;
      const active = transitions.get(panel);
      if (active && active.dismissing) return;
      if (active) resetSheetDrag(panel);
      pointerId = event.pointerId;
      captureGrip = grip;
      startX = event.clientX;
      startY = event.clientY;
      prevY = startY;
      prevTime = event.timeStamp;
      currY = startY;
      currTime = event.timeStamp;
      dragging = false;
      gestures.set(panel, clearGesture);
      window.addEventListener("pointermove", onMove);
      window.addEventListener("pointerup", onUp);
      window.addEventListener("pointercancel", onUp);
    });
  }
}
