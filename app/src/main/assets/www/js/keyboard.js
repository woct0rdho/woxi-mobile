// In-app math keyboard.
//
// Labels show the Wolfram Language text a key inserts. A key whose label is a Wolfram
// function inserts that call with empty brackets and the caret inside (`Sin` -> `Sin[|]`).
// Holding such a key inserts the call with every slot named (`Plot[f, {x, -5, 5}]`),
// wrapping the selection, or the operand at the caret, as the first argument. With a
// selection, a short press replaces it with the call. The extra structure a call needs
// lives in the input assist (`prototypes.js`), not in the key.
//
// Keys that are letters, digits, operators or constants insert their label (or the
// text their `insert` names, such as a pair or `*Degree`), and action keys (Eval,
// Backspace, the bar commands) act on the entry. Vertical swipes change the level:
// Up shows the letters page and then the greek page. Down shows the plot page and then
// the linalg page. Sideways swipes move inside the middle row - algebra, functions,
// math, symbols, data - and every page keeps four key rows, so the keyboard height
// never changes.
//
// Key shape: a `KeySpec` (see `types.js`). `insert` uses `|` to mark the caret.

import { BARS, CONTEXT_PAGE, NEXT, OPPOSITE, PAGES } from "./keyboard-pages.js";
import { el } from "./runtime.js";

const SWIPE_MIN = 26; // px before a drag counts as a swipe
const SLIDE_MS = 90; // how long a flick takes to slide a page in
const COMMIT_RATIO = 0.3; // ... or the drag covered this much of the viewport
const FLICK_SPEED = 0.4; // px/ms that commits a short, fast drag
const RUBBER = 0.35; // how far the pages follow a swipe at the end of an axis
const SHIFT_DOUBLE_TAP = 450; // ms, two taps within this window lock shift
const LONG_PRESS_MS = 380; // ms before a held key fires its second action
const LONG_PRESS_SLOP = 10; // px of movement that turns a hold into a swipe
const SLIDE_FALLBACK_MS = 80; // extra time after the CSS transition before forcing the end
const SHIFT_OFF = 0;
const SHIFT_ONESHOT = 1; // affects the next key only
const SHIFT_LOCKED = 2; // stays on, like caps lock
const SHIFT_NAMES = ["off", "one shot", "locked"];

// Splits 'Sin[|]' into the text to insert and the caret offset from the end.
// A backslash escapes the marker, so '\\|' inserts a literal `|` - the Alternatives
// key needs one, and without the escape the marker inside it would swallow the key.
function parseInsert(spec) {
  let marker = -1;
  for (let i = 0; i < spec.length; i++) {
    if (spec.charAt(i) === "\\") {
      i++;
      continue;
    }
    if (spec.charAt(i) === "|") {
      marker = i;
      break;
    }
  }
  const head = marker < 0 ? spec : spec.slice(0, marker);
  const tail = marker < 0 ? "" : spec.slice(marker + 1);
  const after = tail.replace(/\\\|/g, "|");
  return { text: head.replace(/\\\|/g, "|") + after, caret: after.length };
}

// The keys that show an icon rather than text. Their label stays what it always was
// (the key's name for the test hooks, and the inserted text for Enter/Space). All icons
// share one 24x24 grid, stroke width and cap/join style, so the symbol keys match each
// other instead of depending on the device's fallback font for arrows and boxes.
const KEY_ICONS = {
  back: { path: "M22 5H8l-6 7 6 7h14zM11.5 9.5l5 5M16.5 9.5l-5 5" },
  left: { path: "M19 12H5M11 6l-6 6 6 6" },
  right: { path: "M5 12H19M13 6l6 6-6 6" },
  shift: { path: "M12 4 4 13h4v7h8v-7h4z", fillWhenLocked: true },
  enter: { path: "M18 5v9H6M10 10l-4 4 4 4" },
  space: { path: "M5 9v6h14V9" },
};

function iconOf(key) {
  if (key.icon) return key.icon;
  if (
    key.action === "back" ||
    key.action === "left" ||
    key.action === "right" ||
    key.action === "shift"
  ) {
    return key.action;
  }
  return "";
}

function iconMarkup(name, locked) {
  const icon = KEY_ICONS[name];
  if (!icon) return "";
  const fill = icon.fillWhenLocked && locked ? "currentColor" : "none";
  return (
    '<svg viewBox="0 0 24 24" aria-hidden="true">' +
    '<path d="' +
    icon.path +
    '" fill="' +
    fill +
    '" stroke="currentColor" stroke-width="2" ' +
    'stroke-linecap="round" stroke-linejoin="round"/></svg>'
  );
}

// Shift changes what a key shows and inserts on the letters and greek pages: Latin
// letters become capitals, punctuation shifts (`[` -> `{`, `,` -> `_`), and Greek/Hebrew
// keys switch to their shifted glyphs (`θ` -> `Θ`, `ℵ` -> `ℷ`). Keys on the other pages
// carry no shifted form, so shift leaves them alone.
function pageUsesShift(pageId) {
  return pageId === "letters" || pageId === "greek";
}

function labelFor(key, shifted) {
  if (!shifted) return key.label;
  if (key.shiftLabel) return key.shiftLabel;
  return /^[a-z]$/.test(key.label) ? key.label.toUpperCase() : key.label;
}

// Long-press variant of a letter key for the current shift state, or empty when none.
function altFor(key, shifted) {
  if (shifted && key.shiftAlt !== undefined) return key.shiftAlt;
  return key.alt || "";
}

// The insert spec of a key for the current shift state (see parseInsert).
function insertFor(key, shifted) {
  if (shifted && key.shiftInsert !== undefined) return key.shiftInsert;
  if (key.insert !== undefined) return key.insert;
  if (key.call) return (key.head || key.label) + "[|]";
  return labelFor(key, shifted);
}

// Watches one surface (pad or bar) with delegated pointer events. One pointer owns a
// surface at a time: pressing a key starts its hold timer and moving past SWIPE_MIN
// turns the press into a slide. Release either performs the hold's second action, the
// tap, or the page transition. Pointer capture keeps a gesture alive if the finger
// leaves the surface, and `lostpointercapture`/`pointercancel` reset a stream that
// disappears without a pointerup. Extra fingers are ignored.
Keyboard.prototype.installGestures = function (view, surface) {
  const self = this;
  let pointerId = null; // the pointer that owns the surface, or null
  let key = null; // the KeySpec pressed at pointerdown, when it started on a key
  let startX = 0;
  let startY = 0;
  let dir = null; // the swipe direction once the drag has left its dead zone
  let holdTimer = null;
  let held = false; // the hold wrote its second action: release must not tap
  let pointerAt = 0; // when the last pointer gesture ran, to ignore its synthesized click

  const clearHold = function () {
    if (holdTimer) {
      clearTimeout(holdTimer);
      holdTimer = null;
    }
  };
  const reset = function (cancelled) {
    clearHold();
    pointerAt = Date.now();
    const heldNow = held;
    const pressed = key;
    const direction = dir;
    pointerId = null;
    key = null;
    dir = null;
    held = false;
    if (self.slide) {
      // A cancelled stream resets at once. A normal release decides commit/spring-back.
      if (cancelled) self.finishSlide();
      else self.endSlide(Date.now());
    }
    if (cancelled) {
      if (heldNow && self.handlers.onHoldRelease) self.handlers.onHoldRelease(pressed);
      return;
    }
    if (heldNow) {
      if (self.handlers.onHoldRelease) self.handlers.onHoldRelease(pressed);
      return;
    }
    if (pressed && !direction) self.press(pressed);
  };

  view.addEventListener("pointerdown", function (event) {
    if (event.pointerType === "mouse" && event.button !== 0) return;
    if (pointerId !== null) {
      // A second finger is ignored. A new primary pointer while the old one never
      // reported its end means that stream was lost. Finish its slide and start fresh.
      if (!event.isPrimary) return;
      pointerId = null;
      clearHold();
      if (self.slide) self.finishSlide();
    }
    if (self.slide) {
      if (self.slide.timer) return; // a running slide owns the surface until it lands
      self.finishSlide();
    }
    // The key is a way to type into the entry, not a field of its own: cancelling the
    // press keeps the entry's focus and caret, and the tap is performed on release.
    event.preventDefault();
    pointerId = event.pointerId;
    startX = event.clientX;
    startY = event.clientY;
    dir = null;
    held = false;
    const target = event.target && event.target.closest ? event.target.closest(".woxi-key") : null;
    key = target && target.woxiKey ? target.woxiKey : null;
    try {
      view.setPointerCapture(event.pointerId);
    } catch (error) {
      // Synthetic pointer events from the test hooks have no active pointer to capture.
    }
    if (key && (self.handlers.onLongPress || altFor(key, self.shiftApplies()))) {
      const pressed = key;
      holdTimer = setTimeout(function () {
        holdTimer = null;
        // The finger may have lifted or become a swipe in the meantime.
        if (pointerId === null || key !== pressed) return;
        held = self.longPress(pressed);
      }, LONG_PRESS_MS);
    }
  });
  view.addEventListener("pointermove", function (event) {
    if (pointerId === null || event.pointerId !== pointerId) return;
    const dx = event.clientX - startX;
    const dy = event.clientY - startY;
    if (holdTimer && (Math.abs(dx) > LONG_PRESS_SLOP || Math.abs(dy) > LONG_PRESS_SLOP)) {
      clearHold();
    }
    if (!dir) {
      if (Math.abs(dx) < SWIPE_MIN && Math.abs(dy) < SWIPE_MIN) return;
      const horizontal = Math.abs(dx) > Math.abs(dy);
      if (surface === "bar" && !horizontal) return; // the bar only slides sideways
      dir = horizontal ? (dx < 0 ? "left" : "right") : dy < 0 ? "up" : "down";
      // A swipe is not a press: a pending hold is dropped, and release will not tap.
      clearHold();
      self.beginSlide(surface, dir);
    }
    const along = dir === "left" || dir === "right" ? dx : dy;
    const progress = dir === "left" || dir === "up" ? -along : along;
    self.moveSlide(progress, Date.now());
  });
  const release = function (event, cancelled) {
    if (pointerId === null || event.pointerId !== pointerId) return;
    if (!cancelled) event.preventDefault();
    reset(cancelled);
  };
  view.addEventListener("pointerup", function (event) {
    release(event, false);
  });
  view.addEventListener("pointercancel", function (event) {
    release(event, true);
  });
  view.addEventListener("lostpointercapture", function (event) {
    if (pointerId === null || event.pointerId !== pointerId) return;
    reset(true);
  });
  // Keyboard keys are not focusable controls: a mouse press keeps the entry's focus,
  // and pointer events already handled the tap. A click with detail 0 is a synthesized
  // accessibility activation (no pointer events), so it still presses the key.
  view.addEventListener("mousedown", function (event) {
    event.preventDefault();
  });
  view.addEventListener("click", function (event) {
    event.preventDefault();
    // Touch/pen clicks arrive right after our pointerup and were already handled.
    // A synthesized accessibility activation has no pointer gesture behind it.
    if (event.detail !== 0 || Date.now() - pointerAt < 500) return;
    const target = event.target && event.target.closest ? event.target.closest(".woxi-key") : null;
    if (!self.slide && target && target.woxiKey) self.press(target.woxiKey);
  });
};

// transitions

Keyboard.prototype.viewOf = function (surface) {
  return surface === "bar" ? this.barView : this.padView;
};

Keyboard.prototype.layerOf = function (surface) {
  return surface === "bar" ? this.actionsEl : this.keysEl;
};

// The page a swipe in `dir` would show, or null when the axis ends here (the bar loops,
// so it always has a target). One function for the drag animation and the commit, so a
// slide cannot animate to one page and land on another.
Keyboard.prototype.targetOf = function (surface, dir) {
  if (surface === "bar") {
    if (dir !== "left" && dir !== "right") return null;
    const count = BARS.length;
    return (this.barPage + (dir === "left" ? 1 : count - 1)) % count;
  }
  if (this.back && this.back.dir === OPPOSITE[dir]) return this.back.page;
  return NEXT[this.pageId][dir] || null;
};

// Prepares a transition: the incoming page is built into a layer that waits off-view.
Keyboard.prototype.beginSlide = function (surface, dir) {
  const target = this.targetOf(surface, dir);
  const box = this.viewOf(surface).getBoundingClientRect();
  const layer = el(
    "div",
    surface === "bar" ? "woxi-kb-slide woxi-kb-actions" : "woxi-kb-slide woxi-kb-keys"
  );
  this.slide = {
    surface: surface,
    dir: dir,
    target: target,
    size: dir === "left" || dir === "right" ? box.width : box.height,
    progress: 0,
    lastTime: Date.now(),
    speed: 0,
    startTime: Date.now(),
    committed: false,
    barDirty: false,
    incoming: null,
    timer: 0,
  };
  if (target !== null) {
    if (surface === "bar") this.buildBar(target, layer);
    else this.buildPage(target, layer);
    this.viewOf(surface).appendChild(layer);
    // The incoming layer was built detached (clientWidth 0), so its font fit has to run
    // again now that it has a width.
    this.fitKeys(layer);
    this.slide.incoming = layer;
  }
  this.viewOf(surface).classList.add("woxi-kb-dragging");
  this.updateSlideTransform();
  // Commit the off-viewport position to the layout. Without this flush a fast flick
  // (touch start and end inside one frame) would place the incoming page in view at
  // once instead of sliding it in, so only one page would be visible.
  if (this.slide.incoming) void this.slide.incoming.offsetWidth;
  return target !== null;
};

// Places the two layers for the current progress. At the end of an axis it only pulls.
Keyboard.prototype.updateSlideTransform = function () {
  const slide = this.slide;
  if (!slide) return;
  const horizontal = slide.dir === "left" || slide.dir === "right";
  const forward = slide.dir === "left" || slide.dir === "up";
  const size = slide.size;
  const progress = slide.target === null ? slide.progress * RUBBER : slide.progress;
  const fn = horizontal ? "translateX(" : "translateY(";
  // The two layers move in opposite directions: the current page leaves toward the
  // swipe direction, the incoming one arrives from the far edge (and both are on screen
  // while the transition runs).
  const current = forward ? -progress : progress;
  const incoming = forward ? size - progress : progress - size;
  this.layerOf(slide.surface).style.transform = fn + current + "px)";
  if (slide.incoming) slide.incoming.style.transform = fn + incoming + "px)";
};

Keyboard.prototype.moveSlide = function (progress, time) {
  const slide = this.slide;
  if (!slide) return;
  const dt = Math.max(1, time - slide.lastTime);
  slide.speed = (progress - slide.progress) / dt;
  slide.lastTime = time;
  slide.progress = Math.max(0, progress);
  this.updateSlideTransform();
};

// Release: finish the transition when the drag got far or fast enough, else spring back.
Keyboard.prototype.endSlide = function (time) {
  const slide = this.slide;
  if (!slide) return;
  const elapsed = Math.max(1, time - slide.startTime);
  const speed = Math.max(Math.abs(slide.speed), Math.abs(slide.progress) / elapsed);
  const commit =
    slide.target !== null && (slide.progress > slide.size * COMMIT_RATIO || speed > FLICK_SPEED);
  if (commit) this.applySlideState();
  this.animateSlide(commit ? slide.size : 0);
};

// Flick without a finger: the automation hooks drive the same path a tap-swipe does.
Keyboard.prototype.flick = function (surface, dir) {
  if (this.slide) this.finishSlide();
  if (!this.beginSlide(surface, dir)) {
    // `beginSlide` created the rubber-band layer even though the axis has no target.
    // Clear it or the surface stays in the dragging state and swallows clicks.
    this.finishSlide();
    return false;
  }
  this.applySlideState();
  this.animateSlide(this.slide.size);
  return true;
};

// Applies the state change of the slide that is being committed.
Keyboard.prototype.applySlideState = function () {
  const slide = this.slide;
  slide.committed = true;
  if (slide.surface === "bar") this.barPage = slide.target;
  else this.applySwipe(slide.dir);
};

Keyboard.prototype.animateSlide = function (progress) {
  const slide = this.slide;
  const self = this;
  const view = this.viewOf(slide.surface);
  const current = this.layerOf(slide.surface);
  view.classList.remove("woxi-kb-dragging");
  void current.offsetWidth; // start the transition from the dragged spot
  slide.progress = progress;
  this.updateSlideTransform();
  // The CSS transition is disabled for reduced motion, so waiting for its end would
  // leave the surface in the slide state (and swallow the next tap) for nothing.
  if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
    this.finishSlide();
    return;
  }
  const onEnd = function (event) {
    if (event.target === current) done();
  };
  const done = function () {
    clearTimeout(slide.timer);
    current.removeEventListener("transitionend", onEnd);
    // A timer or transition from an earlier slide must never end a newer one.
    if (self.slide === slide) self.finishSlide();
  };
  current.addEventListener("transitionend", onEnd);
  slide.timer = setTimeout(done, SLIDE_MS + SLIDE_FALLBACK_MS);
};

// Puts the layers back to rest and renders the (possibly new) page in place.
Keyboard.prototype.finishSlide = function () {
  const slide = this.slide;
  if (!slide) return;
  this.slide = null;
  const view = this.viewOf(slide.surface);
  const current = this.layerOf(slide.surface);
  // Reset the layers with the transition switched off: otherwise the reset itself would
  // animate and the viewport would briefly show a half-empty page after every swipe.
  view.classList.add("woxi-kb-dragging");
  current.style.transform = "";
  void current.offsetWidth;
  if (slide.incoming && slide.incoming.parentNode) {
    slide.incoming.parentNode.removeChild(slide.incoming);
  }
  // A spring-back leaves the current page on screen. Only rebuild when the page
  // changed or the context page changed while the finger was down. A committed slide
  // always needs the rest-state DOM for its new page.
  if (slide.surface === "bar") {
    if (slide.committed || slide.barDirty) this.renderBar();
  } else {
    if (slide.committed) this.renderPad();
    if (slide.barDirty) this.renderBar();
  }
  view.classList.remove("woxi-kb-dragging");
};
function Keyboard(handlers) {
  this.handlers = handlers || {};
  this.keysEl = document.getElementById("woxi-kb-keys");
  this.actionsEl = document.getElementById("woxi-kb-actions");
  this.padView = document.getElementById("woxi-kb-pad-view");
  this.barView = document.getElementById("woxi-kb-bar-view");
  this.padView.style.setProperty("--woxi-slide-ms", SLIDE_MS + "ms");
  this.barView.style.setProperty("--woxi-slide-ms", SLIDE_MS + "ms");
  this.pageId = "math";
  this.back = null; // { page, dir } - the step the opposite swipe undoes
  this.barPage = 0;
  this.contextKeys = null; // page 1 while the assist is bound
  this.shift = SHIFT_OFF;
  this.lastShiftTap = 0;
  this.slide = null; // the transition that is running, or the one being dragged
  this.installGestures(this.padView, "pad");
  this.installGestures(this.barView, "bar");
  this.renderBar();
  this.renderPad();
}

// rendering

// True when a key runs a UI command (Eval, Undo/Delete, Cut/Paste, +N/⋯, warning)
// rather than inserting or displaying Wolfram code. Command keys use the UI sans font so
// they cannot be mistaken for literal input keys.
function isCommandKey(key) {
  if (!key.action) return false;
  if (key.action !== "assist") return true;
  const kind = key.detail && key.detail.kind;
  if (kind === "issues" || kind === "more") return true;
  // The options overflow key (`+N`/`⋯`) opens the Call card with a UI label. The signature
  // also opens it, but renders Wolfram parameter names (via `key.html`) and stays monospaced.
  return kind === "call" && key.html === undefined;
}

// The classes of one key: its classes, its span, and the app's state for it. Only
// the app knows whether Undo has anything to undo, so it answers through `keyState`.
// Splitting the responsibility this way keeps every page defined in this file.
Keyboard.prototype.keyClasses = function (key, autoFit) {
  let classes = "woxi-key";
  if (isCommandKey(key)) classes += " woxi-key-cmd";
  const keyClasses = key.classes ? key.classes.split(" ") : [];
  if (keyClasses.length) {
    classes +=
      " " +
      keyClasses
        .map(function (name) {
          return "woxi-key-" + name;
        })
        .join(" ");
  }
  if (key.span) classes += " woxi-key-span-" + key.span;
  // Symbol keys draw their icon as an SVG (see makeKey). The class belongs to the key
  // state so a `refreshKeyStates` rewrite does not drop it.
  const hasIcon = Boolean(iconOf(key));
  if (hasIcon) classes += " woxi-key-iconbtn";
  const fit = Boolean(autoFit) || keyClasses.indexOf("chip") >= 0 || keyClasses.indexOf("sig") >= 0;
  if (fit && !hasIcon) classes += " woxi-key-autofit";
  const state = this.handlers.keyState ? this.handlers.keyState(key) : "";
  if (state) {
    classes +=
      " " +
      state
        .split(" ")
        .map(function (name) {
          return "woxi-key-" + name;
        })
        .join(" ");
  }
  return classes;
};

// Re-applies the state classes to the bar on screen. The buttons are not replaced: a
// button that disappears under a finger never fires its click.
Keyboard.prototype.refreshKeyStates = function () {
  if (this.slide) {
    this.slide.barDirty = true;
    return;
  }
  const keys = this.barKeysOf(this.barPage);
  const buttons = this.actionsEl.children;
  for (let i = 0; i < buttons.length && i < keys.length; i += 1) {
    const classes = this.keyClasses(keys[i]);
    if (buttons[i].className !== classes) buttons[i].className = classes;
  }
};

Keyboard.prototype.makeKey = function (key, autoFit, shifted) {
  const isShifted = shifted !== undefined ? shifted : this.shiftApplies();
  const classes = this.keyClasses(key, autoFit);
  const btn = el("button", classes);
  // The context bar renders rich labels (the signature highlights the argument the
  // caret is in). Every other key is plain text, except the symbol keys (Back, left/right
  // arrows, Shift, Enter, Space): drawing them as SVGs from one 24x24 grid keeps stroke,
  // size and centering identical across fonts and devices. A shift key shows its hollow
  // or filled arrow by the current mode. Chips, the signature, and 4/5/6-col pad keys
  // wrap their content in `.woxi-key-fit`, which `fitKeys` measures and shrinks.
  const icon = iconOf(key);
  const keyClasses = (key.classes || "").split(" ");
  const fit = Boolean(autoFit) || keyClasses.indexOf("chip") >= 0 || keyClasses.indexOf("sig") >= 0;
  if (key.html !== undefined) {
    btn.innerHTML = fit ? '<span class="woxi-key-fit">' + key.html + "</span>" : key.html;
  } else if (icon) {
    btn.innerHTML = iconMarkup(icon, this.shift === SHIFT_LOCKED);
  } else {
    const label = labelFor(key, isShifted);
    if (fit) {
      const span = document.createElement("span");
      span.className = "woxi-key-fit";
      span.textContent = label;
      btn.appendChild(span);
    } else btn.textContent = label;
    const alt = altFor(key, isShifted);
    if (alt) {
      const hint = document.createElement("span");
      hint.className = "woxi-key-alt";
      hint.setAttribute("aria-hidden", "true");
      hint.textContent = alt;
      btn.appendChild(hint);
    }
  }
  btn.type = "button";
  btn.setAttribute("data-key", key.label);
  if (key.action === "shift" && isShifted) {
    if (this.shift === SHIFT_ONESHOT) btn.className += " woxi-key-on";
    if (this.shift === SHIFT_LOCKED) btn.className += " woxi-key-locked";
  }
  // Gestures are delegated to the surface and look the KeySpec up here.
  btn.woxiKey = key;
  return btn;
};

Keyboard.prototype.renderBar = function () {
  this.actionsEl.className = "woxi-kb-slide woxi-kb-actions";
  this.buildBar(this.barPage, this.actionsEl);
};

// Fills `into` with the buttons of one bar page. The context page changes while the
// user types (see `setBarKeys`), so its column widths come from the keys themselves.
Keyboard.prototype.barKeysOf = function (barPage) {
  return barPage === CONTEXT_PAGE && this.contextKeys ? this.contextKeys : BARS[barPage];
};

Keyboard.prototype.buildBar = function (barPage, into) {
  const self = this;
  const keys = this.barKeysOf(barPage);
  into.className = "woxi-kb-slide woxi-kb-actions";
  into.innerHTML = "";
  into.setAttribute("data-bar", String(barPage + 1));
  // Every column has the same width: each key spans 1 column (or its `span`, as the
  // signature does), and the page's total span equally divides the row. On the
  // candidate/options/value rows that means 4, 5 or 6 equal buttons. On the signature
  // row Eval, warning, progress and Back keep 1/6 each and the signature takes the rest.
  let columns = 0;
  for (let i = 0; i < keys.length; i += 1) columns += keys[i].span || 1;
  into.style.gridTemplateColumns = "repeat(" + columns + ", 1fr)";
  keys.forEach(function (key) {
    const node = self.makeKey(key);
    node.style.gridColumn = "span " + (key.span || 1);
    into.appendChild(node);
  });
  this.fitKeys(into);
};

// Re-fits both the action bar and the active pad page (after splash hide, font load, or resize).
Keyboard.prototype.fit = function () {
  this.fitKeys(this.actionsEl);
  this.fitKeys(this.keysEl);
};

// Shrinks any `.woxi-key-autofit` label (context chips, signature, or 4/5/6-column pad keys)
// from its CSS tier ceiling until it fits its cell width. Clears prior inline overrides in
// one pass before measuring so rotation/font-load refills from the CSS tier without
// thrashing layout. Measurement is of the content wrapper's real box, because a button with
// `text-overflow: ellipsis` reports a rounded scrollWidth even while a fraction of a pixel
// still clips.
Keyboard.prototype.fitKeys = function (into) {
  if (!into || !into.isConnected || !into.querySelectorAll) return;
  const keys = into.querySelectorAll(".woxi-key-autofit");
  if (!keys.length) return;
  for (let i = 0; i < keys.length; i += 1) {
    keys[i].style.fontSize = "";
  }
  for (let i = 0; i < keys.length; i += 1) {
    const node = keys[i];
    const label = node.querySelector(".woxi-key-fit");
    if (!label) continue;
    const style = window.getComputedStyle(node);
    const padding = (parseFloat(style.paddingLeft) || 0) + (parseFloat(style.paddingRight) || 0);
    const available = node.clientWidth - padding;
    if (available <= 0) continue;
    let size = parseFloat(style.fontSize) || 12;
    const width = label.getBoundingClientRect().width;
    if (width <= available - 0.5) continue;
    const signature = node.classList.contains("woxi-key-sig");
    const min = signature ? 5 : 5.5;
    // A label's width scales with the font size, so jump to the size that fits (rounded
    // down to the 0.5 px step) and verify. One layout per overflowing key instead of
    // one forced layout for every half-pixel step.
    let fitted = Math.floor(((available - 0.5) / width) * size * 2) / 2;
    if (fitted < min) fitted = min;
    if (fitted < size) {
      size = fitted;
      node.style.fontSize = size + "px";
    }
    while (size > min && label.getBoundingClientRect().width > available - 0.5) {
      size -= 0.5;
      node.style.fontSize = size + "px";
    }
  }
};

// Replaces the context page. It is rebuilt on every keystroke. When it is the page on
// screen it is redrawn at once, and a running slide picks up the new keys when it
// finishes (it reads the stored context keys).
/**
 * @param {import('./types.js').KeySpec[]} keys
 */
Keyboard.prototype.setBarKeys = function (keys) {
  this.contextKeys = keys;
  if (this.slide) {
    this.slide.barDirty = true;
    return;
  }
  if (this.barPage === CONTEXT_PAGE) this.renderBar();
};

// Typing, focusing another entry, or performing an action from the cell/text pages
// returns the bar to the context page: the action rows are one-shot commands, and the
// context row is where typing feedback (signature, completion, warnings) lives.
// Without this, Insert or Undo followed by typing leaves the bar on page 2/3 and the
// assist row invisible until the user swipes back.
Keyboard.prototype.showContextPage = function () {
  if (this.barPage === CONTEXT_PAGE) return;
  this.barPage = CONTEXT_PAGE;
  if (this.slide && this.slide.surface === "bar") {
    this.finishSlide();
    this.renderBar();
  } else if (this.slide) {
    this.slide.barDirty = true;
  } else {
    this.renderBar();
  }
};

Keyboard.prototype.renderPad = function () {
  this.keysEl.className = "woxi-kb-slide woxi-kb-keys";
  this.buildPage(this.pageId, this.keysEl);
};

// Fills `into` with the keys of one pad page, including its grid geometry.
Keyboard.prototype.buildPage = function (pageId, into) {
  const page = PAGES[pageId];
  into.className = "woxi-kb-slide woxi-kb-keys";
  into.innerHTML = "";
  into.setAttribute("data-page", page.id);
  into.setAttribute("data-cols", String(page.cols));
  into.style.gridTemplateColumns = "repeat(" + page.cols + ", 1fr)";
  const autoFit = page.cols <= 6;
  const shifted = this.shiftApplies(pageId);
  for (let i = 0; i < page.keys.length; i++) {
    const node = this.makeKey(page.keys[i], autoFit, shifted);
    into.appendChild(node);
  }
  this.fitKeys(into);
};

// Shift applies to the letters and greek pages only. Other pages always insert what they show.
// An incoming slide preview for another page reflects only locked shift (one-shot clears on swipe).
Keyboard.prototype.shiftApplies = function (pageId) {
  const id = pageId || this.pageId;
  if (!pageUsesShift(id)) return false;
  if (id !== this.pageId) return this.shift === SHIFT_LOCKED;
  return this.shift !== SHIFT_OFF;
};

// gestures

// Applies a swipe to the state only (no rendering). true when the page changed.
Keyboard.prototype.applySwipe = function (dir) {
  const target = this.targetOf("pad", dir);
  if (target === null) return false; // end of the axis: nothing changes, the step is kept
  const left = this.pageId;
  this.pageId = target;
  // The page just left is what the opposite swipe undoes. The next opposite swipe can
  // put it back, so every swipe is reversible.
  this.back = { page: left, dir: dir };
  // A one-shot shift belongs to the page it was armed on. A lock survives (caps lock).
  if (this.shift === SHIFT_ONESHOT) this.shift = SHIFT_OFF;
  this.lastShiftTap = 0;
  return true;
};

// One swipe on the key pad, animated.
Keyboard.prototype.swipe = function (dir) {
  return this.flick("pad", dir);
};

// One swipe on the action bar, animated (its pages loop, so it is never clamped).
Keyboard.prototype.swipeBar = function (dir) {
  return this.flick("bar", dir);
};

// input

// Shift, as on a modern phone keyboard: one tap arms the next key, two quick taps lock
// it (caps lock) and a single tap while locked turns the lock off again.
Keyboard.prototype.toggleShift = function () {
  const now = Date.now();
  const doubleTap = now - this.lastShiftTap < SHIFT_DOUBLE_TAP;
  this.lastShiftTap = now;
  if (this.shift === SHIFT_LOCKED) this.shift = SHIFT_OFF;
  else if (doubleTap) this.shift = SHIFT_LOCKED;
  else if (this.shift === SHIFT_OFF) this.shift = SHIFT_ONESHOT;
  else this.shift = SHIFT_OFF; // a single tap cancels a one-shot shift
  this.renderPad(); // the letters change with the mode
};

Keyboard.prototype.longPress = function (key) {
  const alt = altFor(key, this.shiftApplies());
  if (alt) {
    this.lastShiftTap = 0;
    const insert = parseInsert(alt);
    if (this.handlers.onInsert) this.handlers.onInsert(insert.text, insert.caret, key);
    if (this.shift === SHIFT_ONESHOT) {
      this.shift = SHIFT_OFF;
      this.renderPad();
    }
    return true;
  }
  return !!(this.handlers.onLongPress && this.handlers.onLongPress(key) === true);
};

Keyboard.prototype.press = function (key) {
  if (key.action === "shift") {
    this.toggleShift();
    return;
  }
  // Two shift taps only lock when no other key was typed in between.
  this.lastShiftTap = 0;
  if (key.action) {
    if (this.handlers.onAction) this.handlers.onAction(key.action, key.detail);
    return;
  }
  const spec = insertFor(key, this.shiftApplies());
  const insert = parseInsert(spec);
  if (this.handlers.onInsert) this.handlers.onInsert(insert.text, insert.caret, key);
  if (this.shift === SHIFT_ONESHOT) {
    // the key just consumed it
    this.shift = SHIFT_OFF;
    this.renderPad();
  }
};

// test hooks

// One line describing the visible state, used by the device test harness.
Keyboard.prototype.describe = function () {
  const page = PAGES[this.pageId];
  const labels = [];
  for (let i = 0; i < page.keys.length; i++)
    labels.push(labelFor(page.keys[i], this.shiftApplies()));
  const bar = [];
  const barKeys = this.barKeysOf(this.barPage);
  for (let b = 0; b < barKeys.length; b++) bar.push(barKeys[b].label);
  const padBox = this.keysEl.getBoundingClientRect();
  const barBox = this.actionsEl.getBoundingClientRect();
  return (
    "page=" +
    this.pageId +
    " back=" +
    (this.back ? this.back.page + ":" + this.back.dir : "-") +
    " shift=" +
    this.shift +
    " cols=" +
    page.cols +
    " bar=" +
    (this.barPage + 1) +
    "/" +
    BARS.length +
    " [" +
    bar.join(" ") +
    "]" +
    " padH=" +
    Math.round(padBox.height) +
    " barH=" +
    Math.round(barBox.height) +
    " keys=[" +
    labels.join(" ") +
    "]"
  );
};

export { altFor, insertFor, Keyboard, labelFor, SHIFT_NAMES };
