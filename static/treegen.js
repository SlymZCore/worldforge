// WorldForge — trees that grow by themselves. Pure numbers: used by the page & by its workers, see trees.js.
//
// Broadleaves & old pines follow Palubicki et al. 2009, "Self-organizing tree models": every bud casts a shade below it,
// asks for its share of what the roots send up according to the light it gets (Borchert & Honda), grows towards the
// light, and branches that no longer earn their keep are shed. Neighbors shade them, wind & accidents happen: outlines,
// holes, crooked limbs & dead wood come from there. Firs & spruces add a whorl of boughs a year, which live as long
// as they get light. Palms, bamboos & cacti are built directly.
//
// A tree ends up as three short lists: knots of wood (a tube runs through them), pieces of tube from the thickest
// to the thinnest, and twigs, any first part of which is spread evenly over the crown: the farther, the fewer are drawn.
const TreeGen = (() => {
  const randomFrom = (seed) => {
    let a = (seed * 2654435761) >>> 0;
    return () => {
      a = (a + 0x6d2b79f5) >>> 0;
      let t = a;
      t = Math.imul(t ^ (t >>> 15), t | 1);
      t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
      return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
  };
  const mix = (a, b, t) => a + (b - a) * t, clamp = (x, a = 0, b = 1) => Math.max(a, Math.min(b, x));
  const smooth = (a, b, x) => { const t = clamp((x - a) / (b - a)); return t * t * (3 - 2 * t); };
  const { PI, cos, sin, atan2, hypot, sqrt, exp, min, max, abs, floor, round, ceil } = Math, DEG = PI / 180;
  const add = (a, b, s = 1) => [a[0] + b[0] * s, a[1] + b[1] * s, a[2] + b[2] * s];
  const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
  const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
  const unit = (a) => { const l = hypot(a[0], a[1], a[2]) || 1; return [a[0] / l, a[1] / l, a[2] / l]; };
  const aside = (d) => unit(abs(d[1]) < 0.9 ? [-d[2], 0, d[0]] : [0, d[2], -d[1]]); // some direction square to d
  // d opened by `angle` towards the side `turn` around it
  const opened = (d, angle, turn) => {
    const a = aside(d), b = cross(d, a), c = cos(turn) * sin(angle), s = sin(turn) * sin(angle), k = cos(angle);
    return unit([d[0] * k + a[0] * c + b[0] * s, d[1] * k + a[1] * c + b[1] * s, d[2] * k + a[2] * c + b[2] * s]);
  };
  const wild = (rnd) => { const y = rnd() * 2 - 1, a = rnd() * 2 * PI, r = sqrt(1 - y * y); return [cos(a) * r, y, sin(a) * r]; };

  // ---------------- A tree being built, in metres ----------------
  class Tree {
    constructor(rnd, high) {
      this.rnd = rnd;
      this.high = high; // meant height (m)
      this.chains = [];
      this.twigs = [];
      this.limbs = [[0, 0, 0, 0]]; // where each limb parts from the trunk, & how freely it may be turned there; 0 is the trunk
    }
    limb(at, free = 1) { return this.limbs.push([at[0], at[1], at[2], free]) - 1; }
    // Wood through `points` [x, y, z, radius]
    chain(points, { limb = 0, dead = 0, trunk = 0 } = {}) { if (points.length > 1) this.chains.push({ points, limb, dead, trunk }); }
    // A twig that starts at p & grows along `up`; its leaves look towards `face`.
    twig(p, up, face, size, { limb = 0, tone = 0.5, kind = -1, sag = 0.3, fold = 0.35, wide = 1 } = {}) {
      this.twigs.push({ p, up, face, size, limb, tone, kind: kind < 0 ? floor(this.rnd() * 4) : kind, sag, fold, wide });
    }
  }

  // ---------------- Growth by competition for light ----------------
  const CAP = 15000, GRID = 104;
  let shade = null; // shared by all trees of a worker
  const pools = {};
  const pool = (name, kind, n) => (pools[name] ||= new kind(n));
  // Lengths are counted in internodes. Returns the nodes of the crown, whose first one stands at the top of the bole.
  function grow(sp, { years, crowd, rnd, wind }) {
    shade ||= new Float32Array(GRID ** 3);
    shade.fill(0);
    const P = pool("P", Float32Array, CAP * 3), D = pool("D", Float32Array, CAP * 3), Q = pool("Q", Float32Array, CAP), V = pool("V", Float32Array, CAP);
    const up = pool("up", Int32Array, CAP), main = pool("main", Int32Array, CAP).fill(-1), lat = [pool("lat0", Int32Array, CAP).fill(-1), pool("lat1", Int32Array, CAP).fill(-1)];
    const count = pool("count", Int32Array, CAP), roll = pool("roll", Float32Array, CAP), born = pool("born", Uint8Array, CAP), order = pool("order", Uint8Array, CAP);
    const state = pool("state", Uint8Array, CAP).fill(0); // 1: dead
    const buds = pool("buds", Uint8Array, CAP).fill(0); // side buds still asleep
    const { qmax = 4, a = 0.2, b = 2, alpha = 2, longest = 5, angle = 50, spread = 10, turn = 137.5, pairs = false, light = 0.35, rise = 0.03, riseTrunk = 0.1, gnarl = 0.12, shed = 0.10, leafAge = 3, lead = [0.52, 0.47], side = 0.5, flat = null, budLife = 6, stems = 1, fan = 40, waver = 0 } = sp;
    const half = GRID / 2, floorAt = 14; // rows kept below the crown for drooping limbs
    const fall = Array.from({ length: qmax + 1 }, (_, q) => a * b ** -q);
    const cast = (i, s) => {
      const X = floor(P[i * 3] + half), Y = floor(P[i * 3 + 1] + floorAt), Z = floor(P[i * 3 + 2] + half);
      for (let q = 0; q <= qmax; q++) {
        const y = Y - q;
        if (y < 0 || y >= GRID) continue;
        const v = fall[q] * s, x0 = max(0, X - q), x1 = min(GRID - 1, X + q);
        for (let z = max(0, Z - q); z <= min(GRID - 1, Z + q); z++) for (let x = x0, k = (y * GRID + z) * GRID + x0; x <= x1; x++, k++) shade[k] += v;
      }
    };
    const at = (x, y, z) => {
      const X = floor(x + half), Y = floor(y + floorAt), Z = floor(z + half);
      return X < 1 || Y < 0 || Z < 1 || X >= GRID - 1 || Y >= GRID || Z >= GRID - 1 ? 9 : shade[(Y * GRID + Z) * GRID + X];
    };
    // Trees around: their tops follow that of this one, and each stands at its own distance.
    const reach = years * (sp.pace || 2.1), first = rnd() * 7, around = Array.from({ length: crowd > 0 ? 6 : 0 }, (_, k) => {
      const way = first + (k + 0.7 * (rnd() - 0.5)) * (PI / 3), far = reach * mix(0.95, 0.50, crowd) * (0.75 + 0.6 * rnd());
      return { x: cos(way) * far, z: sin(way) * far, wide: reach * (0.30 + 0.14 * rnd()), high: 0.82 + 0.3 * rnd(), dense: rnd() < 0.15 ? 0 : crowd };
    });
    let top = 1;
    const hidden = (x, y, z) => {
      let sum = 0;
      for (const t of around) {
        const d2 = ((x - t.x) ** 2 + (z - t.z) ** 2) / (t.wide * t.wide);
        if (d2 < 1.6) sum += t.dense * max(0, top * t.high - y - 0.45 * t.wide * d2) * 0.22 * (1.6 - d2);
      }
      return sum;
    };
    const lit = (x, y, z) => {
      let e = max(0, 1 - at(x, y, z) + a) * exp(-hidden(x, y, z));
      if (flat) e *= 1 - 0.93 * smooth(0, 3, y - flat.high * (1 - 0.35 * (x * x + z * z) / (flat.wide * flat.wide)));
      return e;
    };
    let n = 0;
    const node = (parent, x, y, z, dx, dy, dz, ord, t, ro, sleepers) => {
      const i = n++;
      P[i * 3] = x; P[i * 3 + 1] = y; P[i * 3 + 2] = z; D[i * 3] = dx; D[i * 3 + 1] = dy; D[i * 3 + 2] = dz;
      up[i] = parent; order[i] = ord; born[i] = t; roll[i] = ro; buds[i] = sleepers;
      if (y > top) top = y;
      cast(i, 1);
      return i;
    };
    const sides = pairs ? 2 : 1;
    node(-1, 0, 0, 0, 0, 1, 0, 0, 0, rnd() * 7, sides);
    // Several stems part from the same foot.
    for (let s = 1, last = 0; s < stems; s++) {
      const d = opened([0, 1, 0], fan * DEG * (0.6 + 0.6 * rnd()), s * 2.4 + rnd());
      const i = node(last, 0, 0, 0, 0, 1, 0, 0, 0, rnd() * 7, 0), j = node(i, d[0], d[1], d[2], d[0], d[1], d[2], 0, 0, rnd() * 7, sides);
      main[last] = i; lat[0][i] = j; last = i;
      buds[0] = 0;
    }
    const shoot = (i, v, which, t) => {
      const k = min(longest, floor(v));
      if (k < 1 || n + k >= CAP) return;
      const len = clamp(v / k, 0.7, 1.35);
      let d = [D[i * 3], D[i * 3 + 1], D[i * 3 + 2]], ro = roll[i] + (which === 2 ? PI : 0), last = i;
      const ord = order[i] + (which ? 1 : 0);
      if (which) d = opened(d, (angle + spread * (rnd() + rnd() - 1) * 2) * DEG, ro);
      const lift = ord === 0 ? riseTrunk : rise, crooked = gnarl * (ord === 0 ? 0.6 : 1);
      for (let j = 0; j < k; j++) {
        const x = P[last * 3], y = P[last * 3 + 1], z = P[last * 3 + 2], w = 1.6;
        let gx = at(x - w, y, z) - at(x + w, y, z), gy = at(x, y - w, z) - at(x, y + w, z), gz = at(x, y, z - w) - at(x, y, z + w);
        if (around.length) { const w2 = 3, h = (u, q) => exp(-hidden(x + u, y, z + q)); gx += 1.5 * (h(w2, 0) - h(-w2, 0)); gz += 1.5 * (h(0, w2) - h(0, -w2)); }
        const g = light / (hypot(gx, gy, gz) + 0.25);
        d = [d[0] + gx * g + wind[0] + crooked * (rnd() - 0.5) * 2, d[1] + gy * g + lift + crooked * (rnd() - 0.5) * 2, d[2] + gz * g + wind[2] + crooked * (rnd() - 0.5) * 2];
        if (flat && ord > 0) d[1] *= mix(1, flat.level, smooth(0.35, 0.9, y / flat.high));
        d = unit(d);
        ro += turn * DEG + 0.35 * (rnd() - 0.5);
        const c = node(last, x + d[0] * len, y + d[1] * len, z + d[2] * len, d[0], d[1], d[2], min(ord, 250), t, ro, sides);
        if (j || !which) main[last] = c;
        else { lat[which - 1][last] = c; buds[last] = max(0, buds[last] - 1); }
        last = c;
      }
    };
    const kill = (i) => { const stack = [i]; while (stack.length) { const k = stack.pop(); state[k] = 1; if (years - born[k] < 200) cast(k, -(ages[k] ? 0.25 : 1)); for (const c of [main[k], lat[0][k], lat[1][k]]) if (c >= 0 && !state[c]) stack.push(c); } };
    const ages = pool("ages", Uint8Array, CAP).fill(0); // 1 once its leaves are gone
    const accidents = [];
    if (rnd() < (sp.accident ?? 0.45)) accidents.push(floor(years * (0.45 + 0.4 * rnd())));
    if (rnd() < 0.25) accidents.push(floor(years * (0.6 + 0.35 * rnd())));
    for (let t = 0; t < years; t++) {
      for (let i = 0; i < n; i++) if (!state[i] && !ages[i] && t - born[i] > leafAge) { ages[i] = 1; cast(i, -0.75); }
      for (let i = n - 1; i >= 0; i--) {
        if (state[i]) { Q[i] = 0; count[i] = 0; continue; }
        const e = main[i] < 0 || (buds[i] && t - born[i] <= budLife) ? lit(P[i * 3], P[i * 3 + 1], P[i * 3 + 2]) : 0;
        let q = main[i] >= 0 ? Q[main[i]] : e, c = 1 + (main[i] >= 0 ? count[main[i]] : 0);
        for (const l of lat) if (l[i] >= 0) { q += Q[l[i]]; c += count[l[i]]; }
        if (buds[i] && t - born[i] <= budLife) q += e * buds[i];
        Q[i] = q; count[i] = c;
      }
      // What does not earn enough light is shed.
      for (let i = 1; i < n; i++) {
        if (state[i] || main[up[i]] === i || t - born[i] < 2) continue;
        if (Q[i] / count[i] < shed * (order[i] === 1 ? 0.8 : 1)) kill(i);
      }
      if (accidents.includes(t)) {
        // A gust or lightning breaks a large limb: its neighbors will fill the gap, or not.
        const picks = [];
        for (let i = 1; i < n; i++) if (!state[i] && count[i] > 0.07 * count[0] && count[i] < 0.30 * count[0] && count[up[i]] > 1.4 * count[i]) picks.push(i);
        if (picks.length) kill(picks[floor(rnd() * picks.length)]);
      }
      const from = n, old = smooth(0.15, 0.8, t / years);
      V[0] = alpha * Q[0];
      for (let i = 0; i < from; i++) {
        if (state[i]) continue;
        const awake = buds[i] && t - born[i] <= budLife, e = main[i] < 0 || awake ? lit(P[i * 3], P[i * 3 + 1], P[i * 3 + 2]) : 0;
        const m = main[i], qm = m >= 0 ? (state[m] ? 0 : Q[m]) : e, ql = [0, 1].map((k) => (lat[k][i] >= 0 ? (state[lat[k][i]] ? 0 : Q[lat[k][i]]) : k < sides && awake ? e : 0)), l = ql[0] + ql[1];
        const lam = (order[i] === 0 ? mix(lead[0], lead[1], old) : side) + waver * (rnd() - 0.5), whole = lam * qm + (1 - lam) * l;
        if (whole <= 1e-6) continue;
        const vm = (V[i] * lam * qm) / whole, vl = V[i] - vm;
        if (m >= 0) V[m] = vm; else shoot(i, vm, 0, t + 1);
        for (let k = 0; k < 2; k++) if (ql[k] > 0) { const v = (vl * ql[k]) / l; if (lat[k][i] >= 0) V[lat[k][i]] = v; else shoot(i, v, k + 1, t + 1); }
      }
      if (n > CAP - 900) { years = t + 1; break; }
    }
    for (let i = 0; i < n; i++) V[i] = lit(P[i * 3], P[i * 3 + 1], P[i * 3 + 2]); // the light its leaves get
    return { n, P, D, up, main, lat, order, born, state, roll, count, light: V, years };
  }

  // ---------------- Growth towards free places ----------------
  // Runions et al. 2007, "Modeling trees with a space colonization algorithm": places without leaves are scattered in the
  // crown the species would like to have, in masses with gaps between them; the closest limb grows towards each until it gets
  // there. Limbs thus fill all of a crown whose outline is uneven. Gives the same as `grow`.
  function reachOut(sp, { crowd, rnd, wide, clear, age, wind }) {
    const P = pool("P", Float32Array, CAP * 3), D = pool("D", Float32Array, CAP * 3), V = pool("V", Float32Array, CAP), up = pool("up", Int32Array, CAP), main = pool("main", Int32Array, CAP).fill(-1);
    const lat = [pool("lat0", Int32Array, CAP).fill(-1), pool("lat1", Int32Array, CAP).fill(-1)], count = pool("count", Int32Array, CAP).fill(1), roll = pool("roll", Float32Array, CAP), born = pool("born", Uint8Array, CAP), order = pool("order", Uint8Array, CAP), state = pool("state", Uint8Array, CAP).fill(0);
    const open = pool("cand", Uint8Array, CAP).fill(0), bud = pool("budded", Uint8Array, CAP).fill(0);
    const { peak = 0.40, low = 0.12, round: p = 2.2, leader = [0.5, 0.7], forks = 0.4, masses = [8, 14], clumped = 0.55, squash = 0.7, bites = 2, gnarl = 0.2, rise = 0.10, keepOn = 0.7, apart = 2, fill = 1, climb = 0.5, layer = 0 } = sp.crown;
    const H = (sp.crown.fine || 23) * mix(0.72, 1, age), W = min(H * 1.35, (wide / (1 - clear)) * H), widest = clamp(peak + 0.12 * (rnd() - 0.5) + 0.15 * crowd), under = low * (1 - 0.7 * crowd);
    // Uneven outline: slow waves around, and neighbors that leave more room on one side than on another
    const waves = Array.from({ length: 5 }, () => [wild(rnd), rnd() * 7, 1.5 + 2.5 * rnd()]), side = rnd() * 7, oneSided = 0.05 + 0.22 * rnd() * (0.6 + crowd);
    const outline = (x, y, z) => { // how far out a place is: 1 on the outside of the crown
      const t = y / H, u = t < widest ? (widest - t) / (widest + under) : (t - widest) / (1 - widest);
      if (u >= 1) return 9;
      const r = hypot(x, z), a = atan2(z, x), d = [cos(a), (t - 0.4) * 1.6, sin(a)];
      let k = 1 + oneSided * cos(a - side);
      for (const [w, f, q] of waves) k += 0.075 * sin(dot(w, d) * q + f);
      return r / max(0.3, W * k * (1 - u ** p) ** (1 / 2.1));
    };
    const some = (a) => { const y = H * (-under + (1 + under) * rnd()), t = rnd() * 2 * PI, r = W * 1.3 * sqrt(rnd()); return [cos(t) * r, y, sin(t) * r]; };
    // Masses of leaves, on the outside
    const lumps = [], many = round(mix(masses[0], masses[1], rnd()));
    for (let i = 0; i < 400 && lumps.length < many; i++) { const c = some(), o = outline(...c); if (o > 0.45 && o < 0.88 && c[1] > -0.02 * H && lumps.every((l) => hypot(...add(l.c, c, -1)) > 0.42 * W)) lumps.push({ c, r: W * (0.30 + 0.20 * rnd()) }); }
    const holes = Array.from({ length: floor(bites * rnd() * 1.6 + rnd() * 0.6) }, () => { let c = some(); for (let i = 0; i < 40 && !(outline(...c) > 0.8 && outline(...c) < 1.2); i++) c = some(); return { c, r: W * (0.22 + 0.22 * rnd()) }; });
    const goals = [], wanted = round(1050 * fill * mix(0.6, 1, age) * mix(1, 0.72, crowd));
    for (let i = 0; i < wanted * 60 && goals.length < wanted; i++) {
      let q;
      if (rnd() < clumped && lumps.length) { const l = lumps[floor(rnd() * lumps.length)], w = wild(rnd), r = l.r * rnd() ** 0.4; q = [l.c[0] + w[0] * r, l.c[1] + (w[1] < 0 ? 0.45 : 1) * w[1] * r * squash, l.c[2] + w[2] * r]; if (outline(...q) > 1.12) continue; }
      else { q = some(); const o = outline(...q); if (o > 1 || rnd() > 0.12 + 0.88 * smooth(0.25, 0.85, o + 0.35 * smooth(0.6, 1, q[1] / H))) continue; }
      if (holes.some((h) => hypot(...add(q, h.c, -1)) < h.r)) continue;
      if (layer) q[1] = mix(q[1], (floor(q[1] / 3.1) + 0.5) * 3.1, layer);
      goals.push(q);
    }
    let n = 0;
    const node = (parent, at, dir, ord, buds) => {
      const i = n++;
      P.set(at, i * 3); D.set(dir, i * 3); up[i] = parent; order[i] = ord; roll[i] = rnd() * 7; open[i] = 0; bud[i] = buds; main[i] = lat[0][i] = lat[1][i] = -1;
      if (parent >= 0) { if (main[parent] < 0) main[parent] = i; else if (lat[0][parent] < 0) lat[0][parent] = i; else lat[1][parent] = i; }
      return i;
    };
    // The leader, or several that part low
    const at = (i) => [P[i * 3], P[i * 3 + 1], P[i * 3 + 2]], heading = (i) => [D[i * 3], D[i * 3 + 1], D[i * 3 + 2]];
    const stem = (from, dir, far, ord) => {
      let i = from, d = dir, next = floor(1 + rnd() * apart), bow = wild(rnd);
      for (let k = 0; k < far; k++) {
        if (rnd() < 0.22) bow = wild(rnd);
        d = unit([d[0] + gnarl * (0.30 * bow[0] + 0.5 * (rnd() - 0.5)) + wind[0] * 0.5, d[1] + 0.12, d[2] + gnarl * (0.30 * bow[2] + 0.5 * (rnd() - 0.5)) + wind[2] * 0.5]);
        i = node(i, add(at(i), d), d, ord, --next <= 0 ? 1 : 0);
        if (next <= 0) { open[i] = 1; next = max(1, round(apart * (0.6 + 0.8 * rnd()))); }
      }
      open[i] = 1; bud[i] = 1;
    };
    node(-1, [0, 0, 0], [0, 1, 0], 0, 0);
    const top = H * mix(leader[0], leader[1], rnd()) * (1 - 0.0 * crowd), forked = rnd() < forks * (1 - 0.35 * crowd);
    if (forked) {
      const foot = floor(H * (0.02 + 0.22 * rnd())), parts = rnd() < 0.3 ? 3 : 2, turn = rnd() * 7;
      if (foot) stem(0, [0, 1, 0], foot, 0);
      const from = n - 1;
      for (let k = 0; k < parts; k++) stem(from, opened([0, 1, 0], (17 + 20 * rnd()) * DEG, turn + (k * 2 * PI) / parts + 0.6 * rnd()), top * (k ? 0.65 + 0.3 * rnd() : 0.95) - foot, k ? 1 : 0);
    } else stem(0, [0, 1, 0], top, 0);
    const near = new Int32Array(goals.length).fill(-1), far = new Float32Array(goals.length).fill(1e9), gone = new Uint8Array(goals.length), pull = new Float32Array(CAP * 3), kids = new Uint8Array(CAP), best = new Float32Array(goals.length).fill(1e9), stall = new Uint8Array(goals.length);
    let seen = 0, sight = 9;
    for (let turn = 0; turn < 110 && n < CAP - 1200; turn++) {
      const pulled = [], before = n, closed = open.subarray(0, n).reduce((sum, v) => sum + v, 0);
      goals.forEach((q, a) => {
        if (gone[a]) return;
        let from = seen;
        if (near[a] < 0 || !open[near[a]]) { near[a] = -1; far[a] = 1e9; from = 0; }
        for (let i = from; i < n; i++) if (open[i]) { const x = P[i * 3] - q[0], z = P[i * 3 + 2] - q[2], h = x * x + z * z, y = P[i * 3 + 1] - q[1] + climb * sqrt(h), d = h + y * y * 1.25; if (d < far[a]) { far[a] = d; near[a] = i; } }
        const i = near[a], d = i < 0 ? 1e9 : hypot(P[i * 3] - q[0], P[i * 3 + 1] - q[1], P[i * 3 + 2] - q[2]);
        if (d < 1.35) gone[a] = 1;
        else if (i >= 0 && q[1] < P[i * 3 + 1] - 0.6 * hypot(P[i * 3] - q[0], P[i * 3 + 2] - q[2]) - 0.5) { if (++stall[a] > 60) gone[a] = 1; } // no limb goes up, then back down
        else if (d > best[a] - 0.25 && ++stall[a] > 13) gone[a] = 1; // out of reach: nothing wanders around it
        else if (i >= 0 && d < sight) { best[a] = min(best[a], d); if (!pull[i * 3] && !pull[i * 3 + 1] && !pull[i * 3 + 2]) pulled.push(i); for (let c = 0; c < 3; c++) pull[i * 3 + c] += (q[c] - P[i * 3 + c]) / d; }
      });
      seen = n;
      for (const i of pulled) {
        const to = unit([pull[i * 3], pull[i * 3 + 1], pull[i * 3 + 2]]); // limbs may droop a little, never turn back to the ground
        // near the trunk they rise: a limb that dives from there, then turns up, is a hook
        to[1] = max(to[1], mix(0.12, climb > 0.35 ? -0.35 : -0.45, smooth(0.15, 0.7, hypot(P[i * 3], P[i * 3 + 2]) / W)));
        const d = heading(i), tip = main[i] < 0;
        pull[i * 3] = pull[i * 3 + 1] = pull[i * 3 + 2] = 0;
        const next = unit([to[0] + d[0] * (tip ? keepOn : 0.15) + gnarl * 2 * (rnd() - 0.5) + wind[0], to[1] + d[1] * (tip ? keepOn : 0.15) + rise + gnarl * 2 * (rnd() - 0.5), to[2] + d[2] * (tip ? keepOn : 0.15) + gnarl * 2 * (rnd() - 0.5) + wind[2]]);
        // Two limbs never run side by side.
        if (!tip && [main[i], lat[0][i]].some((c) => c >= 0 && dot(heading(c), next) > 0.86)) { open[i] = 0; continue; }
        node(i, add(at(i), next), next, min(200, order[i] + (tip ? 0 : 1)), rnd() < 0.62 ? 1 : 0);
        open[n - 1] = 1;
        if (++kids[i] >= (bud[i] ? 2 : 1) || (lat[1][i] >= 0)) open[i] = 0;
      }
      if (n === before && open.subarray(0, n).reduce((sum, v) => sum + v, 0) === closed) { if (sight > 40) break; sight += 6; }
    }
    // How much each limb bears; what is deep in the crown & near its foot dies.
    for (let i = n - 1; i > 0; i--) count[up[i]] += count[i];
    const bury = (i) => { const stack = [i]; while (stack.length) { const k = stack.pop(); state[k] = 1; for (const c of [main[k], lat[0][k], lat[1][k]]) if (c >= 0) stack.push(c); } };
    for (let i = 1; i < n; i++) if (!state[i] && order[i] && main[up[i]] !== i && count[i] > 2 && count[i] < 40 && P[i * 3 + 1] < 0.30 * H && rnd() < 0.05 + 0.22 * crowd) bury(i);
    for (let i = 0; i < n; i++) {
      const o = min(1.1, outline(P[i * 3], P[i * 3 + 1], P[i * 3 + 2])), t = P[i * 3 + 1] / H;
      V[i] = clamp(0.10 + 0.55 * o * o + 0.40 * t * t);
      born[i] = count[i] < 9 && o > 0.35 ? 100 : 0;
    }
    return { n, P, D, up, main, lat, order, born, state, roll, count, light: V, years: 100, crowd };
  }

  const kindOfBush = (sp) => sp.high[1] < 3;
  // Turns a grown crown into wood & twigs, on a bole `clear` of the height long.
  function crownOf(tree, sp, g, { clear, wide, girth, lean }) {
    const { rnd, high } = tree, { n, P, up, main, lat, state, order } = g;
    let top = 0, low = 0, out = 0;
    const spans = [];
    for (let i = 0; i < n; i++) if (!state[i]) { top = max(top, P[i * 3 + 1]); low = min(low, P[i * 3 + 1]); spans.push(hypot(P[i * 3], P[i * 3 + 2])); }
    spans.sort((x, y) => x - y);
    out = spans[floor(spans.length * 0.97)] || 1;
    // In metres. The crown is brought near the width its species has, without losing its own shape.
    const m = (high * (1 - clear)) / (top + 1.5), k = clamp((wide * high) / (out * m), 0.72, 1.5), base = clear * high;
    // Thickness: the cross-sections of the branches add up, those that were shed count too.
    const tips = pool("tips", Float32Array, CAP).fill(0), R = pool("R", Float32Array, CAP), thick = pool("thick", Int32Array, CAP).fill(-1);
    for (let i = n - 1; i >= 0; i--) {
      if (!tips[i]) tips[i] = 1;
      if (state[i]) { if (i && !state[up[i]]) tips[up[i]] += 0.35 * tips[i]; else if (i) tips[up[i]] += tips[i]; } else if (i) tips[up[i]] += tips[i];
    }
    const tip = sp.tip || 0.007, power = Math.log(tips[0]) / Math.log(girth / tip);
    for (let i = 0; i < n; i++) R[i] = tip * tips[i] ** (1 / power);
    for (let i = 1; i < n; i++) if (!state[i]) { const p = up[i], t = thick[p]; if (t < 0 || R[i] * (main[p] === i ? 1.12 : 1) > R[t] * (main[p] === t ? 1.12 : 1)) thick[p] = i; }
    const X = pool("X", Float32Array, CAP * 3), Y = pool("Y", Float32Array, CAP * 3);
    for (let i = 0; i < n; i++) { X[i * 3] = P[i * 3] * m * k; X[i * 3 + 1] = P[i * 3 + 1] * m; X[i * 3 + 2] = P[i * 3 + 2] * m * k; }
    for (let pass = 0; pass < (sp.smooth ?? 3); pass++) {
      for (let i = 0; i < n; i++) for (let c = 0; c < 3; c++) { const p = i ? up[i] : i, t = thick[i] < 0 ? i : thick[i]; Y[i * 3 + c] = i && t !== i ? 0.5 * X[i * 3 + c] + 0.25 * (X[p * 3 + c] + X[t * 3 + c]) : X[i * 3 + c]; }
      for (let i = 0; i < n * 3; i++) X[i] = Y[i];
    }
    // The trunk & large limbs, stiffer, turn more slowly.
    for (let pass = 0; pass < (sp.crown ? 6 : 0); pass++) {
      for (let i = 1; i < n; i++) if (thick[i] >= 0 && thick[up[i]] === i && R[i] > 0.28 * R[0]) for (let c = 0; c < 3; c++) Y[i * 3 + c] = 0.5 * X[i * 3 + c] + 0.25 * (X[up[i] * 3 + c] + X[thick[i] * 3 + c]);
      for (let i = 1; i < n * 3; i++) X[i] = Y[i];
    }
    // Limbs bend under their weight, the more so as they are thin & level; their ends may turn up again.
    const sag = (sp.sag ?? 0.10), W = pool("W", Float32Array, CAP * 3), T = pool("T", Float32Array, CAP * 4); // T: sine & cosine of the bend so far, and its way
    for (let i = 0; i < n; i++) {
      if (!i) { W.set([X[0], X[1], X[2]], 0); T.set([0, 0, 0, 0], 0); continue; }
      const p = up[i], d = [X[i * 3] - X[p * 3], X[i * 3 + 1] - X[p * 3 + 1], X[i * 3 + 2] - X[p * 3 + 2]], len = hypot(...d) || 1e-6, level = hypot(d[0], d[2]) / len;
      let bend = T[p * 4];
      if (order[i]) bend += (sag * level * len) / sqrt(R[i] / tip) * (sp.lift && R[i] < 0.035 ? -sp.lift : 1);
      bend = clamp(bend, -0.7, 1.1);
      T[i * 4] = bend;
      // Turned down in its own upright plane
      const flat = hypot(d[0], d[2]) || 1e-6, c = cos(bend), s = sin(bend), h = flat * c + d[1] * s, v = d[1] * c - flat * s;
      W[i * 3] = W[p * 3] + (d[0] / flat) * h; W[i * 3 + 1] = W[p * 3 + 1] + v; W[i * 3 + 2] = W[p * 3 + 2] + (d[2] / flat) * h;
    }
    // The bole, a little crooked, then everything above it follows its lean.
    const way = rnd() * 7, bow = rnd() * 7, sway = high * clear * lean * 0.35, footAt = (y) => { const t = y / high; return [cos(way) * lean * high * t * (1.6 - 0.6 * t) * 0.8 + sway * sin(bow + 5 * t) - sway * sin(bow), y, sin(way) * lean * high * t * (1.6 - 0.6 * t) * 0.8 + sway * sin(bow * 2 + 4 * t) - sway * sin(bow * 2)]; };
    const spot = (i) => { const y = W[i * 3 + 1] + base, f = footAt(max(0, y)); return [W[i * 3] + f[0], max(y, i ? min(0.3, 0.03 * high) : 0), W[i * 3 + 2] + f[2]]; };

    // What carries leaves: the rest is dead wood, of which little stays.
    const { twig: twigOf = 0.7, twigAngle = 48, upward = 0.45, outward = 0.6, jumble = 0.75, foliage = sp.leafAge ?? 3, hang = 0, droop = 0.35, fold = 0.35, dense = 1, bare = 0.10 } = sp;
    const twig = twigOf * (sp.crown ? clamp(sqrt(high / 19), 0.82, 1.35) : 1);
    const spots = [], alive = pool("alive", Uint8Array, CAP).fill(0);
    // Older limbs bear short shoots too, down into the crown: without them it would be a shell on bare sticks.
    const inner = (sp.inner ?? 0.5) * (g.crowd ? 0.35 : 0.8), thinWood = girth * 0.17;
    for (let i = 1; i < n; i++) {
      if (state[i]) continue;
      if (g.born[i] >= g.years - foliage + 1 || thick[i] < 0) { if (g.light[i] > bare * (0.4 + 1.2 * rnd())) spots.push(i); }
      else if (order[i] && R[i] < thinWood && g.light[i] > 0.02 && rnd() < inner) spots.push(i);
    }
    for (const i of spots) for (let j = i; j >= 0 && !alive[j]; j = up[j]) alive[j] = 1;

    const swell = sp.bole || ((t) => 1); // thickness along the trunk, of its own for bottle trees
    const limbOf = pool("limbOf", Int32Array, CAP).fill(0), deadWood = (sp.deadWood ?? 0.3) * 0.4;
    // Chains of wood: each goes on through its thickest child.
    const starts = [0];
    while (starts.length) {
      const s = starts.pop(), points = [], isTrunk = s === 0, gone = state[s];
      let limb = 0;
      if (!isTrunk) {
        const p = up[s], from = spot(p), r = min(R[s] * 1.02, R[p] * 0.95);
        limb = limbOf[p] || (R[s] < 0.62 * R[p] || order[s] ? tree.limb(from, clamp(1.25 - R[s] / max(R[p], 1e-4))) : 0);
        // A limb starts inside the one that bears it, along it, then parts from it: no end shows & its foot is a collar.
        if (up[p] >= 0 && R[s] > 0.018 && !(clear <= 0.004 && p === 0)) {
          const under = spot(up[p]), gap = hypot(...add(from, under, -1)) || 1, back = min(1, (1.3 * R[p] + 0.6 * r) / gap);
          points.push([...add(from, add(under, from, -1), back), min(r, R[p] * 0.72)]);
          const next = spot(s), far = hypot(...add(next, from, -1)) || 1;
          points.push([...add(from, add(next, from, -1), min(0.45, (0.55 * R[p]) / far)), min(r * 1.22, R[p] * 0.95)]);
        } else points.push([...from, min(r * 1.25, R[p] * 0.97)]);
      } else if (clear > 0.004) {
        const rows = max(3, round(clear * 14));
        for (let j = 0; j < rows; j++) { const y = (base * j) / rows, f = footAt(y); points.push([f[0], y, f[2], girth * swell(y / high) * mix(1.08, 1, j / rows)]); }
      }
      let i = s, steps = 0, broken = gone ? 1 + floor(rnd() * 4) : Infinity;
      for (; i >= 0; ) {
        limbOf[i] = limb;
        const q = spot(i);
        points.push([...q, R[i] * (isTrunk ? swell(q[1] / high) : 1)]);
        for (const c of [main[i], lat[0][i], lat[1][i]]) if (c >= 0 && c !== thick[i]) {
          if (!state[c]) { if (alive[c] || (R[c] > 0.012 && rnd() < 0.12)) starts.push(c); }
          else if (!gone && R[c] > 0.013 && rnd() < deadWood) starts.push(c); // what is left of a limb that died
        }
        let next = thick[i];
        if (gone) next = main[i];
        else if (next >= 0 && !isTrunk && alive[i] && !alive[next] && R[next] < 0.02) break;
        if (++steps > broken) break;
        i = next;
      }
      if (points.length > 2) for (let j = 1; j + 1 < points.length; j++) points[j][3] = 0.5 * points[j][3] + 0.25 * (points[j - 1][3] + points[j + 1][3]);
      if (gone) points.forEach((p, j) => { p[3] = max(p[3] * 0.8 * (1 - 0.9 * (j / (points.length - 1)) ** 2), 0.006); }); else points[points.length - 1][3] *= 0.45;
      // Below a fork the wood narrows towards the limb that goes on, it does not stop as a post.
      for (let j = points.length - 2; j >= 0 && !gone && !(isTrunk && sp.bole); j--) points[j][3] = min(points[j][3], points[j + 1][3] + 0.10 * hypot(...add(points[j + 1], points[j], -1)));
      // Whatever it bore, no limb ends as a post.
      if (!sp.stems || sp.crown) for (let j = points.length - 1, left = 0; j >= 0; j--) { if (j + 1 < points.length) left += hypot(...add(points[j + 1], points[j], -1)); points[j][3] = min(points[j][3], 0.008 + 0.055 * left); }
      tree.chain(points, { limb, dead: gone ? 1 : 0, trunk: isTrunk ? 1 : 0 });
    }

    // Leaves enough for the ground the crown covers, on shoots that part from what grew in the last years: they start
    // among the limbs, bend towards the light & carry leaves all the way to the outside of the crown.
    const ground = PI * (out * m * k) ** 2, wanted = min(sp.cards || 4300, (dense * (sp.layers || 5.2) * ground * (1 + 0.8 * (high * (1 - clear)) / (2 * out * m * k + 0.1))) / (0.42 * twig * twig));
    const per = wanted / max(1, spots.length), small = kindOfBush(sp), each = small ? 1 : sp.each || 4.5, long = (sp.shoot || 2.0) * twig * clamp((high / sp.high[1]) ** 0.3, 0.6, 1);
    for (const i of spots) {
      const p = spot(i), q = spot(up[i]), d = unit(add(p, q, -1)), limb = limbOf[i], end = thick[i] < 0, light = g.light[i];
      const x = P[i * 3] / (out + 1), z = P[i * 3 + 2] / (out + 1), high1 = (P[i * 3 + 1] - top * 0.35) / (top * 0.65), away = unit([x, max(-0.2, high1), z]);
      const card = (at, dir, size) => {
        const w = wild(rnd), face = unit([away[0] * outward + w[0] * jumble, away[1] * outward + upward + w[1] * jumble, away[2] * outward + w[2] * jumble]);
        tree.twig(at, dir, face, size * twig * (0.72 + 0.5 * rnd()) * mix(0.85, 1.08, clamp(light)), { limb, tone: clamp(0.30 + 0.32 * light + 0.35 * (rnd() - 0.5)), sag: droop * (0.5 + rnd()), fold });
      };
      let many = floor(per + rnd());
      if (end) many = max(1, many);
      const shoots = small ? many : ceil(many / each);
      for (let j = 0; j < shoots; j++) {
        let dir = end && !j ? d : opened(d, (twigAngle + 24 * (rnd() - 0.5)) * DEG, g.roll[i] + j * (sp.pairs ? PI : 2.4) + 0.5 * rnd());
        const from = j ? add(p, add(q, p, -1), 0.9 * rnd()) : p;
        if (small) { card(from, unit([dir[0], dir[1] - hang * (0.5 + rnd()), dir[2]]), 1); continue; }
        const mine = max(1, min(each, many - j * each)), reach = long * (0.55 + 0.6 * rnd()) * mix(0.55, 1, mine / each) * (end && !j ? 1.15 : 1), points = [[...from, min(R[i], 0.006 + 0.0045 * reach)]], K = 3, dirs = [];
        let at = from;
        for (let n = 1; n <= K; n++) {
          dir = unit([dir[0] + 0.16 * away[0] + 0.22 * (rnd() - 0.5), dir[1] * (sp.level ? 0.72 : 1) + 0.16 * (sp.reachUp ?? 0.8) + 0.22 * (rnd() - 0.5) - hang * 0.42 * n / K, dir[2] + 0.16 * away[2] + 0.22 * (rnd() - 0.5)]);
          at = add(at, dir, reach / K);
          if (at[1] < 0.25) at[1] = 0.25;
          dirs.push(dir);
          points.push([...at, mix(points[0][3], 0.0025, n / K)]);
        }
        tree.chain(points, { limb });
        // Leaves in turn on both sides, then at the end
        const turn = rnd() * 7;
        for (let c = 0; c < mine; c++) {
          const t = clamp((c + 0.55 + 0.5 * (rnd() - 0.5)) / mine), n = min(K - 1, floor(t * K)), f = t * K - n, on = add(points[n], add(points[n + 1], points[n], -1), f), last = c + 1 >= mine;
          const way = last ? dirs[K - 1] : opened(dirs[n], (twigAngle * 0.9 + 26 * (rnd() - 0.5)) * DEG, turn + c * (sp.level ? PI : 2.4) + 0.6 * (rnd() - 0.5));
          card(last ? points[K - 1] : on, unit([way[0], way[1] * (sp.level ? 0.6 : 1) - hang * (0.4 + 0.8 * rnd()), way[2]]), last ? 1 : mix(1.0, 0.85, t));
        }
      }
    }
    return { base, girth, m, k, spot, limbOf, R, spots, out: out * m * k, top: high };
  }
  // ---------------- A whorl of boughs a year ----------------
  // Boughs live as long as they get light: down to the ground in a meadow, near the top only among others.
  // Life leaves its marks: tops that broke & were replaced by a bough or two, twin leaders, flat tops of very old firs, dead boughs
  // under the crown.
  function whorled(tree, sp, { crowd, clear, wide, girth, lean, age, pick }) {
    const { rnd, high } = tree;
    const { step = 0.55, boughs = [4, 6], between = 3, up = 48, down = -18, tipUp = 28, sag = 22, power = 0.8, every = 0.30, twig: twigOf = 0.62, side = 58, sideLen = 0.42, hang = 0.25, comb = 0, ragged = 0.18, flatness = 0.35, dead = 0.75, blunt = 0, fold = 0.25, droop = 0.25, longest = 1.3, tuft = 1 } = sp, twig = twigOf * clamp(sqrt(high / 22), 0.80, 1.35);
    const way = rnd() * 7, bow = rnd() * 7, w = high * lean, fate = rnd(), storied = sp.storied ?? 1;
    const flatTop = storied && age > 0.42 && fate < 0.36 * storied ? 0.55 + 0.45 * rnd() : 0, twin = !flatTop && pick === sp.twin ? 0.60 + 0.30 * rnd() : 0, broke = !flatTop && !twin && age > 0.35 && fate > 0.93 ? 0.80 + 0.12 * rnd() : 0;
    const width = mix(0.80, 1.28, rnd()), taper = (power) => power * mix(0.75, 1.3, rnd()), shape = taper(power), hangMore = 14 * (rnd() - 0.5), airy = mix(0.85, 1.25, rnd()), twinWay = rnd() * 7;
    const axis = (y, second = 0) => {
      const t = y / high, off = twin && t > twin ? 0.055 * high * sqrt(min(1, (t - twin) * 5)) * (second ? 1 : -0.45) : 0;
      return [cos(way) * w * t * t + 0.004 * high * sin(bow + 9 * t) * (1 - t) + cos(twinWay) * off, y, sin(way) * w * t * t + 0.004 * high * sin(bow * 2 + 7 * t) * (1 - t) + sin(twinWay) * off];
    };
    const thick = (y) => girth * mix(1.08, 0.02, clamp(y / high) ** 0.92) * (1 - 0.35 * smooth(0.75, 1, y / high)) + 0.006 + 0.0005 * high;
    const trunk = [], rows = max(12, round(high / 1.2));
    const end = broke ? broke * high : high;
    for (let j = 0; j <= rows; j++) { const y = (end * j) / rows; trunk.push([...axis(y), thick(y)]); }
    tree.chain(trunk, { trunk: 1 });
    if (twin) tree.chain(Array.from({ length: 7 }, (_, j) => { const y = high * mix(twin - 0.012, 0.965, j / 6); return [...axis(y, j ? 1 : 0), thick(y) * (j ? 0.8 : 0.6)]; }));
    // Light by side: gaps between the neighbors, and what the boughs above keep for themselves
    const gaps = Array.from({ length: 8 }, () => 0.35 + 1.15 * rnd()), above = new Float32Array(8), W = wide * high * width;
    const favored = rnd() * 7, onesided = 0.10 + 0.25 * crowd + (rnd() < 0.2 ? 0.2 : 0);
    const cards = [], lost = rnd() < 0.3 ? 0.3 + 0.5 * rnd() : -1, lostSide = rnd() * 7;
    let turn = rnd() * 7;
    const bough = (y, a, scale, small) => {
      const d = (high - y) / high, sector = floor(((a / (2 * PI)) % 1) * 8 + 8) % 8;
      const shadeOf = crowd * 4.5 * max(0, d - 0.20) * gaps[sector], light = exp(-shadeOf) * exp(-0.012 * above[sector]) * (1 + onesided * cos(a - favored));
      const second = twin && y / high > twin && rnd() < 0.5, full = W * (blunt ? 1 - exp(-d / blunt) : 1) * mix(d ** shape, 1, blunt ? 0.55 : 0) * (twin && y / high > twin ? 0.9 : 1) * (flatTop ? 1 + 1.5 * flatTop * exp(-(((d - 0.035) / 0.06) ** 2)) : 1) + 0.10 + 0.34 * min(1, (high - y) / 2.2);
      let len = full * scale * mix(0.45, 1, clamp(light * 1.15)) * (1 + ragged * (rnd() + rnd() - 1) * 1.6);
      if (lost > 0 && abs(y / high - lost) < 0.06 && abs(sin((a - lostSide) / 2)) < 0.45) len *= 0.25;
      const fallen = light < 0.10 || y < clear * high * (0.75 + 0.5 * rnd());
      if (fallen && (rnd() > dead * exp(-1.5 * max(0, clear - y / high) * 4) || small)) return;
      if (fallen) len *= 0.12 + 0.5 * rnd() ** 2;
      if (len < 0.08) return;
      above[sector] += len;
      const from = axis(y, second), r0 = min(0.0085 * len + 0.007, thick(y) * 0.55) * (small ? 0.7 : 1), out = [cos(a), sin(a)], old = smooth(0.0, 0.55, d);
      const lift0 = (flatTop ? mix(12, down, old) : mix(up, down, old)) + hangMore * old + 8 * (rnd() - 0.5), bend = (rnd() - 0.5) * 0.35, limb = tree.limb(from, small ? 0.5 : 1);
      const points = [[...from, r0 * 1.4]], K = len > 1.5 ? 7 : 4, dirs = [];
      let p = from, yaw = a;
      for (let j = 1; j <= K; j++) {
        const s = (j - 0.5) / K, e = (lift0 - sag * old * sin(PI * min(1, s * 1.15)) + tipUp * old * s * s) * DEG;
        yaw += bend / K;
        const dir = [cos(yaw) * cos(e), sin(e), sin(yaw) * cos(e)];
        dirs.push(dir);
        p = add(p, dir, len / K);
        points.push([...p, r0 * mix(1, 0.10, j / K)]);
      }
      if (fallen) { tree.chain(points.slice(0, 2 + floor(rnd() * (K - 1))), { limb, dead: 1 }); return; }
      tree.chain(points, { limb });
      const on = (s) => { const t = clamp(s) * K, j = min(K - 1, floor(t)), f = t - j; return [add(points[j], add(points[j + 1], points[j], -1), f), dirs[j]]; };
      const open = clamp(light), tone = () => clamp(0.32 + 0.3 * open + 0.3 * (rnd() - 0.5));
      const flatFace = (dir) => { const u = unit(cross(cross(dir, [0, 1, 0]), dir)), j = wild(rnd); return unit(add(u[1] < 0 ? [-u[0], -u[1], -u[2]] : u, j, flatness)); };
      // Old boughs are bare near the trunk.
      const bare = clamp(0.06 + 0.12 * old + (1 - open) * 0.22), gap = every * mix(0.8, 1.15, old) * (crowd ? 0.62 : 1);
      let left = rnd() < 0.5;
      for (let l = max(0.05, bare * len) + gap * rnd(); l < len * 0.97; l += gap * (0.7 + 0.6 * rnd()) * 0.5) {
        const s = l / len, [q, dir] = on(s), room = min(longest, sideLen * (len - l) * (0.75 + 0.5 * rnd()) + 0.45 * twig * min(1, len), sideLen * len * 0.9 + 0.2 * twig);
        left = !left;
        const flat = unit(cross(dir, [0, 1, 0])), c = cos(side * DEG), z = sin(side * DEG) * (left ? 1 : -1);
        const way1 = unit([dir[0] * c + flat[0] * z, dir[1] * c + flat[1] * z - hang * (0.5 + rnd()), dir[2] * c + flat[2] * z]);
        const many = max(1, round(room / (twig * 0.9)));
        if (room > 1.0 * twig + 0.25) tree.chain([[...q, 0.0045 + 0.003 * room], [...add(q, way1, room * 0.8), 0.003]], { limb });
        for (let j = 0; j < many; j++) cards.push([add(q, way1, (j * room) / many), way1, flatFace(way1), max(min(0.6 * twig, 0.18 + 0.55 * len), min(twig * 1.25, (room / many) * 1.25)), { limb, tone: tone(), sag: droop, fold }]);
        // Side shoots of old spruces hang like a comb.
        if (comb && rnd() < comb * old) { const down1 = unit([dir[0] * 0.25 + 0.3 * (rnd() - 0.5), -1, dir[2] * 0.25 + 0.3 * (rnd() - 0.5)]); cards.push([q, down1, unit(add([out[0], 0.2, out[1]], wild(rnd), 0.6)), twig * (0.7 + 0.5 * rnd()), { limb, tone: tone() - 0.06, sag: 0, fold }]); }
      }
      const [q, dir] = on(0.80), end = min(twig * (0.8 + 0.3 * rnd()), 0.16 + 0.55 * len);
      cards.push([q, dir, flatFace(dir), end, { limb, tone: tone() + 0.05, sag: -0.15, fold }]);
    };
    const n = max(8, round(high / step / airy));
    for (let j = n - 1; j >= 0; j--) {
      const y = min(high * 0.985, ((j + 0.55 + 0.25 * (rnd() - 0.5)) / n) * high);
      if (broke && y > end * 0.99) continue;
      turn += 0.6 + rnd();
      const many = floor(boughs[0] + (boughs[1] - boughs[0] + 1) * rnd());
      for (let k = 0; k < many; k++) if (rnd() > 0.05) bough(y + 0.12 * step * (rnd() - 0.5), turn + ((k + 0.5 * (rnd() - 0.5)) / many) * 2 * PI, 1, false);
      for (let k = 0; k < between * (crowd ? 1.5 : 1); k++) if (rnd() < 0.8) bough(min(high * 0.98, y + step * (0.2 + 0.6 * rnd())), rnd() * 2 * PI, 0.35 + 0.35 * rnd(), true);
    }
    // The leader
    if (broke) { // boughs just under the break turn up & take the lead
      for (let k = 0, many = 1 + floor(2.5 * rnd()); k < many; k++) {
        const a = twinWay + k * 2.3, foot = axis(end * (0.985 - 0.02 * k)), l = (high - foot[1]) * mix(1, 0.7, rnd()), c = cos(a), z = sin(a), points = [0, 0.25, 0.5, 0.75, 1].map((t) => [foot[0] + c * 0.32 * l * sqrt(t), foot[1] + l * t ** 1.35, foot[2] + z * 0.32 * l * sqrt(t), max(0.008, thick(end) * 0.6 * (1 - 0.8 * t))]), limb = tree.limb(foot, 0.5);
        tree.chain(points, { limb });
        for (let i = 0; i < 26; i++) { const t = 0.15 + (0.85 * i) / 26, j = min(3, floor(t * 4)), at = add(points[j], add(points[j + 1], points[j], -1), t * 4 - j), b = i * 2.4 + rnd(), dir = unit([cos(b), 0.55 + 0.5 * t, sin(b)]); cards.push([at.slice(0, 3), dir, unit([-cos(b) * 0.5, 1, -sin(b) * 0.5]), twig * (0.95 - 0.5 * t), { limb, tone: 0.55, sag: droop, fold }]); }
      }
    }
    const tips = broke ? [] : twin ? [axis(high), axis(high * 0.965, 1)] : [axis(high)];
    for (const tip of tips) for (let k = 0; k < 4 * tuft; k++) cards.push([add(tip, [0, 1, 0], -twig * (0.35 + 0.22 * k)), unit(add([0, 1, 0], wild(rnd), 0.10 + 0.08 * k)), wild(rnd), twig * (0.42 + 0.07 * k), { limb: 0, tone: 0.6, sag: 0, fold: 0.1 }]);
    // Too many: some go at random, the others grow a little.
    const most = sp.cards || 5000, keep = min(1, most / cards.length), grown = min(1.35, keep ** -0.4);
    for (const c of cards) if (rnd() < keep) tree.twig(c[0], c[1], c[2], c[3] * grown, c[4]);
    return { base: clear * high, girth };
  }

  // ---------------- Palms, tree ferns ----------------
  function palm(tree, sp, { rnd = tree.rnd, girth, lean, age }) {
    const { high } = tree, { stem = 0.82, fronds = [30, 40], length = 5, wide = 0.55, arch = 1.5, parts = 6, dry = 3, ringed = 1, hangs = 0 } = sp;
    const way = rnd() * 7, L = min(length * mix(0.8, 1.1, age), high * 0.62), hs = high * stem;
    // Leans when young, then turns back towards the light
    const at = (t) => [cos(way) * lean * hs * (1.5 * t - 0.55 * t * t) * t, t * hs, sin(way) * lean * hs * (1.5 * t - 0.55 * t * t) * t + 0.012 * hs * sin(t * 5 + way)];
    tree.chain(Array.from({ length: 15 }, (_, j) => { const t = j / 14; return [...at(t), girth * (1.12 - 0.38 * t ** 0.6) * (1 + 0.05 * sin(t * 23 + way) * ringed)]; }), { trunk: 1 });
    const head = at(1), n = round(mix(fronds[0], fronds[1], rnd()));
    for (let i = 0; i < n + dry; i++) {
      const old = i / n, dead = i >= n, a = i * 137.5 * DEG + 0.25 * (rnd() - 0.5), l = L * (0.78 + 0.3 * rnd()) * (i < 3 ? 0.6 + 0.13 * i : 1);
      let e = dead ? -62 - 20 * rnd() : mix(82, sp.lowest ?? -28, old ** 0.85) + 12 * (rnd() - 0.5), p = add(head, [cos(a) * girth * 0.5, dead ? -0.1 : 0.12 * (1 - old), sin(a) * girth * 0.5]);
      const limb = tree.limb(p, 0.8), bend = arch * (0.75 + 0.5 * rnd()) * 57 * (dead ? 0.2 : mix(0.55, 1, clamp(1.2 - abs(old - 0.4)))), twist = (rnd() - 0.5) * 0.9, sway = (rnd() - 0.5) * 0.4, tone = dead ? 0.4 : mix(0.68, 0.38, old) + 0.1 * (rnd() - 0.5);
      let yaw = a;
      const rib = [[...p, 0.004 * l + 0.004]];
      for (let k = 0; k < parts; k++) {
        const s = k / parts;
        e = max(-86, e - (bend / parts) * (0.45 + 1.1 * s));
        yaw += sway / parts;
        const dir = [cos(yaw) * cos(e * DEG), sin(e * DEG), sin(yaw) * cos(e * DEG)], over = unit(cross(cross(dir, [0, 1, 0.001]), dir)), flat = cross(dir, over);
        const face = unit(add(over, flat, twist * (0.3 + s)));
        // Pictures follow one another along the frond: its foot, its middle twice, its end
        tree.twig(p, dir, face, (l / parts) * 1.10, { limb, tone, kind: k === 0 ? 0 : k === parts - 1 ? 3 : k % 2 ? 1 : 2, sag: 0.10, fold: dead ? -0.9 : hangs ? -0.55 : 0.5, wide: wide * parts * (dead ? 0.7 : 1) });
        tree.twigs[tree.twigs.length - 1].dry = dead ? 1 : 0;
        p = add(p, dir, l / parts);
        rib.push([...p, (0.004 * l + 0.004) * (1 - 0.85 * (k + 1) / parts)]);
      }
      tree.chain(rib, { limb, dead: dead ? 1 : 0 }); // the stem of the frond
    }
    return { base: hs, girth };
  }

  // ---------------- The others ----------------
  function bamboo(tree, sp, { age }) {
    const { rnd, high } = tree, n = round(18 + 12 * rnd());
    for (let i = 0; i < n; i++) {
      const a = i * 2.39996 + rnd() * 0.6, r = high * (0.02 + 0.075 * sqrt((i + 0.5) / n)) * (0.8 + 0.4 * rnd()), h = high * (0.62 + 0.38 * rnd() ** 0.7), over = h * (0.10 + 0.30 * rnd()), thick = 0.028 + 0.02 * rnd();
      const at = (t) => [cos(a) * (r + over * t ** 2.4), h * (t - 0.16 * (over / h) * 3 * t ** 4), sin(a) * (r + over * t ** 2.4)], limb = tree.limb(at(0), 0.4), dead = rnd() < 0.08;
      tree.chain(Array.from({ length: 11 }, (_, j) => [...at(j / 10), thick * mix(1, 0.16, (j / 10) ** 1.6)]), { limb });
      if (dead) continue;
      for (let k = 0; k < 34; k++) {
        const t = 0.26 + 0.74 * ((k + rnd()) / 34), p = at(t), b = rnd() * 7, l = high * 0.10 * mix(1.15, 0.55, t), d = unit([cos(b), 0.5, sin(b)]), q = add(p, d, l * (0.25 + 0.5 * rnd()));
        if (k % 2) tree.chain([[...p, 0.006], [...q, 0.003]], { limb });
        tree.twig(k % 2 ? q : p, unit(add(d, [0, -0.75 * rnd(), 0])), unit(add(wild(rnd), [0, 0.8, 0])), sp.twig * (0.7 + 0.6 * rnd()), { limb, tone: 0.3 + 0.4 * rnd(), sag: 0.8 });
      }
    }
    return { base: 0, girth: 0.12 * high };
  }
  function cactus(tree, sp, { age, girth }) {
    const { rnd, high } = tree, dome = (points, r) => { // rounded end
      const e = points[points.length - 1], b = points[points.length - 2], d = unit(add(e, b, -1));
      return [...points, ...[0.35, 0.62, 0.84, 0.96, 1].map((t) => [...add(e, d, r * t), r * sqrt(max(0.0004, 1 - t * t))])];
    };
    const bow = rnd() * 7, sway = 0.02 * high;
    tree.chain(dome(Array.from({ length: 12 }, (_, j) => { const t = j / 11; return [sway * sin(bow + 3 * t) - sway * sin(bow), t * (high - girth), sway * sin(bow * 2 + 2 * t) - sway * sin(bow * 2), girth * (0.82 + 0.18 * sin(PI * min(1, t * 1.3 + 0.12)))]; }), girth * 0.92), { trunk: 1 });
    const arms = age < 0.3 ? floor(rnd() * 2) : round(1 + age * 5 * rnd() + rnd());
    for (let i = 0; i < arms; i++) {
      const a = i * 2.4 + rnd(), y = high * (0.30 + 0.28 * rnd()), out = girth * (2.0 + 1.1 * rnd()), top = min(high * 0.97, y + high * (0.10 + 0.42 * rnd())), r = girth * (0.55 + 0.22 * rnd()), c = cos(a), s = sin(a), points = [];
      for (let j = 0; j <= 6; j++) { const t = (j / 6) * (PI / 2); points.push([c * out * sin(t), y + out * 0.75 * (1 - cos(t)), s * out * sin(t), r * mix(0.72, 1, j / 6)]); }
      for (let j = 1; j <= 4; j++) points.push([c * out * (1 + 0.03 * j * rnd()), y + out * 0.75 + ((top - y - out * 0.75) * j) / 4, s * out * (1 + 0.03 * j * rnd()), r]);
      tree.chain(dome(points, r * 0.95), { limb: tree.limb([0, y, 0], 0.6) });
    }
    return { base: 0, girth };
  }
  // Each arm ends in a rosette, and forks where it has bloomed.
  function joshua(tree, sp, { age, girth, lean }) {
    const { rnd, high } = tree, rosette = (p, d, limb) => {
      for (let k = 0; k < 13; k++) { const f = opened(d, PI / 2, k * 0.9 + rnd()); tree.twig(add(p, d, -0.32), unit(add(d, f, 0.30 * (k % 4))), f, sp.twig * (0.85 + 0.3 * rnd()), { limb, tone: 0.35 + 0.35 * rnd(), sag: 0, fold: 0.1 }); }
      for (let k = 0; k < 4; k++) { const f = opened(d, PI / 2, k * 1.6 + rnd()); tree.twig(add(p, d, -0.30 - 0.12 * k), unit(add(f, d, 0.1)), d, sp.twig * 0.75, { limb, tone: 0.2, sag: 0.5, fold: 0.1 }); tree.twigs[tree.twigs.length - 1].dry = 1; }
    };
    const arm = (from, d, len, r, depth, limb) => {
      const points = [[...from, r * 1.1]];
      let p = from;
      for (let j = 0; j < 4; j++) { d = unit(add(add(d, wild(rnd), 0.16), [0, 1, 0], 0.10)); p = add(p, d, len / 4); points.push([...p, r * (1 - 0.05 * j)]); }
      const mine = limb || (depth ? tree.limb(from, 0.8) : 0);
      tree.chain(points, { limb: mine, trunk: depth ? 0 : 1 });
      if (p[1] > high * 0.86 || depth > 4 || (depth > 1 && rnd() < 0.22)) return rosette(p, d, mine);
      const turn = rnd() * 7, forks = rnd() < 0.3 ? 3 : 2;
      for (let k = 0; k < forks; k++) arm(p, opened(d, (32 + 22 * rnd()) * DEG, turn + (k * 2 * PI) / forks + 0.5 * rnd()), len * (0.62 + 0.25 * rnd()), r * 0.82, depth + 1, mine);
    };
    arm([0, 0, 0], unit([lean * (rnd() - 0.5), 1, lean * (rnd() - 0.5)]), high * mix(0.55, 0.36, age), girth, 0, 0);
    return { base: high * 0.3, girth };
  }
  function fern(tree, sp) {
    const { rnd, high } = tree, n = round(13 + 9 * rnd()), parts = 4;
    for (let i = 0; i < n; i++) {
      const a = i * 2.39996 + 0.3 * rnd(), l = high * (1.0 + 0.45 * rnd()), limb = tree.limb([0, 0, 0], 0.7);
      let e = mix(80, 35, i / n) + 14 * (rnd() - 0.5), p = [cos(a) * 0.03, 0, sin(a) * 0.03];
      const bend = 70 + 45 * rnd(), tone = 0.3 + 0.4 * rnd();
      for (let k = 0; k < parts; k++) {
        const dir = [cos(a) * cos(e * DEG), sin(e * DEG), sin(a) * cos(e * DEG)], over = unit(cross(cross(dir, [0, 1, 0.001]), dir));
        tree.twig(p, dir, over, (l / parts) * 1.03, { limb, tone, kind: k === 0 ? 0 : k === parts - 1 ? 3 : k % 2 ? 1 : 2, sag: 0.1, fold: 0.25, wide: 0.36 * parts });
        p = add(p, dir, l / parts);
        e -= (bend / parts) * (0.6 + 0.8 * (k / parts));
      }
    }
    return { base: 0, girth: 0.01 };
  }
  // Roots that come down from the limbs, or stand under the trunk like stilts
  function hangingRoots(tree, many) {
    const { rnd } = tree, limbs = tree.chains.filter((c) => !c.dead && c.points[0][3] > 0.05);
    for (let i = 0; i < many && limbs.length; i++) {
      const c = limbs[floor(rnd() * limbs.length)], p = c.points[floor(c.points.length * rnd() * 0.7)], r = 0.010 + 0.045 * rnd() ** 3, x = 0.35 * (rnd() - 0.5), z = 0.35 * (rnd() - 0.5);
      if (p[1] < 2 || rnd() < 0.2) continue;
      const end = -0.25;
      tree.chain([[p[0], p[1], p[2], r * 0.8], [p[0] + x * 0.6, mix(p[1], end, 0.35), p[2] + z * 0.6, r], [p[0] + x, mix(p[1], end, 0.75), p[2] + z, r], [p[0] + x * 1.2, end, p[2] + z * 1.2, r * (end < 0 ? 2.2 : 0.5)]], { limb: c.limb });
    }
  }
  function stilts(tree, girth, clear) {
    const { rnd, high } = tree, n = round(11 + 9 * rnd());
    for (let i = 0; i < n; i++) {
      const a = i * 2.39996 + 0.5 * rnd(), y = high * clear * (0.45 + 0.6 * rnd()), r = high * (0.07 + 0.16 * rnd()), t0 = girth * (0.22 + 0.25 * rnd());
      tree.chain([0, 0.15, 0.35, 0.55, 0.75, 0.9, 1].map((t) => [cos(a + 0.2 * t) * r * sin((t * PI) / 2) ** 0.9, mix(y, -0.15, t ** 1.8), sin(a + 0.2 * t) * r * sin((t * PI) / 2) ** 0.9, t0 * mix(1.2, 0.75, t)]));
    }
  }

  // ---------------- Light inside the crown, and packing ----------------
  const TEXEL = 4; // numbers of 32 bits
  const HEAD = 4; // texels at the head of a tree
  const REACH = 1.6; // farthest place of anything, in heights
  const s16 = (x) => round(clamp(x / REACH, -1, 1) * 32767) & 0xffff, u16 = (x) => round(clamp(x) * 65535), u8 = (x) => round(clamp(x) * 255), s8 = (x) => round(clamp(x, -1, 1) * 127) & 0xff;
  const octa = (v) => { const s = abs(v[0]) + abs(v[1]) + abs(v[2]) || 1; let x = v[0] / s, z = v[2] / s; if (v[1] < 0) [x, z] = [(1 - abs(z)) * (x < 0 ? -1 : 1), (1 - abs(x)) * (z < 0 ? -1 : 1)]; return s8(x) | (s8(z) << 8); };
  // Axes of a twig (across, along, face) as a quaternion
  const spin = (x, y, z) => {
    const t = x[0] + y[1] + z[2];
    let q;
    if (t > 0) { const s = sqrt(t + 1) * 2; q = [(y[2] - z[1]) / s, (z[0] - x[2]) / s, (x[1] - y[0]) / s, s / 4]; }
    else if (x[0] > y[1] && x[0] > z[2]) { const s = sqrt(1 + x[0] - y[1] - z[2]) * 2; q = [s / 4, (y[0] + x[1]) / s, (z[0] + x[2]) / s, (y[2] - z[1]) / s]; }
    else if (y[1] > z[2]) { const s = sqrt(1 + y[1] - x[0] - z[2]) * 2; q = [(y[0] + x[1]) / s, s / 4, (z[1] + y[2]) / s, (z[0] - x[2]) / s]; }
    else { const s = sqrt(1 + z[2] - x[0] - y[1]) * 2; q = [(z[0] + x[2]) / s, (z[1] + y[2]) / s, s / 4, (x[1] - y[0]) / s]; }
    return (s8(q[0]) | (s8(q[1]) << 8) | (s8(q[2]) << 16) | (s8(q[3]) << 24)) >>> 0;
  };
  const RAYS = Array.from({ length: 22 }, (_, i) => { const y = 1 - (2 * (i + 0.5)) / 22, a = i * 2.39996, r = sqrt(1 - y * y); return [cos(a) * r, y, sin(a) * r]; });
  const CELLS = 36;
  function finish(tree, sp, made) {
    const { chains, twigs, limbs } = tree;
    let top = 0;
    for (const c of chains) for (const p of c.points) top = max(top, p[1]);
    for (const t of twigs) top = max(top, t.p[1] + max(0, t.up[1]) * t.size * 0.7);
    const k = 1 / top;
    // How dense the leaves are, cell by cell; how far light gets through them, along rays
    const cell = (2 * REACH * 0.62) / CELLS, thick = new Float32Array(CELLS ** 3), mid = CELLS / 2;
    const cellOf = (x, y, z) => { const X = floor(x / cell + mid), Y = floor(y / cell + 2), Z = floor(z / cell + mid); return X < 0 || Y < 0 || Z < 0 || X >= CELLS || Y >= CELLS || Z >= CELLS ? -1 : (Y * CELLS + Z) * CELLS + X; };
    const leafy = sp.leafy ?? 0.42;
    for (const t of twigs) for (let j = 0; j < 3; j++) { const l = (0.2 + 0.3 * j) * t.size, c = cellOf((t.p[0] + t.up[0] * l) * k, (t.p[1] + t.up[1] * l) * k, (t.p[2] + t.up[2] * l) * k); if (c >= 0) thick[c] += (leafy * t.size * t.size * t.wide * k * k) / 3 / (cell * cell); }
    const seen = (x, y, z, dir, from = 0.8) => {
      let sum = 0;
      for (let s = from; s < 16; s += 1) { const c = cellOf(x + dir[0] * s * cell, y + dir[1] * s * cell, z + dir[2] * s * cell); if (c < 0) break; sum += thick[c]; }
      return exp(-0.55 * sum);
    };
    let out = 0.02, reach = 0.02;
    const cards = twigs.map((t) => {
      const h = t.size * 0.45, x = (t.p[0] + t.up[0] * h) * k, y = (t.p[1] + t.up[1] * h) * k, z = (t.p[2] + t.up[2] * h) * k, b = [0, 0, 0];
      let open = 0;
      for (const r of RAYS) { const v = seen(x, y, z, r); open += v / RAYS.length; b[0] += v * r[0]; b[1] += v * r[1]; b[2] += v * r[2]; }
      reach = max(reach, hypot(x, z) + 0.4 * t.size * k);
      return { t, x, y, z, open, b: unit(add(b, [x, 0.12, z], 0.05)) };
    });
    // Any first part of the list is spread evenly: cards in the order of a curve that fills space, taken by halving.
    const spread = (v) => { let x = floor(clamp(v) * 1023); x = (x | (x << 16)) & 0x30000ff; x = (x | (x << 8)) & 0x300f00f; x = (x | (x << 4)) & 0x30c30c3; return (x | (x << 2)) & 0x9249249; };
    for (const c of cards) c.key = spread(c.x / 3 + 0.5) * 4 + spread(c.y / 2 + 0.2) * 2 + spread(c.z / 3 + 0.5);
    cards.sort((a, b) => a.key - b.key);
    const bits = max(1, ceil(Math.log2(max(2, cards.length))));
    cards.forEach((c, i) => { let r = 0; for (let j = 0; j < bits; j++) r |= ((i >> j) & 1) << (bits - 1 - j); c.rank = r / (0.30 + clamp(c.open * 1.5)); });
    cards.sort((a, b) => a.rank - b.rank);

    // Wood: only the knots that matter are kept.
    const nodes = [], pieces = [];
    for (const c of chains) {
      const pts = c.points, keep = new Uint8Array(pts.length);
      keep[0] = keep[pts.length - 1] = 1;
      const cut = (a, b) => {
        if (b - a < 2) return;
        const d = add(pts[b], pts[a], -1), l2 = dot(d, d) || 1e-9;
        let worst = 0, at = -1;
        for (let i = a + 1; i < b; i++) {
          const v = add(pts[i], pts[a], -1), t = clamp(dot(v, d) / l2), off = hypot(...add(v, d, -t)), r = pts[i][3], thin = abs(r - mix(pts[a][3], pts[b][3], t)), e = off / (min(0.30 * r, 0.05 + 0.05 * r) + 0.012) + thin / (0.22 * r + 0.004);
          if (e > worst) { worst = e; at = i; }
        }
        if (worst > 1) { keep[at] = 1; cut(a, at); cut(at, b); }
      };
      if (sp.how === "cactus") keep.fill(1); else cut(0, pts.length - 1);
      let kept = pts.filter((_, i) => keep[i]);
      if (c.trunk) { // rings where roots spread
        const foot = kept[0], next = kept.find((p) => p[1] > 0.05 * top) || kept[kept.length - 1], rise = [(sp.flare ?? 0.7) > 1.5 ? -0.045 : -0.014, 0, 0.004, 0.010, 0.019, 0.032, 0.052, 0.08].map((y) => y * top).filter((y) => y < next[1] * 0.9);
        const at = (y) => { let i = 0; while (i + 2 < pts.length && pts[i + 1][1] < y) i++; const [a, b] = [pts[i], pts[i + 1]], t = (y - a[1]) / max(1e-6, b[1] - a[1]); return [mix(a[0], b[0], t), y, mix(a[2], b[2], t), mix(a[3], b[3], clamp(t))]; };
        if (kept.length > 1) kept = [...rise.map(at), ...kept.filter((p) => p !== foot && p[1] > (rise.at(-1) ?? 0) * 1.15 + 0.01)];
      }
      if (kept.length < 2) continue;
      const first = nodes.length, turns = max(1, round((2 * PI * kept[min(1, kept.length - 1)][3]) / (sp.barkWide || 1.1))), dense = turns / (2 * PI * max(0.004, kept[min(1, kept.length - 1)][3]));
      let side = null, along = 0;
      kept.forEach((p, i) => {
        const a = kept[max(0, i - 1)], b = kept[min(kept.length - 1, i + 1)], axis = unit(add(b, a, -1));
        side ||= aside(axis);
        side = unit(add(side, axis, -dot(side, axis)));
        if (i) along += hypot(...add(p, kept[i - 1], -1));
        let open = 0;
        if (twigs.length) { for (let r = 0; r < 14; r += 2) open += seen(p[0] * k, p[1] * k, p[2] * k, RAYS[r], 0.3) / 7; } else open = 0.8;
        nodes.push({ p, axis, side, v: along * dense, open, limb: c.limb, dead: c.dead });
        out = max(out, hypot(p[0], p[2]) * k);
        if (i) pieces.push({ node: first + i - 1, r: 0.5 * (p[3] + kept[i - 1][3]), turns, trunk: c.trunk });
      });
    }
    pieces.sort((a, b) => b.r - a.r);
    const segTexels = ceil(pieces.length / 4), limbAt = HEAD, nodeAt = limbAt + limbs.length, segAt = nodeAt + nodes.length, cardAt = segAt + segTexels, texels = cardAt + cards.length * 2;
    const data = new Uint32Array(texels * TEXEL), f = new Float32Array(data.buffer);
    const ball = max(reach, out), middle = 0.5, sizes = cards.map((c) => c.y).sort((a, b) => a - b), low = sizes[floor(sizes.length * 0.05)] ?? 0.3, highest = sizes[floor(sizes.length * 0.97)] ?? 1;
    data.set([cardAt, cards.length, nodeAt, segAt, limbAt, pieces.length, 0, 0], 0);
    f.set([middle, hypot(middle, ball) * 1.01, (low + highest) / 2, reach, sp.flare ?? 0.7, sp.lobes ?? 5, sp.flareHigh ?? 0.035, made.girth * k], 8);
    limbs.forEach((l, i) => { const o = (limbAt + i) * TEXEL; data[o] = s16(l[0] * k) | (s16(l[1] * k) << 16); data[o + 1] = s16(l[2] * k) | (u8(l[3]) << 16); });
    nodes.forEach((n, i) => {
      const o = (nodeAt + i) * TEXEL, [x, y, z, r] = n.p;
      data[o] = s16(x * k) | (s16(y * k) << 16); data[o + 1] = s16(z * k) | (u16((r * k) / 0.25) << 16);
      data[o + 2] = octa(n.axis) | (octa(n.side) << 16); data[o + 3] = min(65535, round(n.v * 256)) | (u8(n.open) << 16) | (n.dead << 24);
    });
    // The limb of a knot is told by its pieces.
    pieces.forEach((s, i) => { data[segAt * TEXEL + i] = (s.node | (min(15, s.turns) << 16) | (min(4095, nodes[s.node].limb) << 20)) >>> 0; });
    cards.forEach(({ t, x, y, z, open, b }, i) => {
      const o = (cardAt + i * 2) * TEXEL, up = t.up, face = unit(add(t.face, up, -dot(t.face, up))), right = cross(up, face);
      data[o] = s16(t.p[0] * k) | (s16(t.p[1] * k) << 16); data[o + 1] = s16(t.p[2] * k) | (u16((t.size * k) / 0.5) << 16);
      data[o + 2] = spin(right, up, face); data[o + 3] = (min(4095, t.limb) | (t.kind << 12) | ((t.dry ? 1 : 0) << 14) | (u8(t.tone) << 16) | (u8(t.sag * 0.5 + 0.5) << 24)) >>> 0;
      data[o + 4] = (octa(b) | (u8(open) << 16) | (u8(t.fold * 0.5 + 0.5) << 24)) >>> 0; data[o + 5] = u8(t.wide / 4) | (floor(tree.rnd() * 256) << 8); data[o + 6] = data[o + 7] = 0;
    });
    return { data, cards: cards.length, pieces: pieces.length, limbs: limbs.length, wide: reach, middle: (low + highest) / 2, half: (highest - low) / 2, ball: hypot(middle, ball) * 1.01, high: top, thin: pieces.map((s) => s.r * k) };
  }

  // ---------------- Species, in the order of `Kind` in flora.rs ----------------
  // Pairs are [in a meadow, among others]. clear: height of the bole; wide: half-width of the crown; girth: radius of the
  // foot, all in heights. Angles in degrees. `leaf` & `bark` are pictures of trees.js.
  const SPECIES = [
    { how: "whorls", storied: 0.3, twin: 9, bares: 0.32, high: [12, 30], clear: [0.02, 0.28], wide: [0.235, 0.21], girth: [0.0098, 0.0075], leaf: "spruce", bark: "barkScales", step: 0.50, up: 45, down: -26, sag: 16, tipUp: 34, power: 1.05, comb: 0.5, hang: 0.42, twig: 0.86, every: 0.20, blunt: 0, ragged: 0.26 }, // Spruce
    { how: "grow", crown: { climb: 0.15, peak: 0.55, low: 0.05, round: 2.0, leader: [0.55, 0.85], forks: 0.3, masses: [11, 17], clumped: 0.9, squash: 0.42, bites: 3, gnarl: 0.30, rise: 0.05, fill: 0.75, apart: 2.5 }, high: [11, 26], clear: [0.24, 0.60], wide: [0.24, 0.18], girth: [0.016, 0.011], leaf: "pine", bark: "barkPlates", years: 13, lead: [0.55, 0.49], angle: 62, spread: 12, rise: 0.06, gnarl: 0.24, shed: 0.16, light: 0.35, leafAge: 2, foliage: 2, twig: 0.62, twigAngle: 40, upward: 0.7, layers: 3.6, inner: 0.15, sag: 0.10, deadWood: 0.55, tip: 0.010, bare: 0.2, jumble: 0.7, droop: 0.05, fold: 0.15 }, // Scots pine
    { how: "whorls", storied: 0.4, twin: 2, bares: 0.35, high: [12, 28], clear: [0.06, 0.45], wide: [0.225, 0.19], girth: [0.0105, 0.0078], leaf: "larch", bark: "barkPlates", step: 0.62, boughs: [2, 5], between: 4, up: 42, down: -12, sag: 20, tipUp: 38, power: 0.95, ragged: 0.4, comb: 0.8, hang: 0.55, twig: 0.78, every: 0.24, sideLen: 0.34, flatness: 0.8 }, // Larch
    { how: "whorls", storied: 0.8, twin: 8, bares: 0.40, high: [22, 48], clear: [0.05, 0.30], wide: [0.205, 0.20], girth: [0.0100, 0.0080], leaf: "fir", bark: "barkSmooth", step: 0.60, up: 38, down: -20, sag: 16, tipUp: 20, power: 0.85, hang: 0.28, twig: 0.98, every: 0.24, longest: 1.9, flatness: 0.5, ragged: 0.28, blunt: 1.1, between: 4 }, // Fir
    { how: "whorls", storied: 0.5, bares: 0.35, high: [34, 56], stands: [45, 85], clear: [0.12, 0.45], wide: [0.14, 0.105], girth: [0.022, 0.017], leaf: "redwood", bark: "barkFibres", step: 0.95, boughs: [3, 5], between: 4, up: 20, down: -38, sag: 10, tipUp: 26, power: 0.6, hang: 0.55, comb: 0.3, twig: 1.15, every: 0.36, longest: 3, ragged: 0.45, blunt: 0.07, flare: 0.9, lobes: 7, flareHigh: 0.03, barkWide: 1.6 }, // Redwood
    { how: "whorls", storied: 0.4, high: [9, 20], clear: [0.02, 0.10], wide: [0.075, 0.07], girth: [0.013, 0.012], leaf: "cypress", bark: "barkFibres", step: 0.30, boughs: [4, 6], between: 4, up: 74, down: 58, sag: -8, tipUp: 22, power: 0.35, hang: -0.8, twig: 0.66, every: 0.24, side: 34, sideLen: 0.5, flatness: 0.1, ragged: 0.35, blunt: 0.22, dead: 0.2, droop: -0.1, leafy: 0.6, tuft: 1 }, // Cypress
    { how: "grow", high: [10, 20], clear: [0.50, 0.66], wide: [0.42, 0.28], girth: [0.017, 0.014], leaf: "pine", bark: "barkPlates", years: 11, lead: [0.47, 0.44], angle: 48, rise: 0.10, riseTrunk: 0.02, gnarl: 0.14, shed: 0.17, flat: { high: 13, wide: 22, level: 0.55 }, leafAge: 2, foliage: 2, twig: 0.66, upward: 1.1, outward: 0.4, layers: 6.8, sag: 0.02, tip: 0.010, bare: 0.12, droop: 0.05, fold: 0.15 }, // Stone pine
    { how: "grow", crown: { climb: 0.30, peak: 0.36, low: 0.06, round: 2.5, leader: [0.18, 0.40], forks: 0.75, masses: [13, 19], clumped: 0.50, squash: 0.78, bites: 1.6, gnarl: 0.36, rise: 0.06, apart: 1.6, fill: 1.3 }, high: [14, 27], clear: [0.17, 0.42], wide: [0.41, 0.31], girth: [0.026, 0.014], cards: 4100, leaf: "oak", bark: "barkRidges", years: 14, lead: [0.50, 0.45], side: 0.49, angle: 58, spread: 14, gnarl: 0.34, light: 0.45, rise: 0.03, shed: 0.11, twig: 0.88, layers: 1.3 * 7.4, sag: 0.10, deadWood: 0.35, waver: 0.03, lobes: 6, flare: 0.9 }, // Oak
    { how: "grow", crown: { climb: 0.75, peak: 0.38, low: 0.08, round: 2.2, leader: [0.30, 0.6], forks: 0.45, masses: [9, 14], clumped: 0.45, squash: 0.65, bites: 1.2, gnarl: 0.13, rise: 0.22, apart: 1.5, layer: 0.2, fill: 1.1 }, high: [17, 32], clear: [0.13, 0.48], wide: [0.34, 0.27], girth: [0.020, 0.012], leaf: "beech", bark: "barkSmooth", years: 14, lead: [0.52, 0.48], side: 0.50, angle: 42, turn: 176, gnarl: 0.10, light: 0.30, rise: 0.10, shed: 0.09, level: 1, reachUp: 0.2, twig: 0.80, upward: 0.55, jumble: 0.85, layers: 1.3 * 7.2, sag: 0.07, lift: 0.6, droop: 0.5, fold: 0.12, lobes: 6, flare: 0.9 }, // Beech
    { how: "grow", crown: { climb: 0.6, peak: 0.34, low: 0.04, round: 1.75, leader: [0.22, 0.42], forks: 0.6, masses: [7, 11], clumped: 0.65, squash: 0.85, bites: 1.8, gnarl: 0.14, rise: 0.30, apart: 1.4, fill: 1.1 }, high: [12, 25], clear: [0.19, 0.48], wide: [0.33, 0.26], girth: [0.020, 0.012], leaf: "maple", bark: "barkScales", years: 13, pairs: true, turn: 90, lead: [0.52, 0.47], side: 0.51, angle: 42, gnarl: 0.12, light: 0.30, rise: 0.08, shed: 0.10, twig: 0.78, upward: 0.7, layers: 1.3 * 6.2, sag: 0.05, droop: 0.5 }, // Maple
    { how: "grow", crown: { climb: 0.6, peak: 0.34, low: 0.04, round: 1.6, leader: [0.8, 0.95], forks: 0.18, masses: [6, 10], clumped: 0.3, bites: 1.5, gnarl: 0.14, rise: 0.38, apart: 1.1, fill: 0.7 }, high: [10, 21], clear: [0.20, 0.50], wide: [0.20, 0.17], girth: [0.011, 0.0075], leaf: "birch", bark: "barkBirch", years: 14, lead: [0.56, 0.52], side: 0.50, angle: 38, gnarl: 0.10, light: 0.22, rise: 0.08, shed: 0.10, twig: 0.56, layers: 3.4, sag: 0.34, hang: 0.9, droop: 0.2, fold: 0.3, outward: 0.8, upward: 0.2, tip: 0.005, flare: 0.5, strands: 0.35, strand: [1, 2] }, // Birch
    { how: "whorls", storied: 0, high: [16, 30], clear: [0.05, 0.16], wide: [0.24, 0.19], girth: [0.013, 0.0105], leaf: "poplar", bark: "barkRidges", step: 0.75, boughs: [2, 4], between: 3, up: 76, down: 62, sag: -4, tipUp: 16, power: 0.55, blunt: 0.10, twig: 0.60, every: 0.46, side: 40, sideLen: 0.30, longest: 1.6, hang: -0.35, flatness: 0.25, ragged: 0.4, dead: 0.3, droop: 0.2 }, // Poplar
    { how: "grow", crown: { climb: 0.7, peak: 0.45, low: 0.02, round: 2.4, leader: [0.3, 0.5], forks: 0.6, masses: [7, 12], clumped: 0.5, bites: 1.5, gnarl: 0.22, rise: 0.25, apart: 1.5, fill: 0.6 }, high: [8, 16], clear: [0.18, 0.30], wide: [0.46, 0.34], girth: [0.033, 0.024], leaf: "willow", bark: "barkRidges", years: 11, lead: [0.48, 0.45], angle: 45, gnarl: 0.20, rise: 0.12, shed: 0.12, twig: 0.85, layers: 2.2, sag: 0.12, hang: 0.7, droop: 0.4, strands: 1, strand: [2, 6], fold: 0.3, outward: 1, upward: 0.1, jumble: 0.6 }, // Weeping willow
    { how: "grow", high: [4, 8.5], clear: [0.16, 0.26], wide: [0.48, 0.36], girth: [0.055, 0.040], leaf: "olive", bark: "barkTwisted", years: 11, lead: [0.47, 0.45], angle: 46, spread: 16, gnarl: 0.32, light: 0.35, rise: 0.05, shed: 0.12, twig: 0.42, layers: 4.2, sag: 0.10, flare: 1.3, lobes: 4, flareHigh: 0.09, tip: 0.006, barkWide: 0.9 }, // Olive
    { how: "grow", crown: { climb: 0.5, peak: 0.34, low: 0.10, round: 2.4, leader: [0.15, 0.35], forks: 0.6, masses: [9, 15], clumped: 0.6, squash: 0.8, bites: 1.2, gnarl: 0.26, rise: 0.10, apart: 1.5, fill: 1.1 }, high: [6, 14], clear: [0.14, 0.34], wide: [0.46, 0.30], girth: [0.032, 0.020], leaf: "holm", bark: "barkTwisted", years: 12, lead: [0.49, 0.46], angle: 50, gnarl: 0.24, light: 0.3, rise: 0.05, shed: 0.09, twig: 0.58, layers: 1.3 * 7.0, sag: 0.06 }, // Holm oak
    { how: "grow", crown: { climb: 0.4, peak: 0.30, low: 0.04, round: 1.7, leader: [0.6, 0.85], forks: 0.2, masses: [8, 12], clumped: 0.35, bites: 1, gnarl: 0.14, rise: 0.12, apart: 1.8, fill: 1.1 }, high: [12, 24], clear: [0.12, 0.40], wide: [0.30, 0.20], girth: [0.019, 0.012], leaf: "laurel", bark: "barkSmooth", years: 13, lead: [0.54, 0.50], side: 0.49, angle: 52, gnarl: 0.12, light: 0.28, rise: 0.05, shed: 0.08, twig: 0.74, layers: 1.3 * 7.0, sag: 0.05 }, // Magnolia & laurels
    { how: "grow", high: [6, 14], clear: [0.26, 0.42], wide: [0.62, 0.45], girth: [0.020, 0.016], leaf: "acacia", bark: "barkRidges", years: 12, lead: [0.46, 0.45], side: 0.52, angle: 46, spread: 14, gnarl: 0.26, light: 0.30, rise: 0.05, riseTrunk: 0.04, shed: 0.13, flat: { high: 11, wide: 34, level: 0.42 }, stems: 3, fan: 34, foliage: 3, twig: 0.66, upward: 1.5, outward: 0.15, jumble: 0.5, layers: 2.9, sag: 0.02, bare: 0.10, droop: 0.15, fold: 0.1, twigAngle: 60 }, // Umbrella thorn
    { how: "grow", high: [11, 22], clear: [0.52, 0.56], wide: [0.36, 0.28], girth: [0.085, 0.070], leaf: "baobab", bark: "barkSmooth", years: 8, lead: [0.46, 0.44], side: 0.52, angle: 62, spread: 16, gnarl: 0.34, light: 0.2, rise: 0.05, shed: 0.10, stems: 5, fan: 62, twig: 0.70, layers: 1.9, sag: 0.06, tip: 0.016, bole: (t) => 0.92 + 0.18 * sin(PI * min(1, t * 1.7 + 0.1)) - 0.55 * smooth(0.40, 0.58, t), flare: 0.35, lobes: 9, flareHigh: 0.05, barkWide: 2.4, foliage: 2 }, // Baobab
    { how: "grow", crown: { climb: 0.5, peak: 0.45, low: 0.03, round: 2.1, leader: [0.35, 0.65], forks: 0.3, masses: [8, 13], clumped: 0.6, squash: 0.8, bites: 2, gnarl: 0.20, rise: 0.15, apart: 2 }, high: [15, 30], clear: [0.30, 0.52], wide: [0.27, 0.19], girth: [0.017, 0.012], leaf: "teak", bark: "barkFibres", years: 12, pairs: true, turn: 90, lead: [0.53, 0.48], angle: 50, gnarl: 0.14, light: 0.3, rise: 0.05, shed: 0.12, twig: 0.95, layers: 1.3 * 4.4, sag: 0.05 }, // Teak
    { how: "grow", high: [38, 56], stands: [42, 62], clear: [0.55, 0.64], wide: [0.42, 0.30], girth: [0.0175, 0.015], leaf: "kapok", bark: "barkSmooth", years: 12, lead: [0.50, 0.44], side: 0.52, angle: 74, spread: 10, gnarl: 0.18, light: 0.3, rise: 0.02, flat: { high: 12, wide: 24, level: 0.6 }, shed: 0.13, twig: 1.45, upward: 1.1, outward: 0.4, layers: 3.6, sag: 0.03, tip: 0.020, flare: 3.2, lobes: 5, flareHigh: 0.055, barkWide: 2.2 }, // Kapok, above all others
    { how: "grow", crown: { climb: 0.7, peak: 0.55, low: 0.02, round: 2.4, leader: [0.15, 0.35], forks: 0.6, masses: [10, 16], clumped: 0.85, squash: 0.75, bites: 2, gnarl: 0.20, rise: 0.18, apart: 1.6 }, high: [28, 50], clear: [0.46, 0.62], wide: [0.24, 0.17], girth: [0.016, 0.0125], leaf: "dipterocarp", bark: "barkFibres", years: 12, lead: [0.51, 0.46], side: 0.50, angle: 48, gnarl: 0.18, light: 0.35, rise: 0.08, shed: 0.12, twig: 1.10, upward: 0.8, layers: 5.4, sag: 0.03, tip: 0.014, flare: 2.0, lobes: 5, flareHigh: 0.035, barkWide: 1.8 }, // Dipterocarp
    { how: "grow", crown: { climb: 0.35, peak: 0.42, low: 0.06, round: 2.6, leader: [0.1, 0.25], forks: 0.8, masses: [11, 17], clumped: 0.6, squash: 0.65, bites: 1.5, gnarl: 0.26, rise: 0.05, apart: 1.5 }, high: [16, 30], clear: [0.16, 0.32], wide: [0.52, 0.34], girth: [0.036, 0.026], leaf: "fig", bark: "barkSmooth", years: 13, lead: [0.47, 0.44], side: 0.50, angle: 60, gnarl: 0.26, light: 0.4, rise: 0.02, shed: 0.09, stems: 3, fan: 38, twig: 0.80, layers: 5.4, sag: 0.08, flare: 1.9, lobes: 7, flareHigh: 0.05, roots: 26, barkWide: 1.5 }, // Strangler fig, with hanging roots
    { how: "palm", high: [12, 25], lean: [0.10, 0.45], girth: [0.0105, 0.010], leaf: "palm", bark: "barkPalm", stem: 0.80, fronds: [24, 32], length: 5.2, wide: 0.4, arch: 1.55, dry: 3, hangs: 1, barkWide: 1.0, flare: 0.7, flareHigh: 0.02, parts: 8 }, // Coconut
    { how: "palm", high: [9, 19], lean: [0.0, 0.10], girth: [0.022, 0.020], leaf: "datepalm", bark: "barkPalm", stem: 0.76, fronds: [52, 70], length: 4.2, wide: 0.28, arch: 1.15, dry: 9, lowest: -40, barkWide: 0.8, flare: 0.3, parts: 7 }, // Date palm
    { how: "grow", crown: { climb: 0.5, peak: 0.45, low: 0.05, round: 2.4, leader: [0.2, 0.4], forks: 0.6, masses: [8, 12], clumped: 0.6, bites: 1.5, gnarl: 0.26, rise: 0.10, apart: 1.4, fill: 0.8 }, high: [5, 13], clear: [0.32, 0.40], wide: [0.38, 0.28], girth: [0.020, 0.016], leaf: "mangrove", bark: "barkSmooth", years: 11, lead: [0.50, 0.47], angle: 48, gnarl: 0.24, light: 0.3, rise: 0.06, shed: 0.10, twig: 0.55, layers: 5.4, sag: 0.04, stilts: true, flare: 0 }, // Mangrove on its stilts
    { how: "palm", high: [3, 8], lean: [0.0, 0.10], girth: [0.022, 0.020], leaf: "treefern", bark: "barkFern", stem: 0.66, fronds: [17, 26], length: 2.7, wide: 0.34, arch: 1.5, dry: 3, parts: 7, lowest: -12, ringed: 0, barkWide: 0.5, flare: 0.9, flareHigh: 0.08 }, // Tree fern
    { how: "bamboo", high: [7, 16], leaf: "bamboo", bark: "barkBamboo", twig: 0.80, barkWide: 0.13, flare: 0 }, // Bamboo
    { how: "cactus", high: [4, 11], girth: [0.036, 0.034], leaf: "spruce", bark: "cactus", flare: 0, barkWide: 1.0 }, // Saguaro
    { how: "joshua", high: [3.5, 9], lean: [0.1, 0.3], girth: [0.027, 0.026], leaf: "yucca", bark: "barkFern", twig: 1.05, flare: 0.5, barkWide: 0.6, leafy: 0.3 }, // Joshua tree
    { how: "grow", high: [1.8, 5], clear: [0.03, 0.05], wide: [0.55, 0.45], girth: [0.040, 0.035], leaf: "saxaul", bark: "barkTwisted", years: 10, stems: 4, fan: 46, lead: [0.48, 0.45], angle: 40, gnarl: 0.40, light: 0.25, rise: 0.05, shed: 0.12, twig: 0.42, layers: 2.0, sag: 0.10, hang: 0.3, tip: 0.005, barkWide: 0.5 }, // Saxaul
    { how: "grow", high: [0.9, 2.6], clear: [0, 0], wide: [0.62, 0.55], girth: [0.022, 0.020], leaf: "bush", bark: "barkSmooth", years: 8, stems: 7, fan: 58, lead: [0.50, 0.48], angle: 44, gnarl: 0.20, shed: 0.07, twig: 0.29, layers: 5.0, sag: 0.05, tip: 0.0035, barkWide: 0.4, cards: 520, flare: 0 }, // Bush
    { how: "grow", high: [0.8, 2.4], clear: [0, 0], wide: [0.95, 0.85], girth: [0.030, 0.028], leaf: "pine", bark: "barkScales", years: 8, stems: 8, fan: 76, lead: [0.52, 0.50], angle: 48, gnarl: 0.22, rise: 0.12, shed: 0.10, twig: 0.42, layers: 4.2, sag: 0.0, tip: 0.006, upward: 0.9, barkWide: 0.4, cards: 420, flare: 0, hang: -0.5 }, // Mountain pine
    { how: "grow", high: [0.25, 0.7], clear: [0, 0], wide: [0.90, 0.85], girth: [0.014, 0.014], leaf: "heath", bark: "barkSmooth", years: 6, stems: 9, fan: 62, lead: [0.52, 0.50], angle: 34, gnarl: 0.16, rise: 0.15, shed: 0.08, twig: 0.22, layers: 4.2, sag: 0, tip: 0.0018, hang: -0.7, barkWide: 0.2, cards: 110, flare: 0 }, // Heath
    { how: "fern", high: [0.5, 1.2], leaf: "fern", bark: "barkFern", flare: 0 }, // Fern
    { how: "grow", high: [0.4, 1.1], clear: [0, 0], wide: [0.80, 0.72], girth: [0.024, 0.024], leaf: "sage", bark: "barkTwisted", years: 7, stems: 8, fan: 60, lead: [0.50, 0.48], angle: 38, gnarl: 0.24, rise: 0.10, shed: 0.08, twig: 0.24, layers: 3.6, sag: 0, tip: 0.0025, hang: -0.4, barkWide: 0.2, cards: 170, flare: 0 }, // Sage
  ];
  // Individuals of a species: ages from young to old, first those of meadows, then those of woods
  const lonely = new Set([16, 17, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34]);
  const picksOf = (kind) => {
    const out = [], each = kind >= 30 ? 5 : kind === 26 || kind === 27 || kind === 33 ? 6 : lonely.has(kind) ? 9 : 7;
    for (const crowd of lonely.has(kind) ? [0] : [0, 0.85]) for (let i = 0; i < each; i++) out.push({ age: each > 1 ? i / (each - 1) : 0.5, crowd });
    return out;
  };
  const PICKS = SPECIES.map((_, kind) => picksOf(kind));

  function make(kind, pick) {
    const sp = SPECIES[kind], { age, crowd } = PICKS[kind][pick], rnd = randomFrom(kind * 977 + pick * 31 + 17), c = crowd ? 1 : 0;
    const high = mix(sp.high[0], sp.high[1], 0.06 + 0.88 * age), tree = new Tree(rnd, high), of = (pair, spread) => (pair ? mix(pair[0], pair[1], c) * (1 + spread * (rnd() + rnd() - 1)) : 0);
    const clear = of(sp.clear, 0.5) * mix(0.8, 1.1, age), wide = of(sp.wide, 0.22), girth = of(sp.girth, 0.12) * mix(0.82, 1.18, age) * high;
    const lean = sp.lean ? mix(sp.lean[0], sp.lean[1], rnd()) : 0.015 + 0.10 * rnd() ** 2.5;
    let made;
    if (sp.how === "grow") {
      const wind = rnd() < 0.3 ? 0.05 + 0.10 * rnd() : 0, a = rnd() * 7, own = { ...sp };
      if (sp.stems && kind < 30) own.stems = max(1, round(sp.stems * (0.4 + 0.9 * rnd())));
      // Some crowns are thick, others thin & full of holes.
      if (sp.crown) own.crown = { ...sp.crown, fill: (sp.crown.fill ?? 1) * mix(0.72, 1.15, rnd()), bites: (sp.crown.bites ?? 2) * mix(0.4, 1.9, rnd()) };
      own.lead = sp.lead.map((l) => l + 0.02 * (rnd() - 0.5));
      const reach = () => reachOut(own, { crowd, rnd, wide, clear, age, wind: [cos(a) * wind, 0, sin(a) * wind] });
      const g = sp.crown ? (crowd ? reach() : lowEnough(reach)) : grow(own, { years: max(5, round(sp.years * mix(0.82, 1.08, age))), crowd, rnd, wind: [cos(a) * wind, 0, sin(a) * wind] });
      made = crownOf(tree, own, g, { clear, wide, girth, lean });
      if (sp.strands) strands(tree, sp);
      if (sp.roots) hangingRoots(tree, round(sp.roots * age * (0.5 + rnd())));
      if (sp.stilts) stilts(tree, girth, clear);
      climbers(tree, sp, kind, pick, crowd, clear);
    } else if (sp.how === "whorls") made = whorled(tree, sp, { crowd, clear: crowd || !sp.bares ? clear : max(clear, sp.bares * 1.35 * age ** 0.7 * rnd() ** 1.2), wide, girth, lean: lean * 0.4, age, pick });
    else made = { palm, bamboo, cactus, joshua, fern }[sp.how](tree, sp, { age, girth, lean });
    return Object.assign(finish(tree, sp, made), { kind, pick });
  }
  // In a meadow light comes from the sides: a crown whose lower limbs did not grow, a mop on a pole, is grown again.
  function lowEnough(reach) {
    let best = null, least = Infinity;
    for (let k = 0; k < 4 && least > 0.22; k++) {
      const g = reach(), ys = [];
      for (let i = 1; i < g.n; i++) if (!g.state[i] && g.born[i] === 100) ys.push(g.P[i * 3 + 1]);
      ys.sort((x, y) => x - y);
      const bare = ys[floor(ys.length * 0.06)] / ys.at(-1);
      if (best && bare >= least) continue;
      // The next try writes over the arrays of this one.
      best = { ...g, lat: g.lat.map((v) => v.slice(0, g.n)) };
      for (const key of ["P", "D", "up", "main", "order", "born", "state", "roll", "count", "light"]) best[key] = g[key].slice(0, key === "P" || key === "D" ? g.n * 3 : g.n);
      least = bare;
    }
    return best;
  }
  // Ivy & climbing plants of the jungle: a sleeve of leaves on some trunks, thick here & thin there, up to some height
  function climbers(tree, sp, kind, pick, crowd, clear) {
    const { rnd, high } = tree, wet = kind >= 19 && kind <= 22, bole = tree.chains.find((c) => c.trunk);
    if (!bole || !(wet ? pick % 2 === 1 : kind >= 7 && kind <= 10 && crowd && pick % 7 === 4)) return;
    // Each stem climbs its own way around the trunk, up to its own height, with leaves on both sides, fewer & fewer near its tip.
    const { points } = bole, stems = wet ? 3 + floor(4 * rnd()) : 3 + floor(3 * rnd()), size = wet ? 0.62 : 0.36, turn = rnd() * 7;
    const on = (y, a, off) => {
      let j = 0;
      while (j + 2 < points.length && points[j + 1][1] < y) j++;
      const p = points[j], q = points[j + 1], t = clamp((y - p[1]) / max(1e-6, q[1] - p[1])), r = mix(p[3], q[3], t) * (1 + (sp.flare ?? 0.7) * 0.45 * exp(-y / max(1e-3, (sp.flareHigh ?? 0.035) * high))) + off;
      return [mix(p[0], q[0], t) + cos(a) * r, y, mix(p[2], q[2], t) + sin(a) * r];
    };
    for (let k = 0; k < stems; k++) {
      const up = high * clear * (0.25 + 0.75 * rnd()), wander = rnd() * 7, line = [], lush = 0.5 + 0.5 * rnd();
      let a = turn + (k * 2 * PI) / stems * 0.7 + 0.5 * rnd();
      for (let y = 0.05; y < up; y += 0.16 + 0.12 * rnd()) {
        const t = y / up;
        a += 0.10 * sin(wander + y * 0.9) + 0.10 * (rnd() - 0.5);
        if (line.length === 0 || y - line.at(-1)[1] > 0.8) line.push([...on(y, a, 0.01), 0.022 * (1 - 0.8 * t) + 0.004]);
        if (rnd() > lush * (1.1 - 0.75 * t) * (0.55 + 0.45 * sin(wander * 3 + y * 1.3))) continue;
        for (let i = rnd() < 0.5 ? 2 : 1; i > 0; i--) {
          const b = a + 0.35 * (rnd() + rnd() - 1), out = [cos(b), 0, sin(b)], w = wild(rnd), hangs = rnd() < 0.5;
          tree.twig(on(y + 0.2 * (rnd() - 0.5), b, 0.02), unit([out[0] * 0.45 + w[0] * 0.8, hangs ? -0.9 : 0.35 + w[1] * 0.5, out[2] * 0.45 + w[2] * 0.8]), unit([out[0] + w[0] * 0.4, 0.5, out[2] + w[2] * 0.4]), size * (0.55 + 0.8 * rnd()), { tone: 0.2 + 0.4 * rnd(), sag: 0.5, fold: 0.25 });
        }
      }
      tree.chain(line);
    }
  }
  // Twigs that hang one below the other
  function strands(tree, sp) {
    const { rnd } = tree, had = tree.twigs.slice();
    for (const t of had) {
      if (rnd() > sp.strands || tree.twigs.length > 5400) continue;
      const many = floor(sp.strand[0] + (sp.strand[1] - sp.strand[0] + 1) * rnd());
      let d = t.up, p = add(t.p, d, t.size * 0.8);
      for (let k = 0; k < many; k++) {
        d = unit([d[0] * 0.35 + 0.08 * (rnd() - 0.5), -1, d[2] * 0.35 + 0.08 * (rnd() - 0.5)]);
        if (p[1] - t.size < max(0.35, 0.10 * tree.high) + 0.06 * tree.high * rnd()) break;
        const w = wild(rnd);
        tree.twig(p, d, unit([w[0] + t.p[0] * 0.1, 0.2, w[2] + t.p[2] * 0.1]), t.size * (0.9 + 0.2 * rnd()), { limb: t.limb, tone: t.tone + 0.05, sag: 0, fold: t.fold });
        p = add(p, d, t.size * 0.82);
      }
    }
  }
  return { SPECIES, PICKS, make, TEXEL, HEAD, REACH };
})();

// In a worker: asked for a species & an individual, gives back a plant.
if (typeof document === "undefined" && typeof postMessage === "function") {
  onmessage = ({ data: [kind, pick] }) => {
    const made = TreeGen.make(kind, pick);
    made.thin = Float32Array.from(made.thin);
    postMessage(made, [made.data.buffer, made.thin.buffer]);
  };
}
