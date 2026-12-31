// Reads the picture of a map: which parts are sea, land, mountains, archipelagos & trenches. Run as a worker by
// sketch.js. Zones are the indices of ZONES there; OUTSIDE is what the map does not cover.
//
// 1. Lines, text & small signs ("ink") are set apart: they tell little by their color.
// 2. The margins around a framed map are left out.
// 3. The other pixels are grouped into a few colors, and all the ways to share them between sea & land are compared.
// 4. When no color tells the sea from the land, as on old maps, closed outlines do.
//
// Lengths are in pixels of a picture of about TRACE_PIXELS, see sketch.js.

const [SEA, LAND, MOUNTAINS, ISLANDS, TRENCH, OUTSIDE] = [0, 1, 2, 3, 4, 255];
const CELL = 8;

// ---------------- Tools ----------------
const norm = (a, b, c = 0) => Math.sqrt(a * a + b * b + c * c); // Math.hypot is far slower

// Oklab, 100 times larger: lightness, green to red, blue to yellow. A difference of 2 is just visible.
function toLab(data, n) {
  const linear = Float32Array.from({ length: 256 }, (_, v) => (v > 10 ? ((v / 255 + 0.055) / 1.055) ** 2.4 : v / 3294.6));
  const lab = [new Float32Array(n), new Float32Array(n), new Float32Array(n)];
  for (let k = 0; k < n; k++) {
    const r = linear[data[4 * k]];
    const g = linear[data[4 * k + 1]];
    const b = linear[data[4 * k + 2]];
    const l = Math.cbrt(0.4122 * r + 0.5363 * g + 0.0515 * b);
    const m = Math.cbrt(0.2119 * r + 0.6807 * g + 0.1074 * b);
    const s = Math.cbrt(0.0883 * r + 0.2817 * g + 0.63 * b);
    lab[0][k] = 21.05 * l + 79.36 * m - 0.41 * s;
    lab[1][k] = 197.8 * l - 242.86 * m + 45.06 * s;
    lab[2][k] = 2.59 * l + 78.27 * m - 80.87 * s;
  }
  return lab;
}

// 1 where `test` holds for the pixel, 0 elsewhere
function maskOf(n, test) {
  const mask = new Uint8Array(n);
  for (let k = 0; k < n; k++) if (test(k)) mask[k] = 1;
  return mask;
}

// Calls `line(first, step, length)` for each row, then for each column.
function eachLine(w, h, line) {
  for (let y = 0; y < h; y++) line(y * w, 1, w);
  for (let x = 0; x < w; x++) line(x, w, h);
}

// Largest (or smallest) value within `r` pixels, in a square.
function extreme(from, w, h, r, largest) {
  const out = from.slice();
  const row = new Float32Array(Math.max(w, h) + 2 * r);
  eachLine(w, h, (first, step, length) => {
    const n = length + 2 * r;
    for (let k = 0; k < length; k++) row[k + r] = out[first + step * k];
    row.fill(row[r], 0, r).fill(row[r + length - 1], r + length, n);
    // Windows of 1, 2, 4... pixels, then the whole one from two of those
    let size = 1;
    const widen = (by) => {
      if (largest) for (let k = 0; k + by < n; k++) row[k] = Math.max(row[k], row[k + by]);
      else for (let k = 0; k + by < n; k++) row[k] = Math.min(row[k], row[k + by]);
    };
    for (; 2 * size <= 2 * r + 1; size *= 2) widen(size);
    if (size < 2 * r + 1) widen(2 * r + 1 - size);
    for (let k = 0; k < length; k++) out[first + step * k] = row[k];
  });
  return out;
}

// Mean within `r` pixels, in a square.
function blurred(from, w, h, r) {
  const out = new Float32Array(from);
  const row = new Float32Array(Math.max(w, h));
  eachLine(w, h, (first, step, length) => {
    for (let k = 0; k < length; k++) row[k] = out[first + step * k];
    let sum = 0;
    let count = 0;
    for (let k = -r; k < length; k++) {
      if (k + r < length) { sum += row[k + r]; count++; }
      if (k - r > 0) { sum -= row[k - r - 1]; count--; }
      if (k >= 0) out[first + step * k] = sum / count;
    }
  });
  return out;
}

// Middle value of the 9 around each pixel: removes the noise of photographs & of compression.
function median(from, w, h) {
  const out = from.slice();
  const middle = (a, b, c) => Math.max(Math.min(a, b), Math.min(Math.max(a, b), c));
  // The 3 values above one another, sorted, in each column
  const [low, mid, high] = [new Float32Array(w), new Float32Array(w), new Float32Array(w)];
  for (let y = 1; y < h - 1; y++) {
    for (let x = 0; x < w; x++) {
      const k = y * w + x;
      low[x] = Math.min(from[k - w], from[k], from[k + w]);
      mid[x] = middle(from[k - w], from[k], from[k + w]);
      high[x] = Math.max(from[k - w], from[k], from[k + w]);
    }
    for (let x = 1; x < w - 1; x++) {
      out[y * w + x] = middle(
        Math.max(low[x - 1], low[x], low[x + 1]),
        middle(mid[x - 1], mid[x], mid[x + 1]),
        Math.min(high[x - 1], high[x], high[x + 1]),
      );
    }
  }
  return out;
}

// Groups of touching pixels with the same label, OUTSIDE apart. `ids` tells the group of each pixel, -1 for none.
function groupsOf(labels, w, h) {
  const ids = new Int32Array(w * h).fill(-1);
  const stack = new Int32Array(w * h);
  const groups = [];
  for (let start = 0; start < w * h; start++) {
    if (ids[start] >= 0 || labels[start] === OUTSIDE) continue;
    const label = labels[start];
    const id = groups.length;
    let n = 1;
    let area = 0;
    let edge = 0; // how much of its outline is that of the map
    let left = w;
    let right = 0;
    let top = h;
    let bottom = 0;
    ids[start] = id;
    stack[0] = start;
    while (n) {
      const k = stack[--n];
      const x = k % w;
      const y = (k - x) / w;
      area++;
      if (x < left) left = x;
      if (x > right) right = x;
      if (y < top) top = y;
      if (y > bottom) bottom = y;
      for (let side = 0; side < 4; side++) {
        const o = side === 0 ? k - 1 : side === 1 ? k + 1 : side === 2 ? k - w : k + w;
        if ((side === 0 && x === 0) || (side === 1 && x === w - 1) || o < 0 || o >= w * h || labels[o] === OUTSIDE) edge++;
        else if (ids[o] < 0 && labels[o] === label) {
          ids[o] = id;
          stack[n++] = o;
        }
      }
    }
    groups.push({ label, area, edge, left, right, top, bottom });
  }
  return { ids, groups };
}

// Gives each pixel without a value, -1, that of the nearest one.
function fillGaps(values, w, h) {
  const queue = new Int32Array(w * h);
  let end = 0;
  for (let k = 0; k < w * h; k++) if (values[k] >= 0) queue[end++] = k;
  for (let i = 0; i < end; i++) {
    const k = queue[i];
    const x = k % w;
    if (x > 0 && values[k - 1] < 0) { values[k - 1] = values[k]; queue[end++] = k - 1; }
    if (x < w - 1 && values[k + 1] < 0) { values[k + 1] = values[k]; queue[end++] = k + 1; }
    if (k >= w && values[k - w] < 0) { values[k - w] = values[k]; queue[end++] = k - w; }
    if (k < w * (h - 1) && values[k + w] < 0) { values[k + w] = values[k]; queue[end++] = k + w; }
  }
  return values;
}

const onBorder = (inside, k, w, h) =>
  k % w === 0 || k % w === w - 1 || k < w || k >= w * (h - 1) || !inside[k - 1] || !inside[k + 1] || !inside[k - w] || !inside[k + w];

// ---------------- Margins ----------------
// The ends of each row of a group, its area without holes, & that of the convex shape around it
function outlineOf(ids, id, g, w) {
  const ends = [];
  for (let y = g.top; y <= g.bottom; y++) {
    let [a, b] = [y * w + g.left, y * w + g.right];
    while (ids[a] !== id) a++;
    while (ids[b] !== id) b--;
    ends.push([a - y * w, b - y * w]);
  }
  const filled = ends.reduce((sum, [a, b]) => sum + b - a + 1, 0);
  const side = (i, sign) => {
    const hull = [];
    ends.forEach((e, y) => {
      const x = e[i] * sign;
      while (hull.length > 1) {
        const [[x0, y0], [x1, y1]] = hull.slice(-2);
        if ((x1 - x0) * (y - y0) >= (x - x0) * (y1 - y0)) break;
        hull.pop();
      }
      hull.push([x, y]);
    });
    return hull.slice(1).reduce((sum, [x, y], k) => sum + ((x + hull[k][0]) / 2) * (y - hull[k][1]), 0);
  };
  const hull = side(1, 1) + side(0, -1) + ends.length;
  return { ends, filled, hull };
}

// Whether what is transparent is the sea, rather than what surrounds a map.
function isCutOut(valid, w, h) {
  const { ids, groups } = groupsOf(valid.map((v) => (v ? 1 : OUTSIDE)), w, h);
  const opaque = groups.reduce((sum, g) => sum + g.area, 0);
  if (!opaque || opaque > 0.95 * w * h) return false;
  const id = groups.reduce((best, g, k) => (g.area > groups[best].area ? k : best), 0);
  const { filled, hull } = outlineOf(ids, id, groups[id], w);
  return groups[id].area < 0.9 * opaque || filled < 0.985 * hull;
}

// Leaves out, in `valid`, what surrounds a framed map: a wide shape without gulf or cape, whatever the projection,
// that the paper around does not reach.
function cutMargins(valid, barrier, w, h) {
  for (let frame = 0; frame < 4; frame++) { // one within the other
    const paper = groupsOf(valid.map((v, k) => (v && !barrier[k] ? 0 : OUTSIDE)), w, h);
    const around = new Uint8Array(w * h);
    // Paper touches the border of the picture, or that of the frame before.
    const real = new Uint8Array(paper.groups.length);
    for (let k = 0; k < w * h; k++) if (paper.ids[k] >= 0 && onBorder(valid, k, w, h)) real[paper.ids[k]] = 1;
    let total = 0;
    for (let k = 0; k < w * h; k++) {
      total += valid[k];
      around[k] = valid[k] && !(paper.ids[k] >= 0 && real[paper.ids[k]]) ? 1 : OUTSIDE;
    }
    const { ids, groups } = groupsOf(around, w, h);
    const id = groups.reduce((best, g, k) => (g.area > (groups[best]?.area ?? 0) ? k : best), -1);
    if (id < 0) return;
    const g = groups[id];
    const { ends, filled, hull } = outlineOf(ids, id, g, w);
    if (filled < 0.45 * total || filled < 0.985 * hull || (!frame && filled > 0.995 * total)) return;
    const inside = new Uint8Array(w * h);
    ends.forEach(([a, b], y) => inside.fill(1, (g.top + y) * w + a, (g.top + y) * w + b + 1));
    // The line of the frame goes too.
    const kept = extreme(inside, w, h, 4, false);
    for (let k = 0; k < w * h; k++) valid[k] = valid[k] && kept[k];
    if (filled > 0.995 * total) return;
  }
}

// ---------------- Colors ----------------
// Up to 13 colors that sum up the pixels that `use` allows: the heaviest far from the others first, then k-means.
function mainColors([L, A, B], use) {
  const table = new Map();
  for (let k = 0; k < L.length; k++) {
    if (!use[k]) continue;
    const key = ((L[k] / 2) | 0) * 10000 + (((A[k] + 50) / 2) | 0) * 100 + (((B[k] + 50) / 2) | 0);
    const bin = table.get(key);
    if (bin) { bin[0] += L[k]; bin[1] += A[k]; bin[2] += B[k]; bin[3]++; } else table.set(key, [L[k], A[k], B[k], 1]);
  }
  const bins = [...table.values()].map(([l, a, b, n]) => [l / n, a / n, b / n, n]);
  const total = bins.reduce((sum, bin) => sum + bin[3], 0);
  const gap = (p, q) => norm(p[0] - q[0], p[1] - q[1], p[2] - q[2]);
  let colors = [];
  const far = bins.map(() => 20);
  while (colors.length < 13) {
    let best = -1;
    let most = 0;
    bins.forEach((bin, k) => {
      const weight = far[k] > 4 ? bin[3] * far[k] ** 2 : 0;
      if (weight > most) [best, most] = [k, weight];
    });
    if (most <= 0.05 * total) break;
    const color = bins[best];
    colors.push(color);
    bins.forEach((bin, k) => { far[k] = Math.min(far[k], gap(bin, color)); });
  }
  for (let turn = 0; turn < 12; turn++) {
    const sums = colors.map(() => [0, 0, 0, 0]);
    for (const bin of bins) {
      const s = sums[nearest(colors, bin[0], bin[1], bin[2])];
      for (let i = 0; i < 3; i++) s[i] += bin[i] * bin[3];
      s[3] += bin[3];
    }
    colors = sums.filter((s) => s[3]).map(([l, a, b, n]) => [l / n, a / n, b / n, n / total]);
  }
  return colors;
}

function nearest(colors, l, a, b) {
  let best = 0;
  let least = Infinity;
  for (let c = 0; c < colors.length; c++) {
    const color = colors[c];
    const d = (l - color[0]) ** 2 + (a - color[1]) ** 2 + (b - color[2]) ** 2;
    if (d < least) { least = d; best = c; }
  }
  return best;
}

// From -1, warm or green, to 1, blue
function blueness([, a, b]) {
  return Math.max(-1, Math.min(1, (-0.57 * a - 0.82 * b) / 3));
}

// ---------------- Sea or land, by colors ----------------
// The map as cells of the most common color in them, OUTSIDE where there is none.
function cellsOf(labels, lab, valid, count, w, h) {
  const [cw, ch] = [Math.ceil(w / CELL), Math.ceil(h / CELL)];
  const cells = new Uint8Array(cw * ch).fill(OUTSIDE);
  const colors = [0, 1, 2].map(() => new Float32Array(cw * ch));
  const inside = new Uint8Array(cw * ch);
  const votes = new Int32Array(count);
  const sums = [0, 1, 2].map(() => new Float32Array(count));
  for (let c = 0; c < cw * ch; c++) {
    votes.fill(0);
    sums.forEach((s) => s.fill(0));
    const [x0, y0] = [(c % cw) * CELL, ((c / cw) | 0) * CELL];
    let [seen, all] = [0, 0];
    for (let y = y0; y < Math.min(h, y0 + CELL); y++) {
      for (let x = x0; x < Math.min(w, x0 + CELL); x++) {
        const k = y * w + x;
        all++;
        seen += valid[k];
        if (labels[k] < 0) continue;
        votes[labels[k]]++;
        for (let i = 0; i < 3; i++) sums[i][labels[k]] += lab[i][k];
      }
    }
    inside[c] = 2 * seen > all ? 1 : 0;
    const best = votes.indexOf(Math.max(...votes));
    if (!inside[c] || !votes[best]) continue;
    cells[c] = best;
    for (let i = 0; i < 3; i++) colors[i][c] = sums[i][best] / votes[best];
  }
  return { cw, ch, cells, colors, inside };
}

// Which colors are the sea: compares all the ways to share them out. Returns the best one, or null.
function seaColors(colors, map, ink) {
  const { cw, ch, cells, inside } = map;
  const n = colors.length;
  if (n < 2) return null;
  const area = new Float64Array(n);
  const border = new Float64Array(n);
  const inked = new Float64Array(n);
  const touch = Array.from({ length: n }, () => new Float64Array(n));
  const jump = Array.from({ length: n }, () => new Float64Array(n));
  let [soft, pairs] = [0, 0];
  for (let k = 0; k < cw * ch; k++) {
    if (cells[k] === OUTSIDE) continue;
    const c = cells[k];
    area[c]++;
    inked[c] += ink[k];
    if (onBorder(inside, k, cw, ch)) border[c]++;
    for (const o of [k % cw < cw - 1 ? k + 1 : -1, k + cw < cw * ch ? k + cw : -1]) {
      if (o < 0 || cells[o] === OUTSIDE) continue;
      const [l, a, b] = map.colors;
      const d = norm(l[k] - l[o], a[k] - a[o], b[k] - b[o]);
      touch[c][cells[o]]++;
      touch[cells[o]][c]++;
      // Only sharp ones: a sea may darken little by little.
      jump[c][cells[o]] += Math.max(0, d - 4);
      jump[cells[o]][c] += Math.max(0, d - 4);
      pairs++;
      if (d > 0.7 && d < 6) soft++;
    }
  }
  const sum = (v) => v.reduce((a, b) => a + b, 0);
  const [cellCount, borderCount] = [sum(area), Math.max(1, sum(border))];
  const allJumps = sum(jump.map(sum));
  const grey = colors.every((c) => norm(c[1], c[2]) < 2.5);
  const dark = grey && soft > 0.2 * pairs; // a map of heights
  const order = colors.map((_, c) => c).sort((a, b) => colors[a][0] - colors[b][0]);
  const blue = colors.map(blueness);
  const options = [];
  for (let set = 1; set < 2 ** n - 1; set++) {
    const sea = colors.map((_, c) => (set >> c) & 1);
    // Without hues, the sea is a range of greys; on a map of heights, the lowest ones.
    if (grey) {
      const turns = order.reduce((t, c, k) => t + (sea[c] !== (sea[order[k - 1]] ?? 0) ? 1 : 0), 0);
      if (turns > 2 || (dark && !sea[order[0]])) continue;
    }
    const share = [0, 0];
    let [edges, main, cut, cutJump, inSea, blueLand] = [0, -1, 0, 0, 0, 0];
    const inks = [0, 0];
    for (let c = 0; c < n; c++) {
      share[sea[c]] += area[c];
      inks[sea[c]] += inked[c];
      if (!sea[c]) { blueLand += blue[c] * area[c]; continue; }
      edges += border[c];
      if (main < 0 || area[c] > area[main]) main = c;
      for (let d = 0; d < n; d++) {
        if (sea[d]) inSea += jump[c][d]; else { cut += touch[c][d]; cutJump += jump[c][d]; }
      }
    }
    if (!cut || share[1] < 0.04 * cellCount || share[0] < 0.015 * cellCount) continue;
    const part = share[1] / cellCount;
    // Shades of blue go together, but no other colors do.
    const apart = (c) => (Math.abs(blue[main]) > 0.5 ? Math.abs(blue[c] - blue[main]) > 0.6 : !grey && norm(...[0, 1, 2].map((i) => colors[c][i] - colors[main][i])) > 6);
    const odd = colors.reduce((t, _, c) => t + (sea[c] && apart(c) ? area[c] : 0), 0);
    const terms = {
      blue: blue[main] * Math.min(1, part / 0.3) - (0.4 * blueLand) / share[0] - (3 * odd) / share[1],
      black: grey && sea[order[0]] ? 0.15 : 0,
      // A blue sea may well be in the middle of the lands.
      border: Math.min(1, edges / borderCount / 0.65) * (1 - 0.6 * Math.max(0, blue[main])),
      smooth: (-1.5 * inSea) / Math.max(1, allJumps),
      strong: cutJump / (cutJump + 4 * cut),
      thick: -0.8 * Math.max(0, Math.min(1, cut / Math.min(...share) - 0.6)),
      size: -Math.max(0, 0.62 - part) - 0.5 * Math.max(0, part - 0.8) - (part > 0.93 ? 0.5 : 0),
      ink: 0.6 * (inks[0] / share[0] - inks[1] / share[1]),
    };
    options.push({ sea, main, terms, score: sum(Object.values(terms)) });
  }
  options.sort((a, b) => b.score - a.score);
  // The sea is in one piece, & holds islands more often than the land holds lakes.
  for (const option of options.slice(0, 40)) {
    const { groups } = groupsOf(cells.map((c) => (c === OUTSIDE ? OUTSIDE : option.sea[c])), cw, ch);
    const seas = groups.filter((g) => g.label);
    const lands = groups.filter((g) => !g.label);
    const alone = (list) => list.filter((g) => !g.edge && g.area > 2).length;
    option.terms.whole = (0.7 * seas.reduce((m, g) => Math.max(m, g.area), 0)) / sum(seas.map((g) => g.area));
    option.terms.islands = 0.5 * (alone(lands) / (alone(lands) + 3) - alone(seas) / (alone(seas) + 3));
    option.score += option.terms.whole + option.terms.islands;
  }
  const [best] = options.slice(0, 40).sort((a, b) => b.score - a.score);
  if (!best) return null;
  const softness = soft / pairs;
  return { ...best, dark, blue: blue[best.main] > 0.5, flat: softness < 0.2, clear: best.terms.strong > 0.3 + 0.4 * softness };
}

// ---------------- Sea or land, by outlines ----------------
// Lines without those of a grid: straight ones all across the map
function withoutGrid(ink, w, h) {
  const out = ink.slice();
  for (const [n, step, m, next] of [[h, w, w, 1], [w, 1, h, w]]) {
    for (let i = 4; i < n - 4; i++) {
      let count = 0;
      for (let j = 0; j < m; j++) count += ink[i * step + j * next];
      if (count < 0.5 * m) continue;
      // What crosses them stays.
      for (let j = 0; j < m; j++) {
        const k = i * step + j * next;
        if (!ink[k - 4 * step] && !ink[k + 4 * step]) out[k] = 0;
      }
    }
  }
  return out;
}

// Regions that lines close; the sea is the one that goes along the borders. Null if the lines close nothing.
function seaByOutlines(ink, valid, w, h) {
  for (const gap of [3, 6, 10]) {
    // Lines may be broken: what a disc of this size cannot go through is closed.
    const near = extreme(ink, w, h, gap, true);
    const { ids, groups } = groupsOf(near.map((v, k) => (v || !valid[k] ? OUTSIDE : 0)), w, h);
    // The inside of a letter is no region.
    for (let k = 0; k < w * h; k++) if (ids[k] >= 0 && groups[ids[k]].area < 80) ids[k] = -1;
    fillGaps(ids, w, h);
    const full = new Float64Array(groups.length);
    const border = new Float64Array(groups.length);
    const shared = new Map();
    let [total, around] = [0, 0];
    for (let k = 0; k < w * h; k++) {
      if (!valid[k]) continue;
      const id = ids[k];
      total++;
      full[id]++;
      if (onBorder(valid, k, w, h)) { border[id]++; around++; }
      else for (const o of [k + 1, k + w]) if (ids[o] !== id) for (const key of [id * groups.length + ids[o], ids[o] * groups.length + id]) shared.set(key, (shared.get(key) ?? 0) + 1);
    }
    let [main, most] = [-1, -Infinity];
    groups.forEach((g, id) => {
      if (g.area < 0.05 * total) return;
      const score = border[id] / around + (0.5 * full[id]) / total - (full[id] - g.area) / full[id];
      if (score > most) [main, most] = [id, score];
    });
    if (main < 0) continue;
    if (full[main] > 1.5 * groups[main].area) return false; // a page of text
    const touching = new Float64Array(groups.length);
    for (const [key, n] of shared) touching[Math.floor(key / groups.length)] += n;
    // A land from top to bottom leaves a sea on each side.
    const sea = groups.map((g, id) => id === main || (full[id] > 0.02 * total && border[id] > 0.04 * around && (shared.get(id * groups.length + main) ?? 0) < 0.15 * touching[id]));
    let land = 0;
    for (let k = 0; k < w * h; k++) if (valid[k] && !sea[ids[k]]) land++;
    if (land > 0.04 * total && land < 0.95 * total) return Uint8Array.from(ids, (id) => (sea[id] ? SEA : LAND));
  }
  return null;
}

// On a map of plain colors, what a line parts from the sea & is not quite of its color is a country, however blue.
function dropLookalikes(found, sea, ink, lab, w, h) {
  const apart = extreme(ink, w, h, 1, true);
  const { ids, groups } = groupsOf(apart.map((v, k) => (v || found[k] !== SEA ? OUTSIDE : SEA)), w, h);
  const alike = new Float64Array(groups.length);
  for (let k = 0; k < w * h; k++) if (ids[k] >= 0 && norm(lab[0][k] - sea[0], lab[1][k] - sea[1], lab[2][k] - sea[2]) < 3) alike[ids[k]]++;
  const main = groups.reduce((best, g, k) => (g.area > groups[best].area ? k : best), 0);
  const land = groups.map((g, k) => k !== main && g.area > 60 && alike[k] < 0.15 * g.area);
  const near = extreme(maskOf(w * h, (k) => ids[k] >= 0 && land[ids[k]]), w, h, 3, true);
  for (let k = 0; k < w * h; k++) if (near[k] && found[k] === SEA) found[k] = ids[k] < 0 ? -1 : land[ids[k]] ? LAND : SEA;
}

// Zones without the specks, nor the holes, smaller than these areas. A small island must have a heart: `sure` tells
// the pixels seen as land by their own color. That of a letter is only met along its strokes.
function withoutSpecks(zones, sure, w, h, island, lake) {
  const { ids, groups } = groupsOf(zones, w, h);
  const heart = new Uint8Array(groups.length);
  const solid = extreme(sure, w, h, 1, false);
  for (let k = 0; k < w * h; k++) if (solid[k]) heart[ids[k]] = 1;
  return zones.map((z, k) => {
    const { area } = groups[ids[k]];
    if (z === LAND) return area < island || (area < 700 && !heart[ids[k]]) ? SEA : LAND;
    return area < lake ? LAND : SEA;
  });
}

// Rivers are no sea, nor are lines land: gives away what is long & thin.
function withoutThreads(zones, w, h) {
  for (const zone of [SEA, LAND]) {
    const own = maskOf(w * h, (k) => zones[k] === zone);
    const wide = extreme(extreme(own, w, h, 2, false), w, h, 2, true);
    if (zone === SEA) {
      const thin = groupsOf(own.map((v, k) => (v && !wide[k] ? 1 : OUTSIDE)), w, h);
      for (let k = 0; k < w * h; k++) if (thin.ids[k] >= 0 && thin.groups[thin.ids[k]].area > 50) zones[k] = LAND;
    } else {
      // The lines of a grid hold to the lands they cross: a cape is never that long.
      for (const [r, most] of [[1, 80], [2, 240], [3, 600]]) {
        const thick = r === 2 ? wide : extreme(extreme(own, w, h, r, false), w, h, r, true);
        const thin = groupsOf(own.map((v, k) => (v && !thick[k] ? 1 : OUTSIDE)), w, h);
        for (let k = 0; k < w * h; k++) if (thin.ids[k] >= 0 && thin.groups[thin.ids[k]].area > most) [zones[k], own[k]] = [SEA, 0];
      }
      // An isthmus is thin too, but it holds to larger lands.
      const { ids, groups } = groupsOf(own.map((v) => (v ? 1 : OUTSIDE)), w, h);
      const heart = new Uint8Array(groups.length);
      for (let k = 0; k < w * h; k++) if (wide[k] && ids[k] >= 0) heart[ids[k]] = 1;
      for (let k = 0; k < w * h; k++) if (ids[k] >= 0 && !heart[ids[k]] && groups[ids[k]].area > 60) zones[k] = SEA;
    }
  }
}

// Legends: boxes of one label with text in them. Calls `found` with the place of each.
function eachBox({ ids, groups }, ink, w, h, least, found) {
  groups.forEach((g, id) => {
    const [bw, bh] = [g.right - g.left + 1, g.bottom - g.top + 1];
    if (Math.min(bw, bh) < least || bw * bh > 0.12 * w * h || !g.left || !g.top || g.right === w - 1 || g.bottom === h - 1) return;
    const own = (x, y) => (ids[y * w + x] === id ? 1 : 0);
    let [rows, columns, inked] = [[0, 0], [0, 0], 0];
    for (let x = g.left; x <= g.right; x++) { rows[0] += own(x, g.top); rows[1] += own(x, g.bottom); }
    for (let y = g.top; y <= g.bottom; y++) { columns[0] += own(g.left, y); columns[1] += own(g.right, y); }
    for (let y = g.top; y <= g.bottom; y++) for (let x = g.left; x <= g.right; x++) inked += ink[y * w + x];
    if (Math.min(...rows) > 0.8 * bw && Math.min(...columns) > 0.8 * bh && inked > 0.05 * bw * bh) found(g);
  });
}

// Islands that are none: legends, clouds over a blue sea, compasses & sea monsters.
function dropDecor(zones, { flat, blue }, lab, ink, strokes, w, h) {
  const all = groupsOf(zones, w, h);
  const { ids, groups } = all;
  const drop = new Set();
  eachBox(all, ink, w, h, 40, (g) => drop.add(g));
  const inked = new Float64Array(groups.length);
  const pale = new Float64Array(groups.length);
  for (let k = 0; k < w * h; k++) {
    inked[ids[k]] += strokes[k];
    if (norm(lab[1][k], lab[2][k]) < 5 && lab[0][k] > 40) pale[ids[k]]++;
  }
  groups.forEach((g, id) => {
    if (g.label !== LAND || g.edge || g.area > 0.02 * w * h) return;
    if (flat === undefined ? inked[id] > 0.3 * g.area : blue && !flat && pale[id] > 0.7 * g.area) drop.add(g);
  });
  for (let k = 0; k < w * h; k++) if (drop.has(groups[ids[k]])) zones[k] = SEA;
}

// Words: signs of about the same height, side by side. Tells which groups of ink are letters.
function lettersOf(groups) {
  const size = (g) => g.bottom - g.top + 1;
  const signs = groups.map((g, id) => ({ ...g, id, tall: size(g), fill: g.area / size(g) / (g.right - g.left + 1) })).filter((g) => g.tall > 5 && g.tall < 50 && g.right - g.left < 3 * g.tall && g.area > 8);
  signs.sort((a, b) => a.left - b.left);
  const words = [];
  signs.forEach((g, k) => {
    g.word ??= words[words.push([]) - 1];
    g.word.push(g);
    for (let i = k + 1; i < signs.length && signs[i].left < g.right + 1.5 * g.tall; i++) {
      const next = signs[i];
      const tall = Math.max(g.tall, next.tall);
      if (!next.word && Math.min(g.tall, next.tall) > 0.5 * tall && Math.abs(g.top + g.bottom - next.top - next.bottom) < 0.7 * tall) {
        next.word = g.word;
        break;
      }
    }
  });
  const letters = new Uint8Array(groups.length);
  for (const word of words) {
    const fill = word.reduce((t, g) => t + g.fill, 0) / word.length;
    if (word.length > 3 && fill < 0.65) for (const g of word) letters[g.id] = 1;
  }
  return letters;
}

// ---------------- Mountains ----------------
// By their colors: brown, then grey & white on maps of altitudes & on photographs, or the brightest on maps of heights.
function highColors(zones, lab, written, { dark, flat }, w, h) {
  const high = new Uint8Array(w * h);
  const [L, A, B] = lab;
  if (dark) {
    const levels = new Uint32Array(128);
    let n = 0;
    for (let k = 0; k < w * h; k++) if (zones[k] === LAND) { levels[Math.max(0, L[k]) | 0]++; n++; }
    const level = (share) => { let [v, sum] = [0, levels[0]]; while (sum < share * n) sum += levels[++v]; return v; };
    const [low, top] = [level(0.03), level(0.985)];
    if (top - low < 12) return null;
    for (let k = 0; k < w * h; k++) high[k] = zones[k] === LAND && L[k] > low + 0.55 * (top - low) ? 1 : 0;
    return high;
  }
  const [l, a, b] = lab.map((v) => blurred(v, w, h, 2));
  // Colors of the coast are mixed with those of the sea.
  const inland = extreme(zones.map((z) => (z === LAND ? 1 : 0)), w, h, 4, false);
  const pale = new Uint8Array(w * h).fill(OUTSIDE);
  let [land, odd, vivid, found] = [0, 0, 0, 0];
  for (let k = 0; k < w * h; k++) {
    if (!inland[k] || written[k]) continue;
    land++;
    const chroma = norm(a[k], b[k]);
    const hue = (Math.atan2(b[k], a[k]) * 180) / Math.PI; // 30 red, 60 brown, 100 yellow, 140 green, below 0 blue & purple
    if (chroma > 4 && (hue < 20 || hue > 170)) odd++;
    if (chroma > 4) vivid++;
    if (chroma > 3.5 && hue > 20 && hue < 88 && l[k] < 64) high[k] = 1;
    else if (!flat && chroma < 3.5 && l[k] > 55) pale[k] = 1;
  }
  // Snow, unless it goes down to the sea: then it is ice.
  const { ids, groups } = groupsOf(pale, w, h);
  const rim = groups.map(() => [0, 0]);
  for (let k = 0; k < w * h; k++) {
    if (ids[k] < 0) continue;
    for (const o of [k - 1, k + 1, k - w, k + w]) if (ids[o] !== ids[k]) { rim[ids[k]][0]++; if (!inland[o]) rim[ids[k]][1]++; }
  }
  for (let k = 0; k < w * h; k++) {
    if (ids[k] >= 0 && rim[ids[k]][1] < 0.2 * rim[ids[k]][0]) high[k] = 1;
    found += high[k];
  }
  // Countries of all colors, or a land all brown or all grey, tell nothing.
  return odd > 0.25 * land || vivid < 0.4 * land || found > 0.5 * land || found < 0.003 * land ? null : high;
}

// By the signs drawn on old maps: crowds of small peaks, two strokes that go down from a point.
function highSigns(zones, strokes, { ids, groups }, w, h) {
  const inland = extreme(zones.map((z) => (z === LAND ? 1 : 0)), w, h, 6, false);
  // Coasts, borders & rivers wind their way too, but they go far for little ink.
  const line = groups.map((g) => {
    const [bw, bh] = [g.right - g.left + 1, g.bottom - g.top + 1];
    return norm(bw, bh) > 70 && g.area < 0.15 * bw * bh;
  });
  const peaks = new Float32Array(w * h);
  const REACH = 7;
  let count = 0;
  for (let y = 5; y < h - 3 * REACH; y++) {
    for (let x = REACH; x < w - REACH; x++) {
      const k = y * w + x;
      if (!strokes[k] || strokes[k - w] || !inland[k] || line[ids[k]]) continue;
      // Follows the stroke down on each side: straight & steep.
      let alone = true;
      const ok = [-1, 1].every((side) => {
        let at = k;
        for (let t = 1; t <= REACH; t++) {
          at += side;
          let down = 0;
          while (down < 4 && !strokes[at]) { at += w; down++; }
          if (down === 4) return false;
          if (strokes[at - 3 * w] || strokes[at - 4 * w]) alone = false;
        }
        const slope = Math.floor((at - side * REACH - k) / w) / REACH;
        return slope > 0.5 && slope < 2.6;
      });
      if (!ok) continue;
      let near = false;
      for (let dy = -4; dy <= 0 && !near; dy++) for (let dx = -4; dx <= 4; dx++) if (peaks[k + dy * w + dx]) near = true;
      if (near) continue;
      peaks[k] = 1;
      count += alone; // the others may be letters, or signs that overlap
    }
  }
  if (count < 12) return null; // a few letters look like them
  // From one sign to the next, but not the lone ones
  const R = 28;
  const crowd = blurred(peaks, w, h, R);
  return blurred(crowd.map((v) => (v * (2 * R + 1) ** 2 > 1.5 ? 1 : 0)), w, h, 10).map((v) => (v > 0.75 ? 1 : 0));
}

function raiseMountains(zones, high, w, h) {
  const smooth = blurred(high, w, h, 3);
  const { ids, groups } = groupsOf(zones.map((z, k) => (z === LAND && smooth[k] > 0.42 ? 1 : OUTSIDE)), w, h);
  return zones.map((z, k) => (ids[k] >= 0 && groups[ids[k]].area > 60 ? MOUNTAINS : z));
}

// ---------------- Archipelagos & trenches ----------------
function gatherIslands(zones, w, h) {
  const { ids, groups } = groupsOf(zones.map((z) => (z === MOUNTAINS ? LAND : z)), w, h);
  const small = groups.map((g) => g.label === LAND && g.area < 400 && !g.edge);
  if (small.filter((v) => v).length < 5) return zones;
  const spots = new Float32Array(w * h);
  groups.forEach((g, id) => { if (small[id]) spots[((g.top + g.bottom) >> 1) * w + ((g.left + g.right) >> 1)] = 1; });
  // Blurred twice, the squares around them get round corners.
  const squares = extreme(maskOf(w * h, (k) => ids[k] >= 0 && small[ids[k]]), w, h, 24, true);
  const near = blurred(blurred(squares, w, h, 10), w, h, 10);
  const patches = groupsOf(zones.map((z, k) => (near[k] > 0.5 && (z === SEA || (ids[k] >= 0 && small[ids[k]])) ? 1 : OUTSIDE)), w, h);
  const inside = new Float64Array(patches.groups.length);
  for (let k = 0; k < w * h; k++) if (patches.ids[k] >= 0) inside[patches.ids[k]] += spots[k];
  const crowded = patches.groups.map((_, id) => inside[id] > 5);
  return zones.map((z, k) => (patches.ids[k] >= 0 && crowded[patches.ids[k]] ? ISLANDS : z));
}

// Narrow bands of the sea, far darker than what is around
function digTrenches(zones, lab, w, h) {
  const sea = zones.map((z) => (z === SEA ? 1 : 0));
  const known = blurred(sea, w, h, 25);
  const around = blurred(lab[0].map((l, k) => (sea[k] ? l : 0)), w, h, 25);
  // Their sharp sides may have had them taken for land.
  const deep = zones.map((z, k) => ((z === SEA || z === LAND) && known[k] > 0.1 && around[k] / known[k] - lab[0][k] > 14 && blueness([0, lab[1][k], lab[2][k]]) > 0.5 ? 1 : 0));
  if (!deep.includes(1)) return zones;
  const smooth = blurred(deep, w, h, 2);
  const wide = blurred(deep, w, h, 12);
  const { ids, groups } = groupsOf(smooth.map((v) => (v > 0.5 ? 1 : OUTSIDE)), w, h);
  const widest = new Float32Array(groups.length);
  for (let k = 0; k < w * h; k++) if (ids[k] >= 0) widest[ids[k]] = Math.max(widest[ids[k]], wide[k]);
  const shore = new Float64Array(groups.length);
  const ground = blurred(zones.map((z, k) => (z === LAND && ids[k] < 0 ? 1 : 0)), w, h, 8);
  for (let k = 0; k < w * h; k++) if (ids[k] >= 0) shore[ids[k]] += ground[k];
  const band = groups.map((g, id) => {
    const length = norm(g.right - g.left, g.bottom - g.top);
    return length > 45 && g.area > 4 * length && widest[id] < 0.95 && g.area < 0.2 * length ** 2 && shore[id] < 0.03 * g.area;
  });
  return zones.map((z, k) => (ids[k] >= 0 && band[ids[k]] ? TRENCH : z));
}

// ---------------- All together ----------------
// Splits a map by its colors: { zones, sure, score, ... }, null if none tells the sea from the land, or false if this
// is no map at all. `sure` tells the pixels seen as land by their own color.
function splitByColors(lab, { ink, lines, written }, valid, w, h) {
  let colors = mainColors(lab, valid);
  const labels = new Int8Array(w * h).fill(-1);
  for (let k = 0; k < w * h; k++) if (valid[k]) labels[k] = nearest(colors, lab[0][k], lab[1][k], lab[2][k]);
  let map = cellsOf(labels, lab, valid, colors.length, w, h);
  // How many pixels each color has, how many of them are ink, & how many are where it is the most common one
  const seen = colors.map(() => [0, 0, 0]);
  for (let k = 0; k < w * h; k++) {
    if (labels[k] < 0) continue;
    const s = seen[labels[k]];
    s[0]++;
    s[1] += ink[k];
    if (map.cells[((k / w / CELL) | 0) * map.cw + (((k % w) / CELL) | 0)] === labels[k]) s[2]++;
  }
  // Colors of ink, then those that lines share with some small country
  const inks = seen.map(([n, inked, own]) => inked > 0.5 * n && own < 0.5 * n);
  const faint = seen.map(([n, inked, own]) => inked > 0.5 * n && own < 0.65 * n).filter((_, c) => !inks[c]);
  const rank = colors.map((_, c) => (inks[c] ? -1 : inks.slice(0, c).filter((ink) => !ink).length));
  colors = colors.filter((_, c) => !inks[c]);
  for (let k = 0; k < w * h; k++) {
    if (labels[k] < 0) continue;
    const c = (labels[k] = written[k] ? -1 : rank[labels[k]]);
    if (c >= 0 && ink[k] && (faint[c] || norm(lab[0][k] - colors[c][0], lab[1][k] - colors[c][1], lab[2][k] - colors[c][2]) > 6)) labels[k] = -1;
  }

  map = cellsOf(labels, lab, valid, colors.length, w, h);
  const { cw, ch, cells } = map;
  const inkShare = blurred(ink, w, h, CELL);
  const inkOf = Float32Array.from({ length: cw * ch }, (_, c) => inkShare[Math.min(h - 1, ((c / cw) | 0) * CELL + 4) * w + Math.min(w - 1, (c % cw) * CELL + 4)]);
  // Legends, without the lines of a grid of the same color that may touch them
  const square = [0, 1, cw, cw + 1];
  const thick = cells.map((c, k) => (square.some((back) => square.every((o) => cells[k - back + o] === c)) ? c : OUTSIDE));
  let boxes = 0;
  eachBox(groupsOf(thick, cw, ch), inkOf, cw, ch, 5, (g) => {
    boxes++;
    for (let y = g.top; y <= g.bottom; y++) cells.fill(OUTSIDE, y * cw + g.left, y * cw + g.right + 1);
    const [left, right] = [g.left * CELL - 4, Math.min(w, (g.right + 1) * CELL + 4)];
    for (let y = g.top * CELL - 4; y < Math.min(h, (g.bottom + 1) * CELL + 4); y++) labels.fill(-1, y * w + left, y * w + right);
  });
  if (boxes > 12) return false; // a wall, a table...

  const best = seaColors(colors, map, inkOf);
  if (!best?.clear) return null;
  const main = colors[best.main];
  const found = labels.map((c) => (c < 0 ? -1 : best.sea[c] ? SEA : LAND));
  const sure = maskOf(w * h, (k) => found[k] === LAND);
  if (best.flat) dropLookalikes(found, main, lines, lab, w, h);
  const mostly = blurred(fillGaps(found, w, h), w, h, 2);
  return { zones: maskOf(w * h, (k) => mostly[k] > 0.5), sure, score: best.score, flat: best.flat, dark: best.dark, blue: best.blue, light: main[0] };
}

// Null if there is no map to be seen.
function trace({ data, width: w, height: h }) {
  const raw = toLab(data, w * h);
  let lab = raw.map((v) => median(v, w, h));
  const valid = maskOf(w * h, (k) => data[4 * k + 3] > 127);

  // Thin parts darker, & lighter, than what is around
  const closed = extreme(extreme(raw[0], w, h, 5, true), w, h, 5, false);
  const opened = extreme(extreme(raw[0], w, h, 5, false), w, h, 5, true);
  const strokes = maskOf(w * h, (k) => closed[k] - raw[0][k] > 7);
  const lights = maskOf(w * h, (k) => raw[0][k] - opened[k] > 7);
  const ink = maskOf(w * h, (k) => strokes[k] || lights[k]);
  const signs = groupsOf(strokes.map((v) => (v ? 1 : OUTSIDE)), w, h);

  const text = new Uint8Array(w * h);
  for (const { ids, groups } of [signs, groupsOf(lights.map((v) => (v ? 1 : OUTSIDE)), w, h)]) {
    const letters = lettersOf(groups);
    for (let k = 0; k < w * h; k++) if (ids[k] >= 0 && letters[ids[k]]) text[k] = 1;
  }
  const written = extreme(text, w, h, 2, true);

  let read;
  if (isCutOut(valid, w, h)) read = { zones: valid.slice(), sure: valid, flat: true };
  else {
    const barrier = ink.slice();
    const step = (k, o) => norm(lab[0][k] - lab[0][o], lab[1][k] - lab[1][o], lab[2][k] - lab[2][o]);
    for (let k = 0; k < w * h - 3 * w; k++) if (k % w < w - 3 && step(k, k + 3) + step(k, k + 3 * w) > 6) barrier[k + w + 1] = 1;
    cutMargins(valid, barrier, w, h);

    const lines = withoutGrid(ink, w, h);
    read = splitByColors(lab, { ink, lines, written }, valid, w, h);
    if (read === null) {
      const zones = seaByOutlines(lines, valid, w, h);
      read = zones && { zones, sure: zones }; // false stays false
    }
    if (read === null || read.score < 1.4) {
      // What is hatched has a tone rather than a color.
      const tones = raw.map((v) => blurred(v, w, h, 5));
      const none = new Uint8Array(w * h);
      const again = splitByColors(tones, { ink: none, lines: none, written: none }, valid, w, h);
      if (again && again.score > (read?.score ?? 0) + 0.3) [read, lab] = [again, tones];
    }
    if (!read) return null;
  }

  let zones = withoutSpecks(read.zones, read.sure, w, h, 40, 250);
  withoutThreads(zones, w, h);
  dropDecor(zones, read, lab, ink, strokes, w, h);
  let [coast, land, total] = [0, 0, 0];
  for (let k = 0; k < w * h; k++) {
    if (!valid[k]) { zones[k] = OUTSIDE; continue; }
    total++;
    land += zones[k];
    if (k >= w && valid[k - 1] && valid[k - w]) coast += (zones[k] !== zones[k - 1]) + (zones[k] !== zones[k - w]);
  }
  if (coast > 0.08 * Math.sqrt(land * (total - land))) return null; // crumbs

  if (read.blue && read.light > 45) zones = digTrenches(zones, lab, w, h);
  const high = [highSigns(zones, strokes, signs, w, h), read.flat === undefined ? null : highColors(zones, lab, written, read, w, h)];
  const extent = high.map((mask) => mask?.reduce((sum, v) => sum + v, 0) ?? 0);
  if (extent[0] || extent[1]) zones = raiseMountains(zones, high[extent[0] > extent[1] ? 0 : 1], w, h);
  return gatherIslands(zones, w, h);
}

// Zones at another size, with smooth outlines rather than large pixels.
function enlarge(zones, w, h, width, height) {
  const out = new Uint8Array(width * height);
  // Where the 16 pixels around have the same zone, it is that one.
  const plain = new Uint8Array(w * h);
  for (let y = 1; y < h - 2; y++) {
    for (let x = 1; x < w - 2; x++) {
      const k = y * w + x;
      let same = 1;
      for (let dy = -w; dy <= 2 * w && same; dy += w) for (let dx = -1; dx < 3; dx++) if (zones[k + dy + dx] !== zones[k]) same = 0;
      plain[k] = same;
    }
  }
  const spline = (t) => [(1 - t) ** 3 / 6, (3 * t ** 3 - 6 * t ** 2 + 4) / 6, (3 * (1 - t) ** 3 - 6 * (1 - t) ** 2 + 4) / 6, t ** 3 / 6];
  const columns = Int32Array.from({ length: width }, (_, i) => Math.floor(Math.max(0, Math.min(w - 1, ((i + 0.5) * w) / width - 0.5))));
  const across = Array.from(columns, (x, i) => spline(Math.max(0, Math.min(w - 1, ((i + 0.5) * w) / width - 0.5)) - x));
  const votes = new Float32Array(256);
  for (let j = 0; j < height; j++) {
    const v = Math.max(0, Math.min(h - 1, ((j + 0.5) * h) / height - 0.5));
    const y = Math.floor(v);
    const down = spline(v - y);
    for (let i = 0; i < width; i++) {
      const x = columns[i];
      let best = zones[y * w + x];
      if (!plain[y * w + x]) {
        const weights = across[i];
        votes.fill(0);
        for (let dy = 0; dy < 4; dy++) {
          const row = Math.max(0, Math.min(h - 1, y + dy - 1)) * w;
          for (let dx = 0; dx < 4; dx++) votes[zones[row + Math.max(0, Math.min(w - 1, x + dx - 1))]] += down[dy] * weights[dx];
        }
        for (const z of [SEA, LAND, MOUNTAINS, ISLANDS, TRENCH, OUTSIDE]) if (votes[z] > votes[best]) best = z;
      }
      out[j * width + i] = best;
    }
  }
  return out;
}

if (typeof importScripts === "function") {
  onmessage = ({ data: { picture, width, height } }) => {
    const zones = trace(picture);
    postMessage(zones && enlarge(zones, picture.width, picture.height, width, height));
  };
}
