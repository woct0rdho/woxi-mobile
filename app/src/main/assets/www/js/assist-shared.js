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

// The action keys shared by every row. A row adds its own keys between Eval and Back.
// Every bar button has the same width (the page's key count divides the row equally).
// Each row supplies the call key's label: the signature row uses the argument
// progress (`1/2`), the options row uses `opts`. Every card-opening key opens the
// sheet on its page, or closes the sheet when that page is already shown.
export const CALL_KEY = {
  label: "call",
  action: "assist",
  detail: { kind: "call" },
  classes: "fn",
  tooltip: "The call card",
};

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
