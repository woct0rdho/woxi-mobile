// Zero-copy binary geometry decoding for interactive 3D scenes.
//
// Rust precomputes center-relative f32 positions, crease-aware snorm8 normals,
// u16/u32 indexed opaque/alpha meshes, deduplicated indexed lines, and compact
// instanced primitive arrays (spheres, cylinders, cones, cuboids, points).
// On little-endian CPUs (ARM64, x86_64) typed arrays view the decoded bytes
// directly with zero DataView loops or JS-array de-indexing.

const IS_LITTLE_ENDIAN = new Uint8Array(new Uint16Array([1]).buffer)[0] === 1;

function decodeBytes(text) {
  if (!text) return new Uint8Array(0);
  const binary = globalThis.atob(text);
  const len = binary.length;
  const bytes = new Uint8Array(len);
  for (let i = 0; i < len; i += 1) bytes[i] = binary.charCodeAt(i);
  return bytes;
}

function decodeF32(text, label) {
  const bytes = decodeBytes(text);
  if (bytes.length % 4 !== 0) throw new Error(`3D ${label} f32 buffer is not 4-byte aligned`);
  if (IS_LITTLE_ENDIAN) {
    return new Float32Array(bytes.buffer, bytes.byteOffset, bytes.byteLength >> 2);
  }
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const out = new Float32Array(bytes.byteLength >> 2);
  for (let i = 0; i < out.length; i += 1) out[i] = view.getFloat32(i * 4, true);
  return out;
}

function decodeIndices(text, idxType) {
  const bytes = decodeBytes(text);
  if (idxType === "u16") {
    if (bytes.length % 2 !== 0) throw new Error("3D u16 index buffer is not 2-byte aligned");
    if (IS_LITTLE_ENDIAN) {
      return new Uint16Array(bytes.buffer, bytes.byteOffset, bytes.byteLength >> 1);
    }
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    const out = new Uint16Array(bytes.byteLength >> 1);
    for (let i = 0; i < out.length; i += 1) out[i] = view.getUint16(i * 2, true);
    return out;
  }
  if (bytes.length % 4 !== 0) throw new Error("3D u32 index buffer is not 4-byte aligned");
  if (IS_LITTLE_ENDIAN) {
    return new Uint32Array(bytes.buffer, bytes.byteOffset, bytes.byteLength >> 2);
  }
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const out = new Uint32Array(bytes.byteLength >> 2);
  for (let i = 0; i < out.length; i += 1) out[i] = view.getUint32(i * 4, true);
  return out;
}

function decodeI8(text) {
  const bytes = decodeBytes(text);
  return new Int8Array(bytes.buffer, bytes.byteOffset, bytes.byteLength);
}

function checkFinite(arr, label) {
  for (let i = 0; i < arr.length; i += 1) {
    if (!Number.isFinite(arr[i])) throw new Error(`3D ${label} contains a non-finite value`);
  }
}

function decodeMeshPart(part) {
  if (!part) return null;
  const positions = decodeF32(part.v, "mesh positions");
  const normals = decodeI8(part.n);
  const indices = decodeIndices(part.i, part.it || "u32");
  if (positions.length % 3 !== 0) throw new Error("3D mesh vertex buffer is not xyz-aligned");
  const vertCount = positions.length / 3;
  if (normals.length !== vertCount * 3) throw new Error("3D normal count does not match vertices");
  if (indices.length % 3 !== 0) throw new Error("3D index buffer is not triangle-aligned");
  checkFinite(positions, "mesh positions");
  for (let i = 0; i < indices.length; i += 1) {
    if (indices[i] >= vertCount) throw new Error("3D mesh index is outside the vertex buffer");
  }
  let colors = null;
  let uniformColor = null;
  if (part.c) {
    colors = decodeBytes(part.c);
    if (colors.length !== vertCount * 4) throw new Error("3D color count does not match vertices");
  } else if (Array.isArray(part.u) && part.u.length === 4) {
    uniformColor = part.u;
  } else {
    throw new Error("3D mesh missing color data");
  }
  return {
    positions,
    normals,
    indices,
    indexType: part.it === "u16" ? "u16" : "u32",
    colors,
    uniformColor,
    count: indices.length,
  };
}

function decodeLinesPart(part) {
  if (!part) return null;
  const positions = decodeF32(part.v, "line positions");
  const indices = decodeIndices(part.i, part.it || "u32");
  if (positions.length % 3 !== 0) throw new Error("3D line vertex buffer is not xyz-aligned");
  const vertCount = positions.length / 3;
  if (indices.length % 2 !== 0) throw new Error("3D line index buffer is not segment-aligned");
  checkFinite(positions, "line positions");
  for (let i = 0; i < indices.length; i += 1) {
    if (indices[i] >= vertCount) throw new Error("3D line index is outside the vertex buffer");
  }
  let colors = null;
  let uniformColor = null;
  if (part.c) {
    colors = decodeBytes(part.c);
    if (colors.length !== vertCount * 4)
      throw new Error("3D line color count does not match vertices");
  } else if (Array.isArray(part.u) && part.u.length === 4) {
    uniformColor = part.u;
  } else {
    throw new Error("3D lines missing color data");
  }
  return {
    positions,
    indices,
    indexType: part.it === "u16" ? "u16" : "u32",
    colors,
    uniformColor,
    count: indices.length,
  };
}

// Splits a packed instance buffer (`floatCount` f32s + 4 u8 RGBA per instance) into
// opaque (`alpha === 255`) and transparent (`alpha < 255`) typed buffers.
function splitInstances(text, floatCount, label) {
  if (!text) return { opaque: null, alpha: null, total: 0 };
  const stride = floatCount * 4 + 4;
  const bytes = decodeBytes(text);
  if (bytes.length % stride !== 0) throw new Error(`3D ${label} instance buffer misaligned`);
  const total = bytes.length / stride;
  if (total === 0) return { opaque: null, alpha: null, total: 0 };

  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  let opaqueCount = 0;
  for (let i = 0; i < total; i += 1) {
    if (bytes[i * stride + floatCount * 4 + 3] === 255) opaqueCount += 1;
  }
  const alphaCount = total - opaqueCount;

  const alloc = (n) =>
    n > 0
      ? { data: new Float32Array(n * floatCount), colors: new Uint8Array(n * 4), count: n }
      : null;
  const opaque = alloc(opaqueCount);
  const alpha = alloc(alphaCount);
  let oi = 0;
  let ai = 0;

  for (let i = 0; i < total; i += 1) {
    const base = i * stride;
    const colBase = base + floatCount * 4;
    const isOpaque = bytes[colBase + 3] === 255;
    const dst = isOpaque ? opaque : alpha;
    const slot = isOpaque ? oi++ : ai++;
    const fOff = slot * floatCount;
    for (let f = 0; f < floatCount; f += 1) {
      const v = view.getFloat32(base + f * 4, true);
      if (!Number.isFinite(v)) throw new Error(`3D ${label} contains non-finite value`);
      dst.data[fOff + f] = v;
    }
    const cOff = slot * 4;
    dst.colors[cOff] = bytes[colBase];
    dst.colors[cOff + 1] = bytes[colBase + 1];
    dst.colors[cOff + 2] = bytes[colBase + 2];
    dst.colors[cOff + 3] = bytes[colBase + 3];
  }
  return { opaque, alpha, total };
}

export function decodeSceneGeometry(payload, { allowEmpty = false } = {}) {
  const opaque = decodeMeshPart(payload.mesh?.opaque);
  const alpha = decodeMeshPart(payload.mesh?.alpha);
  const lines = decodeLinesPart(payload.lines);
  const instRaw = payload.inst || {};
  const spheres = splitInstances(instRaw.spheres, 4, "spheres");
  const cylinders = splitInstances(instRaw.cylinders, 7, "cylinders");
  const cones = splitInstances(instRaw.cones, 7, "cones");
  const cuboids = splitInstances(instRaw.cuboids, 6, "cuboids");
  const points = splitInstances(instRaw.points, 4, "points");

  const hasAny =
    (opaque && opaque.count > 0) ||
    (alpha && alpha.count > 0) ||
    (lines && lines.count > 0) ||
    spheres.total > 0 ||
    cylinders.total > 0 ||
    cones.total > 0 ||
    cuboids.total > 0 ||
    points.total > 0;
  if (!hasAny && !allowEmpty) throw new Error("3D scene has no drawable geometry");

  return {
    opaque,
    alpha,
    lines,
    inst: { spheres, cylinders, cones, cuboids, points },
    hasAlpha:
      Boolean(alpha && alpha.count > 0) ||
      Boolean(spheres.alpha) ||
      Boolean(cylinders.alpha) ||
      Boolean(cones.alpha) ||
      Boolean(cuboids.alpha),
  };
}

export function geometryCounts(decoded) {
  if (!decoded) return { faces: 0, segments: 0, instances: 0 };
  const faces = ((decoded.opaque?.count || 0) + (decoded.alpha?.count || 0)) / 3;
  const segments = (decoded.lines?.count || 0) / 2;
  const inst = decoded.inst || {};
  const instances =
    (inst.spheres?.total || 0) +
    (inst.cylinders?.total || 0) +
    (inst.cones?.total || 0) +
    (inst.cuboids?.total || 0) +
    (inst.points?.total || 0);
  return { faces, segments, instances };
}
