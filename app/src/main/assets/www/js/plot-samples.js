// The samples on their way to something drawable: the engine's base64 little-endian `f64` pairs
// become a `Float64Array` in drawing space (data units, or their logarithm on a log axis).
// `null` when the payload cannot be drawn whole - a series that will not decode, or a color the
// canvas cannot parse - because a curve with a piece missing is worse than no canvas at all.

const BYTES_PER_POINT = 16;
const RGB_MAX = 255;

// `#RRGGBB` or `rgb(r, g, b)` in one comparable form.
function normalizeColor(text) {
  const value = String(text || "")
    .trim()
    .toLowerCase();
  const rgb = /^rgb\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*\)$/.exec(value);
  if (rgb) {
    let hex = "#";
    for (let i = 1; i <= 3; i += 1) {
      const part = Math.max(0, Math.min(RGB_MAX, parseInt(rgb[i], 10))).toString(16);
      hex += part.length === 1 ? "0" + part : part;
    }
    return hex;
  }
  if (/^#[0-9a-f]{6}$/.test(value)) return value;
  return "";
}

function decodeBase64(text) {
  let binary;
  try {
    binary = globalThis.atob(text || "");
  } catch (err) {
    return null;
  }
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i);
  return bytes;
}

// Builds the drawable series from the payload, or null when it cannot be drawn whole.
function build(data) {
  if (!data || data.ok !== true || !data.s || !data.s.length) return null;
  const series = [];
  for (let i = 0; i < data.s.length; i += 1) {
    const raw = data.s[i];
    const color = normalizeColor(raw.c);
    if (!color) return null;
    const bytes = decodeBase64(raw.p);
    if (!bytes || bytes.length % BYTES_PER_POINT !== 0) return null;
    const count = bytes.length / BYTES_PER_POINT;
    if (!count) continue;
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    const points = new Float64Array(count * 2);
    for (let j = 0; j < count; j += 1) {
      const at = j * BYTES_PER_POINT;
      const px = view.getFloat64(at, true);
      const py = view.getFloat64(at + 8, true);
      if (!Number.isFinite(px) || !Number.isFinite(py)) return null;
      points[j * 2] = px;
      points[j * 2 + 1] = py;
    }
    // A parametric or polar curve, and a contour, come back to their first point.
    const closed =
      count > 2 &&
      points[0] === points[(count - 1) * 2] &&
      points[1] === points[(count - 1) * 2 + 1];
    series.push({
      points: points,
      count: count,
      closed: closed,
      color: color,
      width: raw.w,
      opacity: typeof raw.o === "number" ? raw.o : 1,
      dashes: raw.da && raw.da.length ? raw.da : null,
      fill: raw.f
        ? {
            kind: raw.f.k,
            value: raw.f.v,
            to: raw.f.to,
            color: raw.f.c,
            opacity: raw.f.o,
          }
        : null,
      scatter: !!raw.sc,
      marker: raw.m || null,
      markerOpen: !!raw.mo,
      radius: raw.mr > 0 ? raw.mr : 0,
    });
  }
  if (!series.length) return null;
  return { series: series };
}

export { build };
