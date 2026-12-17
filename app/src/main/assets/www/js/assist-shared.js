// Pure values and helpers shared by the assist modules: protocol limits, the action
// keys every row shares, and the small text/identifier helpers. No state, DOM or engine
// access belongs here.

import { argumentEnd, identifierEnd } from "./assist-scan.js";

// The protocol limits below are shared with engine/src/assist/complete.rs. Change the
// engine first. The client must not ask for more than it returns.
export const PROTOCOL = {
  defaultMatches: 24,
  maxMatches: 200,
};

// The candidate/option row never shows more than this many name chips.
export const MAX_CHIPS = 3;

// Builds the sheet-opening overflow key (`+N` when items are hidden, `⋯` when every
// item is already shown) shared by the completion row (`kind: "more"`) and the options
// row (`kind: "call"`). Every card-opening key opens the sheet on its page, switches to
// its page when open on another page, or closes the sheet when that page is already shown.
export function overflowKey(hidden, kind) {
  return {
    label: hidden > 0 ? "+" + hidden : "\u22EF",
    action: "assist",
    detail: { kind: kind },
    classes: "fn",
  };
}

// The text left in the current argument after the name being typed. An options slot is
// empty before and after the caret. `identifierEnd` skips the rest of a name, and
// `argumentEnd` stops at the argument's own comma or bracket.
export function remainingArgument(code, caret, ctx, typed) {
  return code
    .slice(typed ? identifierEnd(code, caret) : caret, argumentEnd(code, caret, ctx))
    .trim();
}

// Whether `text` is a plain symbol name, the only thing that can become a call. A
// literal (an iterator chip such as `{x, -5, 5}`) is inserted as it is.
export function isIdentifier(text) {
  return /^[A-Za-z$`][A-Za-z0-9$`]*$/.test(text || "");
}
