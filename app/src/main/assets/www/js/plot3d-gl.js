// Shared offscreen WebGL2 renderer engine for all 3D plots on the page.
//
// Why one shared context instead of one per card:
// - Android WebView enforces an 8-context WebGL cap. Dedicated contexts caused older
//   3D cells to be evicted and vanish (`display: none`).
// - One offscreen WebGL2 canvas blitted into each card's 2D canvas via GPU-to-GPU
//   `ctx2d.drawImage(glCanvas, ...)` supports unlimited 3D plots with minimal VRAM.
//
// GPU features:
// - `precision highp float;` across all shaders (avoids FP16 boundary clip flicker on Adreno/Mali).
// - Homogeneous perspective projection (`gl_Position.w = distanceToEye`) for true
//   perspective-correct interpolation and hardware near-plane clipping under 20x zoom.
// - `gl.polygonOffset` on surfaces (replaces brittle NDC depth bias).
// - Exact Woxi multi-light Blinn-Phong shader (up to 6 directional lights + ambient + spec + glow).
// - GPU instancing (`drawElementsInstanced`) for Spheres, Cylinders, Cones, Cuboids, and Points.
// - Weighted Blended Order-Independent Transparency (WBOIT, McGuire & Bavoil 2013) with
//   `OES_draw_buffers_indexed` MRT fast path, WebGL2-core 2-pass fallback, and standard alpha fallback.

import { depthRange } from "./plot3d-maths.js";

const MAX_GPU_SCENES = 16;
const MAX_LIGHTS = 6;
const VIEW_CLIP_EPSILON = 1.0001;

// Shared GLSL snippets

const PROJECTION_UNIFORMS = `
uniform vec3 uRight;
uniform vec3 uUp;
uniform vec3 uToward;
uniform vec3 uRelLow;
uniform vec3 uRelSpan;
uniform vec3 uBox;
uniform vec2 uScale;
uniform float uDist;
uniform float uPerspective;
uniform float uNear;
uniform float uFar;
uniform vec2 uCenterShift;

vec4 projectBoxPoint(vec3 p) {
  float sx = dot(p, uRight) - uCenterShift.x;
  float sy = dot(p, uUp) - uCenterShift.y;
  float d = dot(p, uToward);
  float distEye = uDist - d;
  if (uPerspective > 0.5) {
    float zClip = ((uFar + uNear) * distEye - 2.0 * uFar * uNear) / max(uFar - uNear, 1e-6);
    return vec4(sx * uDist / uScale.x, sy * uDist / uScale.y, zClip, distEye);
  }
  float zNdc = (distEye - uNear) / max(uFar - uNear, 1e-6) * 2.0 - 1.0;
  return vec4(sx / uScale.x, sy / uScale.y, zNdc, 1.0);
}
`;

const LIGHTING_FRAGMENT_COMMON = `
precision highp float;
in vec3 vNormal;
in vec4 vColor;
in vec3 vUnit;
in float vClip;
in float vDepthEye;

uniform vec3 uToward;
uniform vec3 uAmbient;
uniform int uLightCount;
uniform vec3 uLightDir[${MAX_LIGHTS}];
uniform vec3 uLightColor[${MAX_LIGHTS}];
uniform vec3 uSpecColor;
uniform float uSpecExp;
uniform vec3 uGlow;
uniform float uDist;
uniform int uPass; // 0 = opaque, 1 = wboit MRT, 2 = wboit accum only, 3 = wboit reveal only

layout(location = 0) out vec4 outColor0;
layout(location = 1) out vec4 outColor1;

vec3 shadeTwoSided(vec3 baseRgb, vec3 rawN) {
  vec3 n = length(rawN) > 1e-6 ? normalize(rawN) : vec3(0.0, 0.0, 1.0);
  if (dot(n, uToward) < 0.0) n = -n;
  vec3 lit = uGlow + uAmbient * baseRgb;
  for (int i = 0; i < ${MAX_LIGHTS}; i++) {
    if (i >= uLightCount) break;
    vec3 l = uLightDir[i];
    float ndl = dot(n, l);
    if (ndl > 0.0) {
      vec3 contrib = baseRgb * ndl;
      if (uSpecExp > 0.0) {
        vec3 h = normalize(l + uToward);
        float ndh = max(dot(n, h), 0.0);
        contrib += uSpecColor * pow(ndh, uSpecExp);
      }
      lit += uLightColor[i] * contrib;
    }
  }
  return clamp(lit, 0.0, 1.0);
}

void emitFragment(vec4 color) {
  if (uPass == 0) {
    outColor0 = color;
    return;
  }
  float zNorm = clamp(vDepthEye / max(uDist * 2.0, 1e-4), 0.01, 2.0);
  float w = color.a * clamp(0.03 / (1e-5 + pow(zNorm, 4.0)), 1e-2, 3e3);
  if (uPass == 1) {
    outColor0 = vec4(color.rgb * color.a * w, color.a * w);
    outColor1 = vec4(color.a, 0.0, 0.0, 1.0);
  } else if (uPass == 2) {
    outColor0 = vec4(color.rgb * color.a * w, color.a * w);
  } else {
    outColor0 = vec4(color.a, 0.0, 0.0, 1.0);
  }
}

void main() {
  if (vClip > 0.5 && any(greaterThan(abs(vUnit), vec3(${VIEW_CLIP_EPSILON})))) discard;
  vec3 rgb = shadeTwoSided(vColor.rgb, vNormal);
  emitFragment(vec4(rgb, vColor.a));
}
`;

// 1. Indexed Surface Mesh Program
const MESH_VS = `#version 300 es
precision highp float;
layout(location = 0) in vec3 aPos;
layout(location = 1) in vec3 aNormal;
layout(location = 2) in vec4 aColor;
uniform float uHasColor;
uniform vec4 uUniformColor;
${PROJECTION_UNIFORMS}
out vec3 vNormal;
out vec4 vColor;
out vec3 vUnit;
out float vClip;
out float vDepthEye;
void main() {
  vec3 unit = (aPos - uRelLow) / max(uRelSpan, vec3(1e-20)) * 2.0 - 1.0;
  vec3 p = unit * uBox;
  gl_Position = projectBoxPoint(p);
  vNormal = aNormal;
  vColor = uHasColor > 0.5 ? aColor : uUniformColor;
  vUnit = unit;
  vClip = 1.0;
  vDepthEye = uDist - dot(p, uToward);
}`;

// 2. Instanced Sphere Program (unit sphere scaled by data radius)
const SPHERE_VS = `#version 300 es
precision highp float;
layout(location = 0) in vec3 aUnitPos;
layout(location = 1) in vec3 aUnitNorm;
layout(location = 2) in vec4 aInstPosRad; // local center xyz + data radius r
layout(location = 3) in vec4 aInstColor;
uniform vec3 uDataScale;
${PROJECTION_UNIFORMS}
out vec3 vNormal;
out vec4 vColor;
out vec3 vUnit;
out float vClip;
out float vDepthEye;
void main() {
  vec3 localPos = aInstPosRad.xyz + aUnitPos * (aInstPosRad.w / max(uDataScale, vec3(1e-30)));
  vec3 unit = (localPos - uRelLow) / max(uRelSpan, vec3(1e-20)) * 2.0 - 1.0;
  vec3 p = unit * uBox;
  vec3 boxScale = (2.0 * uBox) / max(uRelSpan * uDataScale, vec3(1e-30));
  gl_Position = projectBoxPoint(p);
  vNormal = normalize(aUnitNorm / max(boxScale, vec3(1e-12)));
  vColor = aInstColor;
  vUnit = unit;
  vClip = 1.0;
  vDepthEye = uDist - dot(p, uToward);
}`;

// 3. Instanced Cylinder / Cone Program (builds data-space orthonormal frame in VS)
const SEGMENT_VS = `#version 300 es
precision highp float;
layout(location = 0) in vec3 aUnitPos;  // x,y in [-1,1], z in [0,1]
layout(location = 1) in vec3 aUnitNorm;
layout(location = 2) in vec3 aInstA;
layout(location = 3) in vec3 aInstB;
layout(location = 4) in float aInstRad;
layout(location = 5) in vec4 aInstColor;
uniform vec3 uDataScale;
${PROJECTION_UNIFORMS}
out vec3 vNormal;
out vec4 vColor;
out vec3 vUnit;
out float vClip;
out float vDepthEye;
void main() {
  vec3 aData = aInstA * uDataScale;
  vec3 bData = aInstB * uDataScale;
  vec3 axis = bData - aData;
  float len = length(axis);
  vec3 w = len > 1e-12 ? axis / len : vec3(0.0, 0.0, 1.0);
  vec3 ref = abs(w.z) < 0.9 ? vec3(0.0, 0.0, 1.0) : vec3(1.0, 0.0, 0.0);
  vec3 u = normalize(cross(ref, w));
  vec3 v = cross(w, u);
  vec3 posData = mix(aData, bData, aUnitPos.z) + (u * aUnitPos.x + v * aUnitPos.y) * aInstRad;
  vec3 localPos = posData / max(uDataScale, vec3(1e-30));
  vec3 unit = (localPos - uRelLow) / max(uRelSpan, vec3(1e-20)) * 2.0 - 1.0;
  vec3 p = unit * uBox;
  vec3 nData = u * aUnitNorm.x + v * aUnitNorm.y + w * aUnitNorm.z;
  vec3 boxScale = (2.0 * uBox) / max(uRelSpan * uDataScale, vec3(1e-30));
  gl_Position = projectBoxPoint(p);
  vNormal = normalize(nData / max(boxScale, vec3(1e-12)));
  vColor = aInstColor;
  vUnit = unit;
  vClip = 1.0;
  vDepthEye = uDist - dot(p, uToward);
}`;

// 4. Instanced Cuboid Program
const CUBOID_VS = `#version 300 es
precision highp float;
layout(location = 0) in vec3 aUnitPos; // in [0, 1]^3
layout(location = 1) in vec3 aUnitNorm;
layout(location = 2) in vec3 aInstMin;
layout(location = 3) in vec3 aInstMax;
layout(location = 4) in vec4 aInstColor;
${PROJECTION_UNIFORMS}
out vec3 vNormal;
out vec4 vColor;
out vec3 vUnit;
out float vClip;
out float vDepthEye;
void main() {
  vec3 localPos = mix(aInstMin, aInstMax, aUnitPos);
  vec3 unit = (localPos - uRelLow) / max(uRelSpan, vec3(1e-20)) * 2.0 - 1.0;
  vec3 p = unit * uBox;
  gl_Position = projectBoxPoint(p);
  vNormal = aUnitNorm;
  vColor = aInstColor;
  vUnit = unit;
  vClip = 1.0;
  vDepthEye = uDist - dot(p, uToward);
}`;

// 5. Unlit Line Program (no dummy normals!)
const LINE_VS = `#version 300 es
precision highp float;
layout(location = 0) in vec3 aPos;
layout(location = 1) in vec4 aColor;
uniform float uData;
uniform float uHasColor;
uniform vec4 uUniformColor;
${PROJECTION_UNIFORMS}
out vec4 vColor;
out vec3 vUnit;
out float vClip;
void main() {
  vec3 p = aPos;
  vec3 unit = vec3(0.0);
  if (uData > 0.5) {
    unit = (aPos - uRelLow) / max(uRelSpan, vec3(1e-20)) * 2.0 - 1.0;
    p = unit * uBox;
  }
  gl_Position = projectBoxPoint(p);
  vColor = uHasColor > 0.5 ? aColor : uUniformColor;
  vUnit = unit;
  vClip = uData;
}`;

const LINE_FS = `#version 300 es
precision highp float;
in vec4 vColor;
in vec3 vUnit;
in float vClip;
out vec4 fragColor;
void main() {
  if (vClip > 0.5 && any(greaterThan(abs(vUnit), vec3(${VIEW_CLIP_EPSILON})))) discard;
  fragColor = vColor;
}`;

// 6. Anti-aliased 3D Point Discs (`ListPointPlot3D`, `Graphics3D[Point[...]]`)
const POINT_VS = `#version 300 es
precision highp float;
layout(location = 0) in vec4 aPosSize;
layout(location = 1) in vec4 aColor;
uniform float uDpr;
${PROJECTION_UNIFORMS}
out vec4 vColor;
out vec3 vUnit;
void main() {
  vec3 unit = (aPosSize.xyz - uRelLow) / max(uRelSpan, vec3(1e-20)) * 2.0 - 1.0;
  vec3 p = unit * uBox;
  gl_Position = projectBoxPoint(p);
  gl_PointSize = aPosSize.w * uDpr;
  vColor = aColor;
  vUnit = unit;
}`;

const POINT_FS = `#version 300 es
precision highp float;
in vec4 vColor;
in vec3 vUnit;
out vec4 fragColor;
void main() {
  if (any(greaterThan(abs(vUnit), vec3(${VIEW_CLIP_EPSILON})))) discard;
  vec2 c = gl_PointCoord * 2.0 - 1.0;
  float r2 = dot(c, c);
  if (r2 > 1.0) discard;
  float aa = smoothstep(1.0, 0.72, r2);
  // Subtle spherical highlight on 3D dots so overlapping points remain readable.
  float shade = 0.72 + 0.28 * sqrt(max(0.0, 1.0 - r2));
  fragColor = vec4(vColor.rgb * shade, vColor.a * aa);
}`;

// 7. WBOIT Fullscreen Composite Pass
const COMPOSITE_VS = `#version 300 es
precision highp float;
out vec2 vUv;
void main() {
  vec2 pos = vec2((gl_VertexID == 1) ? 3.0 : -1.0, (gl_VertexID == 2) ? 3.0 : -1.0);
  vUv = pos * 0.5 + 0.5;
  gl_Position = vec4(pos, 0.0, 1.0);
}`;

const COMPOSITE_FS = `#version 300 es
precision highp float;
in vec2 vUv;
uniform sampler2D uAccum;
uniform sampler2D uReveal;
out vec4 fragColor;
void main() {
  float reveal = texture(uReveal, vUv).r;
  if (reveal >= 0.9999) discard;
  vec4 accum = texture(uAccum, vUv);
  vec3 avg = accum.rgb / max(accum.a, 1e-5);
  fragColor = vec4(avg, 1.0 - reveal);
}`;

const COPY_FS = `#version 300 es
precision highp float;
in vec2 vUv;
uniform sampler2D uTex;
out vec4 fragColor;
void main() {
  fragColor = texture(uTex, vUv);
}`;

// Unit Primitive Mesh Generators (built once per WebGL2 context)

function buildUnitSphere(stacks = 14, slices = 22) {
  const pos = [];
  const norm = [];
  const idx = [];
  for (let i = 0; i <= stacks; i += 1) {
    const phi = (Math.PI * i) / stacks;
    const sp = Math.sin(phi);
    const cp = Math.cos(phi);
    for (let j = 0; j <= slices; j += 1) {
      const theta = (2 * Math.PI * j) / slices;
      const x = sp * Math.cos(theta);
      const y = sp * Math.sin(theta);
      const z = cp;
      pos.push(x, y, z);
      norm.push(x, y, z);
    }
  }
  const ring = slices + 1;
  for (let i = 0; i < stacks; i += 1) {
    for (let j = 0; j < slices; j += 1) {
      const a = i * ring + j;
      const b = a + ring;
      idx.push(a, b, a + 1, a + 1, b, b + 1);
    }
  }
  return {
    positions: new Float32Array(pos),
    normals: new Float32Array(norm),
    indices: new Uint16Array(idx),
  };
}

function buildUnitCylinder(sides = 20) {
  const pos = [];
  const norm = [];
  const idx = [];
  // Side wall: z in [0, 1]
  for (let i = 0; i <= sides; i += 1) {
    const t = (2 * Math.PI * i) / sides;
    const c = Math.cos(t);
    const s = Math.sin(t);
    pos.push(c, s, 0, c, s, 1);
    norm.push(c, s, 0, c, s, 0);
  }
  for (let i = 0; i < sides; i += 1) {
    const a = i * 2;
    idx.push(a, a + 2, a + 1, a + 1, a + 2, a + 3);
  }
  // Bottom cap (z = 0) and top cap (z = 1)
  const addCap = (z, nz) => {
    const center = pos.length / 3;
    pos.push(0, 0, z);
    norm.push(0, 0, nz);
    const start = pos.length / 3;
    for (let i = 0; i <= sides; i += 1) {
      const t = (2 * Math.PI * i) / sides;
      pos.push(Math.cos(t), Math.sin(t), z);
      norm.push(0, 0, nz);
    }
    for (let i = 0; i < sides; i += 1) {
      if (nz > 0) idx.push(center, start + i, start + i + 1);
      else idx.push(center, start + i + 1, start + i);
    }
  };
  addCap(0, -1);
  addCap(1, 1);
  return {
    positions: new Float32Array(pos),
    normals: new Float32Array(norm),
    indices: new Uint16Array(idx),
  };
}

function buildUnitCone(sides = 20) {
  const pos = [];
  const norm = [];
  const idx = [];
  // Sloped cone side: radius 1 at z=0 tapering to apex (0,0,1)
  const slope = Math.SQRT1_2;
  for (let i = 0; i < sides; i += 1) {
    const t0 = (2 * Math.PI * i) / sides;
    const t1 = (2 * Math.PI * (i + 1)) / sides;
    const tm = 0.5 * (t0 + t1);
    const base = pos.length / 3;
    pos.push(Math.cos(t0), Math.sin(t0), 0, Math.cos(t1), Math.sin(t1), 0, 0, 0, 1);
    norm.push(
      Math.cos(t0) * slope,
      Math.sin(t0) * slope,
      slope,
      Math.cos(t1) * slope,
      Math.sin(t1) * slope,
      slope,
      Math.cos(tm) * slope,
      Math.sin(tm) * slope,
      slope
    );
    idx.push(base, base + 1, base + 2);
  }
  // Base cap at z = 0
  const center = pos.length / 3;
  pos.push(0, 0, 0);
  norm.push(0, 0, -1);
  const start = pos.length / 3;
  for (let i = 0; i <= sides; i += 1) {
    const t = (2 * Math.PI * i) / sides;
    pos.push(Math.cos(t), Math.sin(t), 0);
    norm.push(0, 0, -1);
  }
  for (let i = 0; i < sides; i += 1) idx.push(center, start + i + 1, start + i);
  return {
    positions: new Float32Array(pos),
    normals: new Float32Array(norm),
    indices: new Uint16Array(idx),
  };
}

function buildUnitCuboid() {
  // 6 faces x 4 vertices with crisp flat face normals in [0, 1]^3.
  const faces = [
    {
      n: [0, 0, -1],
      v: [
        [0, 0, 0],
        [0, 1, 0],
        [1, 1, 0],
        [1, 0, 0],
      ],
    },
    {
      n: [0, 0, 1],
      v: [
        [0, 0, 1],
        [1, 0, 1],
        [1, 1, 1],
        [0, 1, 1],
      ],
    },
    {
      n: [0, -1, 0],
      v: [
        [0, 0, 0],
        [1, 0, 0],
        [1, 0, 1],
        [0, 0, 1],
      ],
    },
    {
      n: [0, 1, 0],
      v: [
        [0, 1, 0],
        [0, 1, 1],
        [1, 1, 1],
        [1, 1, 0],
      ],
    },
    {
      n: [-1, 0, 0],
      v: [
        [0, 0, 0],
        [0, 0, 1],
        [0, 1, 1],
        [0, 1, 0],
      ],
    },
    {
      n: [1, 0, 0],
      v: [
        [1, 0, 0],
        [1, 1, 0],
        [1, 1, 1],
        [1, 0, 1],
      ],
    },
  ];
  const pos = [];
  const norm = [];
  const idx = [];
  for (const f of faces) {
    const base = pos.length / 3;
    for (const p of f.v) {
      pos.push(p[0], p[1], p[2]);
      norm.push(f.n[0], f.n[1], f.n[2]);
    }
    idx.push(base, base + 1, base + 2, base, base + 2, base + 3);
  }
  return {
    positions: new Float32Array(pos),
    normals: new Float32Array(norm),
    indices: new Uint16Array(idx),
  };
}

function compileShader(gl, type, src) {
  const sh = gl.createShader(type);
  gl.shaderSource(sh, src);
  gl.compileShader(sh);
  if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) {
    const log = gl.getShaderInfoLog(sh);
    gl.deleteShader(sh);
    throw new Error(log || "3D shader compile failed");
  }
  return sh;
}

function linkProgram(gl, vsSrc, fsSrc) {
  const prog = gl.createProgram();
  const vs = compileShader(gl, gl.VERTEX_SHADER, vsSrc);
  const fs = compileShader(gl, gl.FRAGMENT_SHADER, fsSrc);
  gl.attachShader(prog, vs);
  gl.attachShader(prog, fs);
  gl.linkProgram(prog);
  gl.deleteShader(vs);
  gl.deleteShader(fs);
  if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
    const log = gl.getProgramInfoLog(prog);
    gl.deleteProgram(prog);
    throw new Error(log || "3D shader link failed");
  }
  const u = {};
  const count = gl.getProgramParameter(prog, gl.ACTIVE_UNIFORMS);
  for (let i = 0; i < count; i += 1) {
    const info = gl.getActiveUniform(prog, i);
    if (!info) continue;
    const baseName = info.name.replace(/\[0\]$/, "");
    u[baseName] = gl.getUniformLocation(prog, baseName);
  }
  return { prog, u };
}

function makeBuffer(gl, target, data, usage = gl.STATIC_DRAW) {
  const buf = gl.createBuffer();
  gl.bindBuffer(target, buf);
  gl.bufferData(target, data, usage);
  return buf;
}

function uploadUnit(gl, unit) {
  return {
    pos: makeBuffer(gl, gl.ARRAY_BUFFER, unit.positions),
    norm: makeBuffer(gl, gl.ARRAY_BUFFER, unit.normals),
    idx: makeBuffer(gl, gl.ELEMENT_ARRAY_BUFFER, unit.indices),
    count: unit.indices.length,
  };
}

function deleteUnit(gl, u) {
  if (!u) return;
  gl.deleteBuffer(u.pos);
  gl.deleteBuffer(u.norm);
  gl.deleteBuffer(u.idx);
}

// Shared WebGL2 Renderer Singleton

class SharedGL3D {
  constructor() {
    this.canvas = null;
    this.gl = null;
    this.lost = false;
    this.progs = null;
    this.units = null;
    this.wboit = null;
    this.emptyVao = null;
    this.scratchLineBuf = null;
    this.scratchLineVao = null;
    // LRU Map<sceneKey, GpuScene>
    this.cache = new Map();
    this.listeners = new Set();
  }

  onRestore(fn) {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  ensureContext() {
    if (this.gl && !this.lost) return this.gl;
    if (!this.canvas) {
      if (typeof document === "undefined") return null;
      this.canvas = document.createElement("canvas");
      this.canvas.addEventListener("webglcontextlost", (e) => {
        e.preventDefault();
        this.lost = true;
        this.gl = null;
        this.cache.clear();
        this.wboit = null;
      });
      this.canvas.addEventListener("webglcontextrestored", () => {
        this.lost = false;
        try {
          this.initGL();
          for (const fn of this.listeners) fn();
        } catch (err) {
          console.warn("3D shared WebGL restore failed", err);
        }
      });
    }
    this.initGL();
    return this.gl;
  }

  initGL() {
    const gl = this.canvas.getContext("webgl2", {
      antialias: true,
      alpha: true,
      depth: true,
      premultipliedAlpha: true,
      preserveDrawingBuffer: false,
    });
    if (!gl) throw new Error("3D plots require WebGL2");
    this.gl = gl;
    this.lost = false;
    this.extFloat = gl.getExtension("EXT_color_buffer_float");
    this.extHalfFloat = gl.getExtension("EXT_color_buffer_half_float");
    this.extIndexedBlend = gl.getExtension("OES_draw_buffers_indexed");
    this.canWboit = Boolean(this.extFloat || this.extHalfFloat);

    const litFs = `#version 300 es\n${LIGHTING_FRAGMENT_COMMON}`;
    this.progs = {
      mesh: linkProgram(gl, MESH_VS, litFs),
      sphere: linkProgram(gl, SPHERE_VS, litFs),
      segment: linkProgram(gl, SEGMENT_VS, litFs),
      cuboid: linkProgram(gl, CUBOID_VS, litFs),
      line: linkProgram(gl, LINE_VS, LINE_FS),
      point: linkProgram(gl, POINT_VS, POINT_FS),
      composite: linkProgram(gl, COMPOSITE_VS, COMPOSITE_FS),
      copy: linkProgram(gl, COMPOSITE_VS, COPY_FS),
    };
    this.units = {
      sphere: uploadUnit(gl, buildUnitSphere()),
      cylinder: uploadUnit(gl, buildUnitCylinder()),
      cone: uploadUnit(gl, buildUnitCone()),
      cuboid: uploadUnit(gl, buildUnitCuboid()),
    };
    this.emptyVao = gl.createVertexArray();
    this.scratchLineBuf = gl.createBuffer();
    this.scratchLineVao = gl.createVertexArray();
    gl.bindVertexArray(this.scratchLineVao);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.scratchLineBuf);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 0, 0);
    gl.disableVertexAttribArray(1);
    gl.bindVertexArray(null);
    this.wboit = null;
    this.cache.clear();
  }

  ensureWboitFbo(width, height) {
    const gl = this.gl;
    if (!this.canWboit || !gl) return null;
    if (this.wboit && this.wboit.width === width && this.wboit.height === height) {
      return this.wboit;
    }
    this.deleteWboit();
    const makeTex = (internalFmt, fmt, type) => {
      const tex = gl.createTexture();
      gl.bindTexture(gl.TEXTURE_2D, tex);
      gl.texImage2D(gl.TEXTURE_2D, 0, internalFmt, width, height, 0, fmt, type, null);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
      return tex;
    };
    const accumTex = makeTex(gl.RGBA16F, gl.RGBA, gl.HALF_FLOAT);
    const revealTex = makeTex(gl.R8, gl.RED, gl.UNSIGNED_BYTE);
    const depthRb = gl.createRenderbuffer();
    gl.bindRenderbuffer(gl.RENDERBUFFER, depthRb);
    gl.renderbufferStorage(gl.RENDERBUFFER, gl.DEPTH_COMPONENT24, width, height);

    const opaqueTex = makeTex(gl.RGBA8, gl.RGBA, gl.UNSIGNED_BYTE);
    const opaqueFbo = gl.createFramebuffer();
    gl.bindFramebuffer(gl.FRAMEBUFFER, opaqueFbo);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, opaqueTex, 0);
    gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.RENDERBUFFER, depthRb);
    const opaqueOk = gl.checkFramebufferStatus(gl.FRAMEBUFFER) === gl.FRAMEBUFFER_COMPLETE;

    const mrtFbo = gl.createFramebuffer();
    gl.bindFramebuffer(gl.FRAMEBUFFER, mrtFbo);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, accumTex, 0);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT1, gl.TEXTURE_2D, revealTex, 0);
    gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.RENDERBUFFER, depthRb);
    const mrtOk = gl.checkFramebufferStatus(gl.FRAMEBUFFER) === gl.FRAMEBUFFER_COMPLETE;

    const accumFbo = gl.createFramebuffer();
    gl.bindFramebuffer(gl.FRAMEBUFFER, accumFbo);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, accumTex, 0);
    gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.RENDERBUFFER, depthRb);
    const accumOk = gl.checkFramebufferStatus(gl.FRAMEBUFFER) === gl.FRAMEBUFFER_COMPLETE;

    const revealFbo = gl.createFramebuffer();
    gl.bindFramebuffer(gl.FRAMEBUFFER, revealFbo);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, revealTex, 0);
    gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.RENDERBUFFER, depthRb);
    const revealOk = gl.checkFramebufferStatus(gl.FRAMEBUFFER) === gl.FRAMEBUFFER_COMPLETE;

    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.bindTexture(gl.TEXTURE_2D, null);
    gl.bindRenderbuffer(gl.RENDERBUFFER, null);

    if (this.extIndexedBlend && !mrtOk) this.extIndexedBlend = null;
    const ok = opaqueOk && (this.extIndexedBlend ? mrtOk : accumOk && revealOk);
    if (!ok) {
      this.canWboit = false;
      gl.deleteFramebuffer(opaqueFbo);
      gl.deleteFramebuffer(mrtFbo);
      gl.deleteFramebuffer(accumFbo);
      gl.deleteFramebuffer(revealFbo);
      gl.deleteTexture(opaqueTex);
      gl.deleteTexture(accumTex);
      gl.deleteTexture(revealTex);
      gl.deleteRenderbuffer(depthRb);
      return null;
    }
    this.wboit = {
      width,
      height,
      opaqueTex,
      accumTex,
      revealTex,
      depthRb,
      opaqueFbo,
      mrtFbo,
      accumFbo,
      revealFbo,
    };
    return this.wboit;
  }

  deleteWboit() {
    const gl = this.gl;
    const w = this.wboit;
    if (!gl || !w) return;
    gl.deleteFramebuffer(w.opaqueFbo);
    gl.deleteFramebuffer(w.mrtFbo);
    gl.deleteFramebuffer(w.accumFbo);
    gl.deleteFramebuffer(w.revealFbo);
    gl.deleteTexture(w.opaqueTex);
    gl.deleteTexture(w.accumTex);
    gl.deleteTexture(w.revealTex);
    gl.deleteRenderbuffer(w.depthRb);
    this.wboit = null;
  }

  evictScene(key) {
    const gpu = this.cache.get(key);
    if (!gpu) return;
    this.cache.delete(key);
    this.deleteGpuScene(gpu);
  }

  deleteGpuScene(gpu) {
    const gl = this.gl;
    if (!gl || !gpu) return;
    for (const vao of gpu.vaos) gl.deleteVertexArray(vao);
    for (const buf of gpu.bufs) gl.deleteBuffer(buf);
  }

  getOrUpload(key, decoded) {
    const existing = this.cache.get(key);
    if (existing && existing.source === decoded) {
      // Touch LRU
      this.cache.delete(key);
      this.cache.set(key, existing);
      return existing;
    }
    if (existing) this.evictScene(key);
    while (this.cache.size >= MAX_GPU_SCENES) {
      const oldestKey = this.cache.keys().next().value;
      this.evictScene(oldestKey);
    }
    const gpu = this.uploadScene(decoded);
    this.cache.set(key, gpu);
    return gpu;
  }

  uploadScene(decoded) {
    const gl = this.gl;
    const vaos = [];
    const bufs = [];
    const trackBuf = (target, data) => {
      const b = makeBuffer(gl, target, data);
      bufs.push(b);
      return b;
    };
    const trackVao = () => {
      const v = gl.createVertexArray();
      vaos.push(v);
      return v;
    };

    const uploadMesh = (part) => {
      if (!part || !part.count) return null;
      const vao = trackVao();
      gl.bindVertexArray(vao);
      trackBuf(gl.ARRAY_BUFFER, part.positions);
      gl.enableVertexAttribArray(0);
      gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 0, 0);
      trackBuf(gl.ARRAY_BUFFER, part.normals);
      gl.enableVertexAttribArray(1);
      gl.vertexAttribPointer(1, 3, gl.BYTE, true, 0, 0);
      if (part.colors) {
        trackBuf(gl.ARRAY_BUFFER, part.colors);
        gl.enableVertexAttribArray(2);
        gl.vertexAttribPointer(2, 4, gl.UNSIGNED_BYTE, true, 0, 0);
      } else {
        gl.disableVertexAttribArray(2);
      }
      trackBuf(gl.ELEMENT_ARRAY_BUFFER, part.indices);
      gl.bindVertexArray(null);
      return {
        vao,
        count: part.count,
        idxType: part.indexType === "u16" ? gl.UNSIGNED_SHORT : gl.UNSIGNED_INT,
        hasColor: Boolean(part.colors),
        uniformColor: part.uniformColor ? part.uniformColor.map((c) => c / 255) : [1, 1, 1, 1],
      };
    };

    const uploadLines = (part) => {
      if (!part || !part.count) return null;
      const vao = trackVao();
      gl.bindVertexArray(vao);
      trackBuf(gl.ARRAY_BUFFER, part.positions);
      gl.enableVertexAttribArray(0);
      gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 0, 0);
      if (part.colors) {
        trackBuf(gl.ARRAY_BUFFER, part.colors);
        gl.enableVertexAttribArray(1);
        gl.vertexAttribPointer(1, 4, gl.UNSIGNED_BYTE, true, 0, 0);
      } else {
        gl.disableVertexAttribArray(1);
      }
      trackBuf(gl.ELEMENT_ARRAY_BUFFER, part.indices);
      gl.bindVertexArray(null);
      return {
        vao,
        count: part.count,
        idxType: part.indexType === "u16" ? gl.UNSIGNED_SHORT : gl.UNSIGNED_INT,
        hasColor: Boolean(part.colors),
        uniformColor: part.uniformColor ? part.uniformColor.map((c) => c / 255) : [0, 0, 0, 1],
      };
    };

    const bindUnitAttribs = (unit) => {
      gl.bindBuffer(gl.ARRAY_BUFFER, unit.pos);
      gl.enableVertexAttribArray(0);
      gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 0, 0);
      gl.vertexAttribDivisor(0, 0);
      gl.bindBuffer(gl.ARRAY_BUFFER, unit.norm);
      gl.enableVertexAttribArray(1);
      gl.vertexAttribPointer(1, 3, gl.FLOAT, false, 0, 0);
      gl.vertexAttribDivisor(1, 0);
      gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, unit.idx);
    };

    const uploadSpheres = (group) => {
      if (!group || !group.count) return null;
      const vao = trackVao();
      gl.bindVertexArray(vao);
      bindUnitAttribs(this.units.sphere);
      trackBuf(gl.ARRAY_BUFFER, group.data);
      gl.enableVertexAttribArray(2);
      gl.vertexAttribPointer(2, 4, gl.FLOAT, false, 16, 0);
      gl.vertexAttribDivisor(2, 1);
      trackBuf(gl.ARRAY_BUFFER, group.colors);
      gl.enableVertexAttribArray(3);
      gl.vertexAttribPointer(3, 4, gl.UNSIGNED_BYTE, true, 0, 0);
      gl.vertexAttribDivisor(3, 1);
      gl.bindVertexArray(null);
      return { vao, idxCount: this.units.sphere.count, instCount: group.count };
    };

    const uploadSegments = (group, unit) => {
      if (!group || !group.count) return null;
      const vao = trackVao();
      gl.bindVertexArray(vao);
      bindUnitAttribs(unit);
      trackBuf(gl.ARRAY_BUFFER, group.data);
      gl.enableVertexAttribArray(2);
      gl.vertexAttribPointer(2, 3, gl.FLOAT, false, 28, 0);
      gl.vertexAttribDivisor(2, 1);
      gl.enableVertexAttribArray(3);
      gl.vertexAttribPointer(3, 3, gl.FLOAT, false, 28, 12);
      gl.vertexAttribDivisor(3, 1);
      gl.enableVertexAttribArray(4);
      gl.vertexAttribPointer(4, 1, gl.FLOAT, false, 28, 24);
      gl.vertexAttribDivisor(4, 1);
      trackBuf(gl.ARRAY_BUFFER, group.colors);
      gl.enableVertexAttribArray(5);
      gl.vertexAttribPointer(5, 4, gl.UNSIGNED_BYTE, true, 0, 0);
      gl.vertexAttribDivisor(5, 1);
      gl.bindVertexArray(null);
      return { vao, idxCount: unit.count, instCount: group.count };
    };

    const uploadCuboids = (group) => {
      if (!group || !group.count) return null;
      const vao = trackVao();
      gl.bindVertexArray(vao);
      bindUnitAttribs(this.units.cuboid);
      trackBuf(gl.ARRAY_BUFFER, group.data);
      gl.enableVertexAttribArray(2);
      gl.vertexAttribPointer(2, 3, gl.FLOAT, false, 24, 0);
      gl.vertexAttribDivisor(2, 1);
      gl.enableVertexAttribArray(3);
      gl.vertexAttribPointer(3, 3, gl.FLOAT, false, 24, 12);
      gl.vertexAttribDivisor(3, 1);
      trackBuf(gl.ARRAY_BUFFER, group.colors);
      gl.enableVertexAttribArray(4);
      gl.vertexAttribPointer(4, 4, gl.UNSIGNED_BYTE, true, 0, 0);
      gl.vertexAttribDivisor(4, 1);
      gl.bindVertexArray(null);
      return { vao, idxCount: this.units.cuboid.count, instCount: group.count };
    };

    const uploadPoints = (group) => {
      if (!group || !group.count) return null;
      const vao = trackVao();
      gl.bindVertexArray(vao);
      trackBuf(gl.ARRAY_BUFFER, group.data);
      gl.enableVertexAttribArray(0);
      gl.vertexAttribPointer(0, 4, gl.FLOAT, false, 0, 0);
      trackBuf(gl.ARRAY_BUFFER, group.colors);
      gl.enableVertexAttribArray(1);
      gl.vertexAttribPointer(1, 4, gl.UNSIGNED_BYTE, true, 0, 0);
      gl.bindVertexArray(null);
      return { vao, count: group.count };
    };

    const inst = decoded.inst || {};
    return {
      source: decoded,
      vaos,
      bufs,
      opaque: uploadMesh(decoded.opaque),
      alpha: uploadMesh(decoded.alpha),
      lines: uploadLines(decoded.lines),
      spheres: {
        opaque: uploadSpheres(inst.spheres?.opaque),
        alpha: uploadSpheres(inst.spheres?.alpha),
      },
      cylinders: {
        opaque: uploadSegments(inst.cylinders?.opaque, this.units.cylinder),
        alpha: uploadSegments(inst.cylinders?.alpha, this.units.cylinder),
      },
      cones: {
        opaque: uploadSegments(inst.cones?.opaque, this.units.cone),
        alpha: uploadSegments(inst.cones?.alpha, this.units.cone),
      },
      cuboids: {
        opaque: uploadCuboids(inst.cuboids?.opaque),
        alpha: uploadCuboids(inst.cuboids?.alpha),
      },
      points: {
        opaque: uploadPoints(inst.points?.opaque),
        alpha: uploadPoints(inst.points?.alpha),
      },
    };
  }

  setProjUniforms(u, params) {
    const gl = this.gl;
    gl.uniform3fv(u.uRight, params.basis.right);
    gl.uniform3fv(u.uUp, params.basis.up);
    gl.uniform3fv(u.uToward, params.basis.toward);
    gl.uniform3fv(u.uRelLow, params.relLow);
    gl.uniform3fv(u.uRelSpan, params.relSpan);
    gl.uniform3fv(u.uBox, params.box);
    gl.uniform2f(u.uScale, params.scaleX, params.scaleY);
    gl.uniform1f(u.uDist, params.dist);
    gl.uniform1f(u.uPerspective, params.perspective ? 1 : 0);
    gl.uniform1f(u.uNear, params.near);
    gl.uniform1f(u.uFar, params.far);
    gl.uniform2f(u.uCenterShift, params.centerShift[0], params.centerShift[1]);
  }

  setLitUniforms(u, params, pass) {
    const gl = this.gl;
    gl.uniform3fv(u.uAmbient, params.lightRig.ambient);
    gl.uniform1i(u.uLightCount, params.lightRig.count);
    if (params.lightRig.count > 0) {
      gl.uniform3fv(u.uLightDir, params.lightRig.dirs);
      gl.uniform3fv(u.uLightColor, params.lightRig.colors);
    }
    gl.uniform3fv(u.uSpecColor, params.lightRig.specColor);
    gl.uniform1f(u.uSpecExp, params.lightRig.specExp);
    gl.uniform3fv(u.uGlow, params.lightRig.glow);
    gl.uniform1i(u.uPass, pass);
  }

  drawSurfaces(gpu, params, transparent, pass) {
    const gl = this.gl;
    const slot = transparent ? "alpha" : "opaque";
    const mesh = transparent ? gpu.alpha : gpu.opaque;
    if (mesh) {
      const { prog, u } = this.progs.mesh;
      gl.useProgram(prog);
      this.setProjUniforms(u, params);
      this.setLitUniforms(u, params, pass);
      gl.uniform1f(u.uHasColor, mesh.hasColor ? 1 : 0);
      gl.uniform4fv(u.uUniformColor, mesh.uniformColor);
      gl.bindVertexArray(mesh.vao);
      gl.drawElements(gl.TRIANGLES, mesh.count, mesh.idxType, 0);
    }
    const drawInst = (progObj, item, withScale) => {
      if (!item) return;
      gl.useProgram(progObj.prog);
      this.setProjUniforms(progObj.u, params);
      this.setLitUniforms(progObj.u, params, pass);
      if (withScale) gl.uniform3fv(progObj.u.uDataScale, params.dataScale);
      gl.bindVertexArray(item.vao);
      gl.drawElementsInstanced(gl.TRIANGLES, item.idxCount, gl.UNSIGNED_SHORT, 0, item.instCount);
    };
    drawInst(this.progs.sphere, gpu.spheres[slot], true);
    drawInst(this.progs.segment, gpu.cylinders[slot], true);
    drawInst(this.progs.segment, gpu.cones[slot], true);
    drawInst(this.progs.cuboid, gpu.cuboids[slot], false);
    gl.bindVertexArray(null);
  }

  drawUnlitLines(positions, colorRgb, params) {
    if (!positions || positions.length === 0) return;
    const gl = this.gl;
    const { prog, u } = this.progs.line;
    gl.useProgram(prog);
    this.setProjUniforms(u, params);
    gl.uniform1f(u.uData, 0);
    gl.uniform1f(u.uHasColor, 0);
    gl.uniform4f(u.uUniformColor, colorRgb[0] / 255, colorRgb[1] / 255, colorRgb[2] / 255, 1);
    gl.bindVertexArray(this.scratchLineVao);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.scratchLineBuf);
    gl.bufferData(gl.ARRAY_BUFFER, positions, gl.STREAM_DRAW);
    gl.drawArrays(gl.LINES, 0, positions.length / 3);
    gl.bindVertexArray(null);
  }

  drawSceneLines(lineGpu, params) {
    if (!lineGpu) return;
    const gl = this.gl;
    const { prog, u } = this.progs.line;
    gl.useProgram(prog);
    this.setProjUniforms(u, params);
    gl.uniform1f(u.uData, 1);
    gl.uniform1f(u.uHasColor, lineGpu.hasColor ? 1 : 0);
    gl.uniform4fv(u.uUniformColor, lineGpu.uniformColor);
    gl.bindVertexArray(lineGpu.vao);
    gl.drawElements(gl.LINES, lineGpu.count, lineGpu.idxType, 0);
    gl.bindVertexArray(null);
  }

  drawPoints(ptGpu, params) {
    if (!ptGpu) return;
    const gl = this.gl;
    const { prog, u } = this.progs.point;
    gl.useProgram(prog);
    this.setProjUniforms(u, params);
    gl.uniform1f(u.uDpr, params.dpr);
    gl.bindVertexArray(ptGpu.vao);
    gl.drawArrays(gl.POINTS, 0, ptGpu.count);
    gl.bindVertexArray(null);
  }

  // Renders one 3D scene onto the shared offscreen WebGL2 canvas and returns that canvas
  // for zero-readback GPU blit (`ctx2d.drawImage(glCanvas, ...)`) into the target card.
  render(key, decoded, opts) {
    const gl = this.ensureContext();
    if (!gl) return null;
    const pw = Math.max(1, opts.pixelWidth);
    const ph = Math.max(1, opts.pixelHeight);
    if (this.canvas.width !== pw || this.canvas.height !== ph) {
      this.canvas.width = pw;
      this.canvas.height = ph;
    }
    const gpu = this.getOrUpload(key, decoded);
    const [near, far] = depthRange(opts.camera.dist, opts.box);

    // Prepare view-relative shader bounds in f64 before casting to f32 uniforms.
    const origin = opts.origin;
    const dataScale = opts.scale;
    const relLow = [
      (opts.view[0][0] - origin[0]) / dataScale[0],
      (opts.view[1][0] - origin[1]) / dataScale[1],
      (opts.view[2][0] - origin[2]) / dataScale[2],
    ];
    const relSpan = [
      (opts.view[0][1] - opts.view[0][0]) / dataScale[0],
      (opts.view[1][1] - opts.view[1][0]) / dataScale[1],
      (opts.view[2][1] - opts.view[2][0]) / dataScale[2],
    ];

    // Resolve ViewCenter offset in screen space.
    const cVec = opts.camera.center || [0.5, 0.5, 0.5];
    const cBox = [
      (cVec[0] * 2 - 1) * opts.box[0],
      (cVec[1] * 2 - 1) * opts.box[1],
      (cVec[2] * 2 - 1) * opts.box[2],
    ];
    const basis = opts.camera.basis;
    const centerShift = [
      cBox[0] * basis.right[0] + cBox[1] * basis.right[1] + cBox[2] * basis.right[2],
      cBox[0] * basis.up[0] + cBox[1] * basis.up[1] + cBox[2] * basis.up[2],
    ];

    // Transform camera-space lights into box space once per frame.
    const rawRig = opts.lighting || {
      ambient: [0.35, 0.35, 0.35],
      lights: [{ dir: [0.577, 0.577, 0.577], color: [0.8, 0.8, 0.8], cam: true }],
      spec: [0, 0, 0, 0],
      glow: [0, 0, 0],
    };
    const count = Math.min(MAX_LIGHTS, rawRig.lights ? rawRig.lights.length : 0);
    const dirs = new Float32Array(count * 3);
    const colors = new Float32Array(count * 3);
    for (let i = 0; i < count; i += 1) {
      const l = rawRig.lights[i];
      let dx = l.dir[0];
      let dy = l.dir[1];
      let dz = l.dir[2];
      if (l.cam !== false) {
        dx = basis.right[0] * l.dir[0] + basis.up[0] * l.dir[1] + basis.toward[0] * l.dir[2];
        dy = basis.right[1] * l.dir[0] + basis.up[1] * l.dir[1] + basis.toward[1] * l.dir[2];
        dz = basis.right[2] * l.dir[0] + basis.up[2] * l.dir[1] + basis.toward[2] * l.dir[2];
      }
      const len = Math.hypot(dx, dy, dz) || 1;
      dirs[i * 3] = dx / len;
      dirs[i * 3 + 1] = dy / len;
      dirs[i * 3 + 2] = dz / len;
      colors[i * 3] = l.color[0];
      colors[i * 3 + 1] = l.color[1];
      colors[i * 3 + 2] = l.color[2];
    }

    const params = {
      basis,
      relLow,
      relSpan,
      box: opts.box,
      dataScale,
      scaleX: opts.scaleX,
      scaleY: opts.scaleY,
      dist: opts.camera.dist,
      perspective: opts.camera.perspective !== false,
      near,
      far,
      centerShift,
      dpr: opts.dpr || 1,
      lightRig: {
        ambient: rawRig.ambient || [0.35, 0.35, 0.35],
        count,
        dirs,
        colors,
        specColor: rawRig.spec ? [rawRig.spec[0], rawRig.spec[1], rawRig.spec[2]] : [0, 0, 0],
        specExp: rawRig.spec ? rawRig.spec[3] || 0 : 0,
        glow: rawRig.glow || [0, 0, 0],
      },
    };

    const useWboit = decoded.hasAlpha && this.canWboit && this.ensureWboitFbo(pw, ph);

    gl.viewport(0, 0, pw, ph);
    gl.enable(gl.DEPTH_TEST);
    gl.depthFunc(gl.LEQUAL);
    gl.disable(gl.CULL_FACE);

    if (useWboit) {
      const fbo = this.wboit;
      // Pass 1: Opaque geometry + depth into opaqueFbo (shares depthRb with WBOIT passes)
      gl.bindFramebuffer(gl.FRAMEBUFFER, fbo.opaqueFbo);
      gl.depthMask(true);
      gl.disable(gl.BLEND);
      gl.clearColor(0, 0, 0, 0);
      gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
      gl.enable(gl.POLYGON_OFFSET_FILL);
      gl.polygonOffset(1.0, 1.0);
      this.drawSurfaces(gpu, params, false, 0);
      gl.disable(gl.POLYGON_OFFSET_FILL);
      gl.enable(gl.BLEND);
      gl.blendFuncSeparate(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA, gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
      this.drawPoints(gpu.points.opaque, params);
      this.drawUnlitLines(opts.boxPositions, opts.axisColor, params);

      // Pass 2: Transparent WBOIT accumulation against opaque depthRb
      gl.depthMask(false);
      gl.enable(gl.POLYGON_OFFSET_FILL);
      gl.polygonOffset(1.0, 1.0);
      if (this.extIndexedBlend) {
        gl.bindFramebuffer(gl.FRAMEBUFFER, fbo.mrtFbo);
        gl.drawBuffers([gl.COLOR_ATTACHMENT0, gl.COLOR_ATTACHMENT1]);
        gl.clearBufferfv(gl.COLOR, 0, [0, 0, 0, 0]);
        gl.clearBufferfv(gl.COLOR, 1, [1, 0, 0, 1]);
        this.extIndexedBlend.enableiOES(gl.BLEND, 0);
        this.extIndexedBlend.enableiOES(gl.BLEND, 1);
        this.extIndexedBlend.blendFunciOES(0, gl.ONE, gl.ONE);
        this.extIndexedBlend.blendFunciOES(1, gl.ZERO, gl.ONE_MINUS_SRC_COLOR);
        this.drawSurfaces(gpu, params, true, 1);
        gl.drawBuffers([gl.COLOR_ATTACHMENT0]);
      } else {
        // WebGL2 core 2-pass WBOIT (0 ms CPU sort!)
        gl.bindFramebuffer(gl.FRAMEBUFFER, fbo.accumFbo);
        gl.clearColor(0, 0, 0, 0);
        gl.clear(gl.COLOR_BUFFER_BIT);
        gl.enable(gl.BLEND);
        gl.blendFunc(gl.ONE, gl.ONE);
        this.drawSurfaces(gpu, params, true, 2);

        gl.bindFramebuffer(gl.FRAMEBUFFER, fbo.revealFbo);
        gl.clearColor(1, 0, 0, 1);
        gl.clear(gl.COLOR_BUFFER_BIT);
        gl.blendFunc(gl.ZERO, gl.ONE_MINUS_SRC_COLOR);
        this.drawSurfaces(gpu, params, true, 3);
      }
      gl.disable(gl.POLYGON_OFFSET_FILL);

      // Pass 3: Composite WBOIT directly onto opaqueFbo (keeps opaque depthRb intact without blit!)
      gl.bindFramebuffer(gl.FRAMEBUFFER, fbo.opaqueFbo);
      gl.disable(gl.DEPTH_TEST);
      gl.enable(gl.BLEND);
      gl.blendFuncSeparate(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA, gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
      const comp = this.progs.composite;
      gl.useProgram(comp.prog);
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, fbo.accumTex);
      gl.uniform1i(comp.u.uAccum, 0);
      gl.activeTexture(gl.TEXTURE1);
      gl.bindTexture(gl.TEXTURE_2D, fbo.revealTex);
      gl.uniform1i(comp.u.uReveal, 1);
      gl.bindVertexArray(this.emptyVao);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
      gl.bindVertexArray(null);

      // Pass 4: Lines & transparent points (against opaque depthRb) + axis lines on top
      gl.enable(gl.DEPTH_TEST);
      this.drawSceneLines(gpu.lines, params);
      this.drawPoints(gpu.points.alpha, params);
      gl.disable(gl.DEPTH_TEST);
      this.drawUnlitLines(opts.axisPositions, opts.axisColor, params);

      // Pass 5: Copy premultiplied opaqueTex to default framebuffer (avoids multisample blit issues)
      gl.bindFramebuffer(gl.FRAMEBUFFER, null);
      gl.disable(gl.BLEND);
      gl.disable(gl.DEPTH_TEST);
      const copy = this.progs.copy;
      gl.useProgram(copy.prog);
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, fbo.opaqueTex);
      gl.uniform1i(copy.u.uTex, 0);
      gl.bindVertexArray(this.emptyVao);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
      gl.bindVertexArray(null);
      gl.depthMask(true);
      gl.enable(gl.DEPTH_TEST);
      return this.canvas;
    }

    // Standard single-FBO path (fully opaque scenes, or fallback when WBOIT unavailable)
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.depthMask(true);
    gl.enable(gl.BLEND);
    gl.blendFuncSeparate(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA, gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    gl.clearColor(0, 0, 0, 0);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);

    gl.enable(gl.POLYGON_OFFSET_FILL);
    gl.polygonOffset(1.0, 1.0);
    this.drawSurfaces(gpu, params, false, 0);
    if (decoded.hasAlpha) {
      gl.depthMask(false);
      this.drawSurfaces(gpu, params, true, 0);
      gl.depthMask(true);
    }
    gl.disable(gl.POLYGON_OFFSET_FILL);

    this.drawPoints(gpu.points.opaque, params);
    this.drawPoints(gpu.points.alpha, params);
    this.drawSceneLines(gpu.lines, params);
    this.drawUnlitLines(opts.boxPositions, opts.axisColor, params);

    // Axes drawn on top without depth test (matches Woxi).
    gl.disable(gl.DEPTH_TEST);
    gl.depthMask(false);
    this.drawUnlitLines(opts.axisPositions, opts.axisColor, params);
    gl.depthMask(true);
    gl.enable(gl.DEPTH_TEST);
    return this.canvas;
  }

  disposeAll() {
    const gl = this.gl;
    if (!gl) return;
    for (const gpu of this.cache.values()) this.deleteGpuScene(gpu);
    this.cache.clear();
    this.deleteWboit();
    if (this.units) {
      for (const u of Object.values(this.units)) deleteUnit(gl, u);
      this.units = null;
    }
    if (this.progs) {
      for (const p of Object.values(this.progs)) gl.deleteProgram(p.prog);
      this.progs = null;
    }
    if (this.emptyVao) gl.deleteVertexArray(this.emptyVao);
    if (this.scratchLineVao) gl.deleteVertexArray(this.scratchLineVao);
    if (this.scratchLineBuf) gl.deleteBuffer(this.scratchLineBuf);
    this.gl = null;
  }
}

export const sharedGL = new SharedGL3D();
