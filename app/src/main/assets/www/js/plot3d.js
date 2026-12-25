// Interactive 3D plots.
//
// Each 3D card owns ONE lightweight 2D display canvas (`<canvas class="woxi-plot3d-canvas">`),
// blitting frames from the single shared offscreen WebGL2 renderer (`sharedGL` in `plot3d-gl.js`)
// and drawing crisp 2D tick marks, tick labels, and optional MathML `PlotLabel`/`AxesLabel`s
// on top. That avoids Android WebView's 8-context WebGL eviction cap so notebooks can display
// unlimited 3D plots at full speed.
//
// Gestures change only the camera or data-view uniforms at display rate (no engine work while
// fingers are down). For resamplable heads (`Plot3D`, `ComplexPlot3D`, `ContourPlot3D`,
// `RegionPlot3D`, `ParametricPlot3D`, `SphericalPlot3D`), panning past the sampled coverage or
// zooming deeply triggers a debounced single-flight `plot3d_resample` once fingers lift and
// atomically swaps GPU buffers without moving the live view or camera (zero 1-frame jump).

import {
  buildAxes,
  buildBoxPositions,
  drawAxesOverlay,
  labelPads,
  normalizeAxesFlags,
} from "./plot3d-axes.js";
import { decodeSceneGeometry, geometryCounts } from "./plot3d-geometry.js";
import { sharedGL } from "./plot3d-gl.js";
import {
  autoTicks,
  cameraBasis,
  clamp,
  envelopeAspect,
  fitScale,
  fitView,
  MAX_ELEVATION,
  pinchAxis3D,
  projectedEnvelope,
  transformView,
  viewportPlanePoint,
  zoomCeiling,
  zoomFloor,
  zoomView,
} from "./plot3d-maths.js";
import { parseMathMLElement } from "./render-output.js";

const STATS_LIMIT = 240;
const controllers = new Map();

const THEME_LIGHT = {
  background: "#ffffff",
  axis: [102, 102, 102],
  label: [102, 102, 102],
};
const THEME_DARK = {
  background: "#1a1a1a",
  axis: [153, 153, 153],
  label: [153, 153, 153],
};

function isDefaultTheme(theme) {
  if (theme?.customBg) return false;
  const bg = typeof theme?.background === "string" ? theme.background.toLowerCase() : "";
  return bg === THEME_LIGHT.background || bg === THEME_DARK.background;
}

export function rethemeTheme(theme, isDark) {
  if (!isDefaultTheme(theme)) return theme;
  const next = isDark ? THEME_DARK : THEME_LIGHT;
  return {
    background: next.background,
    axis: next.axis.slice(),
    label: next.label.slice(),
  };
}

// One finger's rotation sensitivity, in radians per CSS pixel.
const ROTATE_RADIANS_PER_PIX = 0.009;
const DRAG_THRESHOLD_PX = 4;
const DOUBLE_TAP_MS = 300;
const DOUBLE_TAP_MAX_DIST_PX = 48;
const CARD_PADDING_PX = 1;
const LABEL_PAD_SLACK = 2;
const STATIC_MIN_SPAN_FRACTION = 0.05;
const RESAMPLE_MIN_SPAN_FRACTION = 1e-4;
const MAX_DEVICE_PIXEL_RATIO = 3;
const RESAMPLE_DEBOUNCE_MS = 160;
const RESAMPLE_MARGIN_FRACTION = 0.25;
const RESAMPLE_ZOOM_REFINE_RATIO = 2.2;
const DENSIFY_ZOOM_RATIO = 0.45;
const VIEW_EPSILON = 1e-6;

function cloneView(view) {
  return view.map(([low, high]) => [low, high]);
}

function viewSignature(view) {
  return (
    view[0][0] +
    "," +
    view[0][1] +
    "|" +
    view[1][0] +
    "," +
    view[1][1] +
    "|" +
    view[2][0] +
    "," +
    view[2][1]
  );
}

function sceneMetadata(scene) {
  return {
    camera: {
      az: scene.camera.az,
      el: scene.camera.el,
      dist: scene.camera.dist,
      perspective: scene.camera.perspective !== false,
      up: Array.isArray(scene.camera.up) ? scene.camera.up.slice(0, 3) : [0, 0, 1],
      angle: Number.isFinite(scene.camera.angle) ? scene.camera.angle : null,
      center: Array.isArray(scene.camera.center)
        ? scene.camera.center.slice(0, 3)
        : [0.5, 0.5, 0.5],
      spherical: Boolean(scene.camera.spherical),
    },
    ranges: cloneView(scene.ranges),
    box: scene.box.slice(0, 3),
    theme: {
      background: scene.theme.background,
      axis: scene.theme.axis.slice(0, 3),
      label: scene.theme.label.slice(0, 3),
      ...(scene.theme.customBg ? { customBg: true } : {}),
    },
    lighting: scene.lighting || null,
    axes: normalizeAxesFlags(scene.axes),
    boxed: scene.boxed !== false,
    faceGrids: Boolean(scene.faceGrids),
    coverage: cloneView(scene.coverage),
    card: scene.card,
    labels: scene.labels || null,
  };
}

function cardStyle(scene) {
  const card = scene.card;
  const width = Number(card.width);
  const height = Number(card.height);
  const aspect = envelopeAspect(
    projectedEnvelope(scene.box, {
      az: scene.camera.az,
      el: scene.camera.el,
      dist: scene.camera.dist,
      perspective: scene.camera.perspective !== false,
      up: scene.camera.up,
      spherical: Boolean(scene.camera.spherical),
    })
  );
  const parts = [];
  if (
    typeof scene.theme.background === "string" &&
    /^#[0-9a-fA-F]{6}$/.test(scene.theme.background)
  ) {
    parts.push("--woxi-plot3d-bg: " + scene.theme.background);
  }
  if (card.full) {
    parts.push("--woxi-plot3d-width: 100%", "--woxi-plot3d-max: 100%");
  } else if (width > 0) {
    parts.push("--woxi-plot3d-width: " + width + "px", "--woxi-plot3d-max: 100%");
  }
  parts.push("--woxi-plot3d-aspect: " + (width > 0 && height > 0 ? width / height : aspect));
  return ' style="' + parts.join("; ") + '"';
}

function isRange(value) {
  return (
    Array.isArray(value) &&
    value.length === 2 &&
    Number.isFinite(value[0]) &&
    Number.isFinite(value[1]) &&
    value[0] < value[1]
  );
}

function isVec3(value, positive) {
  return (
    Array.isArray(value) &&
    value.length === 3 &&
    value.every((v) => Number.isFinite(v) && (!positive || v > 0))
  );
}

function hasGeometryPayload(scene) {
  return Boolean(
    scene.mesh?.opaque ||
    scene.mesh?.alpha ||
    scene.lines ||
    scene.inst?.spheres ||
    scene.inst?.cylinders ||
    scene.inst?.cones ||
    scene.inst?.cuboids ||
    scene.inst?.points
  );
}

// Scene fields required before creating a card or decoding buffers.
export function isScene(scene) {
  return Boolean(
    scene &&
    typeof scene === "object" &&
    scene.camera &&
    Number.isFinite(scene.camera.az) &&
    Number.isFinite(scene.camera.el) &&
    Number.isFinite(scene.camera.dist) &&
    scene.camera.dist > 0 &&
    isVec3(scene.origin, false) &&
    isVec3(scene.scale, true) &&
    Array.isArray(scene.ranges) &&
    scene.ranges.length === 3 &&
    scene.ranges.every(isRange) &&
    Array.isArray(scene.coverage) &&
    scene.coverage.length === 3 &&
    scene.coverage.every(isRange) &&
    isVec3(scene.box, true) &&
    scene.theme &&
    typeof scene.theme === "object" &&
    Array.isArray(scene.theme.axis) &&
    scene.theme.axis.length === 3 &&
    Array.isArray(scene.theme.label) &&
    scene.theme.label.length === 3 &&
    scene.card &&
    typeof scene.card === "object" &&
    hasGeometryPayload(scene)
  );
}

function axesMetadata(axes) {
  return {
    axes: axes.axes,
    axisColor: axes.axisColor,
    labelColor: axes.labelColor,
  };
}

// Container markup for one 3D scene. Geometry stays in the engine item, never in DOM attributes.
export function html(scene, index) {
  if (!isScene(scene)) {
    return '<div class="woxi-out woxi-out-error">Invalid 3D scene</div>';
  }
  return (
    '<div class="woxi-out woxi-out-graphic woxi-plot3d" data-woxi-plot3d="' +
    index +
    '"' +
    cardStyle(scene) +
    '><canvas class="woxi-plot3d-canvas"></canvas></div>'
  );
}

function labelColorCss(theme) {
  const c = theme?.label || [102, 102, 102];
  return "rgb(" + c[0] + "," + c[1] + "," + c[2] + ")";
}

function populateLabelNode(node, label) {
  node.innerHTML = "";
  if (!label) return false;
  if (label.ml) {
    const math = parseMathMLElement(label.ml);
    if (math && node.ownerDocument) {
      node.appendChild(node.ownerDocument.adoptNode(math));
      return true;
    }
  }
  if (label.t) {
    node.textContent = label.t;
    return true;
  }
  return false;
}

class Plot3D {
  constructor(root, scene, requestPlot, bound) {
    this.root = root;
    this.sceneKey = Symbol("plot3d");
    this.requestPlot = typeof requestPlot === "function" ? requestPlot : null;
    this.handleId = Number.isInteger(scene.id) ? scene.id : null;
    this.handleBound = bound !== false && this.handleId !== null;
    this.resampleMode = typeof scene.resample === "string" ? scene.resample : null;
    this.scene = sceneMetadata(scene);

    const docTheme = root.ownerDocument?.documentElement?.getAttribute("data-theme");
    if (docTheme === "dark" || docTheme === "light") {
      this.scene.theme = rethemeTheme(this.scene.theme, docTheme === "dark");
      this.root.style?.setProperty("--woxi-plot3d-bg", this.scene.theme.background);
    }

    this.canvas = root.querySelector(".woxi-plot3d-canvas");
    this.titleEl = null;
    this.mathLayerEl = null;
    this.mathLabelEls = [];
    this.camera = {
      az: this.scene.camera.az,
      el: this.scene.camera.el,
    };
    this.view = cloneView(this.scene.ranges);
    this.origin = scene.origin.slice(0, 3);
    this.scale = scene.scale.slice(0, 3);
    this.coverage = cloneView(this.scene.coverage);
    this.bounds = this.computeBounds();
    this.minSpans = this.computeMinSpans();

    this.counters = {
      frames: 0,
      paint: [],
      spinMs: 0,
      spinDraws: 0,
      resamples: 0,
    };
    this.pointers = new Map();
    this.gesture = null;
    this.moved = false;
    this.viewChanged = false;
    this.tapOrigin = null;
    this.frame = null;
    this.lastTap = null;
    this.disposed = false;
    this.inputHandlers = null;
    this.edgeState = null;
    this.faceGridKey = "";
    this.tickKey = "";
    this.tickCache = null;
    this.boxPositions = null;
    this.boxDirty = true;
    this.axisPositions = new Float32Array(0);
    this.axes = { axes: [], axisColor: this.scene.theme.axis, labelColor: this.scene.theme.label };
    this.titleHeight = 0;

    this.resampleTimer = null;
    this.resampling = false;
    this.resampleQueued = false;
    this.resampleSeq = 0;
    this.densified = false;
    this.unsubRestore = null;

    this.root.classList.remove?.("woxi-plot3d-unsupported");
    try {
      if (!this.canvas) throw new Error("3D plot canvas missing");
      const gl = sharedGL.ensureContext();
      if (!gl) throw new Error("3D plots require WebGL2");
      this.decoded = decodeSceneGeometry(scene);
      this.initialGeom = {
        decoded: this.decoded,
        origin: this.origin.slice(),
        scale: this.scale.slice(),
        coverage: cloneView(this.coverage),
      };
    } catch (err) {
      console.warn("3D WebGL setup failed", err);
      this.disposed = true;
      this.root.classList.add("woxi-plot3d-unsupported");
      return;
    }

    this.unsubRestore = sharedGL.onRestore(() => {
      if (!this.disposed) this.requestDraw();
    });

    try {
      this.mountLabels();
      this.resize();
      this.bindInput();
      this.watchResize();
    } catch (err) {
      console.warn("3D plot setup failed", err);
      this.root.classList.add("woxi-plot3d-unsupported");
      this.dispose();
    }
  }

  rebindHandle(nextId) {
    if (this.disposed) return;
    this.handleId = Number.isInteger(nextId) ? nextId : null;
    this.handleBound = this.handleId !== null;
    this.minSpans = this.computeMinSpans();
  }

  canUnclampedPan() {
    return Boolean(
      this.handleId &&
      this.requestPlot &&
      (this.resampleMode === "domain2d" || this.resampleMode === "domain3d")
    );
  }

  computeBounds() {
    return this.coverage.map(([low, high], axis) => [
      Math.min(low, this.scene.ranges[axis][0]),
      Math.max(high, this.scene.ranges[axis][1]),
    ]);
  }

  computeMinSpans() {
    const frac = this.canUnclampedPan() ? RESAMPLE_MIN_SPAN_FRACTION : STATIC_MIN_SPAN_FRACTION;
    return this.scene.ranges.map(([low, high]) => (high - low) * frac);
  }

  mountLabels() {
    const doc = this.root.ownerDocument;
    if (!doc) return;
    if (this.titleEl && this.titleEl.parentNode) {
      this.titleEl.parentNode.removeChild(this.titleEl);
    }
    this.titleEl = null;
    this.titleHeight = 0;

    const plotLbl = this.scene.labels?.plot;
    if (plotLbl && (plotLbl.ml || plotLbl.t)) {
      const el = doc.createElement("div");
      el.className = "woxi-plot3d-title woxi-out-math";
      el.style.color = labelColorCss(this.scene.theme);
      if (populateLabelNode(el, plotLbl)) {
        this.root.appendChild(el);
        this.titleEl = el;
      }
    }

    if (this.mathLayerEl && this.mathLayerEl.parentNode) {
      this.mathLayerEl.parentNode.removeChild(this.mathLayerEl);
    }
    this.mathLayerEl = null;
    this.mathLabelEls = [];
    const axisLabels = this.scene.labels?.axes || [];
    if (axisLabels.some((l) => l && l.ml)) {
      const layer = doc.createElement("div");
      layer.className = "woxi-plot3d-labels";
      this.root.appendChild(layer);
      this.mathLayerEl = layer;
    }
  }

  syncMathLabels(mathLabels) {
    if (!this.mathLayerEl) return;
    const doc = this.root.ownerDocument;
    const color = labelColorCss(this.scene.theme);
    while (this.mathLabelEls.length > mathLabels.length) {
      const stale = this.mathLabelEls.pop();
      if (stale.el.parentNode) stale.el.parentNode.removeChild(stale.el);
    }
    for (let i = 0; i < mathLabels.length; i += 1) {
      const item = mathLabels[i];
      let slot = this.mathLabelEls[i];
      if (!slot) {
        const el = doc.createElement("div");
        el.className = "woxi-plot3d-math woxi-out-math";
        this.mathLayerEl.appendChild(el);
        slot = { el, ml: "" };
        this.mathLabelEls.push(slot);
      }
      if (slot.ml !== item.ml) {
        populateLabelNode(slot.el, item);
        slot.ml = item.ml;
      }
      slot.el.style.color = color;
      slot.el.style.left = item.x + "px";
      slot.el.style.top = item.y + "px";
      const tx = item.anchor === "end" ? "-100%" : item.anchor === "start" ? "0%" : "-50%";
      slot.el.style.transform = `translate(${tx}, -50%) scale(0.82)`;
    }
  }

  watchResize() {
    if (typeof ResizeObserver === "function") {
      try {
        this.observer = new ResizeObserver(() => this.resize());
        this.observer.observe(this.root);
        return;
      } catch (err) {
        console.warn("3D plot ResizeObserver unavailable", err);
      }
    }
    this.resizeHandler = () => this.resize();
    window.addEventListener("resize", this.resizeHandler);
  }

  resize() {
    if (this.disposed) return;
    const rect = this.root.getBoundingClientRect();
    const width = Math.max(1, Math.round(rect.width));
    const height = Math.max(1, Math.round(rect.height));
    const dpr = Math.min(MAX_DEVICE_PIXEL_RATIO, window.devicePixelRatio || 1);
    const titleH = this.titleEl ? Math.ceil(this.titleEl.getBoundingClientRect().height + 6) : 0;
    if (
      this.displayWidth === width &&
      this.displayHeight === height &&
      this.dpr === dpr &&
      this.titleHeight === titleH
    ) {
      return;
    }
    this.displayWidth = width;
    this.displayHeight = height;
    this.dpr = dpr;
    this.titleHeight = titleH;
    this.canvas.width = Math.round(width * dpr);
    this.canvas.height = Math.round(height * dpr);
    this.canvas.style.width = width + "px";
    this.canvas.style.height = height + "px";
    this.envelope = projectedEnvelope(this.scene.box, this.cameraState());
    this.fitProjection();
    if (this.gesture?.kind === "pinch") this.startPinch();
    this.requestDraw();
  }

  fitProjection() {
    const width = this.displayWidth;
    const height = this.displayHeight;
    if (!width || !height) return;
    const envelope = this.envelope || projectedEnvelope(this.scene.box, this.cameraState());
    const ctx = this.canvas.getContext("2d");
    const pad = (extra) => ({
      left: CARD_PADDING_PX + (extra.left || 0),
      right: CARD_PADDING_PX + (extra.right || 0),
      top: CARD_PADDING_PX + this.titleHeight + (extra.top || 0),
      bottom: CARD_PADDING_PX + (extra.bottom || 0),
    });
    let scale = fitScale(envelope.x, envelope.y, width, height, pad({}));
    if (ctx) {
      const pads = labelPads(
        this.scene,
        this.view,
        this.cameraState(),
        scale,
        scale * (height / width),
        width,
        height,
        ctx
      );
      pads.left += LABEL_PAD_SLACK;
      pads.right += LABEL_PAD_SLACK;
      pads.top += LABEL_PAD_SLACK;
      pads.bottom += LABEL_PAD_SLACK;
      scale = fitScale(envelope.x, envelope.y, width, height, pad(pads));
    }
    const angle = this.scene.camera.angle;
    if (
      this.scene.camera.perspective &&
      Number.isFinite(angle) &&
      angle > 0.01 &&
      angle < Math.PI - 0.01
    ) {
      const fovScale = this.scene.camera.dist * Math.tan(angle * 0.5);
      scale = width >= height ? fovScale * (width / height) : fovScale;
    }
    this.scaleX = scale;
    this.scaleY = scale * (height / width);
  }

  refreshAxes(camera) {
    const sig = viewSignature(this.view);
    const viewChanged = sig !== this.tickKey;
    if (viewChanged) {
      this.tickKey = sig;
      this.tickCache = [
        autoTicks(this.view[0][0], this.view[0][1]),
        autoTicks(this.view[1][0], this.view[1][1]),
        autoTicks(this.view[2][0], this.view[2][1]),
      ];
      if (this.scene.faceGrids) this.boxDirty = true;
    }
    const built = buildAxes(
      this.scene,
      this.view,
      camera,
      this.scene.theme,
      this.edgeState,
      this.tickCache,
      true
    );
    this.edgeState = built.edgeState;
    this.axes = axesMetadata(built);
    this.axisPositions = built.axisPositions;
    if (this.scene.faceGrids && this.edgeState) {
      const nextFaceKey = `${this.edgeState.nearX},${this.edgeState.nearY},${this.edgeState.zFace}`;
      if (nextFaceKey !== this.faceGridKey) {
        this.faceGridKey = nextFaceKey;
        this.boxDirty = true;
      }
    }
    if (this.boxDirty || !this.boxPositions) {
      this.boxPositions = buildBoxPositions(this.scene, this.view, this.edgeState, this.tickCache);
      this.boxDirty = false;
    }
  }

  requestDraw() {
    if (this.frame !== null || this.disposed) return;
    this.frame = window.requestAnimationFrame(() => {
      this.frame = null;
      this.draw();
    });
  }

  basis() {
    return cameraBasis(this.camera.az, this.camera.el, this.scene.camera.up);
  }

  centerShift(basis) {
    const c = this.scene.camera.center;
    if (!c || (c[0] === 0.5 && c[1] === 0.5 && c[2] === 0.5)) return null;
    const cx = (c[0] * 2 - 1) * this.scene.box[0];
    const cy = (c[1] * 2 - 1) * this.scene.box[1];
    const cz = (c[2] * 2 - 1) * this.scene.box[2];
    return [
      cx * basis.right[0] + cy * basis.right[1] + cz * basis.right[2],
      cx * basis.up[0] + cy * basis.up[1] + cz * basis.up[2],
    ];
  }

  cameraState(basis, centerShift) {
    return {
      az: this.camera.az,
      el: this.camera.el,
      dist: this.scene.camera.dist,
      perspective: this.scene.camera.perspective !== false,
      up: this.scene.camera.up,
      center: this.scene.camera.center,
      spherical: this.scene.camera.spherical,
      ...(basis ? { basis } : {}),
      ...(centerShift ? { centerShift } : {}),
    };
  }

  draw() {
    if (this.disposed) return;
    const start = window.performance.now();
    const width = this.displayWidth;
    const height = this.displayHeight;
    if (!width || !height) {
      this.resize();
      return;
    }
    const basis = this.basis();
    const centerShift = this.centerShift(basis);
    const camera = this.cameraState(basis, centerShift);
    this.refreshAxes(camera);

    const glCanvas = sharedGL.render(this.sceneKey, this.decoded, {
      pixelWidth: this.canvas.width,
      pixelHeight: this.canvas.height,
      box: this.scene.box,
      origin: this.origin,
      scale: this.scale,
      view: this.view,
      camera,
      scaleX: this.scaleX,
      scaleY: this.scaleY,
      dpr: this.dpr || 1,
      lighting: this.scene.lighting,
      boxPositions: this.boxPositions,
      axisPositions: this.axisPositions,
      axisColor: this.scene.theme.axis,
    });

    const ctx = this.canvas.getContext("2d");
    if (ctx) {
      const dpr = this.dpr || 1;
      ctx.setTransform(1, 0, 0, 1, 0, 0);
      ctx.clearRect(0, 0, this.canvas.width, this.canvas.height);
      if (glCanvas) {
        ctx.drawImage(glCanvas, 0, 0, this.canvas.width, this.canvas.height);
      }
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      if (this.axes.axes.length > 0) {
        const mathLabels = drawAxesOverlay(
          ctx,
          this.axes,
          camera,
          this.scaleX,
          this.scaleY,
          width,
          height
        );
        this.syncMathLabels(mathLabels);
      } else {
        this.syncMathLabels([]);
      }
    }

    this.counters.frames += 1;
    this.counters.paint.push(window.performance.now() - start);
    if (this.counters.paint.length > STATS_LIMIT) this.counters.paint.shift();
  }

  startPinch() {
    const points = Array.from(this.pointers.values());
    if (points.length < 2) return;
    const distance = Math.max(1, Math.hypot(points[0].x - points[1].x, points[0].y - points[1].y));
    const center = { x: (points[0].x + points[1].x) / 2, y: (points[0].y + points[1].y) / 2 };
    const basis = this.basis();
    this.gesture = {
      kind: "pinch",
      axis: pinchAxis3D(points[0], points[1], basis),
      distance,
      center,
      view: cloneView(this.view),
      basis,
      scaleX: this.scaleX,
      scaleY: this.scaleY,
    };
  }

  bindInput() {
    const root = this.root;
    const local = (event) => {
      const rect = root.getBoundingClientRect();
      return { x: event.clientX - rect.left, y: event.clientY - rect.top };
    };
    const planePoint = (point, basis, scaleX, scaleY) =>
      viewportPlanePoint(
        point.x,
        point.y,
        this.displayWidth,
        this.displayHeight,
        basis,
        scaleX,
        scaleY
      );
    const handlePinch = () => {
      if (this.gesture?.kind !== "pinch") return;
      const points = Array.from(this.pointers.values());
      if (points.length < 2) return;
      const start = this.gesture;
      const distance = Math.max(
        1,
        Math.hypot(points[0].x - points[1].x, points[0].y - points[1].y)
      );
      const center = { x: (points[0].x + points[1].x) / 2, y: (points[0].y + points[1].y) / 2 };
      const unclamped = this.canUnclampedPan();
      const scale = clamp(
        distance / start.distance,
        zoomFloor(start.view, unclamped ? null : this.bounds, start.axis),
        zoomCeiling(start.view, this.minSpans, start.axis)
      );
      const scales =
        start.axis === null
          ? [scale, scale, scale]
          : [
              start.axis === 0 ? scale : 1,
              start.axis === 1 ? scale : 1,
              start.axis === 2 ? scale : 1,
            ];
      const from = planePoint(start.center, start.basis, start.scaleX, start.scaleY);
      const to = planePoint(center, start.basis, start.scaleX, start.scaleY);
      const translate = [
        to[0] - scales[0] * from[0],
        to[1] - scales[1] * from[1],
        to[2] - scales[2] * from[2],
      ];
      const nextView = transformView(start.view, this.scene.box, scales, translate);
      this.view = unclamped ? nextView : fitView(nextView, this.bounds);
      this.viewChanged = true;
      this.requestDraw();
    };
    const capture = (event) => {
      if (!root.setPointerCapture) return;
      try {
        root.setPointerCapture(event.pointerId);
      } catch (err) {
        // The pointer is already gone.
      }
    };
    const down = (event) => {
      if (this.disposed) return;
      if (event.pointerType === "mouse" && event.button !== 0) return;
      event.preventDefault();
      if (this.resampleTimer !== null) {
        window.clearTimeout(this.resampleTimer);
        this.resampleTimer = null;
      }
      const point = local(event);
      capture(event);
      this.pointers.set(event.pointerId, point);
      if (this.pointers.size === 1) {
        this.moved = false;
        this.viewChanged = false;
        this.tapOrigin = point;
        this.gesture = {
          kind: "orbit",
          start: point,
          camera: { az: this.camera.az, el: this.camera.el },
        };
      } else {
        this.moved = true;
        this.gesture = null;
        this.startPinch();
      }
    };
    const move = (event) => {
      if (this.disposed || !this.pointers.has(event.pointerId)) return;
      event.preventDefault();
      const point = local(event);
      this.pointers.set(event.pointerId, point);
      const gesture = this.gesture;
      if (this.pointers.size === 1 && gesture?.kind === "orbit") {
        const dx = point.x - gesture.start.x;
        const dy = point.y - gesture.start.y;
        if (!this.moved) {
          if (Math.hypot(dx, dy) <= DRAG_THRESHOLD_PX) return;
          this.moved = true;
        }
        this.camera.az = gesture.camera.az - dx * ROTATE_RADIANS_PER_PIX;
        this.camera.el = clamp(
          gesture.camera.el + dy * ROTATE_RADIANS_PER_PIX,
          -MAX_ELEVATION,
          MAX_ELEVATION
        );
        this.requestDraw();
      } else if (this.pointers.size >= 2 && gesture?.kind === "pinch") {
        this.moved = true;
        handlePinch();
      }
    };
    root.addEventListener("pointerdown", down, { passive: false });
    root.addEventListener("pointermove", move, { passive: false });
    const release = (event) => {
      if (this.disposed || !this.pointers.has(event.pointerId)) return;
      this.pointers.delete(event.pointerId);
      if (this.pointers.size === 0) {
        const isTap = !this.moved && event.type === "pointerup" && this.tapOrigin;
        const now = Date.now();
        if (
          isTap &&
          this.lastTap &&
          now - this.lastTap.at < DOUBLE_TAP_MS &&
          Math.hypot(this.tapOrigin.x - this.lastTap.x, this.tapOrigin.y - this.lastTap.y) <=
            DOUBLE_TAP_MAX_DIST_PX
        ) {
          this.lastTap = null;
          this.reset();
        } else {
          if (this.viewChanged) this.scheduleResample();
          this.lastTap = isTap ? { at: now, x: this.tapOrigin.x, y: this.tapOrigin.y } : null;
        }
        this.viewChanged = false;
        this.tapOrigin = null;
        this.gesture = null;
      } else if (this.pointers.size === 1) {
        const point = Array.from(this.pointers.values())[0];
        this.gesture = {
          kind: "orbit",
          start: point,
          camera: { az: this.camera.az, el: this.camera.el },
        };
      } else {
        this.moved = true;
        this.gesture = null;
        this.startPinch();
      }
    };
    root.addEventListener("pointerup", release);
    root.addEventListener("pointercancel", release);
    root.addEventListener("lostpointercapture", release);
    this.inputHandlers = { down, move, release };
  }

  needsResample() {
    if (!this.handleId || !this.requestPlot || !this.resampleMode) return false;
    if (this.resampleMode === "densify") {
      if (this.densified) return false;
      for (let axis = 0; axis < 3; axis += 1) {
        const span = this.view[axis][1] - this.view[axis][0];
        const initSpan = this.scene.ranges[axis][1] - this.scene.ranges[axis][0];
        if (initSpan > 0 && span < initSpan * DENSIFY_ZOOM_RATIO) return true;
      }
      return false;
    }
    const axes = this.resampleMode === "domain2d" ? [0, 1] : [0, 1, 2];
    for (let i = 0; i < axes.length; i += 1) {
      const a = axes[i];
      const vLo = this.view[a][0];
      const vHi = this.view[a][1];
      const cLo = this.coverage[a][0];
      const cHi = this.coverage[a][1];
      const vSpan = vHi - vLo;
      const cSpan = cHi - cLo;
      const eps = Math.max(vSpan, cSpan, 1) * VIEW_EPSILON;
      if (vLo < cLo - eps || vHi > cHi + eps) return true;
      if (vSpan > 0 && cSpan / vSpan > RESAMPLE_ZOOM_REFINE_RATIO) return true;
    }
    return false;
  }

  scheduleResample() {
    if (this.disposed || this.pointers.size > 0 || !this.needsResample()) return;
    if (this.resampleTimer !== null) window.clearTimeout(this.resampleTimer);
    this.resampleTimer = window.setTimeout(() => {
      this.resampleTimer = null;
      void this.runResample();
    }, RESAMPLE_DEBOUNCE_MS);
  }

  async runResample() {
    if (this.disposed || this.pointers.size > 0 || !this.needsResample()) return;
    if (this.resampling) {
      this.resampleQueued = true;
      return;
    }
    this.resampling = true;
    this.resampleQueued = false;
    const seq = ++this.resampleSeq;
    const targetRanges = this.view.map(([lo, hi], axis) => {
      if (this.resampleMode === "domain2d" && axis === 2) return [lo, hi];
      if (this.resampleMode === "densify") return [lo, hi];
      const pad = (hi - lo) * RESAMPLE_MARGIN_FRACTION;
      return [lo - pad, hi + pad];
    });
    const req = { handle: this.handleId, ranges: targetRanges };
    try {
      const reply = await this.requestPlot("plot3d_resample", req, this.handleBound, () =>
        this.handleBound ? this.handleId : null
      );
      if (this.disposed || seq !== this.resampleSeq) return;
      if (!reply || reply.status !== "ok" || !reply.content) {
        if (reply?.ename === "ExpiredHandle") {
          this.handleId = null;
          this.minSpans = this.computeMinSpans();
        }
        return;
      }
      const c = reply.content;
      if (!isVec3(c.origin, false) || !isVec3(c.scale, true) || !Array.isArray(c.coverage)) return;
      const nextDecoded = decodeSceneGeometry(c, { allowEmpty: true });
      // Atomic buffer swap: live `this.view` and `this.camera` stay untouched -> zero frame jump!
      this.decoded = nextDecoded;
      this.origin = c.origin.slice(0, 3);
      this.scale = c.scale.slice(0, 3);
      this.coverage = cloneView(c.coverage);
      this.bounds = this.computeBounds();
      if (this.resampleMode === "densify") this.densified = true;
      this.counters.resamples += 1;
      this.requestDraw();
    } catch (err) {
      console.warn("3D plot resample failed", err);
    } finally {
      this.resampling = false;
      if (!this.disposed && this.resampleQueued && this.pointers.size === 0) {
        this.resampleQueued = false;
        this.scheduleResample();
      }
    }
  }

  // Updates geometry & metadata in place (e.g. Manipulate slider drag) while preserving
  // the user's current camera orbit angle (`az`, `el`).
  updateScene(nextScene) {
    if (this.disposed || !isScene(nextScene)) return false;
    let nextDecoded;
    try {
      nextDecoded = decodeSceneGeometry(nextScene);
    } catch {
      return false;
    }
    this.resampleSeq += 1;
    if (this.resampleTimer !== null) {
      window.clearTimeout(this.resampleTimer);
      this.resampleTimer = null;
    }
    const prevBox = this.scene.box;
    const prevPlotLbl = JSON.stringify(this.scene.labels || null);
    this.scene = sceneMetadata(nextScene);
    const docTheme = this.root.ownerDocument?.documentElement?.getAttribute("data-theme");
    if (docTheme === "dark" || docTheme === "light") {
      this.scene.theme = rethemeTheme(this.scene.theme, docTheme === "dark");
    }
    this.root.style?.setProperty("--woxi-plot3d-bg", this.scene.theme.background);
    this.decoded = nextDecoded;
    this.origin = nextScene.origin.slice(0, 3);
    this.scale = nextScene.scale.slice(0, 3);
    this.coverage = cloneView(nextScene.coverage);
    this.view = cloneView(this.scene.ranges);
    this.bounds = this.computeBounds();
    this.minSpans = this.computeMinSpans();
    this.initialGeom = {
      decoded: this.decoded,
      origin: this.origin.slice(),
      scale: this.scale.slice(),
      coverage: cloneView(this.coverage),
    };
    this.boxDirty = true;
    this.faceGridKey = "";
    this.tickKey = "";
    const labelsChanged = prevPlotLbl !== JSON.stringify(this.scene.labels || null);
    if (labelsChanged) {
      this.mountLabels();
      this.titleHeight = this.titleEl
        ? Math.ceil(this.titleEl.getBoundingClientRect().height + 6)
        : 0;
    }
    const boxChanged =
      prevBox[0] !== this.scene.box[0] ||
      prevBox[1] !== this.scene.box[1] ||
      prevBox[2] !== this.scene.box[2];
    if (boxChanged || labelsChanged) {
      this.envelope = projectedEnvelope(this.scene.box, this.cameraState());
      this.fitProjection();
    }
    this.requestDraw();
    return true;
  }

  reset() {
    this.resampleSeq += 1;
    if (this.resampleTimer !== null) {
      window.clearTimeout(this.resampleTimer);
      this.resampleTimer = null;
    }
    this.camera.az = this.scene.camera.az;
    this.camera.el = this.scene.camera.el;
    this.view = cloneView(this.scene.ranges);
    this.decoded = this.initialGeom.decoded;
    this.origin = this.initialGeom.origin.slice();
    this.scale = this.initialGeom.scale.slice();
    this.coverage = cloneView(this.initialGeom.coverage);
    this.bounds = this.computeBounds();
    this.densified = false;
    this.edgeState = null;
    this.faceGridKey = "";
    this.tickKey = "";
    this.boxDirty = true;
    this.viewChanged = false;
    this.requestDraw();
  }

  spin(frames, dy) {
    const total = Math.max(1, frames || 60);
    const step = dy === undefined ? 0.01 : dy;
    const started = window.performance.now();
    const startFrames = this.counters.frames;
    let frame = 0;
    return new Promise((resolve) => {
      const tick = () => {
        this.camera.az += step;
        this.requestDraw();
        frame += 1;
        if (frame >= total) {
          this.counters.spinMs = window.performance.now() - started;
          this.counters.spinDraws = this.counters.frames - startFrames;
          resolve(undefined);
        } else window.requestAnimationFrame(tick);
      };
      window.requestAnimationFrame(tick);
    });
  }

  pinchBy(factor) {
    const unclamped = this.canUnclampedPan();
    const scale = clamp(
      Number(factor) || 1.2,
      zoomFloor(this.view, unclamped ? null : this.bounds),
      zoomCeiling(this.view, this.minSpans)
    );
    const nextView = zoomView(this.view, this.scene.box, scale);
    this.view = unclamped ? nextView : fitView(nextView, this.bounds);
    this.requestDraw();
    this.scheduleResample();
  }

  counts() {
    return geometryCounts(this.decoded);
  }

  resetStats() {
    this.counters.frames = 0;
    this.counters.paint = [];
    this.counters.spinMs = 0;
    this.counters.spinDraws = 0;
    this.counters.resamples = 0;
  }

  state() {
    const counts = this.counts();
    return {
      faces: counts.faces,
      segments: counts.segments,
      instances: counts.instances,
      camera: {
        az: this.camera.az,
        el: this.camera.el,
        dist: this.scene.camera.dist,
        perspective: this.scene.camera.perspective !== false,
      },
      box: this.scene.box,
      ranges: cloneView(this.view),
      coverage: cloneView(this.coverage),
      bounds: cloneView(this.bounds),
      initialView: cloneView(this.scene.ranges),
      card: this.scene.card,
      display: { width: this.displayWidth, height: this.displayHeight },
      scaleX: this.scaleX,
      scaleY: this.scaleY,
      frames: this.counters.frames,
      spinMs: this.counters.spinMs,
      resamples: this.counters.resamples,
      resampleMode: this.resampleMode,
    };
  }

  dispose() {
    this.disposed = true;
    this.resampleSeq += 1;
    if (this.resampleTimer !== null) {
      window.clearTimeout(this.resampleTimer);
      this.resampleTimer = null;
    }
    if (this.handleId && this.handleBound && this.requestPlot) {
      const id = this.handleId;
      this.handleId = null;
      void this.requestPlot("plot3d_release", { handle: id }, true).catch(() => {});
    } else {
      this.handleId = null;
    }
    sharedGL.evictScene(this.sceneKey);
    if (this.unsubRestore) {
      this.unsubRestore();
      this.unsubRestore = null;
    }
    controllers.delete(this.root);
    if (this.observer) this.observer.disconnect();
    if (this.resizeHandler) {
      window.removeEventListener("resize", this.resizeHandler);
      this.resizeHandler = null;
    }
    if (this.inputHandlers) {
      this.root.removeEventListener("pointerdown", this.inputHandlers.down);
      this.root.removeEventListener("pointermove", this.inputHandlers.move);
      this.root.removeEventListener("pointerup", this.inputHandlers.release);
      this.root.removeEventListener("pointercancel", this.inputHandlers.release);
      this.root.removeEventListener("lostpointercapture", this.inputHandlers.release);
      this.inputHandlers = null;
    }
    this.pointers.clear();
    this.gesture = null;
    this.decoded = null;
    this.initialGeom = null;
    if (this.frame !== null) {
      window.cancelAnimationFrame(this.frame);
      this.frame = null;
    }
  }

  retheme(isDark) {
    if (this.disposed || !isDefaultTheme(this.scene.theme)) return;
    const next = rethemeTheme(this.scene.theme, Boolean(isDark));
    if (next.background === this.scene.theme.background) return;
    this.scene.theme = next;
    this.root.style?.setProperty("--woxi-plot3d-bg", next.background);
    if (this.titleEl) this.titleEl.style.color = labelColorCss(next);
    this.requestDraw();
  }
}

// Attach every rendered 3D plot to its scene. Idempotent for the same DOM.
// `bound` is false for scenes restored from a notebook file whose saved handle belongs to an
// earlier engine session. Session replay rebinds them before any resample request is sent.
export function attach(root, items, requestPlot, widgets, bound) {
  if (!root) return;
  pruneDetached();
  items = items || [];
  const plots = root.querySelectorAll(".woxi-plot3d");
  for (let index = 0; index < plots.length; index += 1) {
    const rootPlot = plots[index];
    if (controllers.has(rootPlot)) continue;
    const key = rootPlot.getAttribute("data-woxi-plot3d");
    if (key === null) continue;
    let scene = null;
    if (key.startsWith("m:")) {
      const mIdx = Number(key.slice(2));
      scene = widgets?.[mIdx]?.view?.plot3d || items[mIdx]?.initial?.plot3d || null;
    } else {
      scene = items[Number(key)]?.plot3d || null;
    }
    if (!isScene(scene)) continue;
    let controller;
    try {
      controller = new Plot3D(rootPlot, scene, requestPlot, bound);
    } catch (err) {
      console.warn("3D scene skipped", err);
      rootPlot.classList.add("woxi-plot3d-unsupported");
      continue;
    }
    if (!controller.disposed) controllers.set(rootPlot, controller);
  }
}

// Attaches or updates a single 3D scene inside a container (e.g., Manipulate view).
export function attachScene(rootPlot, scene, requestPlot) {
  if (!rootPlot || !isScene(scene)) return null;
  pruneDetached();
  const existing = controllers.get(rootPlot);
  if (existing && !existing.disposed) {
    if (existing.updateScene(scene)) return existing;
    existing.dispose();
  }
  let controller;
  try {
    controller = new Plot3D(rootPlot, scene, requestPlot);
  } catch (err) {
    console.warn("3D scene skipped", err);
    rootPlot.classList.add("woxi-plot3d-unsupported");
    return null;
  }
  if (!controller.disposed) {
    controllers.set(rootPlot, controller);
    return controller;
  }
  return null;
}

export function detach(root) {
  if (!root) return;
  for (const plot of root.querySelectorAll(".woxi-plot3d")) {
    controllers.get(plot)?.dispose();
  }
}

// Rebinds a restored 3D plot controller to the handle registered during session replay.
export function rebind(rootPlot, nextId) {
  const controller = rootPlot && controllers.get(rootPlot);
  if (controller && !controller.disposed) controller.rebindHandle(nextId);
}

export function retheme(root, isDark) {
  pruneDetached();
  if (!root || !root.querySelectorAll) return;
  for (const plot of root.querySelectorAll(".woxi-plot3d")) {
    controllers.get(plot)?.retheme(isDark);
  }
}

export function firstController() {
  pruneDetached();
  return controllers.values().next().value || null;
}

export function lastController() {
  pruneDetached();
  const values = Array.from(controllers.values());
  return values.length ? values[values.length - 1] : null;
}

function pruneDetached() {
  for (const [root, controller] of Array.from(controllers)) {
    if (controller.disposed || !root.isConnected) controller.dispose();
  }
}

export function perfLine(controller) {
  if (!controller) return "plot3d: no controller";
  const counts = controller.counts();
  const paint = controller.counters.paint.slice().sort((a, b) => a - b);
  const median = paint.length ? paint[Math.floor(paint.length / 2)] : 0;
  return (
    "plot3d faces=" +
    counts.faces +
    " segments=" +
    counts.segments +
    (counts.instances ? " inst=" + counts.instances : "") +
    " frames=" +
    controller.counters.frames +
    " paint=" +
    Math.round(median * 10) / 10 +
    "ms" +
    (controller.counters.resamples ? " resamples=" + controller.counters.resamples : "") +
    (controller.counters.spinMs
      ? " spin=" +
        Math.round(controller.counters.spinMs) +
        "ms/" +
        Math.round((1000 * controller.counters.spinDraws) / controller.counters.spinMs) +
        "fps"
      : "")
  );
}
