// The caret's context: which call it is in, which variant applies, whether the slot is
// an option/iterator/signature, and the option names already used by the call. This is
// the decision core. `contextFor` is the one function that chooses a bar state.

import {
  callArgumentRange,
  matchForward,
  optionNamesInCall,
  optionRuleAt,
  optionRuleName,
  prefixSpan,
  scanContext,
} from "./assist-scan.js";
import { remainingArgument } from "./assist-shared.js";
import { curatedOptions } from "./prototypes.js";

// With an open-ended arity, Woxi only says where the required arguments end, not
// where the options begin. Require this many arguments before an empty argument is
// read as an option slot. Generated forms and an explicit option prefix stay precise.
const MIN_ARGS_BEFORE_OPTIONS = 3;

// Whether an argument index is past a call's declared arguments. A finite maximum is
// exact. An open-ended arity only says where the required arguments end, not where the
// options begin (DSolve accepts one or more equations, then two positional arguments), so
// be conservative there. Generated forms and an option prefix remain the precise paths.
// A head with no declared arity must also have at least a few arguments before an empty
// argument is read as an option slot.
function afterDeclaredArguments(arity, argIndex) {
  if (!arity) return argIndex >= MIN_ARGS_BEFORE_OPTIONS;
  const min = arity[0];
  const max = arity[1];
  if (max === null || max === undefined) {
    return argIndex >= Math.max(min, MIN_ARGS_BEFORE_OPTIONS);
  }
  return argIndex >= max;
}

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
// signature can be navigated before the new iterator is typed.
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

// The positional arguments of the whole call, ignoring option rules and empty
// arguments. Counting only the arguments before the caret misread a complete
// multi-argument call when the caret was in an earlier argument: `Table[i + j,
// {i, 1, 2}, {j, 1, 3}]` with the caret in the body looked like a two-argument form.
function positionalArguments(code, ctx) {
  if (!ctx.call) return [];
  const inspected = this.inspectionOf(ctx.head);
  const names = inspected ? inspected.optionNames : null;
  const args = [];
  for (let index = 0; ; index += 1) {
    const range = callArgumentRange(code, ctx.call.open, index);
    if (range.missing) break;
    const argument = code.slice(range.start, range.end).trim();
    if (!argument) continue;
    const rule = optionRuleName(argument);
    if (rule && (names ? names.has(rule) : /^[A-Z]/.test(rule))) continue;
    args.push({ index: index, text: argument });
  }
  return args;
}

// The number of positional arguments in the call the caret is in, ignoring the option
// rules and empty arguments. Variant choice must not let an option turn a two-argument
// form into a larger overload (`Solve[x^2 == 1, x, |]` is the options slot, not the
// three-argument `domain` form).
function positionalArgumentCount(code, ctx) {
  return positionalArguments.call(this, code, ctx).length;
}

// The call whose options are being typed, when the caret's argument is only an option
// prefix: the completion ranks that call's options first, and the ones the call already
// names below the ones it does not. `optionsInCall` is the same reader the options row
// uses to avoid offering an option twice.
function optionsContext(info, read) {
  if (!info.optionPrefix || !info.ctx.head || !info.ctx.call) return null;
  // Sorted so the same call always makes the same request (and cache key).
  const used = Object.keys(this.optionsInCall(read.code, info.ctx)).sort();
  return { head: info.ctx.head, used: used };
}

// Options already written in the call, so the chips do not offer them twice.
function optionsInCall(code, ctx) {
  return ctx.call ? optionNamesInCall(code, ctx.call.open) : {};
}

// The one place that decides which state the bar should be in. `refresh` fills that state
// with requests, `refreshBar` refills it from what is already cached (a warning that arrives
// later must not turn an iterator row or an option row back into the bare signature), and a
// late answer is only applied while the context still asks for it.
//
// The order is the priority: a name being typed is always a completion (`Fra` in a call's
// options slot is the symbol, not a row of options), then an argument that is only an
// option prefix is the options slot, then an empty iterator `{}`, then the signature.
function contextFor(read) {
  const code = read.code;
  const caret = read.caret;
  const ctx = scanContext(code, caret);
  const span = prefixSpan(code, caret);
  const variant = this.variantFor(
    ctx.head,
    this.positionalArgumentCount(code, ctx),
    null,
    code,
    ctx
  );
  const past = !!(ctx.head && variant && ctx.argIndex >= variant.length);
  const slot =
    ctx.head && variant && !past ? variant[Math.min(ctx.argIndex, variant.length - 1)] : null;
  const argStart = ctx.call ? ctx.call.argStart : 0;
  // The iterator row is only for the iterator slot's own empty pair. A filled pair, an
  // empty `{}` at the start of a filled iterator, or an empty list nested inside one is
  // an argument being edited, not a slot waiting for a value.
  const open = ctx.open && ctx.open.ch === "{" ? ctx.open.open : -1;
  const close = open >= 0 ? matchForward(code, open) : -1;
  const iterator =
    slot &&
    slot.role === "iterator" &&
    (slot.examples || []).length > 0 &&
    close >= 0 &&
    code.slice(argStart, open).trim() === "" &&
    code.slice(open + 1, close).trim() === "" &&
    /^\s*(?:[,\]]|$)/.test(code.slice(close + 1))
      ? slot
      : null;
  const argument = ctx.call ? code.slice(argStart, caret) : "";
  // A rule at the start of the current argument is a value position, not another
  // option: `Frame -> {1, |}` must not fall through to the options row. A member of
  // the value can still be a name (`Frame -> T` completes), but a delimiter, a sign
  // or a number means the caret is editing a value, so the bar stays idle.
  const rule = ctx.call ? optionRuleAt(code, ctx.call.open, caret, ctx) : null;
  const callOptions = ctx.head ? this.optionsOf(ctx.head) : null;
  const curatedCallOptions = ctx.head ? curatedOptions(ctx.head) : [];
  const declaresOptions = !!((callOptions && callOptions.length) || curatedCallOptions.length);
  // Generated forms are the normal source of an options position. A head without one can
  // still declare options. Its arity and defaults are fetched by `ensureCallMeta`.
  const metaOptions = !!(
    !variant &&
    ctx.head &&
    declaresOptions &&
    afterDeclaredArguments(this.callArityOf(ctx.head), ctx.argIndex)
  );
  const inOptions = !!(past || (slot && slot.role === "options") || metaOptions);
  const prefixOffset = span.start - argStart;
  const beforePrefix = prefixOffset >= 0 ? argument.slice(0, prefixOffset) : argument;
  // An options row belongs to an argument that only holds the option name being typed
  // (or nothing). `Plot[..., 1 + |]` is an expression in the options position, not a
  // new option, and a numeric literal is not an option prefix either. The rest of the
  // argument matters too: a caret at the start of an existing option (`|Frame -> True`)
  // or of a value (`|1`) is not the empty options slot. `identifierEnd` skips the rest
  // of the name being typed. `argumentEnd` stops at this argument's comma or bracket.
  const optionStart =
    inOptions &&
    !rule &&
    beforePrefix.trim() === "" &&
    (span.text === "" || /^[A-Za-z$`]/.test(span.text));
  const optionPrefix = optionStart && remainingArgument(code, caret, ctx, span.text) === "";
  let state = "idle";
  if (ctx.inString || ctx.commentDepth > 0) state = "idle";
  else if (rule) {
    if (rule.value.trim() === "") state = "value";
    else state = /^[A-Za-z$`]/.test(span.text) ? "candidates" : "idle";
  } else if (/(?:->|:>)\s*$/.test(code.slice(0, caret))) state = "idle";
  else if (/^[A-Za-z$`]/.test(span.text)) state = "candidates";
  else if (optionPrefix) state = "options";
  else if (iterator) state = "iterator";
  else if (ctx.head && variant) state = "signature";
  return {
    ctx: ctx,
    span: span,
    variant: variant,
    optionPrefix: optionPrefix,
    iterator: iterator,
    ruleOption: rule ? rule.option : "",
    state: state,
  };
}

export function installContext(Assist) {
  Object.assign(Assist.prototype, {
    ensurePrototypes,
    variantsOf,
    variantKey,
    variantFor,
    positionalArguments,
    positionalArgumentCount,
    optionsContext,
    optionsInCall,
    contextFor,
  });
}
