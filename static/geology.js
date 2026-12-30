// WorldForge — geological sections & the cutaway of the planet.
// Loaded after app.js, whose state, camera & helpers it uses.

// ---------------- Cutaway: a quarter of the planet removed ----------------
// The crust & the top of the mantle (90 km) are drawn far thicker than they are, so as to be seen.
const CUT_HALF = Math.PI / 4;
const CUT_BAND = 0.15;
const cutaway = { on: false, lon: 0, version: -1, faces: [] };

const cutProgram = linkProgram(`#version 300 es
precision highp float;
layout(location = 0) in vec2 aGrid; // latitude in [0, 1], radius in [0, 1]
uniform mat4 uViewProjRot;
uniform vec3 uCamPos;
uniform float uLon;
out vec2 vAt;
out vec3 vDir;
void main() {
  float lat = (aGrid.x - 0.5) * 3.14159265;
  vDir = vec3(cos(lat) * cos(uLon), sin(lat), cos(lat) * sin(uLon));
  vAt = vec2(aGrid.x, aGrid.y * 1.01);
  gl_Position = uViewProjRot * vec4(vDir * vAt.y - uCamPos, 1.0);
}`, `#version 300 es
precision highp float;
in vec2 vAt;
in vec3 vDir;
uniform sampler2D uRocks;
uniform sampler2D uGround;
uniform float uBand;
uniform float uRadiusKm;
uniform float uWater;
out vec4 outColor;
${LIGHT_GLSL}

float hash(vec2 p) { return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); }
float noise(vec2 p) {
  vec2 i = floor(p), f = fract(p);
  f = f * f * (3.0 - 2.0 * f);
  return mix(mix(hash(i), hash(i + vec2(1, 0)), f.x), mix(hash(i + vec2(0, 1)), hash(i + 1.0), f.x), f.y);
}

void main() {
  float ground = 1.0 + texture(uGround, vec2(vAt.x, 0.5)).r;
  float r = vAt.y;
  if (r > ground) {
    if (r > 1.0 || uWater < 0.5) discard;
    outColor = vec4(fromDisplay(vec3(0.10, 0.34, 0.55)), 1.0);
    return;
  }
  float t = (ground - r) / uBand;
  if (t < 1.0) {
    vec3 c = texture(uRocks, vec2(vAt.x, sqrt(t))).rgb;
    outColor = vec4(fromDisplay(c * (0.92 + 0.16 * hash(floor(vAt * vec2(2400.0, 900.0))))), 1.0);
    return;
  }
  // Below, true proportions
  float depth = mix(uRadiusKm, 90.0, r / (ground - uBand)) * (6371.0 / uRadiusKm);
  vec2 p = vDir.xy * r + vec2(vDir.z * r, 0.0);
  float flow = noise(p * 9.0 + 2.0 * noise(p * 5.0)) - 0.5;
  vec3 c;
  if (depth < 410.0) c = mix(vec3(0.46, 0.50, 0.28), vec3(0.62, 0.42, 0.22), depth / 410.0);
  else if (depth < 660.0) c = vec3(0.36, 0.50, 0.50);
  else if (depth < 2890.0) c = mix(vec3(0.58, 0.28, 0.16), vec3(0.78, 0.26, 0.10), (depth - 660.0) / 2230.0);
  else if (depth < 5150.0) c = mix(vec3(0.94, 0.50, 0.12), vec3(1.0, 0.72, 0.24), (depth - 2890.0) / 2260.0);
  else c = mix(vec3(1.0, 0.88, 0.56), vec3(1.0, 0.97, 0.86), (depth - 5150.0) / 1221.0);
  c *= 1.0 + flow * (depth < 5150.0 ? 0.35 : 0.06);
  for (int i = 0; i < 4; i++) {
    float limit = float[4](410.0, 660.0, 2890.0, 5150.0)[i];
    c *= 1.0 - 0.35 * (1.0 - smoothstep(0.0, 22.0, abs(depth - limit)));
  }
  outColor = vec4(fromDisplay(c), 1.0);
}`, ["uViewProjRot", "uCamPos", "uLon", "uRocks", "uGround", "uBand", "uRadiusKm", "uWater"]);

const cutGrid = (() => {
  const [w, h] = [160, 24];
  const pts = [];
  const at = (i, j) => [i / w, j / h];
  for (let j = 0; j < h; j++) {
    for (let i = 0; i < w; i++) pts.push(...at(i, j), ...at(i + 1, j), ...at(i, j + 1), ...at(i + 1, j), ...at(i + 1, j + 1), ...at(i, j + 1));
  }
  const vao = gl.createVertexArray();
  gl.bindVertexArray(vao);
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(pts), gl.STATIC_DRAW);
  gl.enableVertexAttribArray(0);
  gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
  gl.bindVertexArray(null);
  return { vao, count: pts.length / 2 };
})();

// Height at which app.js draws an altitude, before the scale of the relief
const drawnHeight = (m) => Math.max(m / 8000, -1.4) * 0.034;

async function loadCutaway() {
  const version = state.version;
  cutaway.version = version;
  const lons = [cutaway.lon - CUT_HALF, cutaway.lon + CUT_HALF];
  setToast("Coupe de la planète…");
  try {
    const faces = await Promise.all(lons.map(async (lon) => {
      const res = await fetch(`/api/shell?lon=${lon}`);
      if (!res.ok) throw new Error("shell");
      const buf = await res.arrayBuffer();
      const [w, h] = new Uint32Array(buf, 0, 2);
      return { lon, w, h, ground: new Float32Array(buf, 8, w), rgb: new Uint8Array(buf, 8 + 4 * w, w * h * 3) };
    }));
    if (cutaway.version !== version || !cutaway.on || Math.abs(lons[0] - (cutaway.lon - CUT_HALF)) > 1e-9) return;
    cutaway.faces.forEach((f) => { gl.deleteTexture(f.rocks); gl.deleteTexture(f.heights); });
    cutaway.faces = faces.map((f) => {
      const texture = (internal, format, type, w, h, data, filter) => {
        const t = gl.createTexture();
        gl.bindTexture(gl.TEXTURE_2D, t);
        gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
        gl.texImage2D(gl.TEXTURE_2D, 0, internal, w, h, 0, format, type, data);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, filter);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, filter);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
        return t;
      };
      return {
        lon: f.lon,
        rocks: texture(gl.RGB8, gl.RGB, gl.UNSIGNED_BYTE, f.w, f.h, f.rgb, gl.LINEAR),
        heights: texture(gl.R32F, gl.RED, gl.FLOAT, f.w, 1, f.ground.map((m) => drawnHeight(m) * getReliefExag()), gl.NEAREST),
      };
    });
  } catch {
    cutaway.version = -1;
    cutaway.on = false;
    syncCutaway();
  } finally {
    setToast(null);
  }
}

function syncCutaway() {
  document.getElementById("btnCutaway").classList.toggle("active", cutaway.on);
  document.getElementById("cutLegend").classList.toggle("hidden", !cutaway.on);
}

// The quarter only opens once what lies behind is known.
const isCut = () => cutaway.on && cutaway.faces.length === 2;
const inCut = (dir) => isCut() && dir[0] * Math.cos(cutaway.lon) + dir[2] * Math.sin(cutaway.lon) > Math.cos(CUT_HALF) * Math.hypot(dir[0], dir[2]);

function drawCutaway(viewProjRot, cam) {
  if (!cutaway.on) return;
  if (cutaway.version !== state.version) loadCutaway();
  if (!isCut()) return;
  const { program: p, loc: at } = cutProgram;
  gl.useProgram(p);
  gl.bindVertexArray(cutGrid.vao);
  gl.uniformMatrix4fv(at.uViewProjRot, false, viewProjRot);
  gl.uniform3f(at.uCamPos, ...cam.camPos);
  gl.uniform1f(at.uBand, CUT_BAND);
  gl.uniform1f(at.uRadiusKm, state.params.planet.radius_km);
  gl.uniform1f(at.uWater, state.showWater ? 1 : 0);
  gl.uniform1i(at.uRocks, 0);
  gl.uniform1i(at.uGround, 1);
  gl.disable(gl.CULL_FACE);
  for (const f of cutaway.faces) {
    gl.uniform1f(at.uLon, f.lon);
    gl.activeTexture(gl.TEXTURE1);
    gl.bindTexture(gl.TEXTURE_2D, f.heights);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, f.rocks);
    gl.drawArrays(gl.TRIANGLES, 0, cutGrid.count);
  }
  gl.enable(gl.CULL_FACE);
}

document.getElementById("btnCutaway").addEventListener("click", () => {
  cutaway.on = !cutaway.on;
  if (cutaway.on) {
    cutaway.lon = state.lon;
    cutaway.version = -1;
    cutaway.faces = [];
    // Seen from far enough to take it all in
    state.flight = null;
    state.altitude = Math.max(state.altitude, 1.9);
    state.pitch = 0;
    state.autoRotate = false;
    document.getElementById("btnAutoRotate").classList.remove("active");
  }
  syncCutaway();
});

document.getElementById("btnPlants").addEventListener("click", (e) => {
  state.showPlants = !state.showPlants;
  e.target.classList.toggle("active", state.showPlants);
});

// ---------------- Beds under the inspected point ----------------
const formatDepth = (m) => (m >= 10000 ? `${Math.round(m / 1000).toLocaleString("fr-FR")} km` : m >= 1000 ? `${(m / 1000).toFixed(1).replace(".", ",")} km` : `${Math.round(m)} m`);

function hardnessLabel(e) {
  if (e < 0.5) return "Très résistante";
  if (e < 0.8) return "Résistante";
  if (e < 1.3) return "Moyenne";
  if (e < 2.2) return "Tendre";
  return "Très tendre";
}

function rockRows(r) {
  const row = (label, value) => `<div class="probe-row"><span>${label}</span><strong>${value}</strong></div>`;
  const shown = r.layers.slice(0, 60);
  const bar = (l) => {
    const thick = l.bottom_m - l.top_m;
    const height = Math.max(15, Math.min(64, 5 * Math.log2(1 + thick / 6)));
    return `<div class="bed" style="height:${height.toFixed(0)}px" title="${l.family} — épaisseur ${formatDepth(thick)}"><i style="background:rgb(${l.color.join(",")})"></i><span>${l.label}</span><small>${formatDepth(l.top_m)}</small></div>`;
  };
  return (
    row("Roche", `${r.label} <small>(${r.family})</small>`) +
    (r.under && r.under !== r.label ? row("Dessous", r.under) : "") +
    row("Aspect", r.looks) +
    row("Érosion", `${hardnessLabel(r.erodibility)}${r.solubility > 0.3 ? " • soluble" : ""}`) +
    row("Formes typiques", r.landforms) +
    row("Province", r.province) +
    `<details class="beds"><summary>Strates jusqu'au centre (${shown.length})</summary>${shown.map(bar).join("")}</details>`
  );
}

// ---------------- Geological section ----------------
const sectionModal = document.getElementById("sectionModal");
const sectionCanvas = document.getElementById("sectionCanvas");
let section = null;

async function loadSection() {
  const km = document.getElementById("sectionLength").value;
  const depth = document.getElementById("sectionDepth").value;
  const note = document.getElementById("sectionNote");
  note.textContent = "Calcul de la coupe…";
  const at = section.at;
  const url = `/api/section?lat=${at.lat}&lon=${at.lon}&heading=${at.heading}&km=${km}${depth ? `&depth=${depth}` : ""}`;
  const asked = (section.asked = url);
  const res = await fetch(url);
  if (section.asked !== asked) return;
  if (!res.ok) {
    note.textContent = "La coupe n'a pas pu être calculée.";
    return;
  }
  const buf = await res.arrayBuffer();
  const size = new Uint32Array(buf, 0, 1)[0];
  const head = JSON.parse(new TextDecoder().decode(new Uint8Array(buf, 4, size)));
  const ground = new Float32Array(buf, 4 + size, head.width);
  const rocks = new Uint8Array(buf, 4 + size + 4 * head.width, head.width * head.rows);
  Object.assign(section, { head, ground, rocks });
  paintSection();
}

function speck(x, y) {
  let v = Math.imul(x, 0x9e3779b1) ^ Math.imul(y, 0x85ebca6b);
  v = Math.imul(v ^ (v >>> 15), 0x2c1b3c6d);
  v = Math.imul(v ^ (v >>> 12), 0x297a2d39);
  return ((v ^ (v >>> 15)) >>> 24) / 255;
}

function paintSection() {
  const { head, ground, rocks } = section;
  const { width: w, rows: h, top_m: top, bottom_m: bottom } = head;
  sectionCanvas.width = w;
  sectionCanvas.height = h;
  const ctx = sectionCanvas.getContext("2d");
  const img = ctx.createImageData(w, h);
  const mPerRow = (top - bottom) / h;
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const k = y * w + x;
      const r = rocks[k];
      let c;
      if (r === 255) c = [150 + (70 * y) / h, 190 + (40 * y) / h, 226];
      else if (r === 254) c = [44, 112, 158];
      else {
        const [, family, color] = head.rocks[r];
        const above = y > 0 ? rocks[k - w] : r;
        const grain = (speck(x, y) - 0.5) * (family.startsWith("Magmatique") ? 0.16 : 0.07);
        // Bedding of sediments, foliation of metamorphic rocks
        const depth = ground[x] - (top - y * mPerRow);
        const lines = family.startsWith("Sédimentaire") ? (Math.floor(y / 3) % 2 ? 0.04 : -0.03) : family === "Métamorphique" ? 0.05 * Math.sin(y * 1.3 + Math.sin(x * 0.12) * 2.5) : 0;
        const contact = above !== r ? 0.72 : 1;
        const soil = depth < mPerRow && ground[x] > 0 ? 0.75 : 1;
        c = color.map((v) => v * (1 + grain + lines) * contact * soil);
      }
      img.data.set([c[0], c[1], c[2], 255], k * 4);
    }
  }
  ctx.putImageData(img, 0, 0);
  // Altitudes on the left
  ctx.font = "11px Segoe UI, sans-serif";
  ctx.textBaseline = "middle";
  const raw = (top - bottom) / 6;
  const unit = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 5, 10].map((k) => k * unit).find((s) => s >= raw);
  for (let a = Math.ceil(bottom / step) * step; a < top; a += step) {
    const y = (top - a) / mPerRow;
    if (y < 8 || y > h - 8) continue;
    ctx.fillStyle = "rgba(255,255,255,0.35)";
    ctx.fillRect(0, y, 8, 1);
    const text = Math.abs(a) >= 10000 ? `${Math.round(a / 1000)} km` : `${Math.round(a)} m`;
    ctx.fillStyle = "rgba(8,14,24,0.7)";
    ctx.fillRect(10, y - 7, ctx.measureText(text).width + 8, 14);
    ctx.fillStyle = "#fff";
    ctx.fillText(text, 14, y);
  }
  const stretch = (head.length_km * 1000) / w / mPerRow;
  document.getElementById("sectionNote").textContent =
    `Hauteurs ${stretch >= 1.5 ? `étirées ${stretch.toFixed(stretch < 10 ? 1 : 0).replace(".", ",")} fois` : stretch < 0.67 ? "comprimées" : "à l'échelle"}. Survole la coupe pour lire les roches.`;
  // Rocks in view, the most widespread first
  const counts = new Map();
  for (const r of rocks) if (r < 254) counts.set(r, (counts.get(r) || 0) + 1);
  document.getElementById("sectionLegend").innerHTML = [...counts]
    .sort((a, b) => b[1] - a[1])
    .map(([r]) => `<span><i style="background:rgb(${head.rocks[r][2].join(",")})"></i>${head.rocks[r][0]}</span>`)
    .join("");
}

sectionCanvas.addEventListener("pointermove", (e) => {
  if (!section?.head) return;
  const { head, ground, rocks } = section;
  const box = sectionCanvas.getBoundingClientRect();
  const x = Math.max(0, Math.min(head.width - 1, Math.floor(((e.clientX - box.left) / box.width) * head.width)));
  const y = Math.max(0, Math.min(head.rows - 1, Math.floor(((e.clientY - box.top) / box.height) * head.rows)));
  const r = rocks[y * head.width + x];
  const depth = ground[x] - (head.top_m - ((y + 0.5) * (head.top_m - head.bottom_m)) / head.rows);
  document.getElementById("sectionNote").textContent =
    r === 255 ? `Sol à ${Math.round(ground[x])} m` : r === 254 ? `Mer, fond à ${Math.round(ground[x])} m`
      : `${head.rocks[r][0]} (${head.rocks[r][1].toLowerCase()}) • à ${formatDepth(Math.max(0, depth))} sous le sol • ${head.provinces[x]}`;
});

document.getElementById("btnSection").addEventListener("click", () => {
  // Across the screen, through the middle of the view
  section = { at: { lat: (state.lat * 180) / Math.PI, lon: (state.lon * 180) / Math.PI, heading: state.heading } };
  // About as wide as what is on screen
  const seen = 0.9 * state.altitude * state.params.planet.radius_km;
  const lengths = [...document.getElementById("sectionLength").options].map((o) => Number(o.value));
  document.getElementById("sectionLength").value = String(lengths.find((k) => k >= seen) || lengths.at(-1));
  sectionModal.classList.remove("hidden");
  loadSection();
});
for (const id of ["sectionLength", "sectionDepth"]) document.getElementById(id).addEventListener("change", loadSection);
for (const id of ["btnCloseSection", "sectionBackdrop"]) document.getElementById(id).addEventListener("click", () => sectionModal.classList.add("hidden"));
