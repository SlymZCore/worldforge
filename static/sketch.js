// Drawing of a sketch that the world then follows, see drawing.rs.
// - The sketch is a flat map of the whole planet, one zone per pixel; its left & right edges touch. As on the globe
//   seen from outside, longitudes decrease to the right.
// - The brush has the shape it leaves on the globe: a flat map stretches what lies near the poles, so it widens there.

const SKETCH_W = 1024;
const SKETCH_H = 512;
// Letters of the zones, those of sketch.rs; the first one is the blank paper
const ZONES = [
  { letter: "w", color: [255, 255, 255], size: 800 },
  { letter: "l", color: [104, 168, 76], size: 1500 },
  { letter: "m", color: [138, 88, 44], size: 400 },
  { letter: "a", color: [242, 142, 36], size: 1200 },
  { letter: "t", color: [30, 58, 138], size: 250 },
];
const SKETCH_KEY = "worldforge-sketch";
const MAX_UNDO = 40;

const sketch = {
  zones: new Uint8Array(SKETCH_W * SKETCH_H),
  zone: 1,
  tool: "brush",
  freedom: 0.25,
  undo: [],
  redo: [],
  loaded: false,
  world: "", // mark of the last world made from this drawing, or that it was taken from
  stroke: null, // { before, last } or { lasso: [[x, y], ...] } while the button is down
  cursor: null, // on the map, in pixels
  saveTimer: null,
};

const sketchModal = document.getElementById("sketchModal");
const sketchCanvas = document.getElementById("sketchCanvas");
const sketchOverlay = document.getElementById("sketchOverlay");
const sketchPaper = sketchCanvas.getContext("2d");
const sketchImage = sketchPaper.createImageData(SKETCH_W, SKETCH_H);
const sketchSize = document.getElementById("sketchSize");
const sketchFreedom = document.getElementById("sketchFreedom");

const sketchIsOpen = () => !sketchModal.classList.contains("hidden");

// ---------------- The drawing as text ----------------
function encodeZones(zones) {
  let runs = "";
  for (let k = 0; k < zones.length; ) {
    const start = k;
    while (k < zones.length && zones[k] === zones[start]) k++;
    runs += ZONES[zones[start]].letter + (k - start);
  }
  return runs;
}

// Null if it is not a drawing of the size of ours.
function decodeZones(runs) {
  const zones = new Uint8Array(SKETCH_W * SKETCH_H);
  let k = 0;
  for (const [, letter, count] of String(runs).matchAll(/([a-z])(\d+)/g)) {
    const zone = ZONES.findIndex((z) => z.letter === letter);
    if (zone < 0) return null;
    zones.fill(zone, k, k + Number(count));
    k += Number(count);
  }
  return k === zones.length ? zones : null;
}

// Tells drawings apart without keeping them twice.
function markOf(runs) {
  let h = 0x811c9dc5;
  for (let k = 0; k < runs.length; k++) h = Math.imul(h ^ runs.charCodeAt(k), 0x01000193);
  return `${runs.length}-${h >>> 0}`;
}

// ---------------- Paper ----------------
function showZones(from = 0, to = SKETCH_H) {
  const data = sketchImage.data;
  for (let k = from * SKETCH_W; k < to * SKETCH_W; k++) {
    const [r, g, b] = ZONES[sketch.zones[k]].color;
    data[4 * k] = r;
    data[4 * k + 1] = g;
    data[4 * k + 2] = b;
    data[4 * k + 3] = 255;
  }
  sketchPaper.putImageData(sketchImage, 0, 0, 0, from, SKETCH_W, to - from);
}

// Half-width, in pixels, of a disc of the globe where it crosses the row at `y`: negative outside of it.
function discHalfWidth(y, centerY, radius) {
  const lat = Math.PI * (0.5 - y / SKETCH_H);
  const lat0 = Math.PI * (0.5 - centerY / SKETCH_H);
  const c = (Math.cos(radius) - Math.sin(lat) * Math.sin(lat0)) / Math.max(1e-9, Math.cos(lat) * Math.cos(lat0));
  if (c >= 1) return -1;
  return c <= -1 ? SKETCH_W / 2 : (Math.acos(c) / (2 * Math.PI)) * SKETCH_W;
}

const brushRadius = () => Number(sketchSize.value) / 2 / (state.params ? state.params.planet.radius_km : 6371);

function stamp(x, y, radius) {
  const reach = (radius / Math.PI) * SKETCH_H;
  const from = Math.max(0, Math.floor(y - reach));
  const to = Math.min(SKETCH_H, Math.ceil(y + reach) + 1);
  for (let row = from; row < to; row++) {
    const half = discHalfWidth(row + 0.5, y, radius);
    if (half < 0) continue;
    const start = Math.ceil(x - half - 0.5);
    const count = Math.min(SKETCH_W, Math.floor(x + half - 0.5) - start + 1);
    for (let k = 0; k < count; k++) {
      sketch.zones[row * SKETCH_W + ((((start + k) % SKETCH_W) + SKETCH_W) % SKETCH_W)] = sketch.zone;
    }
  }
  // Smaller than a pixel, it still leaves a mark.
  sketch.zones[Math.min(SKETCH_H - 1, Math.floor(y)) * SKETCH_W + (((Math.floor(x) % SKETCH_W) + SKETCH_W) % SKETCH_W)] = sketch.zone;
  return [from, to];
}

function brushTo(x, y) {
  const radius = brushRadius();
  const [x0, y0] = sketch.stroke.last;
  const length = Math.hypot(x - x0, y - y0) * (Math.PI / SKETCH_H);
  const steps = Math.max(1, Math.min(600, Math.ceil(length / Math.max(radius / 4, 0.004))));
  let [from, to] = [SKETCH_H, 0];
  for (let k = 1; k <= steps; k++) {
    const rows = stamp(x0 + ((x - x0) * k) / steps, y0 + ((y - y0) * k) / steps, radius);
    from = Math.min(from, rows[0]);
    to = Math.max(to, rows[1]);
  }
  sketch.stroke.last = [x, y];
  showZones(from, to);
}

function lassoPath(ctx, points, shift) {
  ctx.moveTo(points[0][0] + shift, points[0][1]);
  for (const [x, y] of points) ctx.lineTo(x + shift, y);
  ctx.closePath();
}

function fillLasso(points) {
  if (points.length < 3) return;
  const mask = new OffscreenCanvas(SKETCH_W, SKETCH_H).getContext("2d");
  mask.beginPath();
  // What sticks out on one side comes back on the other.
  for (const shift of [-SKETCH_W, 0, SKETCH_W]) lassoPath(mask, points, shift);
  mask.fill();
  const { data } = mask.getImageData(0, 0, SKETCH_W, SKETCH_H);
  for (let k = 0; k < sketch.zones.length; k++) if (data[4 * k + 3] > 127) sketch.zones[k] = sketch.zone;
  showZones();
}

// ---------------- Grid & cursor ----------------
function drawSketchOverlay() {
  const ctx = sketchOverlay.getContext("2d");
  const box = sketchOverlay.getBoundingClientRect();
  const ratio = window.devicePixelRatio || 1;
  const [w, h] = [Math.round(box.width * ratio), Math.round(box.height * ratio)];
  if (!w || !h) return;
  if (sketchOverlay.width !== w || sketchOverlay.height !== h) [sketchOverlay.width, sketchOverlay.height] = [w, h];
  ctx.setTransform(1, 0, 0, 1, 0, 0);
  ctx.clearRect(0, 0, w, h);
  ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
  const [width, height] = [box.width, box.height];

  // Dark on a light halo: readable on the paper as on the colors
  const line = (x0, y0, x1, y1, color, dash = []) => {
    for (const [style, thickness] of [["rgba(255,255,255,0.35)", 2.5], [color, 1]]) {
      ctx.strokeStyle = style;
      ctx.lineWidth = thickness;
      ctx.setLineDash(dash);
      ctx.beginPath();
      ctx.moveTo(x0, y0);
      ctx.lineTo(x1, y1);
      ctx.stroke();
    }
  };
  const at = (latDeg) => Math.round((0.5 - latDeg / 180) * height) + 0.5;
  for (let lon = 30; lon < 360; lon += 30) {
    const x = Math.round((lon / 360) * width) + 0.5;
    line(x, 0, x, height, "rgba(30,41,59,0.20)");
  }
  for (const lat of [-60, -30, 30, 60]) line(0, at(lat), width, at(lat), "rgba(30,41,59,0.20)");

  const tilt = (axialTilt() * 180) / Math.PI;
  const circles = [[0, "Équateur", "rgba(190,24,60,0.75)", []]];
  if (tilt > 3) {
    for (const side of [1, -1]) {
      circles.push([side * tilt, "Tropique", "rgba(180,83,9,0.75)", [7, 5]]);
      circles.push([side * (90 - tilt), "Cercle polaire", "rgba(3,105,161,0.8)", [7, 5]]);
    }
  }
  ctx.font = '600 11px "Segoe UI", system-ui, sans-serif';
  ctx.textBaseline = "middle";
  for (const [lat, name, color, dash] of circles) {
    line(0, at(lat), width, at(lat), color, dash);
    ctx.setLineDash([]);
    ctx.fillStyle = "rgba(255,255,255,0.85)";
    ctx.fillRect(6, at(lat) - 8, ctx.measureText(name).width + 10, 16);
    ctx.fillStyle = color.replace(/[\d.]+\)$/, "1)");
    ctx.fillText(name, 11, at(lat) + 0.5);
  }

  // From here on in pixels of the sketch
  ctx.setLineDash([]);
  ctx.save();
  ctx.scale(width / SKETCH_W, height / SKETCH_H);
  const pixel = SKETCH_W / width;
  const outline = (draw) => {
    ctx.beginPath();
    for (const shift of [-SKETCH_W, 0, SKETCH_W]) draw(shift);
    for (const [style, thickness] of [["rgba(255,255,255,0.9)", 3.5], ["rgba(15,23,42,0.95)", 1.5]]) {
      ctx.strokeStyle = style;
      ctx.lineWidth = thickness * pixel;
      ctx.stroke();
    }
  };
  if (sketch.stroke?.lasso) {
    const points = sketch.stroke.lasso;
    ctx.beginPath();
    for (const shift of [-SKETCH_W, 0, SKETCH_W]) lassoPath(ctx, points, shift);
    ctx.fillStyle = `rgba(${ZONES[sketch.zone].color.join(",")},0.45)`;
    ctx.fill();
    outline((shift) => lassoPath(ctx, points, shift));
  } else if (sketch.cursor && sketch.tool === "brush") {
    const [x, y] = sketch.cursor;
    const radius = brushRadius();
    const reach = (radius / Math.PI) * SKETCH_H;
    const [top, bottom] = [Math.max(0, y - reach), Math.min(SKETCH_H, y + reach)];
    const sides = [];
    for (let k = 0; k <= 64; k++) {
      // Closer together where the outline turns
      const row = top + (bottom - top) * (0.5 - 0.5 * Math.cos((Math.PI * k) / 64));
      sides.push([row, Math.max(0, discHalfWidth(row, y, radius))]);
    }
    outline((shift) => {
      sides.forEach(([row, half], k) => (k ? ctx.lineTo(x + shift - half, row) : ctx.moveTo(x + shift - half, row)));
      for (const [row, half] of sides.toReversed()) ctx.lineTo(x + shift + half, row);
      ctx.closePath();
    });
  }
  ctx.restore();
}

let overlayAsked = false;
function refreshSketchOverlay() {
  if (overlayAsked) return;
  overlayAsked = true;
  requestAnimationFrame(() => {
    overlayAsked = false;
    if (sketchIsOpen()) drawSketchOverlay();
  });
}

// ---------------- State of the controls ----------------
function refreshSketchControls() {
  for (const b of document.querySelectorAll("[data-zone]")) {
    const on = ZONES[sketch.zone].letter === b.dataset.zone;
    b.classList.toggle("active", on);
    b.setAttribute("aria-pressed", on);
  }
  for (const b of document.querySelectorAll("[data-tool]")) {
    b.classList.toggle("active", sketch.tool === b.dataset.tool);
    b.setAttribute("aria-pressed", sketch.tool === b.dataset.tool);
  }
  sketchSize.value = ZONES[sketch.zone].size;
  sketchSize.disabled = sketch.tool !== "brush";
  document.getElementById("sketchSizeVal").textContent = `${Number(sketchSize.value).toLocaleString("fr-FR")} km`;
  sketchFreedom.value = sketch.freedom;
  document.getElementById("btnSketchUndo").disabled = !sketch.undo.length;
  document.getElementById("btnSketchRedo").disabled = !sketch.redo.length;
  document.getElementById("btnSketchClear").disabled = !sketch.zones.some((z) => z !== 0);
  const go = document.getElementById("btnSketchGenerate");
  go.disabled = !sketch.zones.some((z) => z >= 1 && z <= 3);
  go.title = go.disabled ? "Dessine d'abord une terre, des montagnes ou un archipel" : "";
}

function saveDraft() {
  clearTimeout(sketch.saveTimer);
  const draft = { freedom: sketch.freedom, world: sketch.world, runs: encodeZones(sketch.zones) };
  try { localStorage.setItem(SKETCH_KEY, JSON.stringify(draft)); } catch { /* private browsing, or no room left */ }
}

function sketchChanged() {
  refreshSketchControls();
  refreshSketchOverlay();
  clearTimeout(sketch.saveTimer);
  sketch.saveTimer = setTimeout(saveDraft, 300);
}

// ---------------- Changes that can be undone ----------------
function remember(before) {
  if (before.every((z, k) => z === sketch.zones[k])) return;
  sketch.undo.push(before);
  if (sketch.undo.length > MAX_UNDO) sketch.undo.shift();
  sketch.redo = [];
}

function replaceZones(zones) {
  const before = sketch.zones;
  sketch.zones = zones;
  remember(before);
  showZones();
  sketchChanged();
}

function stepBack(from, to) {
  if (sketch.stroke || !from.length) return;
  to.push(sketch.zones);
  sketch.zones = from.pop();
  showZones();
  sketchChanged();
}

const undoSketch = () => stepBack(sketch.undo, sketch.redo);
const redoSketch = () => stepBack(sketch.redo, sketch.undo);

// ---------------- Pointer ----------------
// Left & right of the map, positions go on: the planet is round.
function sketchPoint(e) {
  const box = sketchOverlay.getBoundingClientRect();
  const y = ((e.clientY - box.top) / box.height) * SKETCH_H;
  return [((e.clientX - box.left) / box.width) * SKETCH_W, Math.max(0, Math.min(SKETCH_H - 0.01, y))];
}

sketchOverlay.addEventListener("pointerdown", (e) => {
  if (e.button !== 0 || sketch.stroke) return;
  sketchOverlay.setPointerCapture(e.pointerId);
  const at = sketchPoint(e);
  sketch.cursor = at;
  sketch.stroke = { before: sketch.zones.slice(), last: at };
  if (sketch.tool === "lasso") sketch.stroke.lasso = [at];
  else brushTo(...at);
  refreshSketchOverlay();
});

sketchOverlay.addEventListener("pointermove", (e) => {
  sketch.cursor = sketchPoint(e);
  if (sketch.stroke?.lasso) sketch.stroke.lasso.push(sketch.cursor);
  else if (sketch.stroke) brushTo(...sketch.cursor);
  refreshSketchOverlay();
});

function endStroke() {
  if (!sketch.stroke) return;
  const { before, lasso } = sketch.stroke;
  sketch.stroke = null;
  if (lasso) fillLasso(lasso);
  remember(before);
  sketchChanged();
}
sketchOverlay.addEventListener("pointerup", endStroke);
sketchOverlay.addEventListener("pointercancel", endStroke);
sketchOverlay.addEventListener("pointerleave", () => {
  if (sketch.stroke) return;
  sketch.cursor = null;
  refreshSketchOverlay();
});
new ResizeObserver(refreshSketchOverlay).observe(sketchOverlay);

// ---------------- Opening & closing ----------------
function loadDraft() {
  if (sketch.loaded) return;
  sketch.loaded = true;
  let draft = null;
  try { draft = JSON.parse(localStorage.getItem(SKETCH_KEY)); } catch { /* private browsing, or damaged */ }
  const zones = draft && decodeZones(draft.runs);
  if (!zones) return;
  sketch.zones = zones;
  if (draft.freedom >= 0 && draft.freedom <= 1) sketch.freedom = draft.freedom;
  sketch.world = String(draft.world ?? "");
}

function openSketch() {
  loadDraft();
  // A draft goes before the sketch of the world it comes from, but not before that of another world.
  const drawn = state.params?.sketch;
  const zones = drawn && markOf(drawn.runs) !== sketch.world && decodeZones(drawn.runs);
  sketchModal.classList.remove("hidden");
  state.keysDown.clear();
  sketchModal.querySelector(".modal-dialog").focus();
  if (zones) {
    sketch.freedom = drawn.freedom;
    sketch.world = markOf(drawn.runs);
    replaceZones(zones);
  } else {
    showZones();
    refreshSketchControls();
  }
  refreshSketchOverlay();
}

function closeSketch() {
  endStroke();
  saveDraft();
  sketch.cursor = null;
  sketchModal.classList.add("hidden");
}

// Before the shortcuts of the globe, which must not see the keys pressed while drawing
window.addEventListener("keydown", (e) => {
  if (!sketchIsOpen()) return;
  e.stopPropagation();
  const key = e.key.toLowerCase();
  if (key === "escape") closeSketch();
  else if ((e.ctrlKey || e.metaKey) && key === "z") (e.shiftKey ? redoSketch : undoSketch)();
  else if ((e.ctrlKey || e.metaKey) && key === "y") redoSketch();
  else return;
  e.preventDefault();
}, true);

document.getElementById("btnSketch").addEventListener("click", openSketch);
document.getElementById("btnEditSketch").addEventListener("click", openSketch);
for (const id of ["btnCloseSketch", "sketchBackdrop"]) document.getElementById(id).addEventListener("click", closeSketch);

// ---------------- Tools ----------------
for (const b of document.querySelectorAll("[data-zone]")) {
  const zone = ZONES.findIndex((z) => z.letter === b.dataset.zone);
  b.querySelector("i").style.background = `rgb(${ZONES[zone].color.join(",")})`;
  b.addEventListener("click", () => {
    sketch.zone = zone;
    refreshSketchControls();
  });
}
for (const b of document.querySelectorAll("[data-tool]")) {
  b.addEventListener("click", () => {
    sketch.tool = b.dataset.tool;
    refreshSketchControls();
  });
}
// Each color keeps its own size: a chain is thinner than a continent.
sketchSize.addEventListener("input", () => {
  ZONES[sketch.zone].size = Number(sketchSize.value);
  refreshSketchControls();
});
sketchFreedom.addEventListener("input", () => {
  sketch.freedom = Number(sketchFreedom.value);
  sketchChanged();
});
document.getElementById("btnSketchUndo").addEventListener("click", undoSketch);
document.getElementById("btnSketchRedo").addEventListener("click", redoSketch);
document.getElementById("btnSketchClear").addEventListener("click", () => replaceZones(new Uint8Array(SKETCH_W * SKETCH_H)));

document.getElementById("btnSketchWorld").addEventListener("click", async (e) => {
  const button = e.currentTarget;
  button.disabled = true;
  try {
    const res = await fetch("/api/sketch");
    const zones = res.ok && decodeZones((await res.json()).runs);
    if (!zones) throw new Error(`erreur ${res.status}`);
    // This world already has its bays & capes.
    sketch.freedom = 0.1;
    replaceZones(zones);
  } catch (error) {
    alert(`Impossible de reprendre le monde actuel :\n\n${error.message}`);
  } finally {
    button.disabled = false;
  }
});

// ---------------- The world made from it ----------------
document.getElementById("btnSketchGenerate").addEventListener("click", async () => {
  const before = state.params;
  const runs = encodeZones(sketch.zones);
  const params = structuredClone(before);
  params.sketch = { width: SKETCH_W, height: SKETCH_H, freedom: sketch.freedom, runs };
  const world = sketch.world;
  closeSketch();
  clearTimeout(state.debounceTimer);
  stopTimelinePlayback();
  state.params = params;
  // Continents have not drifted yet from where they were drawn.
  let done = false;
  try {
    done = await setGeologicalTime(0, true);
  } finally {
    // Marked before its world is there, a drawing would give way to that of the world before.
    if (done) sketch.world = markOf(runs);
    else if (state.params === params) {
      sketch.world = world;
      state.params = before;
      syncControlsFromParams(before);
    }
    saveDraft();
  }
});

document.getElementById("btnDropSketch").addEventListener("click", () => {
  clearTimeout(state.debounceTimer);
  stopTimelinePlayback();
  state.params = structuredClone(state.params);
  delete state.params.sketch;
  const preset = state.presets.find((p) => p.id === state.params.preset);
  setGeologicalTime(preset ? preset.params.tectonics.drift_myr : 80, true);
});

// What the drawing decides can no longer be set. Called by app.js whenever the world changes.
function showSketchState(params) {
  const drawn = !!params.sketch;
  document.getElementById("sketchCard").classList.toggle("hidden", !drawn);
  for (const [id, text] of [
    ["contRatio", (v) => `${Math.round(v * 100)}%`],
    ["supercontinentCycle", (v) => `${Math.round(v * 100)}%`],
    ["landFraction", (v) => `${Math.round(v * 100)}%`],
  ]) {
    const slider = document.getElementById(id);
    slider.disabled = drawn;
    slider.closest(".field").title = drawn ? "Sans effet sur un monde dessiné : c'est le croquis qui place les terres." : "";
    slider.closest(".field").classList.toggle("field-off", drawn);
    document.getElementById(`${id}Val`).textContent = drawn ? "croquis" : text(slider.value);
  }
}
