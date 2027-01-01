// Sculpts the world on screen by hand: relief, lakes, biomes, plants, rocks, snow & sand, see hand.rs.
// - A stroke acts once along its path, in full up to a share of the radius (the hardness), then less & less to its edge.
// - The strokes are part of the settings of the world: each change sends the whole list. The server draws them at once,
//   even those still being painted; rivers follow once the hand rests.

const BRUSH_TOOLS = {
  raise: { kind: "height", color: [255, 176, 82] },
  lower: { kind: "height", color: [96, 165, 250] },
  smooth: { kind: "smooth", color: [94, 234, 212] },
  rough: { kind: "rough", color: [232, 121, 92] },
  trees: { kind: "element", color: [52, 178, 82] },
  grass: { kind: "element", color: [163, 210, 74] },
  rocks: { kind: "element", color: [176, 166, 156] },
  snow: { kind: "element", color: [236, 244, 255] },
  sand: { kind: "element", color: [236, 202, 116] },
  lake: { kind: "element", color: [56, 132, 214] },
  biome: { kind: "element", color: [190, 140, 240] },
};
const REMOVING_COLOR = [226, 74, 74];
const BRUSH_KM = [0.5, 2000];
const BRUSH_M = [5, 4000]; // height that a stroke adds or removes
const MAX_BRUSH_POINTS = 1000; // of a stroke, for the server
const RIVERS_MS = 300; // rest of the hand before rivers are worked out again

const brush = {
  tool: "raise",
  size: 0, // radius in km, chosen from the zoom the first time
  hardness: 0.3,
  amounts: { height: 300, smooth: 0.5, rough: 0.5, element: 1 },
  biome: "SubtropicalDesert", // the one to paint, as `Biome` names it
  adding: true, // elements are added rather than removed
  hand: false, // the space bar is down: the globe is dragged instead of painted
  cursor: null, // on the page, in pixels
  stroke: null, // { color, radius, path, dirs, rings, sent, shown, asked } while the button is down
  trails: [], // strokes whose tiles have not come yet
  edits: [], // strokes of the world on screen, those on their way included, but for the one being painted
  undo: [],
  redo: [],
  wanted: false, // there is something new to send
  sending: false,
  drawn: false, // something is left on the canvas
};

const brushPanel = document.getElementById("brushPanel");
const brushCanvas = document.getElementById("brushCanvas");
const brushSize = document.getElementById("brushSize");
const brushHardness = document.getElementById("brushHardness");
const brushAmount = document.getElementById("brushAmount");
const brushBiome = document.getElementById("brushBiome");

const brushIsOpen = () => !brushPanel.classList.contains("hidden");
const brushKind = () => BRUSH_TOOLS[brush.tool].kind;
const brushColor = () => (brushKind() === "element" && !brush.adding ? REMOVING_COLOR : BRUSH_TOOLS[brush.tool].color);

// ---------------- Strokes ----------------
const strokePoint = ([x, y, z]) => [Math.asin(Math.max(-1, Math.min(1, y))), Math.atan2(z, x)].map((a) => Number(((a * 180) / Math.PI).toFixed(6)));
const strokeDir = (at) => {
  const [lat, lon] = at.map((a) => (a * Math.PI) / 180);
  return [Math.cos(lat) * Math.cos(lon), Math.sin(lat), Math.cos(lat) * Math.sin(lon)];
};
const apart = (a, b) => Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]);

// Goes on to `to` by steps of at most `gap` (radians).
function walk(dirs, to, gap) {
  const from = dirs.at(-1) ?? to;
  const steps = Math.max(1, Math.ceil(apart(from, to) / gap));
  for (let k = 1; k <= steps; k++) dirs.push(v3Norm(v3Add(v3Scale(from, 1 - k / steps), v3Scale(to, k / steps))));
}

// What `next` no longer has of `before`, and what it adds: only the end of the list ever changes.
function changedStrokes(before = [], next = []) {
  let same = 0;
  while (same < before.length && same < next.length && JSON.stringify(before[same]) === JSON.stringify(next[same])) same++;
  const gone = before.slice(same), added = next.slice(same);
  // A stroke that goes on only changes the ground around its new end. A lake rises or falls as a whole.
  if (gone.length === 1 && added.length === 1 && gone[0].tool !== "lake") {
    const [{ path: from, ...old }, { path: to, ...now }] = [gone[0], added[0]];
    if (JSON.stringify(old) === JSON.stringify(now) && from.every((at, k) => at[0] === to[k]?.[0] && at[1] === to[k][1])) return [{ ...now, path: to.slice(from.length - 1) }];
  }
  return [...gone, ...added];
}

// The list `mine`, made from `before`, once another window has made `theirs` from it.
function rebase(before = [], mine, theirs = []) {
  const text = (list) => list.map((stroke) => JSON.stringify(stroke)), [was, own] = [text(before), text(mine)];
  let same = 0;
  while (same < was.length && was[same] === own[same]) same++;
  const gone = new Set(was.slice(same));
  return [...theirs.filter((stroke) => !gone.has(JSON.stringify(stroke))), ...mine.slice(same)];
}

// Tells whether a tile lies around one of these strokes.
function touchedBy(strokes, planetKm) {
  // shortcut: past that many strokes, all tiles are drawn again; gather neighboring strokes if that is too slow.
  if (strokes.length > 200) return () => true;
  const areas = strokes.map(({ path, radius_km }) => {
    const reach = (1.04 * (radius_km + 5)) / planetKm, dirs = [];
    for (const at of path) walk(dirs, strokeDir(at), reach / 2);
    const mid = v3Norm(dirs.reduce(v3Add));
    return { dirs, mid, reach, wide: dirs.reduce((most, d) => Math.max(most, apart(d, mid)), 0) };
  });
  return (face, level, x, y) => {
    const step = 2 / (1 << level), at = cubeToSphere(face, -1 + (x + 0.5) * step, -1 + (y + 0.5) * step), half = 0.71 * step;
    return areas.some(({ dirs, mid, reach, wide }) => apart(at, mid) < wide + reach + half && dirs.some((d) => apart(at, d) < reach + half));
  };
}

// ---------------- Sending ----------------
const withEdits = ({ edits, ...params }, next) => (next.length ? { ...params, edits: next } : params);

function setEdits(next) {
  brush.edits = next;
  brush.wanted = true;
  state.params = withEdits(state.params, next);
  refreshBrush();
  sendEdits();
}

// One request at a time: only the last list matters.
async function sendEdits() {
  if (brush.sending) return;
  brush.sending = true;
  try {
    for (let refused = 0; brush.wanted; ) {
      const { stroke, edits } = brush, painted = stroke?.dirs.length;
      const list = stroke ? [...edits, strokeSoFar(stroke)] : edits, planet = planetOf(worldShown), before = worldShown.edits;
      brush.wanted = false;
      if (stroke) stroke.asked = stroke.path.length;
      const res = await fetch(`/api/edit?ver=${state.version}`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(list),
      });
      const world = await res.json().catch(() => ({}));
      if (res.ok) {
        refused = 0;
        if (stroke) stroke.shown = painted;
        if (world.version > state.version) showWorld(world, true);
        continue;
      }
      // Rivers may just have followed the stroke before: the same world has another version.
      if (res.status === 409 && refused++ < 3) {
        await (making ?? followWorld());
        if (!changedStrokes(worldShown.edits, list).length) continue;
        if (planetOf(worldShown) === planet) {
          brush.edits = rebase(before, brush.edits, worldShown.edits);
          brush.wanted = true;
          state.params = withEdits(state.params, brush.edits);
          continue;
        }
      }
      throw new Error(world.error ?? `erreur ${res.status}`);
    }
  } catch (error) {
    brush.wanted = false;
    brush.stroke = null;
    brush.trails = [];
    resetEdits(worldShown);
    state.params = withEdits(state.params, brush.edits);
    alert(`Retouche impossible :\n\n${error.message}`);
  } finally {
    brush.sending = false;
    refreshBrush();
  }
}

function resetEdits(params) {
  Object.assign(brush, { edits: params.edits ?? [], undo: [], redo: [] });
}

// Called by app.js whenever the world changes.
function showEdits(params) {
  if (brush.sending || brush.stroke) return; // the strokes on their way come after this world
  if (changedStrokes(brush.edits, params.edits).length) resetEdits(params);
  refreshBrush();
}

// Rivers take long, and each new stroke would have them start again.
let riversTimer = null;
function refineLater(params, version) {
  clearTimeout(riversTimer);
  riversTimer = setTimeout(() => {
    if (version !== state.version) return;
    if (brush.stroke || brush.sending) refineLater(params, version);
    else refineWorld(params, version);
  }, RIVERS_MS);
}

// Before another planet takes the place of this one: `false` if what was sculpted there is worth more.
const mayLoseEdits = () => !state.params.edits?.length
  || confirm("Ce que tu as sculpté sera perdu avec ce monde, sauf si tu l'as gardé dans « Sauvegardes ».\n\nPasser à un autre monde ?");

function dropEdits() {
  if (!mayLoseEdits()) return false;
  state.params = withEdits(state.params, []);
  return true;
}

// ---------------- Changes that can be undone ----------------
const brushMayAct = () => !brush.stroke && !making && !waiting;

function changeEdits(next) {
  brush.undo.push(brush.edits);
  brush.redo = [];
  setEdits(next);
}

function undoEdit() {
  if (!brushMayAct() || !(brush.undo.length || brush.edits.length)) return;
  brush.redo.push(brush.edits);
  // In a world opened from a save, strokes go one by one.
  setEdits(brush.undo.pop() ?? brush.edits.slice(0, -1));
}

function redoEdit() {
  if (!brushMayAct() || !brush.redo.length) return;
  brush.undo.push(brush.edits);
  setEdits(brush.redo.pop());
}

// ---------------- Painting ----------------
function paintTo({ dir, distance }) {
  const { stroke } = brush;
  if (stroke.path.length && apart(stroke.path.at(-1), dir) < 0.1 * stroke.radius) return;
  if (stroke.path.length >= MAX_BRUSH_POINTS) stroke.path = stroke.path.filter((_, k) => k % 2 === 0);
  stroke.path.push(dir);
  const pixel = (2 * distance * Math.tan((21 * Math.PI) / 180)) / canvas.clientHeight;
  const first = stroke.dirs.length;
  walk(stroke.dirs, dir, Math.max(0.25 * stroke.radius, pixel));
  const exag = getReliefExag();
  for (const d of stroke.dirs.slice(first)) stroke.rings.push(ringAround(d, stroke.radius, 20, () => 1 + sampleSurfaceDisp(d, exag)));
}

const strokeSoFar = ({ sent, path }) => ({ ...sent, path: path.map(strokePoint) });

// Shows what is being painted, once the tiles of the last time are there: asked for too often, none would ever come.
function showStroke() {
  const { stroke } = brush;
  // What can be seen on the ground needs no stain any more.
  stroke.rings.fill(null, 0, stroke.shown);
  if (stroke.path.length === stroke.asked || brush.sending || making || waiting) return;
  brush.wanted = true;
  sendEdits();
}

function endBrushStroke(keep) {
  const { stroke } = brush;
  if (!stroke) return;
  brush.stroke = null;
  if (making || waiting) return; // a stroke must not land on the next world
  if (keep) {
    brush.trails.push(stroke);
    changeEdits([...brush.edits, strokeSoFar(stroke)]);
  } else if (stroke.asked) setEdits(brush.edits);
}

// Before the listeners of app.js, which would move the camera
canvas.addEventListener("pointerdown", (e) => {
  if (!brushIsOpen() || e.button !== 0 || e.shiftKey || e.altKey || brush.hand) return;
  e.stopImmediatePropagation();
  const ground = brushMayAct() && groundAtClientPos(e.clientX, e.clientY);
  if (!ground || inCut(ground.dir)) return;
  canvas.setPointerCapture(e.pointerId);
  const kind = brushKind(), amount = brush.amounts[kind];
  const less = brush.tool === "lower" || (kind === "element" && !brush.adding);
  brush.stroke = {
    sent: { tool: brush.tool === "lower" ? "raise" : brush.tool, radius_km: brush.size, hardness: brush.hardness, amount: less ? -amount : amount, ...(brush.tool === "biome" && { biome: brush.biome }) },
    color: brushColor(),
    radius: brush.size / state.params.planet.radius_km,
    path: [],
    dirs: [],
    rings: [],
    shown: 0, // how many of these rings the world on screen has
    asked: 0, // points of the path sent
  };
  paintTo(ground);
}, true);

canvas.addEventListener("pointermove", (e) => {
  if (!brushIsOpen()) return;
  brush.cursor = [e.clientX, e.clientY];
  const ground = brush.stroke && groundAtClientPos(e.clientX, e.clientY);
  if (ground && !inCut(ground.dir)) paintTo(ground);
});
canvas.addEventListener("pointerup", () => endBrushStroke(true));
canvas.addEventListener("pointercancel", () => endBrushStroke(false));
canvas.addEventListener("pointerleave", () => { if (!brush.stroke) brush.cursor = null; });

canvas.addEventListener("wheel", (e) => {
  if (!brushIsOpen() || e.ctrlKey) return;
  e.preventDefault();
  e.stopImmediatePropagation();
  if (!brush.stroke) setBrushSize(brush.size * 2 ** (wheelNotches(e) / 4));
}, { capture: true, passive: false });

// ---------------- Brush & strokes on the ground ----------------
// Points of a circle of the ground, at the distance from the center of the planet that `high` gives
function ringAround(dir, radius, count, high) {
  const east = v3Norm(v3Cross(Math.abs(dir[1]) < 0.99 ? [0, 1, 0] : [1, 0, 0], dir)), north = v3Cross(dir, east);
  return Array.from({ length: count }, (_, k) => {
    const a = (2 * Math.PI * k) / count;
    const side = v3Add(v3Scale(east, Math.cos(a)), v3Scale(north, Math.sin(a)));
    const p = v3Add(v3Scale(dir, Math.cos(radius)), v3Scale(side, Math.sin(radius)));
    return v3Scale(p, high(p));
  });
}

// From a point of the planet to a picture of this size, or null behind the horizon or the camera
function projector(cam, w, h) {
  const zoom = h / 2 / Math.tan((21 * Math.PI) / 180);
  const horizon = Math.acos(Math.min(1, 1 / cam.camR));
  return (p) => {
    const r = Math.hypot(...p);
    if (Math.acos(Math.min(1, v3Dot(p, cam.camDir) / r)) > horizon + Math.acos(Math.min(1, 1 / r))) return null;
    const rel = v3Sub(p, cam.camPos), z = v3Dot(rel, cam.camFwd);
    return z > 0 ? [w / 2 + (zoom * v3Dot(rel, cam.camRight)) / z, h / 2 - (zoom * v3Dot(rel, cam.camUp)) / z] : null;
  };
}

// Called at each frame.
function drawBrush(cam, reliefExag, drawList) {
  if ((brush.trails.length || brush.stroke) && !drawList.some((item) => item.entry.stale)) {
    if (!brush.sending) brush.trails = [];
    if (brush.stroke) showStroke();
  }
  const busy = brushIsOpen() || brush.trails.length > 0;
  if (!busy && !brush.drawn) return;
  brush.drawn = busy;
  brushCanvas.classList.toggle("hidden", !busy);
  if (!busy) return;
  const ctx = brushCanvas.getContext("2d"), { width: w, height: h } = canvas;
  if (brushCanvas.width !== w || brushCanvas.height !== h) [brushCanvas.width, brushCanvas.height] = [w, h];
  else ctx.clearRect(0, 0, w, h);

  const place = projector(cam, w, h);

  // Discs that all turn the same way leave one even stain, wherever they overlap.
  for (const { rings, color } of brush.stroke ? [...brush.trails, brush.stroke] : brush.trails) {
    ctx.beginPath();
    for (const ring of rings.filter(Boolean)) {
      ring.map(place).filter(Boolean).forEach(([x, y], k) => (k ? ctx.lineTo(x, y) : ctx.moveTo(x, y)));
      ctx.closePath();
    }
    ctx.fillStyle = `rgba(${color.join(",")},0.42)`;
    ctx.fill();
  }

  if (!brush.cursor || !brushIsOpen() || brush.hand || state.dragging || making) return;
  const ground = groundAtClientPos(...brush.cursor);
  if (!ground || inCut(ground.dir)) return;
  const ratio = w / Math.max(1, canvas.clientWidth), radius = brush.size / state.params.planet.radius_km;
  const outline = (reach, alpha) => {
    const ring = ringAround(ground.dir, reach, 64, (p) => 1 + sampleSurfaceDisp(p, reliefExag)).map(place);
    ctx.beginPath();
    for (let k = 0; k <= 64; k++) {
      const [from, to] = [ring[(k + 63) % 64], ring[k % 64]];
      if (to) ctx[from && k ? "lineTo" : "moveTo"](...to);
    }
    for (const [style, thickness] of [[`rgba(8,12,22,${0.75 * alpha})`, 4], [`rgba(${brushColor().join(",")},${alpha})`, 2]]) {
      ctx.strokeStyle = style;
      ctx.lineWidth = thickness * ratio;
      ctx.stroke();
    }
  };
  if (brush.hardness > 0.03 && brush.hardness < 0.97) outline(radius * brush.hardness, 0.5);
  outline(radius, 1);
}

// ---------------- Panel ----------------
// Even steps of these sliders multiply the value.
const onScale = (v, [low, high]) => Math.log(v / low) / Math.log(high / low);
const fromScale = (t, [low, high]) => Number((low * (high / low) ** t).toPrecision(2));

function refreshBrush() {
  const kind = brushKind(), amount = brush.amounts[kind], inMeters = kind === "height";
  for (const b of brushPanel.querySelectorAll("[data-brush]")) {
    b.classList.toggle("active", b.dataset.brush === brush.tool);
    b.setAttribute("aria-pressed", b.dataset.brush === brush.tool);
  }
  for (const b of brushPanel.querySelectorAll("[data-adding]")) {
    const on = kind === "element" && (b.dataset.adding === "1") === brush.adding;
    b.disabled = kind !== "element";
    b.classList.toggle("active", on);
    b.setAttribute("aria-pressed", on);
  }
  brushBiome.parentElement.classList.toggle("hidden", brush.tool !== "biome");
  const show = (slider, value, text) => {
    slider.value = value;
    slider.setAttribute("aria-valuetext", text);
    document.getElementById(`${slider.id}Val`).textContent = text;
  };
  const percent = (v) => `${Math.round(v * 100)} %`;
  show(brushSize, onScale(brush.size, BRUSH_KM), `${Number(brush.size.toPrecision(2)).toLocaleString("fr-FR")} km`);
  show(brushHardness, brush.hardness, percent(brush.hardness));
  show(brushAmount, inMeters ? onScale(amount, BRUSH_M) : amount, inMeters ? `${amount.toLocaleString("fr-FR")} m` : percent(amount));
  document.getElementById("btnBrushUndo").disabled = !brush.undo.length && !brush.edits.length;
  document.getElementById("btnBrushRedo").disabled = !brush.redo.length;
  document.getElementById("btnBrushClear").disabled = !brush.edits.length;
  canvas.parentElement.classList.toggle("sculpting", brushIsOpen());
  canvas.parentElement.classList.toggle("holding", brush.hand);
}

function setBrushSize(km) {
  brush.size = Number(Math.max(BRUSH_KM[0], Math.min(BRUSH_KM[1], km)).toPrecision(3));
  refreshBrush();
}

function openBrush() {
  if (!brush.size) {
    // A brush that covers a small part of the view, and heights to match
    setBrushSize(0.1 * state.altitude * Math.tan((21 * Math.PI) / 180) * state.params.planet.radius_km);
    brush.amounts.height = Number(Math.max(20, Math.min(1500, 60 * Math.sqrt(brush.size))).toPrecision(1));
  }
  setAutoRotate(false); // the ground would slip away under the brush
  state.flight = null;
  brushPanel.classList.remove("hidden");
  syncBrushButtons();
}

function closeBrush() {
  endBrushStroke(true);
  brush.cursor = null;
  brush.hand = false;
  brushPanel.classList.add("hidden");
  syncBrushButtons();
}

function syncBrushButtons() {
  const open = brushIsOpen(), button = document.getElementById("btnBrush");
  button.setAttribute("aria-expanded", open);
  document.getElementById("btnAutoRotate").disabled = open;
  refreshBrush();
}

function holdGlobe(hand) {
  if (brush.hand === hand) return;
  brush.hand = hand;
  refreshBrush();
}

// Before the shortcuts of the globe. Those of a dialog, or of a text being typed, come first.
window.addEventListener("keydown", (e) => {
  if (!brushIsOpen() || document.querySelector(".modal:not(.hidden)")) return;
  const key = e.key.toLowerCase(), ctrl = e.ctrlKey || e.metaKey;
  if (key === "escape") brush.stroke ? endBrushStroke(false) : closeBrush();
  else if (e.target.matches?.("input[type=text]")) return;
  else if (ctrl && key === "z") (e.shiftKey ? redoEdit : undoEdit)();
  else if (ctrl && key === "y") redoEdit();
  // Away from the globe, the space bar still presses the buttons.
  else if (key === " " && brush.cursor && !brush.stroke) holdGlobe(true);
  // Over the globe, the arrows move it, even right after a slider was set.
  else if (key.startsWith("arrow") && brush.cursor && e.target.type === "range") state.keysDown.add(e.code);
  else return;
  e.preventDefault();
  e.stopPropagation();
}, true);
window.addEventListener("keyup", (e) => { if (e.key === " ") holdGlobe(false); });
window.addEventListener("blur", () => holdGlobe(false));

for (const b of brushPanel.querySelectorAll("[data-brush]")) {
  b.querySelector("i").style.background = `rgb(${BRUSH_TOOLS[b.dataset.brush].color.join(",")})`;
  b.addEventListener("click", () => {
    brush.tool = b.dataset.brush;
    refreshBrush();
  });
}
for (const b of brushPanel.querySelectorAll("[data-adding]")) {
  b.addEventListener("click", () => {
    brush.adding = b.dataset.adding === "1";
    refreshBrush();
  });
}
brush.biome = brushBiome.value;
brushBiome.addEventListener("change", () => { brush.biome = brushBiome.value; });
brushSize.addEventListener("input", () => setBrushSize(fromScale(brushSize.value, BRUSH_KM)));
brushHardness.addEventListener("input", () => {
  brush.hardness = Number(brushHardness.value);
  refreshBrush();
});
brushAmount.addEventListener("input", () => {
  const t = Number(brushAmount.value);
  brush.amounts[brushKind()] = brushKind() === "height" ? fromScale(t, BRUSH_M) : Math.max(0.01, t);
  refreshBrush();
});
document.getElementById("btnBrushUndo").addEventListener("click", undoEdit);
document.getElementById("btnBrushRedo").addEventListener("click", redoEdit);
document.getElementById("btnBrushClear").addEventListener("click", () => { if (brushMayAct()) changeEdits([]); });
document.getElementById("btnBrush").addEventListener("click", () => (brushIsOpen() ? closeBrush : openBrush)());
document.getElementById("btnCloseBrush").addEventListener("click", closeBrush);
