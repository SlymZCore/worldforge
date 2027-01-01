// Drawing of a sketch that the world then follows, see drawing.rs.
// - The sketch is a flat map of the whole planet, one zone per pixel; its left & right edges touch. As on the globe
//   seen from outside, longitudes decrease to the right.
// - The brush has the shape it leaves on the globe: a flat map stretches what lies near the poles, so it widens there.

const SKETCH_W = 4096;
const SKETCH_H = 2048;
// Letters of the zones, those of sketch.rs; the first one is the blank paper
const ZONES = [
  { letter: "w", color: [255, 255, 255] },
  { letter: "l", color: [104, 168, 76] },
  { letter: "m", color: [138, 88, 44] },
  { letter: "a", color: [242, 142, 36] },
  { letter: "t", color: [30, 58, 138] },
];
// Biomes that can be painted over the land, those of Biome::PAINTED in the same order; the first one leaves it to the climate.
const BIOMES = [
  { letter: "_" },
  { letter: "A", color: [240, 248, 255], name: "Calotte glaciaire", hint: "Glace et neige toute l'année" },
  { letter: "B", color: [158, 164, 176], name: "Toundra", hint: "Mousses et lichens sur un sol gelé" },
  { letter: "C", color: [24, 84, 104], name: "Taïga", hint: "Forêt de conifères aux hivers rudes" },
  { letter: "D", color: [18, 92, 26], name: "Forêt tempérée", hint: "Feuillus, pluies toute l'année" },
  { letter: "E", color: [206, 226, 110], name: "Prairie", hint: "Steppe et prairie tempérées, presque sans arbres" },
  { letter: "F", color: [196, 178, 160], name: "Désert froid", hint: "Sec, avec des hivers glacés" },
  { letter: "G", color: [150, 132, 30], name: "Maquis", hint: "Climat méditerranéen : étés secs, hivers doux" },
  { letter: "H", color: [250, 204, 92], name: "Désert chaud", hint: "Un désert comme le Sahara, presque sans pluie" },
  { letter: "I", color: [214, 122, 84], name: "Brousse", hint: "Buissons épars, semi-aride" },
  { letter: "J", color: [246, 236, 40], name: "Savane", hint: "Hautes herbes et arbres isolés, une saison des pluies" },
  { letter: "K", color: [60, 214, 150], name: "Forêt tropicale sèche", hint: "Chaude, avec une longue saison sèche" },
  { letter: "L", color: [0, 58, 52], name: "Forêt tropicale humide", hint: "Jungle, chaude et pluvieuse toute l'année" },
];
const SKETCH_KEY = "worldforge-sketch";
const MAX_UNDO = 40;
const MIN_BRUSH_KM = 20;
const MAX_BRUSH_KM = 3000;
const MAX_ZOOM = 16;
const TRACE_PIXELS = 1.3e6; // size at which trace.js reads all images

const sketch = {
  zones: new Uint8Array(SKETCH_W * SKETCH_H),
  runs: `w${SKETCH_W * SKETCH_H}`, // the zones as text, but for the stroke being drawn
  biomes: new Uint8Array(SKETCH_W * SKETCH_H), // painted over the land
  biomeRuns: "", // the same as text, empty if there are none
  zone: 1,
  biome: null, // the one being painted instead of the zone
  tool: "brush",
  size: 800, // of the brush, in km
  view: { zoom: 1, x: 0, y: 0 }, // part of the map in sight: its top left corner, from 0 to 1
  hand: false, // the space bar is down: the map is dragged instead of drawn on
  freedom: 0.25,
  undo: [],
  redo: [],
  loaded: false,
  world: "", // mark of the last world made from this drawing, or that it was taken from
  ref: [0, 0], // how far the reference image is from the middle, in % of the map
  stroke: null, // { last }, with { lasso: [[x, y], ...] }, { ref } or { pan } too, while the button is down
  cursor: null, // on the map, in pixels
  saveTimer: null,
};

const sketchModal = document.getElementById("sketchModal");
const sketchCanvas = document.getElementById("sketchCanvas");
const sketchOverlay = document.getElementById("sketchOverlay");
const sketchPaper = sketchCanvas.getContext("2d");
const sketchImage = sketchPaper.createImageData(SKETCH_W, SKETCH_H);
const sketchPixels = new Uint32Array(sketchImage.data.buffer);
const zoneInks = new Uint32Array(new Uint8Array(ZONES.flatMap((z) => [...z.color, 255])).buffer);
const biomeInks = new Uint32Array(new Uint8Array(BIOMES.flatMap((b) => [...(b.color ?? [0, 0, 0]), 255])).buffer);
const sketchSize = document.getElementById("sketchSize");
const sketchFreedom = document.getElementById("sketchFreedom");
const sketchZoom = document.getElementById("sketchZoom");

const sketchIsOpen = () => !sketchModal.classList.contains("hidden");

// ---------------- The drawing as text ----------------
const holdsBiomes = (zone) => zone >= 1 && zone <= 3; // neither the ocean nor a trench

function encodeZones(zones, kinds = ZONES) {
  let runs = "";
  for (let k = 0; k < zones.length; ) {
    const start = k;
    while (k < zones.length && zones[k] === zones[start]) k++;
    runs += kinds[zones[start]].letter + (k - start);
  }
  return runs;
}

const encodeBiomes = (biomes) => (biomes.some((b) => b) ? encodeZones(biomes, BIOMES) : "");
// None if they are missing or damaged
const decodeBiomes = (runs) => (runs && decodeZones(runs, BIOMES)) || new Uint8Array(SKETCH_W * SKETCH_H);

// Null if it is not a drawing. Those of another size, as older ones are, are brought to ours.
function decodeZones(runs, kinds = ZONES) {
  const text = String(runs);
  const found = [];
  const ends = [];
  let end = 0;
  for (let k = 0; k < text.length; ) {
    const zone = kinds.findIndex((z) => z.letter === text[k]);
    const from = ++k;
    while (text.charCodeAt(k) < 58) k++;
    end += parseInt(text.slice(from, k), 10);
    if (zone < 0 || !(end <= SKETCH_W * SKETCH_H)) return null;
    found.push(zone);
    ends.push(end);
  }
  const height = Math.sqrt(end / 2);
  if (!height || !Number.isInteger(height)) return null;
  const drawn = new Uint8Array(end);
  found.forEach((zone, k) => drawn.fill(zone, ends[k - 1] ?? 0, ends[k]));
  if (height === SKETCH_H) return drawn;
  const zones = new Uint8Array(SKETCH_W * SKETCH_H);
  for (let k = 0; k < zones.length; k++) {
    const row = Math.floor((Math.floor(k / SKETCH_W) * height) / SKETCH_H);
    zones[k] = drawn[row * 2 * height + Math.floor(((k % SKETCH_W) * height) / SKETCH_H)];
  }
  return zones;
}

// Tells drawings apart without keeping them twice.
function markOf({ runs: zones, biomes }) {
  const runs = zones + (biomes ?? "");
  let h = 0x811c9dc5;
  for (let k = 0; k < runs.length; k++) h = Math.imul(h ^ runs.charCodeAt(k), 0x01000193);
  return `${runs.length}-${h >>> 0}`;
}

// ---------------- Paper ----------------
const wrapColumn = (x) => ((x % SKETCH_W) + SKETCH_W) % SKETCH_W;

// Repaints a part of the map: biomes are stripes, between which the zones stay in sight. The part may stick
// out of the left & right edges.
function showZones(left = 0, top = 0, right = SKETCH_W, bottom = SKETCH_H) {
  const from = right - left < SKETCH_W ? wrapColumn(left) : 0;
  const to = from + Math.min(SKETCH_W, right - left);
  for (const [start, end] of [[from, Math.min(SKETCH_W, to)], [0, to - SKETCH_W]]) {
    if (end <= start || bottom <= top) continue;
    for (let row = top * SKETCH_W; row < bottom * SKETCH_W; row += SKETCH_W) {
      for (let k = row + start; k < row + end; k++) {
        const [zone, biome] = [sketch.zones[k], sketch.biomes[k]];
        const striped = biome && (k + row / SKETCH_W) % 32 < 20 && holdsBiomes(zone);
        sketchPixels[k] = striped ? biomeInks[biome] : zoneInks[zone];
      }
    }
    sketchPaper.putImageData(sketchImage, 0, 0, start, top, end - start, bottom - top);
  }
}

// Half-width, in pixels, of a disc of the globe where it crosses the row at `y`: negative outside of it.
function discHalfWidth(y, centerY, radius) {
  const lat = Math.PI * (0.5 - y / SKETCH_H);
  const lat0 = Math.PI * (0.5 - centerY / SKETCH_H);
  const c = (Math.cos(radius) - Math.sin(lat) * Math.sin(lat0)) / Math.max(1e-9, Math.cos(lat) * Math.cos(lat0));
  if (c >= 1) return -1;
  return c <= -1 ? SKETCH_W / 2 : (Math.acos(c) / (2 * Math.PI)) * SKETCH_W;
}

const brushRadius = () => sketch.size / 2 / (state.params ? state.params.planet.radius_km : 6371);

// Paints a run of pixels. The sea has no biome.
function paintRun(from, to) {
  if (sketch.biome === null) sketch.zones.fill(sketch.zone, from, to);
  else for (let k = from; k < to; k++) if (holdsBiomes(sketch.zones[k])) sketch.biomes[k] = sketch.biome;
}

// Returns the part of the map it touches: left, top, right, bottom.
function stamp(x, y, radius) {
  const reach = (radius / Math.PI) * SKETCH_H;
  const from = Math.max(0, Math.floor(y - reach));
  const to = Math.min(SKETCH_H, Math.ceil(y + reach) + 1);
  // Smaller than a pixel, it still leaves a mark.
  let [left, right] = [Math.floor(x), Math.floor(x) + 1];
  const middle = Math.floor(y) * SKETCH_W + wrapColumn(left);
  paintRun(middle, middle + 1);
  for (let row = from; row < to; row++) {
    const half = discHalfWidth(row + 0.5, y, radius);
    const start = Math.ceil(x - half - 0.5);
    const count = Math.min(SKETCH_W, Math.floor(x + half - 0.5) - start + 1);
    if (half < 0 || count <= 0) continue;
    const first = row * SKETCH_W;
    const end = wrapColumn(start) + count;
    paintRun(first + wrapColumn(start), first + Math.min(SKETCH_W, end));
    if (end > SKETCH_W) paintRun(first, first + end - SKETCH_W);
    left = Math.min(left, start);
    right = Math.max(right, start + count);
  }
  return [left, from, right, to];
}

function brushTo(x, y) {
  const radius = brushRadius();
  const [x0, y0] = sketch.stroke.last;
  const steps = Math.max(1, Math.ceil(Math.hypot(x - x0, y - y0) / Math.max(0.5, (radius / Math.PI) * SKETCH_H / 5)));
  const touched = [Infinity, Infinity, -Infinity, -Infinity];
  for (let k = 1; k <= steps; k++) {
    const part = stamp(x0 + ((x - x0) * k) / steps, y0 + ((y - y0) * k) / steps, radius);
    part.forEach((v, i) => { touched[i] = (i < 2 ? Math.min : Math.max)(touched[i], v); });
  }
  sketch.stroke.last = [x, y];
  showZones(...touched);
}

function lassoPath(ctx, points, shift) {
  ctx.moveTo(points[0][0] + shift, points[0][1]);
  for (const [x, y] of points) ctx.lineTo(x + shift, y);
  ctx.closePath();
}

function fillLasso(points) {
  if (points.length < 3) return;
  const [xs, ys] = [points.map((p) => p[0]), points.map((p) => p[1])];
  const least = (values) => Math.floor(values.reduce((a, b) => Math.min(a, b)));
  const most = (values) => Math.floor(values.reduce((a, b) => Math.max(a, b))) + 1;
  const [left, top, right, bottom] = [least(xs), least(ys), most(xs), most(ys)];
  const mask = new OffscreenCanvas(right - left, bottom - top).getContext("2d", { willReadFrequently: true });
  mask.translate(-left, -top);
  mask.beginPath();
  lassoPath(mask, points, 0);
  mask.fill();
  const { data, width, height } = mask.getImageData(0, 0, right - left, bottom - top);
  // What sticks out on one side comes back on the other.
  for (let k = 0; k < width * height; k++) {
    if (data[4 * k + 3] <= 127) continue;
    const at = (top + Math.floor(k / width)) * SKETCH_W + wrapColumn(left + (k % width));
    paintRun(at, at + 1);
  }
  showZones(left, top, right, bottom);
}

// ---------------- Zoom ----------------
// Shows the map `zoom` times larger, from a point of it on: it always fills its frame.
function placeSheet(zoom, x, y) {
  zoom = Math.max(1, Math.min(MAX_ZOOM, zoom));
  [x, y] = [x, y].map((v) => Math.max(0, Math.min(1 - 1 / zoom, v)));
  sketch.view = { zoom, x, y };
  document.getElementById("sketchSheet").style.transform = `scale(${zoom}) translate(${-100 * x}%, ${-100 * y}%)`;
  sketchZoom.textContent = `Zoom ${Math.round(zoom * 100)} %`;
  sketchZoom.classList.toggle("hidden", zoom === 1);
  refreshSketchOverlay();
}
sketchZoom.addEventListener("click", () => placeSheet(1, 0, 0));

// The arrows move the map for as long as they are down, two at once for a diagonal.
const ARROWS = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };
const arrowsDown = new Set();
function glideSheet(before) {
  requestAnimationFrame((now) => {
    if (!arrowsDown.size) return;
    if (before && !sketch.stroke) {
      const { zoom, x, y } = sketch.view;
      const step = (0.7 * Math.min(50, now - before)) / 1000 / zoom; // 70 % of what is in sight per second
      const [dx, dy] = [0, 1].map((k) => [...arrowsDown].reduce((sum, code) => sum + ARROWS[code][k], 0));
      placeSheet(zoom, x + dx * step, y + dy * step);
      // The brush stays under the mouse.
      if (sketch.cursor) sketch.cursor = [sketch.cursor[0] + (sketch.view.x - x) * SKETCH_W, sketch.cursor[1] + (sketch.view.y - y) * SKETCH_H];
    }
    glideSheet(now);
  });
}

// Notches of the wheel, up being positive. A touchpad gives small parts of them, but for a pinch, which comes as
// whole notches that only `deltaY` tells apart.
function wheelNotches(e) {
  const pixels = Math.abs(e.deltaY) * [1, 33, 800][e.deltaMode];
  return -Math.sign(e.deltaY) * Math.min(Math.abs(e.wheelDeltaY) / 120, pixels / 25, 3);
}

sketchModal.addEventListener("wheel", (e) => {
  const onMap = e.target === sketchOverlay;
  if (onMap || e.ctrlKey) e.preventDefault(); // with ctrl, the browser would zoom the whole page
  if (!onMap) return;
  sketch.cursor = sketchPoint(e);
  if (e.ctrlKey) {
    const { zoom, x, y } = sketch.view;
    const next = Math.max(1, Math.min(MAX_ZOOM, zoom * 2 ** (wheelNotches(e) / 3)));
    // The point under the cursor stays there.
    const [u, v] = [sketch.cursor[0] / SKETCH_W, sketch.cursor[1] / SKETCH_H];
    placeSheet(next, u - ((u - x) * zoom) / next, v - ((v - y) * zoom) / next);
    sketch.cursor = sketchPoint(e);
  } else if (sketch.tool === "brush") {
    setBrush(sketch.size * 2 ** (wheelNotches(e) / 4));
    if (sketch.stroke && !sketch.stroke.pan) brushTo(...sketch.cursor);
  }
}, { passive: false });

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
  const { zoom, x: left, y: top } = sketch.view;
  const [width, height] = [box.width * zoom, box.height * zoom]; // of the whole map
  // Smaller than those of the screen, its pixels are averaged: some would be skipped.
  sketchCanvas.style.imageRendering = width * ratio < SKETCH_W ? "" : "pixelated";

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
  const at = (latDeg) => Math.round((0.5 - latDeg / 180 - top) * height) + 0.5;
  for (let lon = 30; lon < 360; lon += 30) {
    const x = Math.round((lon / 360 - left) * width) + 0.5;
    line(x, 0, x, box.height, "rgba(30,41,59,0.20)");
  }
  for (const lat of [-60, -30, 30, 60]) line(0, at(lat), box.width, at(lat), "rgba(30,41,59,0.20)");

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
    line(0, at(lat), box.width, at(lat), color, dash);
    ctx.setLineDash([]);
    ctx.fillStyle = "rgba(255,255,255,0.85)";
    ctx.fillRect(6, at(lat) - 8, ctx.measureText(name).width + 10, 16);
    ctx.fillStyle = color.replace(/[\d.]+\)$/, "1)");
    ctx.fillText(name, 11, at(lat) + 0.5);
  }

  // From here on in pixels of the sketch
  ctx.setLineDash([]);
  ctx.save();
  ctx.translate(-left * width, -top * height);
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
    ctx.fillStyle = `rgba(${((sketch.biome === null ? ZONES[sketch.zone] : BIOMES[sketch.biome]).color ?? [255, 255, 255]).join(",")},0.45)`;
    ctx.fill();
    outline((shift) => lassoPath(ctx, points, shift));
  } else if (sketch.cursor && sketch.tool === "brush" && !sketchRuler.on && !sketch.hand && !sketch.stroke?.pan) {
    const [x, y] = sketch.cursor;
    const radius = brushRadius();
    const reach = (radius / Math.PI) * SKETCH_H;
    const [from, to] = [Math.max(0, y - reach), Math.min(SKETCH_H, y + reach)];
    const sides = [];
    for (let k = 0; k <= 64; k++) {
      // Closer together where the outline turns
      const row = from + (to - from) * (0.5 - 0.5 * Math.cos((Math.PI * k) / 64));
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
    const on = sketch.biome === null && ZONES[sketch.zone].letter === b.dataset.zone;
    b.classList.toggle("active", on);
    b.setAttribute("aria-pressed", on);
  }
  for (const b of document.querySelectorAll("[data-biome]")) {
    const on = sketch.biome === Number(b.dataset.biome);
    b.classList.toggle("active", on);
    b.setAttribute("aria-pressed", on);
  }
  for (const b of document.querySelectorAll("[data-tool]")) {
    b.classList.toggle("active", sketch.tool === b.dataset.tool);
    b.setAttribute("aria-pressed", sketch.tool === b.dataset.tool);
  }
  // Even steps of the slider multiply the size.
  sketchSize.value = Math.log(sketch.size / MIN_BRUSH_KM) / Math.log(MAX_BRUSH_KM / MIN_BRUSH_KM);
  sketchSize.disabled = sketch.tool !== "brush";
  const size = `${Number(sketch.size.toPrecision(2)).toLocaleString("fr-FR")} km`;
  sketchSize.setAttribute("aria-valuetext", size);
  document.getElementById("sketchSizeVal").textContent = size;
  sketchOverlay.style.cursor = sketch.stroke?.pan ? "grabbing" : sketch.hand ? "grab" : sketchRuler.on ? "crosshair" : sketch.tool === "ref" ? "move" : "";
  sketchFreedom.value = sketch.freedom;
  document.getElementById("btnSketchUndo").disabled = !sketch.undo.length;
  document.getElementById("btnSketchRedo").disabled = !sketch.redo.length;
  document.getElementById("btnSketchClear").disabled = !/[^w\d]/.test(sketch.runs);
  const go = document.getElementById("btnSketchGenerate");
  go.disabled = !/[lma]/.test(sketch.runs);
  go.title = go.disabled ? "Dessine d'abord une terre, des montagnes ou un archipel" : "";
}

function saveDraft() {
  clearTimeout(sketch.saveTimer);
  const draft = { size: sketch.size, freedom: sketch.freedom, world: sketch.world, runs: sketch.runs, biomes: sketch.biomeRuns };
  try { localStorage.setItem(SKETCH_KEY, JSON.stringify(draft)); } catch { /* private browsing, or no room left */ }
}

function sketchChanged() {
  refreshSketchControls();
  refreshSketchOverlay();
  clearTimeout(sketch.saveTimer);
  sketch.saveTimer = setTimeout(saveDraft, 300);
}

// ---------------- Changes that can be undone ----------------
// Makes one step of what has changed since the last one.
function remember() {
  // Those that the sea has covered are gone.
  for (let k = 0; k < sketch.biomes.length; k++) if (sketch.biomes[k] && !holdsBiomes(sketch.zones[k])) sketch.biomes[k] = 0;
  const [runs, biomes] = [encodeZones(sketch.zones), encodeBiomes(sketch.biomes)];
  if (runs === sketch.runs && biomes === sketch.biomeRuns) return;
  sketch.undo.push([sketch.runs, sketch.biomeRuns]);
  if (sketch.undo.length > MAX_UNDO) sketch.undo.shift();
  sketch.redo = [];
  [sketch.runs, sketch.biomeRuns] = [runs, biomes];
}

function replaceZones(zones, biomes = sketch.biomes) {
  [sketch.zones, sketch.biomes] = [zones, biomes];
  remember();
  showZones();
  sketchChanged();
}

function stepBack(from, to) {
  if (sketch.stroke || !from.length) return;
  to.push([sketch.runs, sketch.biomeRuns]);
  [sketch.runs, sketch.biomeRuns] = from.pop();
  [sketch.zones, sketch.biomes] = [decodeZones(sketch.runs), decodeBiomes(sketch.biomeRuns)];
  showZones();
  sketchChanged();
}

const undoSketch = () => stepBack(sketch.undo, sketch.redo);
const redoSketch = () => stepBack(sketch.redo, sketch.undo);

// ---------------- Pointer ----------------
// Left & right of the map, positions go on: the planet is round.
function sketchPoint(e) {
  const box = sketchOverlay.getBoundingClientRect();
  const { zoom, x, y } = sketch.view;
  const row = (y + (e.clientY - box.top) / box.height / zoom) * SKETCH_H;
  return [(x + (e.clientX - box.left) / box.width / zoom) * SKETCH_W, Math.max(0, Math.min(SKETCH_H - 0.01, row))];
}

sketchOverlay.addEventListener("pointerdown", (e) => {
  const pan = e.button === 1 || (e.button === 0 && sketch.hand);
  if ((e.button !== 0 && !pan) || sketch.stroke) return;
  sketchOverlay.setPointerCapture(e.pointerId);
  const at = sketchPoint(e);
  sketch.cursor = at;
  sketch.stroke = { last: at };
  if (pan) {
    sketch.stroke.pan = [e.clientX, e.clientY];
    refreshSketchControls();
  } else if (sketch.tool === "lasso") sketch.stroke.lasso = [at];
  else if (sketch.tool === "ref") sketch.stroke.ref = sketch.ref;
  else brushTo(...at);
  refreshSketchOverlay();
});
// The middle button would scroll the page by itself.
sketchOverlay.addEventListener("mousedown", (e) => { if (e.button === 1) e.preventDefault(); });

sketchOverlay.addEventListener("pointermove", (e) => {
  if (sketch.stroke?.pan) {
    const [x0, y0] = sketch.stroke.pan;
    const { zoom, x, y } = sketch.view;
    const box = sketchOverlay.getBoundingClientRect();
    placeSheet(zoom, x - (e.clientX - x0) / box.width / zoom, y - (e.clientY - y0) / box.height / zoom);
    sketch.stroke.pan = [e.clientX, e.clientY];
  }
  sketch.cursor = sketchPoint(e);
  if (sketch.stroke?.lasso) sketch.stroke.lasso.push(sketch.cursor);
  else if (sketch.stroke?.ref) {
    const { ref, last } = sketch.stroke;
    placeRef(ref[0] + ((sketch.cursor[0] - last[0]) / SKETCH_W) * 100, ref[1] + ((sketch.cursor[1] - last[1]) / SKETCH_H) * 100);
  } else if (sketch.stroke && !sketch.stroke.pan) brushTo(...sketch.cursor);
  refreshSketchOverlay();
});

function endStroke() {
  if (!sketch.stroke) return;
  const { lasso } = sketch.stroke;
  sketch.stroke = null;
  if (lasso) fillLasso(lasso);
  remember();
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
  [sketch.zones, sketch.biomes] = [zones, decodeBiomes(draft.biomes)];
  [sketch.runs, sketch.biomeRuns] = [encodeZones(zones), encodeBiomes(sketch.biomes)];
  if (draft.size >= MIN_BRUSH_KM && draft.size <= MAX_BRUSH_KM) sketch.size = draft.size;
  if (draft.freedom >= 0 && draft.freedom <= 1) sketch.freedom = draft.freedom;
  sketch.world = String(draft.world ?? "");
}

function openSketch() {
  loadDraft();
  // A draft goes before the sketch of the world it comes from, but not before that of another world.
  const drawn = state.params?.sketch;
  const zones = drawn && markOf(drawn) !== sketch.world && decodeZones(drawn.runs);
  sketchModal.classList.remove("hidden");
  state.keysDown.clear();
  sketchModal.querySelector(".modal-dialog").focus();
  if (zones) {
    sketch.freedom = drawn.freedom;
    sketch.world = markOf(drawn);
    replaceZones(zones, decodeBiomes(drawn.biomes));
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
  sketch.hand = false;
  arrowsDown.clear();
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
  // Away from the map, the space bar still presses the buttons.
  else if (key === " " && sketch.cursor) holdSheet(true);
  // Nor do the arrows leave a slider being set.
  else if (ARROWS[e.code] && !e.ctrlKey && !e.altKey && !e.metaKey && (sketch.cursor || e.target.type !== "range")) {
    if (!arrowsDown.size) glideSheet();
    arrowsDown.add(e.code);
  } else return;
  e.preventDefault();
}, true);

function holdSheet(hand) {
  if (sketch.hand === hand) return;
  sketch.hand = hand;
  refreshSketchControls();
  refreshSketchOverlay();
}
window.addEventListener("keyup", (e) => {
  arrowsDown.delete(e.code);
  if (e.key === " ") holdSheet(false);
});
window.addEventListener("blur", () => {
  arrowsDown.clear();
  holdSheet(false);
});

document.getElementById("btnSketch").addEventListener("click", openSketch);
document.getElementById("btnEditSketch").addEventListener("click", openSketch);
for (const id of ["btnCloseSketch", "sketchBackdrop"]) document.getElementById(id).addEventListener("click", closeSketch);

// ---------------- Tools ----------------
for (const b of document.querySelectorAll("[data-zone]")) {
  const zone = ZONES.findIndex((z) => z.letter === b.dataset.zone);
  b.querySelector("i").style.background = `rgb(${ZONES[zone].color.join(",")})`;
  b.addEventListener("click", () => {
    sketch.zone = zone;
    sketch.biome = null;
    if (sketch.tool === "ref") sketch.tool = "brush"; // a color is chosen to paint, not to move the image
    refreshSketchControls();
  });
}
BIOMES.forEach(({ color, name = "Au climat", hint }, biome) => {
  const b = document.createElement("button");
  b.className = "swatch";
  b.dataset.biome = biome;
  b.title = biome ? `${hint}. Se peint sur les terres, les montagnes et les archipels : sans effet sur l'océan` : "Gomme des biomes : ici, le climat décidera";
  if (color) b.append(document.createElement("i"));
  if (color) b.firstChild.style.background = `rgb(${color.join(",")})`;
  b.append(name);
  b.addEventListener("click", () => {
    sketch.biome = biome;
    if (sketch.tool === "ref") sketch.tool = "brush";
    refreshSketchControls();
  });
  document.getElementById("sketchBiomes").append(b);
});
for (const b of document.querySelectorAll("[data-tool]")) {
  b.addEventListener("click", () => {
    sketch.tool = b.dataset.tool;
    refreshSketchControls();
  });
}
function setBrush(km) {
  sketch.size = Math.max(MIN_BRUSH_KM, Math.min(MAX_BRUSH_KM, km));
  sketchChanged();
}
sketchSize.addEventListener("input", () => setBrush(MIN_BRUSH_KM * (MAX_BRUSH_KM / MIN_BRUSH_KM) ** sketchSize.value));
sketchFreedom.addEventListener("input", () => {
  sketch.freedom = Number(sketchFreedom.value);
  sketchChanged();
});
document.getElementById("btnSketchUndo").addEventListener("click", undoSketch);
document.getElementById("btnSketchRedo").addEventListener("click", redoSketch);
document.getElementById("btnSketchClear").addEventListener("click", () => replaceZones(new Uint8Array(SKETCH_W * SKETCH_H), decodeBiomes("")));

document.getElementById("btnSketchWorld").addEventListener("click", async (e) => {
  const button = e.currentTarget;
  button.disabled = true;
  try {
    const res = await fetch("/api/sketch");
    const drawn = res.ok ? await res.json() : null;
    const zones = drawn && decodeZones(drawn.runs);
    if (!zones) throw new Error(`erreur ${res.status}`);
    // This world already has its bays & capes.
    sketch.freedom = 0.1;
    replaceZones(zones, decodeBiomes(drawn.biomes));
  } catch (error) {
    alert(`Impossible de reprendre le monde actuel :\n\n${error.message}`);
  } finally {
    button.disabled = false;
  }
});

// ---------------- Reference image ----------------
// shortcut: forgotten when the page reloads, being too big for localStorage; keep it in IndexedDB if that is missed.
const sketchRef = document.getElementById("sketchRef");
const sketchRefFile = document.getElementById("sketchRefFile");
const sketchRefSize = document.getElementById("sketchRefSize");
const sketchRefOpacity = document.getElementById("sketchRefOpacity");

const showRefOpacity = () => { sketchRef.style.opacity = sketchRefOpacity.value; };
sketchRefOpacity.addEventListener("input", showRefOpacity);

function placeRef(...at) {
  const scale = 2 ** sketchRefSize.value;
  const aspect = sketchRef.naturalWidth / sketchRef.naturalHeight || 2;
  // So that it cannot get lost, its middle stays on the map; once larger than the map, it may go until its edge is at the middle.
  const reach = [aspect / 2, 2 / aspect].map((share) => 50 * Math.max(1, scale * Math.min(1, share)));
  sketch.ref = at.map((v, k) => Math.max(-reach[k], Math.min(reach[k], v)));
  sketchRef.style.translate = `${sketch.ref[0]}% ${sketch.ref[1]}%`;
  sketchRef.style.scale = scale;
}
sketchRefSize.addEventListener("input", () => placeRef(...sketch.ref));

document.getElementById("btnSketchRef").addEventListener("click", () => sketchRefFile.click());
sketchRefFile.addEventListener("change", async () => {
  const [file] = sketchRefFile.files;
  sketchRefFile.value = ""; // so that the same file can be chosen again
  if (!file) return;
  const image = new Image();
  image.src = URL.createObjectURL(file);
  try {
    await image.decode();
  } catch {
    URL.revokeObjectURL(image.src);
    alert(`« ${file.name} » n'est pas une image lisible.`);
    return;
  }
  URL.revokeObjectURL(sketchRef.src);
  sketchRef.src = image.src;
  sketchRefSize.value = 0;
  placeRef(0, 0);
  showRefOpacity();
  for (const el of [sketchRef, document.getElementById("sketchRefTools")]) el.classList.remove("hidden");
});

// Draws by itself what trace.js recognizes on the part of the image that is on the map.
async function traceRef(picture, width, height) {
  const worker = new Worker("/trace.js");
  try {
    return await new Promise((done, fail) => {
      worker.onmessage = (e) => done(e.data);
      worker.onerror = () => fail(new Error("La lecture de l'image a échoué."));
      worker.postMessage({ picture, width, height }, [picture.data.buffer]);
    });
  } finally {
    worker.terminate();
  }
}

document.getElementById("btnSketchTrace").addEventListener("click", async (e) => {
  const button = e.currentTarget;
  const text = button.textContent;
  button.disabled = true;
  button.textContent = "Lecture de l'image…";
  try {
    const [w, h] = [sketchRef.naturalWidth, sketchRef.naturalHeight];
    const fit = Math.min(SKETCH_W / w, SKETCH_H / h) * 2 ** sketchRefSize.value;
    const [x, y] = [(0.5 + sketch.ref[0] / 100) * SKETCH_W - (w * fit) / 2, (0.5 + sketch.ref[1] / 100) * SKETCH_H - (h * fit) / 2];
    const [left, top] = [Math.max(0, Math.round(x)), Math.max(0, Math.round(y))];
    const width = Math.min(SKETCH_W, Math.round(x + w * fit)) - left;
    const height = Math.min(SKETCH_H, Math.round(y + h * fit)) - top;
    const scale = Math.min(2 / fit, Math.sqrt(TRACE_PIXELS / (width * height))); // a small image would only get blurred
    const paper = new OffscreenCanvas(Math.round(width * scale), Math.round(height * scale)).getContext("2d");
    paper.imageSmoothingQuality = "high";
    paper.drawImage(sketchRef, (x - left) * scale, (y - top) * scale, w * fit * scale, h * fit * scale);
    const found = await traceRef(paper.getImageData(0, 0, paper.canvas.width, paper.canvas.height), width, height);
    if (!found) throw new Error("Aucune carte reconnue : il faut une image où la mer et les terres se distinguent par leur couleur, ou par des contours fermés.");
    endStroke();
    const zones = sketch.zones.slice();
    for (let k = 0, row = top * SKETCH_W + left; k < found.length; row += SKETCH_W) {
      for (let x = 0; x < width; x++, k++) if (found[k] < ZONES.length) zones[row + x] = found[k]; // else outside of the map
    }
    replaceZones(zones);
    // The drawing takes the place of the image, which the slider brings back.
    sketchRefOpacity.value = 0;
    showRefOpacity();
    if (sketch.tool === "ref") sketch.tool = "brush";
    refreshSketchControls();
  } catch (error) {
    alert(`Impossible de dessiner d'après cette image :\n\n${error.message}`);
  } finally {
    button.disabled = false;
    button.textContent = text;
  }
});

// ---------------- The world made from it ----------------
document.getElementById("btnSketchGenerate").addEventListener("click", async () => {
  const before = state.params;
  if (!dropEdits()) return;
  const { runs, biomeRuns } = sketch;
  const params = structuredClone(state.params);
  params.sketch = { width: SKETCH_W, height: SKETCH_H, freedom: sketch.freedom, runs };
  if (biomeRuns) params.sketch.biomes = biomeRuns;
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
    if (done) sketch.world = markOf(params.sketch);
    else if (state.params === params) {
      sketch.world = world;
      state.params = before;
      syncControlsFromParams(before);
    }
    saveDraft();
  }
});

document.getElementById("btnDropSketch").addEventListener("click", () => {
  if (!dropEdits()) return;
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
