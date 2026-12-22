// Local linear automatic tick generator mirroring Woxi 0.5.0's `AxisTicks::new`
// (`woxi/src/functions/plot.rs` and `plot_axes.rs`). Pinned character-for-character against live
// Woxi output via `tests/plot-ticks.test.js` and `tests/fixtures/ticks.json`.
//
// Only linear automatic axes are synthesized here (log axes use Woxi's 800-line
// `Charting`ScaledTicks` port and remain engine-driven via `plot_view` + `absorb_ticks`).

const MAX_INTERVALS = 8;
const MAX_TICKS = 10000;
const SUPERSCRIPTS = {
  "-": "\u207B",
  "+": "\u207A",
  0: "\u2070",
  1: "\u00B9",
  2: "\u00B2",
  3: "\u00B3",
  4: "\u2074",
  5: "\u2075",
  6: "\u2076",
  7: "\u2077",
  8: "\u2078",
  9: "\u2079",
};

// Smallest `m * 10^k` (`m` in `[1, 2, 5]`) cutting `range` into fewer than `maxIntervals` intervals.
// Mirrors `tick_step_below` in `woxi/src/functions/plot.rs`.
/**
 * @param {number} range
 * @param {number} [maxIntervals]
 * @returns {number}
 */
function tickStepBelow(range, maxIntervals) {
  const limit = maxIntervals === undefined ? MAX_INTERVALS : maxIntervals;
  const span = Math.abs(range);
  if (!Number.isFinite(span) || !(span > 0)) return 1;
  let mag = Math.pow(10, Math.floor(Math.log10(span / limit)));
  const threshold = limit * (1 - 1e-12);
  const mults = [1, 2, 5];
  for (let guard = 0; guard < 64; guard += 1) {
    for (let i = 0; i < mults.length; i += 1) {
      const step = mults[i] * mag;
      if (span / step < threshold) return step;
    }
    mag *= 10;
  }
  return span;
}

// Number of minor subdivisions between consecutive major ticks (`4` for `2 * 10^k`, else `5`).
// Mirrors `minor_tick_divisions` in `woxi/src/functions/plot.rs`.
/**
 * @param {number} major
 * @returns {number}
 */
function minorTickDivisions(major) {
  const mantissa = major / Math.pow(10, Math.floor(Math.log10(Math.abs(major))));
  return Math.abs(mantissa - 2) < 1e-6 ? 4 : 5;
}

function toUnicodeSuperscript(text) {
  let out = "";
  for (let i = 0; i < text.length; i += 1) {
    const ch = text[i];
    out += SUPERSCRIPTS[ch] !== undefined ? SUPERSCRIPTS[ch] : ch;
  }
  return out;
}

function groupDigits(s) {
  const neg = s.startsWith("-");
  const rest = neg ? s.slice(1) : s;
  const dot = rest.indexOf(".");
  const intPart = dot >= 0 ? rest.slice(0, dot) : rest;
  const frac = dot >= 0 ? rest.slice(dot) : "";
  if (intPart.length < 5 || !/^\d+$/.test(intPart) || (frac && !/^\.\d*$/.test(frac))) {
    return s;
  }
  const n = intPart.length;
  const first = n % 3 === 0 ? 3 : n % 3;
  let grouped = (neg ? "-" : "") + intPart.slice(0, first);
  for (let i = first; i < n; i += 3) {
    grouped += "\u2009" + intPart.slice(i, i + 3);
  }
  return grouped + frac;
}

function tickStepDecimals(step) {
  const s = Math.abs(step);
  if (!Number.isFinite(s) || s <= 0) return 0;
  for (let d = 0; d <= 6; d += 1) {
    const scaled = s * Math.pow(10, d);
    if (Math.abs(scaled - Math.round(scaled)) < 1e-6 * Math.max(scaled, 1)) return d;
  }
  return null;
}

function scientificParts(v) {
  let exp = Math.floor(Math.log10(Math.abs(v)));
  let mantissa = v / Math.pow(10, exp);
  if (Math.abs(Math.abs(mantissa) - 10) < 1e-9 || Math.abs(mantissa) > 10) {
    exp += 1;
    mantissa /= 10;
  }
  return [mantissa, exp];
}

function formatScientificTick(v) {
  const parts = scientificParts(v);
  const m = parts[0];
  const exp = parts[1];
  let mantissa;
  if (Math.abs(m - Math.round(m)) < 1e-9) {
    mantissa = String(Math.round(m));
  } else {
    mantissa = m.toFixed(3).replace(/0+$/, "").replace(/\.$/, "");
  }
  return mantissa + "\u00D710" + toUnicodeSuperscript(String(exp));
}

function formatSmallDecimalTick(v) {
  const magnitude = Math.abs(v) * (1 + 1e-9);
  const decimals = Math.max(0, 5 - Math.floor(Math.log10(magnitude)));
  const s = v.toFixed(decimals);
  return s.includes(".") ? s.replace(/0+$/, "").replace(/\.$/, "") : s;
}

function formatTickUngrouped(v) {
  const magnitude = Math.abs(v);
  if (magnitude < 1e6 && Math.abs(v - Math.round(v)) < 1e-9) {
    const r = Math.round(v);
    return String(r === 0 ? 0 : r);
  }
  if (magnitude >= 1e6 || (magnitude > 0 && magnitude < 1e-5)) {
    return formatScientificTick(v);
  }
  return formatSmallDecimalTick(v);
}

function formatTick(v) {
  return groupDigits(formatTickUngrouped(v));
}

// Mirrors `format_tick_with_step` in `woxi/src/functions/plot.rs`.
/**
 * @param {number} v
 * @param {number} step
 * @returns {string}
 */
function formatTickWithStep(v, step) {
  if (Number.isFinite(step) && step !== 0 && Math.abs(step) < 1e-5) {
    if (Math.abs(v) < Math.abs(step) * 1e-6) return "0";
    const snapped = Math.round(v / step) * step;
    const magnitude = Math.abs(snapped);
    if (magnitude >= 1e-5 * (1 - 1e-9) && magnitude < 1e6) {
      return formatSmallDecimalTick(snapped);
    }
    return formatScientificTick(v);
  }
  const decimals = tickStepDecimals(step);
  if (decimals === null || decimals === 0) return formatTick(v);
  const magnitude = Math.abs(v);
  const effectivelyZero = magnitude < Math.abs(step) * 1e-6;
  if (magnitude >= 1e6 || (!effectivelyZero && magnitude < 1e-5)) {
    return formatTick(v);
  }
  return groupDigits((effectivelyZero ? 0 : v).toFixed(decimals));
}

function padDecimalLabel(label, decimals) {
  const dot = label.indexOf(".");
  const have = dot >= 0 ? label.length - dot - 1 : 0;
  if (have >= decimals) return label;
  return (dot < 0 ? label + "." : label) + "0".repeat(decimals - have);
}

function padScientificMantissa(label, decimals) {
  const idx = label.indexOf("\u00D7");
  if (idx < 0) return label;
  return padDecimalLabel(label.slice(0, idx), decimals) + label.slice(idx);
}

// Computes Woxi's exact automatic linear major and minor ticks for `[min, max]`.
/**
 * @param {number} min
 * @param {number} max
 * @param {number} [maxIntervals]
 * @returns {{ majors: { v: number, t: string }[], minors: number[], step: number }}
 */
function linearAutoTicks(min, max, maxIntervals) {
  const empty = { majors: [], minors: [], step: 0 };
  if (!Number.isFinite(min) || !Number.isFinite(max) || max <= min) return empty;
  const major = tickStepBelow(max - min, maxIntervals === undefined ? MAX_INTERVALS : maxIntervals);
  if (!Number.isFinite(major) || !(major > 0)) return empty;
  const divisions = minorTickDivisions(major);
  const minor = major / divisions;
  const first = Math.ceil(min / minor - 1e-9);
  const last = Math.floor(max / minor + 1e-9);
  if (!Number.isFinite(first) || !Number.isFinite(last) || last - first > MAX_TICKS) return empty;

  const rawMajors = [];
  const minors = [];
  for (let i = first; i <= last; i += 1) {
    const v = i * minor;
    const mod = ((i % divisions) + divisions) % divisions;
    if (mod === 0) {
      rawMajors.push(Math.abs(v) < minor * 1e-6 ? 0 : v);
    } else {
      minors.push(v);
    }
  }

  // Base label per major + shared decimal / scientific-mantissa widths.
  const fine = Math.abs(major) < 1e-5;
  let maxDec = -1;
  let maxSci = -1;
  const baseLabels = new Array(rawMajors.length);
  for (let i = 0; i < rawMajors.length; i += 1) {
    const label = formatTickWithStep(rawMajors[i], major);
    baseLabels[i] = label;
    const times = label.indexOf("\u00D7");
    if (times >= 0) {
      const m = label.slice(0, times);
      const dot = m.indexOf(".");
      const frac = dot >= 0 ? m.length - dot - 1 : 0;
      if (frac > maxSci) maxSci = frac;
    } else if (fine) {
      const dot = label.indexOf(".");
      if (dot >= 0) {
        const frac = label.length - dot - 1;
        if (frac > maxDec) maxDec = frac;
      }
    }
  }

  const majors = new Array(rawMajors.length);
  for (let i = 0; i < rawMajors.length; i += 1) {
    let label = baseLabels[i];
    if (fine && !label.includes("\u00D7") && maxDec > 0) {
      label = padDecimalLabel(label, maxDec);
    } else if (maxSci > 0) {
      label = padScientificMantissa(label, maxSci);
    }
    majors[i] = { v: rawMajors[i], t: label };
  }
  return { majors: majors, minors: minors, step: major };
}

export { formatTickWithStep, linearAutoTicks, minorTickDivisions, tickStepBelow };
