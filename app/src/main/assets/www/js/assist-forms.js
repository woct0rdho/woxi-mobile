// Call forms and variant selection: generated docs forms for each head, the arity
// fallback from inspect answers, placeholder slots for repeated iterators, and which
// form a call is in. Pure form logic. `assist-context.js` decides the bar state and
// `assist-skeleton.js` writes the skeleton.

import { callArgumentRange } from "./assist-scan.js";

// Request the generated help data once per session: forms for every documented
// function, generated from the pinned Woxi docs.
function ensurePrototypes() {
  const self = this;
  if (this.formsAsked || !this.query) return;
  this.formsAsked = true;
  this.query("prototypes_request", {}).then(
    function (reply) {
      if (!reply || reply.status !== "ok" || !reply.content || !reply.content.heads) {
        self.formsAsked = false;
        return;
      }
      self.forms = Object.assign(Object.create(null), reply.content.heads || {});
      self.variantCache = Object.create(null);
      // A call drawn before the answer arrived now has its forms, and the
      // options-position decision may have changed for a cached prefix. `refreshBar`
      // repaints non-candidate rows. A candidate list is requested again.
      self.clearMatchCache();
      if (self.keyboard) self.refreshBar();
      self.requestCurrentMatches();
      if (self.sheetOpen) self.renderSheet();
    },
    function () {
      self.formsAsked = false;
    }
  );
}

// Top-level items of a brace list (`{x, 0, Pi}` -> ["x", "0", "Pi"]). Used to
// match a concrete iterator argument and to derive a placeholder for a synthesized
// repeated iterator slot.
function braceItems(text) {
  const value = String(text || "").trim();
  if (value.charAt(0) !== "{") return [];
  const items = [];
  let depth = 0;
  let start = 1;
  let inString = false;
  for (let i = 0; i < value.length; i += 1) {
    const ch = value.charAt(i);
    if (inString) {
      if (ch === "\\") i += 1;
      else if (ch === '"') inString = false;
      continue;
    }
    if (ch === '"') {
      inString = true;
      continue;
    }
    if (ch === "{" || ch === "[" || ch === "(") {
      depth += 1;
      if (depth === 1) start = i + 1;
    } else if (ch === "}" || ch === "]" || ch === ")") {
      depth -= 1;
      if (depth === 0) {
        items.push(value.slice(start, i).trim());
        break;
      }
    } else if (ch === "," && depth === 1) {
      items.push(value.slice(start, i).trim());
      start = i + 1;
    }
  }
  if (depth > 0) {
    const tail = value.slice(start).trim();
    if (tail) items.push(tail);
  }
  return items;
}

// Number of top-level elements in a brace list (`{x, 0, Pi}` -> 3). Used to match a
// concrete iterator argument to a generated form's iterator slot.
function iteratorParts(text) {
  const value = String(text || "").trim();
  if (value.charAt(0) !== "{") return 0;
  return braceItems(value).length;
}

function iteratorVariable(text) {
  const first = braceItems(text)[0] || "";
  return /^[A-Za-z$`][A-Za-z0-9$`]*$/.test(first) ? first : "";
}

function iteratorSlotText(variable, parts) {
  if (!variable) return "";
  if (parts === 1) return "{" + variable + "}";
  if (parts === 2) return "{" + variable + ", max}";
  if (parts === 3) return "{" + variable + ", min, max}";
  if (parts >= 4) return "{" + variable + ", min, max, step}";
  return "";
}

// The next unused iterator variable for a placeholder slot (`i`, `j` -> `k`).
function nextIteratorVariable(variant) {
  const used = Object.create(null);
  for (let i = 0; i < variant.length; i += 1) {
    if (variant[i].role !== "iterator") continue;
    const name = iteratorVariable(variant[i].text);
    if (name) used[name] = true;
  }
  const letters = "ijklmnopqrstuvwxyz";
  for (let i = 0; i < letters.length; i += 1) {
    if (!used[letters.charAt(i)]) return letters.charAt(i);
  }
  return "i";
}

// A slot for an iterator beyond the documented ones. The placeholder follows the
// shape of the actual argument when it is already a brace list. An empty trailing
// slot falls back to the shape of the repeated documented slot. No examples are reused
// or invented for a synthesized slot.
function repeatedIteratorSlot(base, argument, variant) {
  if (!base || base.role !== "iterator") return null;
  const text = String(argument || "").trim();
  if (!text || text.charAt(0) === "{") {
    const items = braceItems(text);
    const baseParts = iteratorParts(base.text) || 3;
    let parts = items.length;
    if (!text.endsWith("}") && parts < baseParts) parts = baseParts;
    const variable = iteratorVariable(text) || nextIteratorVariable(variant);
    // An empty brace pair `{}` uses the documented iterator shape. A count
    // iterator such as `{3}` has no variable and gets a neutral `{n}` placeholder.
    if (items.length === 1 && !items[0]) {
      const slotText = iteratorSlotText(nextIteratorVariable(variant), baseParts);
      return slotText ? { text: slotText, role: "iterator", examples: [] } : null;
    }
    if (!iteratorVariable(text) && parts === 1) {
      return { text: "{n}", role: "iterator", examples: [] };
    }
    const slotText = iteratorSlotText(variable, parts || baseParts);
    return slotText ? { text: slotText, role: "iterator", examples: [] } : null;
  }
  if (/^[+-]?(\d+(\.\d*)?|\.\d+)$/.test(text)) {
    return { text: "n", role: "number", examples: [] };
  }
  return null;
}

// The forms of a head: generated docs forms loaded for the session, or the arity
// fallback from the head's inspect answer. Each variant is an array of
// `{text, role, examples}` slots.
function variantsOf(head) {
  if (!head) return null;
  const cached = this.variantCache[head];
  if (cached !== undefined) return cached;
  let source = null;
  if (Object.prototype.hasOwnProperty.call(this.forms, head)) {
    source = this.forms[head];
  } else {
    const inspected = this.inspectionOf(head);
    if (inspected && inspected.info && Array.isArray(inspected.info.forms)) {
      source = inspected.info.forms;
    }
  }
  let result = null;
  if (Array.isArray(source) && source.length) {
    result = source.map(function (variant) {
      const slots = (variant.slots || []).map(function (slot) {
        return {
          text: slot.text,
          role: slot.role,
          examples: (slot.examples || []).slice(),
        };
      });
      if (variant.repeat === true) slots.repeat = true;
      return slots;
    });
  }
  this.variantCache[head] = result;
  return result;
}

function variantKey(head) {
  const entry = this.sink.entryKey ? this.sink.entryKey() : null;
  return head + "@" + (entry === null || entry === undefined ? "?" : entry);
}

// Whether a slot expects a shape that is recognizable in a half-typed argument. Used
// to let a trailing comma continue into a larger form (`Range[1, |]` -> `Range[min,
// max]`) without stealing the options slot of a completed form whose next slot is a
// free expression (`Solve[x^2 == 1, x, |]`).
function isTypedSlotRole(role) {
  return role === "number" || role === "iterator" || role === "data" || role === "list";
}

function slotMatchScore(slot, argument) {
  const text = String(argument || "").trim();
  if (!text) return 0;
  if (slot.role === "iterator") {
    if (text.charAt(0) !== "{") return -1;
    return iteratorParts(text) === iteratorParts(slot.text) ? 2 : 1;
  }
  if (slot.role === "number") {
    if (/^[+-]?(\d+(\.\d*)?|\.\d+)$/.test(text)) return 2;
    if (text.charAt(0) === "{") return -1;
    return 0;
  }
  if (slot.role === "list" || slot.role === "data") {
    return text.charAt(0) === "{" ? 2 : 0;
  }
  if (slot.role === "symbol") {
    return /^[A-Za-z$`][A-Za-z0-9$`]*$/.test(text) ? 2 : 0;
  }
  return 1;
}

function variantFor(head, args, variants, code, ctx) {
  variants = variants || this.variantsOf(head);
  if (!variants || !variants.length) return null;
  const chosen = this.variantChoice[this.variantKey(head)];
  if (chosen !== undefined && variants[chosen]) {
    const picked = variants[chosen];
    return extendRepeatedVariant.call(this, picked, args, code, ctx) || picked;
  }
  // The variant whose slots the call has reached: the largest one that still fits,
  // else the smallest. `args` is the positional argument count. The option rules were
  // already removed by `positionalArgumentCount`, so they do not pick a variant.
  let best = null;
  let smallest = null;
  for (let i = 0; i < variants.length; i += 1) {
    const size = variants[i].length;
    if (size <= args && (!best || size > best.length)) best = variants[i];
    if (!smallest || size < smallest.length) smallest = variants[i];
  }
  let pool = null;
  if (best) {
    pool = variants.filter(function (variant) {
      return variant.length === best.length;
    });
  } else if (smallest) {
    pool = variants.filter(function (variant) {
      return variant.length === smallest.length;
    });
  }
  if (!pool || !pool.length) return best || smallest;
  if (best && code && ctx && ctx.call && ctx.argIndex >= best.length) {
    const longer = variants.filter(function (variant) {
      return (
        variant.length > best.length &&
        variant[best.length] &&
        isTypedSlotRole(variant[best.length].role)
      );
    });
    if (longer.length) {
      const smallestLonger = Math.min.apply(
        null,
        longer.map(function (variant) {
          return variant.length;
        })
      );
      pool = longer.filter(function (variant) {
        return variant.length === smallestLonger;
      });
    }
  }
  if (pool.length > 1 && code && ctx && ctx.call) {
    let winner = pool[0];
    let bestScore = -Infinity;
    for (let index = 0; index < pool.length; index += 1) {
      const variant = pool[index];
      let score = 0;
      for (let slotIndex = 0; slotIndex < variant.length; slotIndex += 1) {
        const range = callArgumentRange(code, ctx.call.open, slotIndex);
        if (range.missing) break;
        const argument = code.slice(range.start, range.end).trim();
        if (!argument) continue;
        score += slotMatchScore(variant[slotIndex], argument);
      }
      if (score > bestScore) {
        winner = variant;
        bestScore = score;
      }
    }
    return extendRepeatedVariant.call(this, winner, args, code, ctx) || winner;
  }
  const selected = pool[0] || best || smallest;
  return extendRepeatedVariant.call(this, selected, args, code, ctx) || selected;
}

// Extend a form whose trailing iterator slots repeat (flagged from Woxi's open arity
// and lack of options by the docs pipeline) when the call has more arguments than the
// documented form. A trailing comma also gets the next placeholder slot so the
// signature shows that slot before the new iterator is typed.
function extendRepeatedVariant(variant, args, code, ctx) {
  if (!variant || variant.repeat !== true || !code || !ctx || !ctx.call) return null;
  let target = args;
  const activeRange = callArgumentRange(code, ctx.call.open, ctx.argIndex);
  const activeEmpty =
    !activeRange.missing && code.slice(activeRange.start, activeRange.end).trim() === "";
  if (activeEmpty && ctx.argIndex >= variant.length) {
    target = Math.max(target, ctx.argIndex + 1);
  }
  if (target <= variant.length) return null;
  const positional = this.positionalArguments(code, ctx);
  const extended = variant.slice();
  const base = variant[variant.length - 1];
  for (let slotIndex = variant.length; slotIndex < target; slotIndex += 1) {
    const argument = positional[slotIndex] ? positional[slotIndex].text : "";
    const slot = repeatedIteratorSlot(base, argument, extended);
    if (!slot) return null;
    extended.push(slot);
  }
  extended.repeat = true;
  return extended;
}

export function installForms(Assist) {
  Object.assign(Assist.prototype, {
    ensurePrototypes,
    variantsOf,
    variantKey,
    variantFor,
  });
}
