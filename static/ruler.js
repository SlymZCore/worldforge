// Measures distances along the surface of the planet, on the globe & on the map to draw, and tells the scale of both.
// Two clicks, or one drag, set the ends of the ruler.

const RULER_STEPS = 96;
const planetKm = () => state.params?.planet.radius_km ?? EARTH_RADIUS_KM;
const showKm = (km) => km < 1 ? `${Math.round(km * 1000)} m` : `${Number(km.toPrecision(km < 100 ? 3 : 4)).toLocaleString("fr-FR", { maximumFractionDigits: 2 })} km`;

// `pick(event)` gives the direction of a point from the center of the planet, `place()` a function from there to pixels
// of the picture, or null out of sight, and `takes` whether the button of an event is for the ruler.
function makeRuler({ button, surface, pick, place, takes }) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.classList.add("ruler", "hidden");
  svg.innerHTML = '<path class="ruler-edge"/><path class="ruler-line"/><circle r="4"/><circle r="4"/><text></text>';
  surface.after(svg);
  const [edge, line, ...rest] = svg.children, label = rest.pop();
  const ruler = {
    on: false,
    ends: [],
    set(on) {
      Object.assign(ruler, { on, ends: [] });
      button.classList.toggle("active", on);
      button.setAttribute("aria-pressed", on);
      svg.classList.toggle("hidden", !on);
      surface.classList.toggle("measuring", on);
    },
    draw() {
      if (!ruler.on) return;
      const to = place(), [a, b] = ruler.ends;
      const angle = b ? 2 * Math.asin(Math.min(1, apart(a, b) / 2)) : 0;
      let path = "", last = null, middle = null;
      for (let k = 0; b && k <= RULER_STEPS; k++) {
        const t = k / RULER_STEPS, s = Math.sin(angle) || 1;
        const dir = v3Norm(angle < 1e-4 ? v3Add(v3Scale(a, 1 - t), v3Scale(b, t)) : v3Add(v3Scale(a, Math.sin((1 - t) * angle) / s), v3Scale(b, Math.sin(t * angle) / s)));
        const at = to(dir);
        // On the flat map, the way may leave by one side & come back by the other.
        path += at ? `${last && Math.abs(at[0] - last[0]) < svg.clientWidth / 2 ? "L" : "M"}${at.map((v) => v.toFixed(1))}` : "";
        last = at;
        if (at && (!middle || Math.abs(t - 0.5) < Math.abs(middle.t - 0.5))) middle = { at, t };
      }
      for (const p of [edge, line]) p.setAttribute("d", path);
      rest.forEach((dot, k) => {
        const at = ruler.ends[k] && to(ruler.ends[k]);
        dot.style.display = at ? "" : "none";
        if (at) { dot.setAttribute("cx", at[0]); dot.setAttribute("cy", at[1]); }
      });
      label.textContent = middle ? showKm(angle * planetKm()) : "";
      if (middle) { label.setAttribute("x", Math.min(svg.clientWidth - 45, Math.max(45, middle.at[0]))); label.setAttribute("y", Math.max(16, middle.at[1] - 10)); }
    },
  };
  let from = null; // where the button went down, until the second end is set
  surface.addEventListener("pointerdown", (e) => {
    if (!ruler.on || !takes(e)) return;
    e.stopImmediatePropagation();
    const at = pick(e);
    if (!at) return;
    if (from) from = null; // the second click
    else {
      ruler.ends = [at, at];
      from = { x: e.clientX, y: e.clientY };
    }
  }, true);
  surface.addEventListener("pointermove", (e) => {
    const at = ruler.on && from && pick(e);
    if (at) ruler.ends[1] = at;
  }, true);
  surface.addEventListener("pointerup", (e) => {
    if (from && Math.hypot(e.clientX - from.x, e.clientY - from.y) > 5) from = null;
  }, true);
  surface.addEventListener("dblclick", (e) => { if (ruler.on) e.stopImmediatePropagation(); }, true);
  button.addEventListener("click", () => { from = null; ruler.set(!ruler.on); });
  return ruler;
}

const globeRuler = makeRuler({
  button: document.getElementById("btnRuler"),
  surface: canvas,
  pick: (e) => groundAtClientPos(e.clientX, e.clientY)?.dir ?? null,
  place: () => {
    const to = projector(state.lastCam, canvas.clientWidth, canvas.clientHeight), exag = getReliefExag();
    return (dir) => to(v3Scale(dir, 1 + sampleSurfaceDisp(dir, exag)));
  },
  takes: (e) => e.button === 0 && !e.shiftKey && !e.altKey,
});

const sketchRuler = makeRuler({
  button: document.getElementById("btnSketchRuler"),
  surface: sketchOverlay,
  pick: (e) => {
    const [x, y] = sketchPoint(e);
    return strokeDir([180 * (0.5 - y / SKETCH_H), 360 * (0.5 - x / SKETCH_W)]);
  },
  place: () => {
    const { zoom, x, y } = sketch.view, { clientWidth: w, clientHeight: h } = sketchOverlay;
    return (dir) => {
      const [lat, lon] = strokePoint(dir);
      return [((((0.5 - lon / 360) % 1) + 1) % 1 - x) * zoom * w, (0.5 - lat / 180 - y) * zoom * h];
    };
  },
  takes: (e) => e.button === 0 && !sketch.hand,
});
// Whoever picks something to draw with is done measuring.
sketchModal.addEventListener("click", (e) => { if (e.target.closest("[data-tool], [data-zone], [data-biome]")) sketchRuler.set(false); });
document.getElementById("btnBrush").addEventListener("click", () => globeRuler.set(false));
document.getElementById("btnRuler").addEventListener("click", () => { if (globeRuler.on && brushIsOpen()) closeBrush(); });
window.addEventListener("keydown", (e) => { if (e.key === "Escape" && globeRuler.on && !document.querySelector(".modal:not(.hidden)")) globeRuler.set(false); });

// ---------------- Scales ----------------
// A bar as long as a round distance, of 60 to 150 pixels
function showScale(bar, kmPerPixel) {
  const most = 150 * kmPerPixel, unit = 10 ** Math.floor(Math.log10(most));
  const km = [5, 2, 1].find((n) => n * unit <= most) * unit;
  bar.firstElementChild.style.width = `${km / kmPerPixel}px`;
  bar.lastElementChild.textContent = showKm(km);
}

const globeScale = document.getElementById("globeScale"), sketchScale = document.getElementById("sketchScale");
function drawRulers() {
  if (sketchIsOpen()) {
    const { zoom, y } = sketch.view, lat = Math.PI * (0.5 - y - 0.5 / zoom);
    if (sketchOverlay.clientWidth) showScale(sketchScale, (2 * Math.PI * planetKm() * Math.cos(lat)) / zoom / sketchOverlay.clientWidth);
    sketchRuler.draw();
  } else if (state.lastCam && state.params) {
    showScale(globeScale, (2 * state.altitude * Math.tan((21 * Math.PI) / 180) * planetKm()) / canvas.clientHeight);
    globeRuler.draw();
  }
  requestAnimationFrame(drawRulers);
}
requestAnimationFrame(drawRulers);
